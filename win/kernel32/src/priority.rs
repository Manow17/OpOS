//! Priorities: SetThreadPriority, SetPriorityClass, the boost flags and
//! what asks for them. The kernel has the table (`sched::class`).
//!
//! Measured on Windows 11 (threadprio.c, prioclass.c):
//! * SetThreadPriority takes -2 to 2, 15 and -15, and 16 and -16 as those
//!   two; anything else is ERROR_INVALID_PARAMETER, after the handle.
//! * SetPriorityClass takes the lowest class of several and ignores other
//!   bits; with none it is ERROR_INVALID_PARAMETER, before the handle.
//!   REALTIME_PRIORITY_CLASS gives HIGH_PRIORITY_CLASS without an error.
//! * THREAD_MODE_BACKGROUND_BEGIN puts the calling thread at priority 4
//!   (GetThreadPriority then says how far below the class that is);
//!   PROCESS_MODE_BACKGROUND_BEGIN changes no priority.

use crate::error::{ERROR_INVALID_PARAMETER, SetLastError, fail};
use crate::nt;
use crate::process::{GetCurrentProcessId, GetCurrentThreadId};
use crate::thread::basic;
use core::sync::atomic::{AtomicBool, Ordering};
use opos_winabi::sys::THREAD_BACKGROUND_MODE;

const THREAD_PRIORITY_TIME_CRITICAL: i32 = 15;
const THREAD_PRIORITY_ERROR_RETURN: i32 = i32::MAX;
const THREAD_MODE_BACKGROUND_BEGIN: i32 = 0x1_0000;
const THREAD_MODE_BACKGROUND_END: i32 = 0x2_0000;
const PROCESS_MODE_BACKGROUND_BEGIN: u32 = 0x10_0000;
const PROCESS_MODE_BACKGROUND_END: u32 = 0x20_0000;
pub const NORMAL_PRIORITY_CLASS: u32 = 0x20;
const REALTIME: u8 = 4;
const HIGH: u8 = 3;

const ERROR_THREAD_MODE_ALREADY_BACKGROUND: u32 = 400;
const ERROR_THREAD_MODE_NOT_BACKGROUND: u32 = 401;
const ERROR_PROCESS_MODE_ALREADY_BACKGROUND: u32 = 402;
const ERROR_PROCESS_MODE_NOT_BACKGROUND: u32 = 403;
const STATUS_UNSUCCESSFUL: i32 = 0xC000_0001u32 as i32;
const STATUS_PRIVILEGE_NOT_HELD: i32 = 0xC000_0061u32 as i32;

// Information classes of threads and processes.
const THREAD_BASE_PRIORITY: u32 = 3;
const THREAD_PRIORITY_BOOST: u32 = 14;
const PROCESS_PRIORITY_CLASS: u32 = 18;
const PROCESS_PRIORITY_BOOST: u32 = 22;

/// TRUE, or FALSE with the last error, for a status.
fn done(s: i32) -> i32 {
    if s < 0 { fail(s) } else { 1 }
}

fn set_thread(h: usize, class: u32, mut value: i32) -> i32 {
    // SAFETY: a 4-byte buffer; the kernel checks the handle.
    unsafe { nt::NtSetInformationThread(h, class, (&raw mut value).cast(), 4) }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetThreadPriority(h: usize) -> i32 {
    match basic(h) {
        // The kernel's 16 and -16 are levels 15 and -15.
        Some(b) if b.base_priority.abs() == THREAD_PRIORITY_TIME_CRITICAL + 1 => b.base_priority - b.base_priority.signum(),
        Some(b) => b.base_priority,
        None => THREAD_PRIORITY_ERROR_RETURN,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn SetThreadPriority(h: usize, level: i32) -> i32 {
    match level {
        THREAD_MODE_BACKGROUND_BEGIN => background_thread(h, true),
        THREAD_MODE_BACKGROUND_END => background_thread(h, false),
        _ if level.abs_diff(0) == THREAD_PRIORITY_TIME_CRITICAL as u32 => done(set_thread(h, THREAD_BASE_PRIORITY, level + level.signum())),
        _ => done(set_thread(h, THREAD_BASE_PRIORITY, level)),
    }
}

/// The background mode, which only the thread itself can begin and end.
fn background_thread(h: usize, on: bool) -> i32 {
    let Some(b) = basic(h) else { return 0 };
    if b.thread_id as u32 != GetCurrentThreadId() {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    }
    match set_thread(h, THREAD_BACKGROUND_MODE, i32::from(on)) {
        STATUS_UNSUCCESSFUL => {
            SetLastError(if on { ERROR_THREAD_MODE_ALREADY_BACKGROUND } else { ERROR_THREAD_MODE_NOT_BACKGROUND });
            0
        }
        s => done(s),
    }
}

/// The class CreateProcess's or SetPriorityClass's `flags` name, as the
/// kernel numbers them: the lowest if there are several, 0 if none.
pub(crate) fn class_number(flags: u32) -> u8 {
    const RISING: [(u32, u8); 6] = [(0x40, 1), (0x4000, 5), (NORMAL_PRIORITY_CLASS, 2), (0x8000, 6), (0x80, HIGH), (0x100, REALTIME)];
    RISING.iter().find(|(flag, _)| flags & flag != 0).map_or(0, |&(_, number)| number)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetPriorityClass(h: usize) -> u32 {
    let mut b = [0u8; 2];
    // SAFETY: a buffer of the class's size.
    let s = unsafe { nt::NtQueryInformationProcess(h, PROCESS_PRIORITY_CLASS, b.as_mut_ptr(), 2, core::ptr::null_mut()) };
    if s < 0 {
        return fail(s) as u32;
    }
    match b[1] {
        1 => 0x40,
        HIGH => 0x80,
        REALTIME => 0x100,
        5 => 0x4000,
        6 => 0x8000,
        _ => NORMAL_PRIORITY_CLASS,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn SetPriorityClass(h: usize, class: u32) -> i32 {
    match class {
        PROCESS_MODE_BACKGROUND_BEGIN => return background_process(h, true),
        PROCESS_MODE_BACKGROUND_END => return background_process(h, false),
        _ => {}
    }
    let set = |number: u8| {
        // SAFETY: a PROCESS_PRIORITY_CLASS (foreground, class).
        unsafe { nt::NtSetInformationProcess(h, PROCESS_PRIORITY_CLASS, [0, number].as_ptr(), 2) }
    };
    match class_number(class) {
        0 => {
            SetLastError(ERROR_INVALID_PARAMETER);
            0
        }
        REALTIME => match set(REALTIME) {
            STATUS_PRIVILEGE_NOT_HELD => done(set(HIGH)),
            s => done(s),
        },
        number => done(set(number)),
    }
}

/// The background mode, which only the process itself can begin and end.
/// On Windows it lowers the priority of its disk and memory use; OpOS has
/// neither, so it is only remembered.
fn background_process(h: usize, on: bool) -> i32 {
    static BACKGROUND: AtomicBool = AtomicBool::new(false);
    if crate::child::GetProcessId(h) != GetCurrentProcessId() {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    }
    if BACKGROUND.swap(on, Ordering::Relaxed) == on {
        SetLastError(if on { ERROR_PROCESS_MODE_ALREADY_BACKGROUND } else { ERROR_PROCESS_MODE_NOT_BACKGROUND });
        return 0;
    }
    1
}

// ----------------------------------------------------------- boosts ----

/// Writes a queried flag, if the query's status `s` is a success.
///
/// # Safety
/// `out` is the caller's BOOL.
unsafe fn give_flag(s: i32, flag: u32, out: *mut i32) -> i32 {
    if s >= 0 {
        // SAFETY: the caller's contract.
        unsafe { out.write(flag as i32) };
    }
    done(s)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetThreadPriorityBoost(h: usize, disabled: *mut i32) -> i32 {
    let mut flag = 0u32;
    // SAFETY: a buffer of the class's size; the caller's out pointer.
    unsafe {
        let s = nt::NtQueryInformationThread(h, THREAD_PRIORITY_BOOST, (&raw mut flag).cast(), 4, core::ptr::null_mut());
        give_flag(s, flag, disabled)
    }
}

/// Remembered only: OpOS raises no thread for the wait it ends, and one
/// that starves is raised whatever this says.
#[unsafe(no_mangle)]
pub extern "system" fn SetThreadPriorityBoost(h: usize, disable: i32) -> i32 {
    done(set_thread(h, THREAD_PRIORITY_BOOST, disable))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetProcessPriorityBoost(h: usize, disabled: *mut i32) -> i32 {
    let mut flag = 0u32;
    // SAFETY: a buffer of the class's size; the caller's out pointer.
    unsafe {
        let s = nt::NtQueryInformationProcess(h, PROCESS_PRIORITY_BOOST, (&raw mut flag).cast(), 4, core::ptr::null_mut());
        give_flag(s, flag, disabled)
    }
}

/// Every thread's flag, and that of threads made later.
#[unsafe(no_mangle)]
pub extern "system" fn SetProcessPriorityBoost(h: usize, disable: i32) -> i32 {
    // SAFETY: a 4-byte buffer; the kernel checks the handle.
    done(unsafe { nt::NtSetInformationProcess(h, PROCESS_PRIORITY_BOOST, (&raw const disable).cast(), 4) })
}
