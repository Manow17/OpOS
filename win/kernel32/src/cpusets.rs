//! CPU sets: a number for each processor, by which a program asks to run on
//! some of them.
//!
//! Measured on Windows (k32query.c): the ids count up from 0x100; a buffer
//! too short is ERROR_INSUFFICIENT_BUFFER with the length needed; an id that
//! does not exist is ERROR_CPU_SET_INVALID.

use crate::child::basic;
use crate::error::{ERROR_INVALID_PARAMETER, refuse};
use crate::out::ERROR_INSUFFICIENT_BUFFER;
use crate::topology::{processor_count, threads_per_core};

const ERROR_NOT_SUPPORTED: u32 = 50;
const ERROR_CPU_SET_INVALID: u32 = 813;

const FIRST_ID: u32 = 0x100;
const CPU_SET_INFORMATION: u32 = 0;

/// SYSTEM_CPU_SET_INFORMATION.
#[repr(C)]
pub struct CpuSet {
    size: u32,
    kind: u32,
    id: u32,
    group: u16,
    processor: u8,
    /// The first processor of the core.
    core: u8,
    last_level_cache: u8,
    numa_node: u8,
    efficiency_class: u8,
    flags: u8,
    scheduling: u32,
    allocation_tag: u64,
}

const _: () = assert!(size_of::<CpuSet>() == 32);

/// All processors, as a single process has none of its own.
///
/// # Safety
/// `returned` is writable; `sets` is null or has `length` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSystemCpuSetInformation(sets: *mut CpuSet, length: u32, returned: *mut u32, _process: usize, flags: u32) -> i32 {
    if flags != 0 {
        return refuse(ERROR_INVALID_PARAMETER);
    }
    let (count, threads) = (processor_count(), threads_per_core());
    let need = count * size_of::<CpuSet>() as u32;
    // SAFETY: the caller's contract; the sets fit.
    unsafe {
        returned.write(need);
        if sets.is_null() || length < need {
            return refuse(ERROR_INSUFFICIENT_BUFFER);
        }
        for i in 0..count {
            sets.add(i as usize).write_unaligned(CpuSet {
                size: size_of::<CpuSet>() as u32,
                kind: CPU_SET_INFORMATION,
                id: FIRST_ID + i,
                group: 0,
                processor: i as u8,
                core: (i - i % threads) as u8,
                last_level_cache: 0,
                numa_node: 0,
                efficiency_class: 0,
                flags: 0,
                scheduling: 0,
                allocation_tag: 0,
            });
        }
    }
    1
}

/// OpOS does not choose processors by sets: only taking the choice back, or
/// choosing them all, is what it does.
///
/// # Safety
/// `ids` has `count` entries.
unsafe fn choose(ids: *const u32, count: u32) -> i32 {
    if count == 0 {
        return 1;
    }
    if ids.is_null() {
        return refuse(ERROR_INVALID_PARAMETER);
    }
    // SAFETY: the caller's contract.
    let ids = unsafe { core::slice::from_raw_parts(ids, count as usize) };
    let all = FIRST_ID..FIRST_ID + processor_count();
    if !ids.iter().all(|id| all.contains(id)) {
        return refuse(ERROR_CPU_SET_INVALID);
    }
    if all.into_iter().all(|id| ids.contains(&id)) { 1 } else { refuse(ERROR_NOT_SUPPORTED) }
}

/// # Safety
/// `ids` has `count` entries.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetThreadSelectedCpuSets(thread: usize, ids: *const u32, count: u32) -> i32 {
    if crate::thread::basic(thread).is_none() {
        return 0;
    }
    // SAFETY: the caller's contract.
    unsafe { choose(ids, count) }
}

/// # Safety
/// `ids` has `count` entries.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetProcessDefaultCpuSets(process: usize, ids: *const u32, count: u32) -> i32 {
    if basic(process).is_none() {
        return 0;
    }
    // SAFETY: the caller's contract.
    unsafe { choose(ids, count) }
}

/// None are chosen.
///
/// # Safety
/// `needed` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetThreadSelectedCpuSets(thread: usize, _ids: *mut u32, _count: u32, needed: *mut u32) -> i32 {
    if crate::thread::basic(thread).is_none() {
        return 0;
    }
    // SAFETY: the caller's contract.
    unsafe { needed.write(0) };
    1
}
