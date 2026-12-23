//! `audiodg.exe`: the audio mixer's process. Phase 7 piece 6 writes its two
//! threads around `opos-mixer`; until then it ends at once and says that
//! it has nothing to play on.

#![no_std]
#![no_main]

use opos_dllmem as _;
use opos_dllrt as _;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn ExitProcess(code: u32) -> !;
}

#[global_allocator]
static ALLOC: opos_dllmem::ProcessHeap = opos_dllmem::ProcessHeap;

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    // SAFETY: a plain call.
    unsafe { ExitProcess(1) }
}
