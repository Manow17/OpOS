//! `opos-jit`: shaders as x86-64 code for eight lanes, with AVX2 and FMA.
//! Without them the interpreter serves.

#![no_std]

extern crate alloc;

use alloc::sync::Arc;
use opos_gputypes::Error;
use opos_shader::Shader;
use opos_shader::run::Program;

/// `Unsupported` without AVX2 and FMA.
pub fn compile(shader: &Shader) -> Result<Arc<dyn Program>, Error> {
    let _ = shader;
    Err(Error::Unsupported)
}
