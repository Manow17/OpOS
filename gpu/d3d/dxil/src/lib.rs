//! `opos-dxil`: the bytecode of shader models 6 (Direct3D 12), read into the
//! shared shader form. Phase 9.
//!
//! * `bits`, `module`: LLVM 3.7's bitcode, as its documentation has it.
//! * `facts`, `op`: what DXIL's specification puts into it.
//! * `inline`, `flow`, `plan`: a function without calls and jumps.
//! * `translate`, `emit`: the form.
//! * `list`: a module as text.

#![no_std]

extern crate alloc;

pub mod bits;
mod emit;
mod facts;
mod flow;
mod inline;
pub mod list;
pub mod module;
pub mod op;
mod plan;
mod translate;

use alloc::vec::Vec;
use facts::Entry;
use module::Module;
use opos_dxcontainer::{Container, Error, names};
use opos_gputypes::front::{Facts, Front, Places, Refused, limit};
use plan::Plan;

/// What is wrong with a shader, or what of it cannot be translated.
pub type Bad = &'static str;

/// Changes whenever the translation of some shader does.
pub const VERSION: u32 = 1;

/// A shader that was read and understood, but for what it is bound to.
pub struct Program {
    kind: u32,
    model: [u8; 2],
    module: Module,
    entry: Entry,
    main: Plan,
    patch: Option<Plan>,
}

/// Reads a container.
pub fn parse(bytes: &[u8]) -> Result<Program, Refused> {
    if bytes.len() > limit::BYTES {
        return Err(Refused::Large("a shader's bytes"));
    }
    let container = Container::read(bytes).map_err(|e| match e {
        Error::Signature(why) => Refused::Broken(why),
        Error::NotAContainer => Refused::Broken("not a container"),
        Error::Version => Refused::Broken("a container of another version"),
        Error::Short => Refused::Broken("the container ends too soon"),
    })?;
    let part = container.part(names::DXIL).ok_or(Refused::Broken("no DXIL in the container"))?;
    let (kind, model, code) = bitcode(part).ok_or(Refused::Broken("the DXIL part is too short"))?;
    Program::new(kind, model, Module::read(code).map_err(Refused::Broken)?)
}

/// The kind and model of the shader, and its bitcode.
fn bitcode(part: &[u8]) -> Option<(u32, [u8; 2], &[u8])> {
    let word = |at: usize| Some(u32::from_le_bytes(part.get(at..at + 4)?.try_into().ok()?));
    let version = word(0)?;
    // The offset counts from the magic, 8 bytes in.
    let start = usize::try_from(word(16)?).ok()?.checked_add(8)?;
    let code = part.get(start..start.checked_add(word(20)? as usize)?)?;
    (word(8)? == u32::from_le_bytes(*b"DXIL")).then_some((version >> 16, [(version >> 4 & 15) as u8, (version & 15) as u8], code))
}

impl Program {
    fn new(kind: u32, model: [u8; 2], module: Module) -> Result<Program, Refused> {
        let entry = facts::read(&module, kind, model)?;
        let main = Plan::new(&module, entry.main)?;
        let patch = entry.patch.map(|f| Plan::new(&module, f)).transpose()?;
        Ok(Program { kind, model, module, entry, main, patch })
    }

    /// The same shader with a changed module, as tests make some.
    pub fn with(&self, change: impl FnOnce(&mut Module)) -> Result<Program, Refused> {
        let mut module = self.module.clone();
        change(&mut module);
        Program::new(self.kind, self.model, module)
    }

    pub fn facts(&self) -> &Facts {
        &self.entry.facts
    }

    /// The module as it was read, for `list`.
    pub fn module(&self) -> &Module {
        &self.module
    }

    pub fn translate(&self, places: &Places) -> Result<Front, Refused> {
        let mut data = Vec::new();
        let shader = translate::write(&self.module, &self.entry, &self.main, false, places, &mut data)?;
        let patch = self.patch.as_ref().map(|p| translate::write(&self.module, &self.entry, p, true, places, &mut data)).transpose()?;
        Ok(Front { shader, patch, data })
    }
}
