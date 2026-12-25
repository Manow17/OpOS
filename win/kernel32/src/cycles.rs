//! Processor time in ticks of the time-stamp counter.

use crate::error::{ERROR_INVALID_PARAMETER, fail, refuse};
use crate::nt;
use crate::out::ERROR_INSUFFICIENT_BUFFER;
use crate::procinfo::system_information;
use opos_winabi::sys::{PROCESS_CYCLES, SYSTEM_IDLE_CYCLES, THREAD_CYCLES};

/// Writes the answer of `query`, which fills in eight bytes.
///
/// # Safety
/// `out` is null or writable.
unsafe fn answer(out: *mut u64, query: impl FnOnce(*mut u8) -> i32) -> i32 {
    if out.is_null() {
        return refuse(ERROR_INVALID_PARAMETER);
    }
    let mut ticks = 0u64;
    let s = query((&raw mut ticks).cast());
    if s < 0 {
        return fail(s);
    }
    // SAFETY: the caller's contract.
    unsafe { out.write_unaligned(ticks) };
    1
}

/// # Safety
/// `ticks` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn QueryThreadCycleTime(thread: usize, ticks: *mut u64) -> i32 {
    // SAFETY: the caller's out pointer; a buffer of eight bytes.
    unsafe { answer(ticks, |b| nt::NtQueryInformationThread(thread, THREAD_CYCLES, b, 8, core::ptr::null_mut())) }
}

/// # Safety
/// `ticks` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn QueryProcessCycleTime(process: usize, ticks: *mut u64) -> i32 {
    // SAFETY: the caller's out pointer; a buffer of eight bytes.
    unsafe { answer(ticks, |b| nt::NtQueryInformationProcess(process, PROCESS_CYCLES, b, 8, core::ptr::null_mut())) }
}

/// The ticks each processor was idle.
///
/// # Safety
/// `length` is writable; `ticks` is null or has `*length` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn QueryIdleProcessorCycleTime(length: *mut u32, ticks: *mut u64) -> i32 {
    let Some(idle) = system_information(SYSTEM_IDLE_CYCLES, 8 * 64) else { return 0 };
    let need = idle.len() as u32;
    // SAFETY: the caller's contract.
    unsafe {
        let have = length.read();
        length.write(need);
        if ticks.is_null() {
            return 1;
        }
        if have < need {
            return refuse(ERROR_INSUFFICIENT_BUFFER);
        }
        core::ptr::copy_nonoverlapping(idle.as_ptr(), ticks.cast(), idle.len());
    }
    1
}
