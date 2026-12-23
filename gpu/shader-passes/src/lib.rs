//! `opos-shader-passes`: what both compilers do to a shader first.

#![no_std]

extern crate alloc;

use alloc::vec::Vec;
use opos_shader::Shader;

pub fn optimize(shader: &mut Shader) {
    let _ = shader;
    unimplemented!("Phase 8 piece 6")
}

/// By value: whether it differs between lanes, and the number of the
/// instruction that uses it last, counted in order.
pub struct Facts { pub varies: Vec<bool>, pub last_use: Vec<u32> }
pub fn facts(shader: &Shader) -> Facts {
    let _ = shader;
    unimplemented!("Phase 8 piece 6")
}
