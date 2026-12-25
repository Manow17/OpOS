//! The process's own memory.

use crate::nt;
use crate::remote::{self, CURRENT_PROCESS, MemoryBasicInformation};

#[unsafe(no_mangle)]
pub extern "system" fn VirtualAlloc(addr: usize, size: usize, kind: u32, protect: u32) -> usize {
    remote::VirtualAllocEx(CURRENT_PROCESS, addr, size, kind, protect)
}

#[unsafe(no_mangle)]
pub extern "system" fn VirtualFree(addr: usize, size: usize, kind: u32) -> i32 {
    remote::VirtualFreeEx(CURRENT_PROCESS, addr, size, kind)
}

/// # Safety
/// As [`remote::VirtualProtectEx`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn VirtualProtect(addr: usize, size: usize, protect: u32, old: *mut u32) -> i32 {
    // SAFETY: forwarded.
    unsafe { remote::VirtualProtectEx(CURRENT_PROCESS, addr, size, protect, old) }
}

/// # Safety
/// As [`remote::VirtualQueryEx`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn VirtualQuery(addr: usize, out: *mut MemoryBasicInformation, length: usize) -> usize {
    // SAFETY: forwarded.
    unsafe { remote::VirtualQueryEx(CURRENT_PROCESS, addr, out, length) }
}

/// FlushInstructionCache: NtFlushInstructionCache (which, as on Windows
/// x64, succeeds whatever it is given).
#[unsafe(no_mangle)]
pub extern "system" fn FlushInstructionCache(process: usize, base: usize, size: usize) -> i32 {
    // SAFETY: plain call.
    let s = unsafe { nt::NtFlushInstructionCache(process, base, size) };
    if s < 0 { crate::error::fail(s) } else { 1 }
}

/// FlushProcessWriteBuffers: every other processor drains its store buffer.
#[unsafe(no_mangle)]
pub extern "system" fn FlushProcessWriteBuffers() {
    // SAFETY: plain call.
    unsafe { nt::NtFlushProcessWriteBuffers() };
}
