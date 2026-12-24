//! An execution unit: one thread's instructions, run as the manual says.
//!
//! What the shared form of an instruction leaves out counts as the manual's
//! usual case: control register 0 as a thread finds it (rounding to the nearest
//! even, denormals of 32 and 16 bits are zeros), and AccWrEn set on the three
//! instructions that must have it.

pub mod arith;
pub mod legal;
pub mod num;
pub mod region;
mod thread;
pub mod waits;

pub use thread::{INSTRUCTION, Registers, Send, Stop, Thread};
