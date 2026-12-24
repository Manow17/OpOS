//! What each of the programs needs to be one, and a little of Windows.

use alloc::vec::Vec;
use opos_dllmem as _;
use opos_dllrt as _;
pub use opos_dllrt::log;

#[global_allocator]
static ALLOC: opos_dllmem::ProcessHeap = opos_dllmem::ProcessHeap;

/// The personality routine that the prebuilt `compiler_builtins` names in its
/// unwind data. Nothing here ever unwinds, so it is never called (as in the
/// compositor).
#[unsafe(no_mangle)]
pub extern "C" fn __CxxFrameHandler3() -> i32 {
    1 // ExceptionContinueSearch
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn ExitProcess(code: u32) -> !;
    fn GetTickCount64() -> u64;
    fn Sleep(ms: u32);
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

pub fn exit(code: u32) -> ! {
    // SAFETY: a plain call.
    unsafe { ExitProcess(code) }
}

pub fn ms() -> u64 {
    // SAFETY: a plain call.
    unsafe { GetTickCount64() }
}

pub fn sleep(ms: u32) {
    // SAFETY: a plain call.
    unsafe { Sleep(ms) }
}
