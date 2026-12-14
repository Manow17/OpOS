//! Heaps.

use crate::error::SetLastError;
use crate::nt;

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

const CURRENT_PROCESS: usize = usize::MAX;

#[unsafe(no_mangle)]
pub extern "system" fn VirtualAlloc(addr: usize, size: usize, kind: u32, protect: u32) -> usize {
    let (mut base, mut len) = (addr, size);
    // SAFETY: valid out pointers; our own process.
    let s = unsafe { nt::NtAllocateVirtualMemory(CURRENT_PROCESS, &mut base, 0, &mut len, kind, protect) };
    if s < 0 {
        crate::error::fail(s);
        return 0;
    }
    base
}

#[unsafe(no_mangle)]
pub extern "system" fn VirtualFree(addr: usize, size: usize, kind: u32) -> i32 {
    let (mut base, mut len) = (addr, size);
    // SAFETY: as above.
    let s = unsafe { nt::NtFreeVirtualMemory(CURRENT_PROCESS, &mut base, &mut len, kind) };
    if s < 0 { crate::error::fail(s) } else { 1 }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn VirtualProtect(addr: usize, size: usize, protect: u32, old: *mut u32) -> i32 {
    if old.is_null() {
        SetLastError(crate::error::ERROR_INVALID_PARAMETER);
        return 0;
    }
    let (mut base, mut len) = (addr, size);
    let mut o = 0u32;
    // SAFETY: as above.
    let s = unsafe { nt::NtProtectVirtualMemory(CURRENT_PROCESS, &mut base, &mut len, protect, &mut o) };
    if s < 0 {
        return crate::error::fail(s);
    }
    // SAFETY: the caller's out pointer.
    unsafe { old.write(o) };
    1
}

/// MEMORY_BASIC_INFORMATION.
#[repr(C)]
#[derive(Default)]
pub struct MemoryBasicInformation {
    pub base: usize,
    pub allocation_base: usize,
    pub allocation_protect: u32,
    pub partition_id: u16,
    pub region_size: usize,
    pub state: u32,
    pub protect: u32,
    pub kind: u32,
}

/// Returns the size written (48), or 0 on failure.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn VirtualQuery(addr: usize, out: *mut MemoryBasicInformation, length: usize) -> usize {
    let mut written = 0usize;
    // SAFETY: the caller's buffer of `length` bytes.
    let s = unsafe { nt::NtQueryVirtualMemory(CURRENT_PROCESS, addr, 0, out.cast(), length, &mut written) };
    if s < 0 {
        crate::error::fail(s);
        return 0;
    }
    written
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
