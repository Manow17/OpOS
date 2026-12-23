//! `gpuchain.exe`: a window that presents whole pictures from a chain, for the harness (Phase 8 piece 15).

#![no_std]
#![no_main]

use opos_dllmem as _;
use opos_dllrt as _;

#[global_allocator]
static ALLOC: opos_dllmem::ProcessHeap = opos_dllmem::ProcessHeap;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn ExitProcess(code: u32) -> !;
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    opos_dllrt::log(format_args!("OPOS-UNSUPPORTED gpuchain"));
    // SAFETY: a plain call.
    unsafe { ExitProcess(1) }
}
