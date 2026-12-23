//! `opos-xe-compiler`: shaders as Xe-LP code for 8 and 16 lanes.

#![no_std]

extern crate alloc;

use alloc::vec::Vec;
use opos_gputypes::{Element, Error};
use opos_shader::{Shader, Stage};

pub struct Key { pub stage: Stage, pub elements: Vec<Element>, pub inputs: Vec<u32>, pub targets: u8, pub samples: u32, pub dual: bool } // inputs: where a pixel shader finds each slot
pub struct Kernel {
    pub code: Vec<u8>, // all widths
    pub starts: [Option<Start>; 3], // for 8, 16 and 32 lanes
    pub scratch: u32, // bytes a thread
    pub shared: u32,
    pub barrier: bool,
    pub inputs: Vec<u32>, // slots read, in the order they arrive
    pub outputs: Vec<u32>, // slots written, in the order they leave
    pub root: Vec<u32>, // root words pushed into registers, in order
    pub uses: u32, // USES_*
    pub barycentrics: u8, // 3DSTATE_WM's six bits, in its order: which sets arrive
    pub local_ids: bool, // a compute thread gets its lanes' X, Y, Z: three registers a set of 16 lanes, 16 bits each
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Start { pub offset: u32, pub payload: u8 } // first instruction, first register after the header
pub const USES_KILL: u32 = 1;
pub const USES_DEPTH_OUT: u32 = 2;
pub const USES_COVERAGE_OUT: u32 = 4;
pub const USES_POSITION: u32 = 8;
pub const USES_SAMPLE_RATE: u32 = 16;
pub const USES_WRITES: u32 = 32; // side effects
pub const USES_DEPTH_IN: u32 = 64;
pub const USES_W_IN: u32 = 128;
pub const USES_COVERAGE_IN: u32 = 256;
pub const USES_VERTEX_ID: u32 = 512;
pub const USES_INSTANCE_ID: u32 = 1024;
pub const USES_PRIMITIVE_ID: u32 = 2048;
pub fn compile_xe(shader: &Shader, key: &Key) -> Result<Kernel, Error> {
    let _ = (shader, key);
    Err(Error::Unsupported)
}
