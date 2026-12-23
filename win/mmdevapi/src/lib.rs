//! OpOS's mmdevapi.dll: the audio devices (IMMDeviceEnumerator and its
//! relatives). Phase 7 piece 14 fills it.

#![no_std]

mod stub;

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
