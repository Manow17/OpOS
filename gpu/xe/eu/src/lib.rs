//! `opos-xe-eu`: runs what `opos-xe-compiler` made and draws what
//! `opos-xe-user` wrote. Written from the manuals alone, for host tests.

#![no_std]

extern crate alloc;

use alloc::vec::Vec;
use opos_gputypes::{Crew, Error};
use opos_xe::Frames;
use opos_xe_isa::Instr;
use opos_xe_model::Packet;

/// Draws what a batch says, from its bytes alone: state, tiled surfaces, compiled shaders. Gives its targets' pixels, rows tight.
pub fn replay(packets: &[Packet], memory: &dyn Frames, crew: &dyn Crew) -> Result<Vec<Vec<u8>>, Error> {
    let _ = (packets, memory, crew);
    Err(Error::Unsupported)
}

/// Runs a compiled shader on one thread's registers. `send` gets the instruction, its two descriptors
/// (read from a0 where they lie there), the registers and the lanes that run. Err also for a value read
/// before it was waited for. `lanes`: a bit for each that starts.
#[allow(clippy::type_complexity)]
pub fn execute(code: &[u8], start: u32, lanes: u32, registers: &mut [[u8; 32]; 128], send: &mut dyn FnMut(&Instr, [u32; 2], &mut [[u8; 32]; 128], u32)) -> Result<(), Error> {
    let _ = (code, start, lanes, registers, send);
    Err(Error::Unsupported)
}
