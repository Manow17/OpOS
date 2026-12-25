//! `opos-jit`: shaders as x86-64 code for eight lanes, with AVX2 and FMA.
//! Without them the interpreter serves. What a shader means is the
//! interpreter's to say (`opos_shader::run::interpret`); this gives the same
//! bits, but for Rcp, Div, Sqrt, Rsqrt, Exp2, Log2, Sin and Cos, which stay
//! within Direct3D's error.
//!
//! * `plan.rs`: what is known before: which values share a place, when each is
//!   used, what is the same in all lanes.
//! * `code.rs`: registers and places while code is written; the frame.
//! * `flow.rs`: blocks under masks.
//! * `ops.rs`, `wide.rs`, `convert.rs`, `math.rs`: arithmetic.
//! * `memory.rs`: buffers, scratch, atomics, other vertices' inputs.
//! * `lanes.rs`: lanes that look at each other.
//! * `calls.rs`: textures, barriers and what else is called through `Help`.
//! * `asm.rs`: the encoder; `pages.rs`: memory that runs.
//!
//! A value is one register of eight lanes, or two of four if it has 64 bits.

#![no_std]

extern crate alloc;
#[cfg(test)]
extern crate std;

mod asm;
mod calls;
mod code;
mod convert;
mod flow;
mod lanes;
mod math;
mod memory;
mod ops;
mod pages;
mod plan;
mod wide;

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::arch::x86_64::{__cpuid, __cpuid_count, _xgetbv};
use opos_gputypes::Error;
use opos_shader::Shader;
use opos_shader::run::{Call, Program};

/// `Unsupported` without AVX2 and FMA, and for a shader that needs more than
/// 32 KiB of stack: the interpreter runs those.
pub fn compile(shader: &Shader) -> Result<Arc<dyn Program>, Error> {
    if !available() {
        return Err(Error::Unsupported);
    }
    Ok(Arc::new(Compiled { pages: pages::Pages::new(&code(shader)?)? }))
}

/// The code of a shader: a function `extern "win64" fn(*mut Call)`, which runs
/// wherever it lies, aligned to 32 bytes. One with 64-bit divisions or
/// conversions runs in this process alone: it calls functions of this crate.
pub fn code(shader: &Shader) -> Result<Vec<u8>, Error> {
    opos_shader::check(shader)?;
    flow::write(code::Code::new(shader, &plan::Plan::new(shader))).ok_or(Error::Unsupported)
}

/// Whether the processor has AVX2, FMA, F16C, BMI1 and BMI2, and the system
/// keeps the registers.
pub fn available() -> bool {
    const FMA_XSAVE_AVX_F16C: u32 = 1 << 12 | 1 << 27 | 1 << 28 | 1 << 29;
    const BMI1_AVX2_BMI2: u32 = 1 << 3 | 1 << 5 | 1 << 8;
    const REGISTERS: u64 = 6;
    #[target_feature(enable = "xsave")]
    fn kept() -> u64 {
        // SAFETY: only called where the system uses XSAVE.
        unsafe { _xgetbv(0) }
    }
    __cpuid(0).eax >= 7
        && __cpuid(1).ecx & FMA_XSAVE_AVX_F16C == FMA_XSAVE_AVX_F16C
        && __cpuid_count(7, 0).ebx & BMI1_AVX2_BMI2 == BMI1_AVX2_BMI2
        // SAFETY: the bit of OSXSAVE is set.
        && unsafe { kept() } & REGISTERS == REGISTERS
}

struct Compiled {
    pages: pages::Pages,
}

impl Program for Compiled {
    unsafe fn run(&self, call: &mut Call) {
        // SAFETY: the pages hold a function of this kind.
        let f = unsafe { core::mem::transmute::<*const core::ffi::c_void, unsafe extern "win64" fn(*mut Call)>(self.pages.start()) };
        // SAFETY: the caller's promise about the pointers of `call`.
        unsafe { f(call) };
    }
}
