//! OpOS's d3dcompiler_47.dll: every export is a forwarder to opd3d.dll (see build.rs).

#![no_std]

use opos_dllrt as _;

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, _reason: u32, _reserved: usize) -> i32 {
    1
}
