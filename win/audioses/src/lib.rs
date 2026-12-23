//! OpOS's audioses.dll: WASAPI's audio clients, clocks, volumes and
//! sessions. Phase 7 piece 14 fills it.

#![no_std]

extern crate alloc;

mod teststream; // OpOS's own test exports; piece 22 removes them

use opos_dllmem as _;
use opos_dllrt as _;

/// The heap this DLL's Rust code comes from.
#[global_allocator]
static ALLOC: opos_dllmem::ProcessHeap = opos_dllmem::ProcessHeap;

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, _reason: u32, _reserved: usize) -> i32 {
    1
}
