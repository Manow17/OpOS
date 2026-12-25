//! Locks on parts of a file: `LockFile`, `LockFileEx`, `UnlockFile` and
//! `UnlockFileEx`, on NtLockFile and NtUnlockFile (k32lock.c has the rules).

use crate::error::{ERROR_INVALID_PARAMETER, fail, refuse};
use crate::file::std_handle;
use crate::io::{Overlapped, context_of, overlapped_result, wait_pending};
use crate::nt::{IoStatus, NtLockFile, NtUnlockFile};

const LOCKFILE_FAIL_IMMEDIATELY: u32 = 1;
const LOCKFILE_EXCLUSIVE_LOCK: u32 = 2;
const STATUS_PENDING: usize = 0x103;

fn join(low: u32, high: u32) -> u64 {
    u64::from(high) << 32 | u64::from(low)
}

/// Locks the range exclusively, or fails at once.
#[unsafe(no_mangle)]
pub extern "system" fn LockFile(file: usize, offset: u32, offset_high: u32, length: u32, length_high: u32) -> i32 {
    let (file, mut iosb) = (std_handle(file), IoStatus::default());
    // SAFETY: valid pointers.
    let s = unsafe { NtLockFile(file, 0, 0, 0, &mut iosb, &join(offset, offset_high), &join(length, length_high), 0, 1, 1) };
    let s = wait_pending(file, s, &iosb);
    if s < 0 { fail(s) } else { 1 }
}

#[unsafe(no_mangle)]
pub extern "system" fn UnlockFile(file: usize, offset: u32, offset_high: u32, length: u32, length_high: u32) -> i32 {
    let mut iosb = IoStatus::default();
    // SAFETY: valid pointers.
    let s = unsafe { NtUnlockFile(std_handle(file), &mut iosb, &join(offset, offset_high), &join(length, length_high), 0) };
    if s < 0 { fail(s) } else { 1 }
}

/// # Safety
/// `overlapped` is an OVERLAPPED that stays until the lock is taken.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LockFileEx(file: usize, flags: u32, reserved: u32, length: u32, length_high: u32, overlapped: *mut Overlapped) -> i32 {
    if reserved != 0 {
        return refuse(ERROR_INVALID_PARAMETER);
    }
    let (at_once, exclusive) = (flags & LOCKFILE_FAIL_IMMEDIATELY != 0, flags & LOCKFILE_EXCLUSIVE_LOCK != 0);
    // SAFETY: the caller's contract.
    unsafe {
        let offset = join((*overlapped).offset, (*overlapped).offset_high);
        (*overlapped).status.status = STATUS_PENDING;
        let context = context_of(overlapped);
        let s = NtLockFile(std_handle(file), (*overlapped).event, 0, context, &mut (*overlapped).status, &offset, &join(length, length_high), 0, at_once.into(), exclusive.into());
        overlapped_result(s, overlapped, core::ptr::null_mut())
    }
}

/// # Safety
/// `overlapped` is an OVERLAPPED.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn UnlockFileEx(file: usize, reserved: u32, length: u32, length_high: u32, overlapped: *mut Overlapped) -> i32 {
    if reserved != 0 {
        return refuse(ERROR_INVALID_PARAMETER);
    }
    // SAFETY: the caller's contract.
    let s = unsafe {
        let offset = join((*overlapped).offset, (*overlapped).offset_high);
        NtUnlockFile(std_handle(file), &mut (*overlapped).status, &offset, &join(length, length_high), 0)
    };
    if s < 0 { fail(s) } else { 1 }
}
