//! OpOS's psapi.dll: every export is a forwarder to kernel32 (see
//! build.rs), where the process status functions live as `K32*`.

#![no_std]

use opos_dllrt as _;

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, _reason: u32, _reserved: usize) -> i32 {
    1
}
