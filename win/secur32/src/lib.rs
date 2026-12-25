//! OpOS's secur32.dll: the older name of sspicli.dll, to whose functions
//! every export leads, as on Windows (build.rs).

#![no_std]

use opos_dllmem as _;
use opos_dllrt as _;

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, _reason: u32, _reserved: usize) -> i32 {
    1
}
