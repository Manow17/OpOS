//! OpOS's x3daudio1_7.dll: where a sound is heard from. The mathematics is in
//! `opos-xaudio2`, whose xaudio2_9.dll exports the same two functions.

#![no_std]

use opos_xaudio2::x3d::{self, DspSettings, Emitter, Listener};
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

/// X3DAudioInitialize, which in this version returns nothing.
///
/// # Safety
/// `handle` takes 20 bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn X3DAudioInitialize(mask: u32, speed_of_sound: f32, handle: *mut [u8; 20]) {
    // SAFETY: the caller's contract.
    unsafe { x3d::initialize(mask, speed_of_sound, handle) };
}

/// X3DAudioCalculate.
///
/// # Safety
/// `handle` is from X3DAudioInitialize, the others are X3DAudio's
/// structures, with the arrays that they need for `flags`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn X3DAudioCalculate(handle: *const [u8; 20], listener: *const Listener, emitter: *const Emitter, flags: u32, settings: *mut DspSettings) {
    // SAFETY: the caller's contract.
    unsafe { x3d::calculate(handle, listener, emitter, flags, settings) };
}
