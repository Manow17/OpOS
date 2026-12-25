//! Heaps and the process's own memory.

use crate::error::SetLastError;
use crate::nt;
use crate::remote::{self, CURRENT_PROCESS, MemoryBasicInformation};

#[unsafe(no_mangle)]
pub extern "system" fn GetProcessHeap() -> usize {
    nt::process_heap()
}

#[unsafe(no_mangle)]
pub extern "system" fn HeapCreate(options: u32, initial: usize, maximum: usize) -> usize {
    // HEAP_GROWABLE when no maximum is given.
    let flags = options | if maximum == 0 { 2 } else { 0 };
    // SAFETY: plain heap creation.
    let h = unsafe { nt::RtlCreateHeap(flags, 0, maximum, initial, 0, 0) };
    if h == 0 {
        SetLastError(crate::error::ERROR_NOT_ENOUGH_MEMORY);
    }
    h
}

#[unsafe(no_mangle)]
pub extern "system" fn HeapDestroy(h: usize) -> i32 {
    // SAFETY: the caller gives the heap up.
    i32::from(unsafe { nt::RtlDestroyHeap(h) } == 0)
}

#[unsafe(no_mangle)]
pub extern "system" fn HeapAlloc(h: usize, flags: u32, size: usize) -> *mut u8 {
    // SAFETY: plain heap call.
    unsafe { nt::RtlAllocateHeap(h, flags, size) }
}

#[unsafe(no_mangle)]
pub extern "system" fn HeapFree(h: usize, flags: u32, p: *mut u8) -> i32 {
    // SAFETY: plain heap call.
    i32::from(unsafe { nt::RtlFreeHeap(h, flags, p) })
}

#[unsafe(no_mangle)]
pub extern "system" fn HeapReAlloc(h: usize, flags: u32, p: *mut u8, size: usize) -> *mut u8 {
    // SAFETY: plain heap call.
    unsafe { nt::RtlReAllocateHeap(h, flags, p, size) }
}

#[unsafe(no_mangle)]
pub extern "system" fn HeapSize(h: usize, flags: u32, p: *mut u8) -> usize {
    // SAFETY: plain heap call.
    unsafe { nt::RtlSizeHeap(h, flags, p) }
}

#[unsafe(no_mangle)]
pub extern "system" fn HeapValidate(h: usize, flags: u32, p: *mut u8) -> i32 {
    // SAFETY: plain heap call.
    i32::from(unsafe { nt::RtlValidateHeap(h, flags, p) })
}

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
