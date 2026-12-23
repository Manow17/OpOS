//! `w32gpu.exe`: the GPU device's calls from user mode, with the test
//! engine (Phase 8 piece 2), for the kernel's self-tests.

#![no_std]
#![no_main]

use opos_dllmem as _;
use opos_dllrt as _;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn ExitProcess(code: u32) -> !;
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    opos_dllrt::log(format_args!("OPOS-UNSUPPORTED w32gpu"));
    // SAFETY: a plain call.
    unsafe { ExitProcess(1) }
}
