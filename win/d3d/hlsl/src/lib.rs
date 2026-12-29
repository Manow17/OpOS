//! `opos-hlsl`: a compiler for HLSL up to shader model 5.1. ARCHITECTURE.md,
//! "The HLSL compiler".
//!
//! * `pre/`: the preprocessor, bytes to tokens; `parse/`: the parser.
//! * `check/`: types, overloads, conversions: called by the parser, it builds
//!   `tree.rs`, where nothing is left to guess.
//! * `lower/`: the tree into the shader form, every call inline; what the
//!   shader's signatures and constant buffers are ([`Unit`]).
//! * `write/`: DXBC of a [`Unit`] (Phase 9 piece 22).
//! * `report.rs`: messages as fxc writes them; `names.rs`, `types.rs`.
//!
//! **Limits.** The source may come from anywhere: nesting, macros, unrolling
//! and the size of the shader are bounded, each with an error, and no part
//! goes as deep as the source says.

#![no_std]

extern crate alloc;

mod check;
mod lower;
mod names;
mod parse;
mod pre;
mod report;
mod token;
mod tree;
mod types;
mod write;

use alloc::string::String;
use alloc::vec::Vec;
use opos_gputypes::front::{Binding, Class, Facts};
use opos_gputypes::shader::Shader;

pub struct Input<'a> {
    pub source: &'a [u8],
    pub name: &'a str,
    pub defines: &'a [(&'a str, &'a str)],
    pub include: Option<&'a mut Include<'a>>,
    pub entry: &'a str,
    pub profile: &'a str,
    pub flags: u32, // D3DCOMPILE_*
}
/// Gives a file: its name, whether it stands in "..." rather than <...>, and
/// how many files the `#include` is in, 0 in the source.
pub type Include<'a> = dyn FnMut(&str, bool, usize) -> Option<Vec<u8>> + 'a;
pub struct Output { pub container: Option<Vec<u8>>, pub messages: String } // messages: as fxc writes them
/// Checked, with every name resolved, every call inline: the front (21)
/// makes it, the writer of DXBC (22) reads it.
#[derive(Clone, PartialEq, Debug)]
pub struct Unit {
    pub shader: Shader, // bound as `Unit::bindings` says
    pub patch: Option<Shader>, // a hull shader's second part, once a patch
    pub data: Vec<u32>, // constants it indexes, by rows of four: at `Place::Root(DATA)`
    pub facts: Facts,
    pub names: Vec<Bound>, // of `facts.resources`, one for each
    pub constants: Vec<ConstantBuffer>,
}
/// What reflection says of a resource beyond `Facts`.
#[derive(Clone, PartialEq, Debug)]
pub struct Bound { pub name: String, pub kind: u32, pub flags: u32, pub samples: u32 } // kind: D3D_SHADER_INPUT_TYPE; flags: D3D_SHADER_INPUT_FLAGS
#[derive(Clone, PartialEq, Debug)]
pub struct ConstantBuffer { pub name: String, pub kind: u32, pub register: u32, pub space: u32, pub bytes: u32, pub variables: Vec<Variable> } // kind: D3D_CBUFFER_TYPE; 3: a structured buffer's element
#[derive(Clone, PartialEq, Debug)]
pub struct Variable { pub name: String, pub offset: u32, pub bytes: u32, pub kind: VariableKind, pub default: Vec<u8>, pub used: bool }
#[derive(Clone, PartialEq, Debug)]
pub struct VariableKind { pub name: String, pub class: u32, pub number: u32, pub rows: u32, pub columns: u32, pub elements: u32, pub members: Vec<(String, u32, VariableKind)> } // D3D_SHADER_VARIABLE_CLASS and _TYPE; members: offset

/// The root word whose address leads to `Unit::data`.
pub const DATA: u32 = 78;

impl Unit {
    /// Where its shaders look for registers: register r of a class in the
    /// n-th space is entry `root[class + 4 * n] + r` of the heap, constant
    /// buffers as raw views.
    pub fn bindings(&self) -> Vec<Binding> {
        lower::bindings(&self.facts)
    }
}

/// The class of a root word of [`Unit::bindings`], and which space.
pub fn table(word: u32) -> (Class, u32) {
    let class = [Class::Constants, Class::View, Class::Access, Class::Sampler][word as usize % 4];
    (class, word / 4)
}

/// The source after the preprocessor, and warnings; or the messages.
pub fn preprocess(input: &mut Input) -> Result<(Vec<u8>, String), String> {
    let mut names = names::Names::new();
    let mut report = report::Report::new(false);
    match pre::print(input, &mut names, &mut report) {
        Ok(text) => Ok((text, report.text)),
        Err(_) => Err(report.text),
    }
}

/// The shader in the form, and warnings; or the messages with the error.
pub fn read(input: &mut Input) -> Result<(Unit, String), String> {
    let mut check = check::Check::new(input.entry, input.profile, input.flags);
    check.report.file(input.name);
    let made = (|| {
        check.profile(input.profile)?;
        let read = pre::run(input, &mut check.names, &mut check.report);
        parse::parse(read, &mut check)?;
        let entry = check.finish()?;
        lower::lower(&check.p, &check.names, &mut check.report, &entry)
    })();
    match made {
        Ok(unit) if check.report.good() => Ok((unit, check.report.text)),
        _ => Err(check.report.text),
    }
}

pub fn write(unit: &Unit) -> Result<Vec<u8>, String> {
    write::write(unit, 0)
}

pub fn compile(input: &mut Input) -> Output {
    match read(input) {
        Err(messages) => Output { container: None, messages },
        Ok((unit, messages)) => match write::write(&unit, input.flags) {
            Ok(container) => Output { container: Some(container), messages },
            Err(more) => Output { container: None, messages: messages + &more },
        },
    }
}
