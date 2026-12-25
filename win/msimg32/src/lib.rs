//! OpOS's msimg32.dll: every export is a forwarder to gdi32 (see build.rs),
//! where the same functions live as `Gdi*`.

#![no_std]

use opos_dllrt as _;

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, _reason: u32, _reserved: usize) -> i32 {
    1
}
