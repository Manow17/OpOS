//! Memory that is to be there, or need not be: `VirtualLock`,
//! `PrefetchVirtualMemory`, `DiscardVirtualMemory`, `OfferVirtualMemory`,
//! memory resource notifications, and what of it can be asked for.
//!
//! Measured on Windows 11 (k32resident.c). OpOS never pages out: memory that
//! was brought in stays, what is offered or discarded keeps its data, and
//! prefetching is a hint it does not need.

use crate::error::{ERROR_INVALID_PARAMETER, fail, refuse};
use crate::nt::{self, ObjectAttributes, UnicodeString};
use crate::procquery::lockable_bytes;
use crate::remote::{CURRENT_PROCESS, MemoryBasicInformation, VirtualQueryEx};
use alloc::vec::Vec;

const PAGE: usize = 0x1000;
const LARGE_PAGE: usize = 0x20_0000;
const MEM_COMMIT: u32 = 0x1000;
const MEM_PRIVATE: u32 = 0x2_0000;
const PAGE_READWRITE: u32 = 0x04;
const PAGE_EXECUTE_READWRITE: u32 = 0x40;
const MAP_PROCESS: u32 = 1;
const SYNCHRONIZE: u32 = 0x0010_0000;
const EVENT_QUERY_STATE: u32 = 1;
const STATUS_TIMEOUT: i32 = 0x102;
const ERROR_WORKING_SET_QUOTA: u32 = 1453;

/// Locks at most what the smallest working set leaves room for. (Windows
/// counts all that is locked, this only what one call asks for.)
#[unsafe(no_mangle)]
pub extern "system" fn VirtualLock(address: usize, size: usize) -> i32 {
    let (mut base, mut length) = (address, size);
    if size > lockable_bytes() {
        return refuse(ERROR_WORKING_SET_QUOTA);
    }
    // SAFETY: valid pointers; the kernel checks the range.
    let s = unsafe { nt::NtLockVirtualMemory(CURRENT_PROCESS, &mut base, &mut length, MAP_PROCESS) };
    if s < 0 { fail(s) } else { 1 }
}

#[unsafe(no_mangle)]
pub extern "system" fn VirtualUnlock(address: usize, size: usize) -> i32 {
    let (mut base, mut length) = (address, size);
    // SAFETY: valid pointers; the kernel checks the range.
    let s = unsafe { nt::NtUnlockVirtualMemory(CURRENT_PROCESS, &mut base, &mut length, MAP_PROCESS) };
    if s < 0 { fail(s) } else { 1 }
}

/// The size of the processor's large pages. (Using them needs a privilege no
/// program has: VirtualAlloc fails with ERROR_PRIVILEGE_NOT_HELD.)
#[unsafe(no_mangle)]
pub extern "system" fn GetLargePageMinimum() -> usize {
    LARGE_PAGE
}

/// Pages come when they are touched; as on Windows, ranges nothing is in are
/// no error.
#[unsafe(no_mangle)]
pub extern "system" fn PrefetchVirtualMemory(_process: usize, count: usize, _ranges: usize, _flags: u32) -> i32 {
    if count == 0 { refuse(ERROR_INVALID_PARAMETER) } else { 1 }
}

/// ERROR_SUCCESS if the range is whole pages of the program's own memory that
/// it can write, else ERROR_INVALID_PARAMETER.
fn own_pages(address: usize, size: usize) -> u32 {
    let Some(end) = address.checked_add(size).filter(|end| (address | end) % PAGE == 0 && size != 0) else { return ERROR_INVALID_PARAMETER };
    let mut at = address;
    while at < end {
        let mut m = MemoryBasicInformation::default();
        // SAFETY: `m` is a whole MEMORY_BASIC_INFORMATION.
        let known = unsafe { VirtualQueryEx(CURRENT_PROCESS, at, &mut m, size_of::<MemoryBasicInformation>()) } != 0;
        if !known || m.state != MEM_COMMIT || m.kind != MEM_PRIVATE || !matches!(m.protect, PAGE_READWRITE | PAGE_EXECUTE_READWRITE) {
            return ERROR_INVALID_PARAMETER;
        }
        at = m.base + m.region_size;
    }
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn DiscardVirtualMemory(address: usize, size: usize) -> u32 {
    own_pages(address, size)
}

#[unsafe(no_mangle)]
pub extern "system" fn OfferVirtualMemory(address: usize, size: usize, priority: u32) -> u32 {
    if matches!(priority, 1..=4) { own_pages(address, size) } else { ERROR_INVALID_PARAMETER }
}

/// ERROR_SUCCESS: the data is still there. (Windows refuses memory that was
/// not offered, which is not known here.)
#[unsafe(no_mangle)]
pub extern "system" fn ReclaimVirtualMemory(address: usize, size: usize) -> u32 {
    own_pages(address, size)
}

/// No memory is watched for writes: VirtualAlloc refuses MEM_WRITE_WATCH, so
/// these get no address they could take.
#[unsafe(no_mangle)]
pub extern "system" fn GetWriteWatch(_flags: u32, _address: usize, _size: usize, _found: usize, _count: usize, _granularity: usize) -> u32 {
    refuse(ERROR_INVALID_PARAMETER);
    u32::MAX
}

#[unsafe(no_mangle)]
pub extern "system" fn ResetWriteWatch(_address: usize, _size: usize) -> u32 {
    refuse(ERROR_INVALID_PARAMETER);
    u32::MAX
}

/// The kernel's event for little (0) or much (1) free memory.
#[unsafe(no_mangle)]
pub extern "system" fn CreateMemoryResourceNotification(kind: u32) -> usize {
    let name = match kind {
        0 => "\\KernelObjects\\LowMemoryCondition",
        1 => "\\KernelObjects\\HighMemoryCondition",
        _ => return refuse(ERROR_INVALID_PARAMETER) as usize,
    };
    let name: Vec<u16> = name.encode_utf16().collect();
    let us = UnicodeString::new(&name);
    let attributes = ObjectAttributes::new(&us, false);
    let mut h = 0;
    // SAFETY: valid pointers.
    let s = unsafe { nt::NtOpenEvent(&mut h, SYNCHRONIZE | EVENT_QUERY_STATE, &attributes) };
    if s < 0 { fail(s) as usize } else { h }
}

/// # Safety
/// `state` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn QueryMemoryResourceNotification(notification: usize, state: *mut i32) -> i32 {
    if state.is_null() {
        return refuse(ERROR_INVALID_PARAMETER);
    }
    // SAFETY: the time is 0, so the call returns at once.
    let s = unsafe { nt::NtWaitForSingleObject(notification, 0, &0) };
    if s < 0 {
        return fail(s);
    }
    // SAFETY: the caller's contract.
    unsafe { state.write(i32::from(s != STATUS_TIMEOUT)) };
    1
}
