//! The processors a process and its threads run on.
//!
//! A thread's affinity mask and ideal processor are kept and given back as
//! Windows does, but OpOS's scheduler does not follow them yet: a thread runs
//! on any processor. A process cannot be kept to some of them at all, and that
//! fails.
//!
//! Measured on Windows 11 (k32cpu.c): SetThreadAffinityMask leaves out bits
//! past the last processor and returns the mask there was; a mask without a
//! processor is refused, and by the others one with such bits too.

use crate::error::{ERROR_CALL_NOT_IMPLEMENTED, ERROR_INVALID_PARAMETER, SetLastError, fail};
use crate::nt::{self, peb};
use crate::topology::{GroupAffinity, ProcessorNumber, all_processors};
use opos_winabi::peb as P;

/// Thread information classes.
const THREAD_AFFINITY_MASK: u32 = 4;
const THREAD_IDEAL_PROCESSOR: u32 = 13;
const THREAD_GROUP_INFORMATION: u32 = 30;
const THREAD_IDEAL_PROCESSOR_EX: u32 = 33;

/// MAXIMUM_PROCESSORS: SetThreadIdealProcessor only asks.
const ANY_PROCESSOR: u32 = 64;

/// The processor the caller runs on, as the kernel sees it.
#[unsafe(no_mangle)]
pub extern "system" fn GetCurrentProcessorNumber() -> u32 {
    // SAFETY: a plain call without arguments.
    unsafe { nt::NtGetCurrentProcessorNumber() }
}

/// # Safety
/// `out` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCurrentProcessorNumberEx(out: *mut ProcessorNumber) {
    let number = GetCurrentProcessorNumber() as u8;
    // SAFETY: the caller's contract.
    unsafe { out.write_unaligned(ProcessorNumber { number, ..Default::default() }) };
}

/// Asks for a thread information class that has the size of `T`.
pub(crate) fn query<T: Default>(thread: usize, class: u32) -> Option<T> {
    let mut v = T::default();
    // SAFETY: a buffer of the class's size.
    let s = unsafe { nt::NtQueryInformationThread(thread, class, (&raw mut v).cast(), size_of::<T>() as u32, core::ptr::null_mut()) };
    if s < 0 {
        fail(s);
        return None;
    }
    Some(v)
}

/// Sets a thread information class that has the size of `T`.
pub(crate) fn set<T>(thread: usize, class: u32, mut value: T) -> i32 {
    // SAFETY: a buffer of the class's size, which the kernel only reads.
    let s = unsafe { nt::NtSetInformationThread(thread, class, (&raw mut value).cast(), size_of::<T>() as u32) };
    if s < 0 { fail(s) } else { 1 }
}

#[unsafe(no_mangle)]
pub extern "system" fn SetThreadAffinityMask(thread: usize, mask: usize) -> usize {
    let Some(old) = query::<GroupAffinity>(thread, THREAD_GROUP_INFORMATION) else { return 0 };
    if set(thread, THREAD_AFFINITY_MASK, mask as u64 & all_processors()) == 0 { 0 } else { old.mask as usize }
}

/// # Safety
/// `out` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetThreadGroupAffinity(thread: usize, out: *mut GroupAffinity) -> i32 {
    let Some(v) = query::<GroupAffinity>(thread, THREAD_GROUP_INFORMATION) else { return 0 };
    // SAFETY: the caller's contract.
    unsafe { out.write_unaligned(v) };
    1
}

/// A mask of 0 stands for all processors of the group.
///
/// # Safety
/// `new` is a GROUP_AFFINITY; `old` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetThreadGroupAffinity(thread: usize, new: *const GroupAffinity, old: *mut GroupAffinity) -> i32 {
    // SAFETY: the caller's contract.
    unsafe {
        if !old.is_null() && GetThreadGroupAffinity(thread, old) == 0 {
            return 0;
        }
        let mut v = new.read_unaligned();
        if v.mask == 0 {
            v.mask = all_processors();
        }
        set(thread, THREAD_GROUP_INFORMATION, v)
    }
}

/// # Safety
/// `out` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetThreadIdealProcessorEx(thread: usize, out: *mut ProcessorNumber) -> i32 {
    let Some(v) = query::<ProcessorNumber>(thread, THREAD_IDEAL_PROCESSOR_EX) else { return 0 };
    // SAFETY: the caller's contract.
    unsafe { out.write_unaligned(v) };
    1
}

/// # Safety
/// `new` is a PROCESSOR_NUMBER; `old` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetThreadIdealProcessorEx(thread: usize, new: *const ProcessorNumber, old: *mut ProcessorNumber) -> i32 {
    // SAFETY: the caller's contract.
    unsafe {
        let v = new.read_unaligned();
        if v.reserved != 0 {
            SetLastError(ERROR_INVALID_PARAMETER);
            return 0;
        }
        if !old.is_null() && GetThreadIdealProcessorEx(thread, old) == 0 {
            return 0;
        }
        set(thread, THREAD_IDEAL_PROCESSOR_EX, v)
    }
}

/// Returns the ideal processor there was, u32::MAX for a failure.
#[unsafe(no_mangle)]
pub extern "system" fn SetThreadIdealProcessor(thread: usize, processor: u32) -> u32 {
    if processor > ANY_PROCESSOR {
        SetLastError(ERROR_INVALID_PARAMETER);
        return u32::MAX;
    }
    let Some(old) = query::<ProcessorNumber>(thread, THREAD_IDEAL_PROCESSOR_EX) else { return u32::MAX };
    if set(thread, THREAD_IDEAL_PROCESSOR, processor) == 0 { u32::MAX } else { u32::from(old.number) }
}

/// The processors the process may run on (the PEB's mask) and the
/// processors there are. The process handle is not looked at: every process
/// may run on all.
///
/// # Safety
/// `process_mask` and `system_mask` are null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetProcessAffinityMask(_process: usize, process_mask: *mut usize, system_mask: *mut usize) -> i32 {
    if process_mask.is_null() || system_mask.is_null() {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: the caller's contract.
    unsafe {
        process_mask.write(process_affinity());
        system_mask.write(all_processors() as usize);
    }
    1
}

fn process_affinity() -> usize {
    // SAFETY: a PEB field.
    unsafe { (peb().add(P::ACTIVE_PROCESS_AFFINITY_MASK) as *const usize).read() }
}

/// Setting the mask it already has succeeds; restricting a process to
/// fewer processors is not supported.
#[unsafe(no_mangle)]
pub extern "system" fn SetProcessAffinityMask(_process: usize, mask: usize) -> i32 {
    if mask == process_affinity() {
        return 1;
    }
    let refused = mask == 0 || mask as u64 & !all_processors() != 0;
    SetLastError(if refused { ERROR_INVALID_PARAMETER } else { ERROR_CALL_NOT_IMPLEMENTED });
    0
}
