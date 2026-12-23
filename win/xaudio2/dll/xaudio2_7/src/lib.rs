//! OpOS's xaudio2_7.dll: the exports of this version of XAudio2 around
//! `opos-xaudio2`. Phase 7 piece 18 fills it.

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
