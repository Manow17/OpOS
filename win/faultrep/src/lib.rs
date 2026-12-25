//! OpOS's faultrep.dll: reports of crashes to Microsoft. OpOS sends none.

#![no_std]

use opos_dllmem as _;
use opos_dllrt as _;

/// frrvErr: the report failed.
const FAILED: i32 = 3;

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, _reason: u32, _reserved: usize) -> i32 {
    1
}

/// Reports nothing, and says that it did not.
#[unsafe(no_mangle)]
pub extern "system" fn ReportFault(_exception: *const core::ffi::c_void, _options: u32) -> i32 {
    FAILED
}
