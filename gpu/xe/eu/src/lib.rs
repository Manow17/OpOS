//! `opos-xe-eu`: runs what `opos-xe-compiler` made and draws what
//! `opos-xe-user` wrote. Written from the manuals alone, for host tests.
//!
//! * [`unit`]: an execution unit: registers, arithmetic, flow, and the marks of
//!   Gen12's software scoreboard. A value read before it was waited for is an
//!   error, not an old value.
//! * [`message`]: the units a thread sends messages to: samplers, data ports,
//!   the URB, the render targets.
//! * [`state`], [`textures`], [`memory`]: surfaces and samplers from their
//!   bytes, and what they hold.
//! * `replay`: a whole batch, over the rasterizer of `opos-raster`.

#![no_std]

extern crate alloc;

mod lock;
pub mod memory;
pub mod message;
mod replay;
pub mod state;
pub mod textures;
pub mod unit;

use alloc::vec::Vec;
use opos_gputypes::{Crew, Error};
use opos_xe::Frames;
use opos_xe_isa::Instr;
use opos_xe_model::Packet;
use unit::{INSTRUCTION, Stop, Thread};

/// Draws what a batch says, from its bytes alone: state, tiled surfaces, compiled shaders. Gives its targets' pixels, rows tight.
pub fn replay(packets: &[Packet], memory: &dyn Frames, crew: &dyn Crew) -> Result<Vec<Vec<u8>>, Error> {
    replay::replay(packets, memory, crew)
}

/// Runs a compiled shader on one thread's registers. `send` gets the instruction, its two descriptors
/// (read from a0 where they lie there), the registers and the lanes that run. Err also for a value read
/// before it was waited for. `lanes`: a bit for each that starts.
#[allow(clippy::type_complexity)]
pub fn execute(code: &[u8], start: u32, lanes: u32, registers: &mut [[u8; 32]; 128], send: &mut dyn FnMut(&Instr, [u32; 2], &mut [[u8; 32]; 128], u32)) -> Result<(), Error> {
    let program: Vec<Result<Instr, Error>> = code.as_chunks().0.iter().map(opos_xe_isa::decode).collect();
    run(&|at| program.get((at / INSTRUCTION) as usize).copied().unwrap_or(Err(BEHIND)), start, lanes, registers, send)
}

const BEHIND: Error = Error::Invalid("a jump out of the code");

/// [`execute`], over instructions that are decoded already, 16 bytes each.
#[allow(clippy::type_complexity)]
pub fn execute_decoded(program: &[Instr], start: u32, lanes: u32, registers: &mut [[u8; 32]; 128], send: &mut dyn FnMut(&Instr, [u32; 2], &mut [[u8; 32]; 128], u32)) -> Result<(), Error> {
    run(&|at| program.get((at / INSTRUCTION) as usize).copied().ok_or(BEHIND), start, lanes, registers, send)
}

#[allow(clippy::type_complexity)]
fn run(code: &dyn Fn(u32) -> Result<Instr, Error>, start: u32, lanes: u32, registers: &mut [[u8; 32]; 128], send: &mut dyn FnMut(&Instr, [u32; 2], &mut [[u8; 32]; 128], u32)) -> Result<(), Error> {
    let mut thread = Thread::new(start, lanes);
    // A thread alone is a whole group: its barrier lets it through.
    while thread.run(code, registers, &mut |i, words, registers, lanes| Ok(send(i, words, registers, lanes)))? != Stop::End {}
    Ok(())
}
