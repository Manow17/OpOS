//! OpOS's xaudio2_8.dll: every export is a forwarder to xaudio2_9.dll (see
//! build.rs).

#![no_std]

use opos_dllrt as _;

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, _reason: u32, _reserved: usize) -> i32 {
    1
}
