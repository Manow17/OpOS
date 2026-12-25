//! OpOS's dwmapi.dll: what programs ask of the desktop's composition.
//!
//! * `attribute.rs`: a window's attributes and what is seen of its frame;
//! * `compose.rs`: the frame clock, transparent windows, the accent colour;
//! * `absent.rs`: what this compositor does not have;
//! * `sys.rs`: imports, errors, the kernel's word on one window.

#![no_std]

mod absent;
mod attribute;
mod compose;
mod sys;

use opos_dllrt as _;

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, _reason: u32, _reserved: usize) -> i32 {
    1
}
