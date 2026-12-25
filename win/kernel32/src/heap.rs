//! Heaps: `HeapCreate`, `HeapAlloc` and the rest, on ntdll's.
//!
//! Measured on Windows 11 (k32heap.c): a heap can be given the low
//! fragmentation mode (2) once, unless it has a fixed size or no lock; it
//! cannot be given another. (OpOS has one allocator, which has bins for
//! small blocks, so the mode is only kept.) HeapWalk goes through a segment,
//! its blocks and what is not committed of it, then the blocks with pages of
//! their own, and ends with ERROR_NO_MORE_ITEMS. HeapUnlock gives TRUE even
//! if nothing is locked.

use crate::error::{ERROR_NOT_ENOUGH_MEMORY, SetLastError, fail, refuse};
use crate::nt::{self, HeapPiece};

const HEAP_GROWABLE: u32 = 2;
const ERROR_NO_MORE_ITEMS: u32 = 259;

// PROCESS_HEAP_ENTRY's wFlags.
const PROCESS_HEAP_REGION: u16 = 1;
const PROCESS_HEAP_UNCOMMITTED_RANGE: u16 = 2;
const PROCESS_HEAP_ENTRY_BUSY: u16 = 4;

#[unsafe(no_mangle)]
pub extern "system" fn GetProcessHeap() -> usize {
    nt::process_heap()
}

/// # Safety
/// `heaps` has room for `count` handles.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetProcessHeaps(count: u32, heaps: *mut usize) -> u32 {
    // SAFETY: forwarded.
    unsafe { nt::RtlGetProcessHeaps(count, heaps) }
}

#[unsafe(no_mangle)]
pub extern "system" fn HeapCreate(options: u32, initial: usize, maximum: usize) -> usize {
    let flags = options | if maximum == 0 { HEAP_GROWABLE } else { 0 };
    // SAFETY: plain heap creation.
    let h = unsafe { nt::RtlCreateHeap(flags, 0, maximum, initial, 0, 0) };
    if h == 0 {
        SetLastError(ERROR_NOT_ENOUGH_MEMORY);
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

/// The size of the largest free block.
#[unsafe(no_mangle)]
pub extern "system" fn HeapCompact(h: usize, flags: u32) -> usize {
    // SAFETY: plain heap call.
    unsafe { nt::RtlCompactHeap(h, flags) }
}

#[unsafe(no_mangle)]
pub extern "system" fn HeapLock(h: usize) -> i32 {
    // SAFETY: plain heap call.
    i32::from(unsafe { nt::RtlLockHeap(h) })
}

#[unsafe(no_mangle)]
pub extern "system" fn HeapUnlock(h: usize) -> i32 {
    // SAFETY: plain heap call.
    i32::from(unsafe { nt::RtlUnlockHeap(h) })
}

/// # Safety
/// `information` has `length` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn HeapSetInformation(h: usize, class: u32, information: *const u8, length: usize) -> i32 {
    // SAFETY: forwarded.
    let s = unsafe { nt::RtlSetHeapInformation(h, class, information, length) };
    if s < 0 { fail(s) } else { 1 }
}

/// # Safety
/// `information` has `length` bytes; `needed` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn HeapQueryInformation(h: usize, class: u32, information: *mut u8, length: usize, needed: *mut usize) -> i32 {
    // SAFETY: forwarded.
    let s = unsafe { nt::RtlQueryHeapInformation(h, class, information, length, needed) };
    if s < 0 { fail(s) } else { 1 }
}

/// PROCESS_HEAP_ENTRY, with the part of its union that a region has.
#[repr(C)]
pub struct ProcessHeapEntry {
    data: usize,
    size: u32,
    overhead: u8,
    region: u8,
    flags: u16,
    committed: u32,
    uncommitted: u32,
    first: usize,
    last: usize,
}

/// # Safety
/// `entry` is a PROCESS_HEAP_ENTRY: with no address, or as the last call left
/// it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn HeapWalk(h: usize, entry: *mut ProcessHeapEntry) -> i32 {
    let mut piece = HeapPiece::default();
    // SAFETY: the caller's entry; `piece` is ours.
    if unsafe { nt::OpHeapWalk(h, (*entry).data, &mut piece) } == 0 {
        return refuse(ERROR_NO_MORE_ITEMS);
    }
    let flags = match piece.kind {
        HeapPiece::SEGMENT => PROCESS_HEAP_REGION,
        HeapPiece::UNCOMMITTED => PROCESS_HEAP_UNCOMMITTED_RANGE,
        HeapPiece::BUSY => PROCESS_HEAP_ENTRY_BUSY,
        _ => 0,
    };
    let short = |v: usize| u32::try_from(v).unwrap_or(u32::MAX);
    // SAFETY: the caller's entry.
    unsafe {
        entry.write(ProcessHeapEntry {
            data: piece.data,
            size: short(piece.size),
            overhead: piece.overhead,
            region: piece.segment,
            flags,
            committed: short(piece.committed),
            uncommitted: short(piece.uncommitted),
            first: piece.first,
            last: piece.last,
        });
    }
    1
}
