//! OpOS's ucrtbase.dll: the Universal C runtime, which MSVC `/MD` programs
//! and MinGW's UCRT programs reach through the `api-ms-win-crt-*` API set
//! names. Everything is in [`opos_crt`], whose functions behave the UCRT
//! way here.

#![no_std]

use opos_crt as _;

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, reason: u32, reserved: usize) -> i32 {
    opos_crt::dll_main(reason, reserved, true)
}
