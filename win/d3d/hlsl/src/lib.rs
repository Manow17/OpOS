//! `opos-hlsl`: a compiler for HLSL. ARCHITECTURE.md, "The HLSL compiler".
//! Phase 9 pieces 21 (the front) and 22 (the writer); empty so far.

#![no_std]

extern crate alloc;

mod write;

use alloc::string::String;
use alloc::vec::Vec;
use opos_gputypes::front::Facts;
pub use write::write;

const LATER: &str = "error X9999: the compiler is not written yet";

pub struct Input<'a> {
    pub source: &'a [u8],
    pub name: &'a str,
    pub defines: &'a [(&'a str, &'a str)],
    pub include: &'a mut dyn FnMut(&str, bool) -> Option<Vec<u8>>, // bool: "..." rather than <...>
    pub entry: &'a str,
    pub profile: &'a str,
    pub flags: u32, // D3DCOMPILE_*
}

pub struct Output {
    pub container: Option<Vec<u8>>,
    pub messages: String, // as fxc writes them
}

/// Checked, with every name resolved, every call inline: the front (21)
/// makes it, the writer of DXBC (22) reads it.
pub struct Unit {
    pub shader: opos_gputypes::shader::Shader,
    pub facts: Facts,
    pub constants: Vec<ConstantBuffer>,
}

pub struct ConstantBuffer {
    pub name: String,
    pub register: u32,
    pub bytes: u32,
    pub variables: Vec<Variable>,
}

pub struct Variable {
    pub name: String,
    pub offset: u32,
    pub bytes: u32,
    pub kind: VariableKind,
    pub default: Vec<u8>,
    pub used: bool,
}

/// `class` and `number`: D3D_SHADER_VARIABLE_CLASS and _TYPE; `members`: name, offset, kind.
#[derive(Clone, PartialEq, Debug)]
pub struct VariableKind {
    pub class: u32,
    pub number: u32,
    pub rows: u32,
    pub columns: u32,
    pub elements: u32,
    pub members: Vec<(String, u32, VariableKind)>,
}

pub fn preprocess(_input: &mut Input) -> Result<Vec<u8>, String> {
    Err(LATER.into())
}

pub fn read(_input: &mut Input) -> Result<(Unit, String), String> {
    Err(LATER.into())
}

pub fn compile(input: &mut Input) -> Output {
    match read(input).and_then(|(unit, messages)| Ok((write(&unit)?, messages))) {
        Ok((container, messages)) => Output { container: Some(container), messages },
        Err(messages) => Output { container: None, messages },
    }
}
