//! What else is asked and set about a process: its architecture, debugger,
//! handles, working set, and hints about how it runs.
//!
//! Measured on Windows 11 (k32info.c): a working set's limits are cut to whole
//! pages, and the lower one is at least 20 pages; both -1 empty it and leave
//! the limits.

use crate::child::basic;
use crate::error::{ERROR_CALL_NOT_IMPLEMENTED, ERROR_INVALID_PARAMETER, fail, refuse};
use crate::nt;
use crate::threadopt::check_throttling;
use core::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

const ERROR_BAD_LENGTH: u32 = 24;

const PROCESS_HANDLE_COUNT: u32 = 20;

// ------------------------------------------------------ architecture ----

/// # Safety
/// `wow64` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsWow64Process(process: usize, wow64: *mut i32) -> i32 {
    if basic(process).is_none() {
        return 0;
    }
    // SAFETY: the caller's contract. OpOS runs only 64-bit programs.
    unsafe { wow64.write(0) };
    1
}

/// The process's machine is IMAGE_FILE_MACHINE_UNKNOWN, as it is native.
///
/// # Safety
/// `process_machine` is writable, `native_machine` null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsWow64Process2(process: usize, process_machine: *mut u16, native_machine: *mut u16) -> i32 {
    const IMAGE_FILE_MACHINE_AMD64: u16 = 0x8664;
    if basic(process).is_none() {
        return 0;
    }
    // SAFETY: the caller's contract.
    unsafe {
        process_machine.write(0);
        if !native_machine.is_null() {
            native_machine.write(IMAGE_FILE_MACHINE_AMD64);
        }
    }
    1
}

// --------------------------------------------------------- debugging ----

/// A breakpoint in the caller's thread: an exception that ends the process
/// unless it is handled, as there is no debugger.
#[unsafe(no_mangle)]
pub extern "system" fn DebugBreak() {
    // SAFETY: raises EXCEPTION_BREAKPOINT.
    unsafe { core::arch::asm!("int3") };
}

/// # Safety
/// `present` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CheckRemoteDebuggerPresent(process: usize, present: *mut i32) -> i32 {
    if process == 0 || present.is_null() {
        return refuse(ERROR_INVALID_PARAMETER);
    }
    if basic(process).is_none() {
        return 0;
    }
    // SAFETY: the caller's contract. OpOS has no debugging of processes.
    unsafe { present.write(0) };
    1
}

// ----------------------------------------------------------- numbers ----

/// # Safety
/// `count` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetProcessHandleCount(process: usize, count: *mut u32) -> i32 {
    let mut n = 0u32;
    // SAFETY: a buffer of the class's size.
    let s = unsafe { nt::NtQueryInformationProcess(process, PROCESS_HANDLE_COUNT, (&raw mut n).cast(), 4, core::ptr::null_mut()) };
    if s < 0 {
        return fail(s);
    }
    // SAFETY: the caller's contract.
    unsafe { count.write(n) };
    1
}

/// OpOS does not count a process's reads and writes, so this fails.
#[unsafe(no_mangle)]
pub extern "system" fn GetProcessIoCounters(process: usize, _counters: *mut u64) -> i32 {
    if basic(process).is_none() { 0 } else { refuse(ERROR_CALL_NOT_IMPLEMENTED) }
}

// ------------------------------------------------------- working set ----

const PAGE: usize = 4096;
const SMALLEST: usize = 20 * PAGE;
const QUOTA_HARDWS_MIN_ENABLE: u32 = 1;
const QUOTA_HARDWS_MIN_DISABLE: u32 = 2;
const QUOTA_HARDWS_MAX_ENABLE: u32 = 4;
const QUOTA_HARDWS_MAX_DISABLE: u32 = 8;

/// This process's limits, Windows's at first: they only advise a system that
/// pages, which OpOS does not.
static MINIMUM: AtomicUsize = AtomicUsize::new(50 * PAGE);
static MAXIMUM: AtomicUsize = AtomicUsize::new(345 * PAGE);
static LIMITS: AtomicU32 = AtomicU32::new(QUOTA_HARDWS_MIN_DISABLE | QUOTA_HARDWS_MAX_DISABLE);

/// Whether the handle is this process's; other processes' limits are not
/// known.
fn is_own(process: usize) -> bool {
    match basic(process) {
        Some(b) if b.process_id as u32 == crate::process::GetCurrentProcessId() => true,
        Some(_) => refuse(ERROR_CALL_NOT_IMPLEMENTED) != 0,
        None => false,
    }
}

/// # Safety
/// The pointers are writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetProcessWorkingSetSize(process: usize, minimum: *mut usize, maximum: *mut usize) -> i32 {
    let mut flags = 0;
    // SAFETY: forwarded.
    unsafe { GetProcessWorkingSetSizeEx(process, minimum, maximum, &mut flags) }
}

/// # Safety
/// The pointers are writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetProcessWorkingSetSizeEx(process: usize, minimum: *mut usize, maximum: *mut usize, flags: *mut u32) -> i32 {
    if !is_own(process) {
        return 0;
    }
    // SAFETY: the caller's contract.
    unsafe {
        minimum.write(MINIMUM.load(Ordering::Relaxed));
        maximum.write(MAXIMUM.load(Ordering::Relaxed));
        flags.write(LIMITS.load(Ordering::Relaxed));
    }
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn SetProcessWorkingSetSize(process: usize, minimum: usize, maximum: usize) -> i32 {
    SetProcessWorkingSetSizeEx(process, minimum, maximum, 0)
}

#[unsafe(no_mangle)]
pub extern "system" fn SetProcessWorkingSetSizeEx(process: usize, minimum: usize, maximum: usize, flags: u32) -> i32 {
    if !is_own(process) {
        return 0;
    }
    let both = |a: u32, b: u32| flags & (a | b) == a | b;
    let twice = both(QUOTA_HARDWS_MIN_ENABLE, QUOTA_HARDWS_MIN_DISABLE) || both(QUOTA_HARDWS_MAX_ENABLE, QUOTA_HARDWS_MAX_DISABLE);
    if twice || flags > 0xF || minimum > maximum || maximum == 0 {
        return refuse(ERROR_INVALID_PARAMETER);
    }
    let empties = minimum == usize::MAX && maximum == usize::MAX;
    if !empties {
        let whole = |v: usize| (v & !(PAGE - 1)).max(SMALLEST);
        MINIMUM.store(whole(minimum), Ordering::Relaxed);
        MAXIMUM.store(whole(maximum), Ordering::Relaxed);
    }
    let mut limits = LIMITS.load(Ordering::Relaxed);
    for (on, off) in [(QUOTA_HARDWS_MIN_ENABLE, QUOTA_HARDWS_MIN_DISABLE), (QUOTA_HARDWS_MAX_ENABLE, QUOTA_HARDWS_MAX_DISABLE)] {
        if flags & (on | off) != 0 {
            limits = limits & !(on | off) | flags & (on | off);
        }
    }
    LIMITS.store(limits, Ordering::Relaxed);
    1
}

/// The most VirtualLock takes: what the smallest working set leaves when a
/// few pages of the program's are in it (measured: 44 of 50).
pub(crate) fn lockable_bytes() -> usize {
    MINIMUM.load(Ordering::Relaxed).saturating_sub(6 * PAGE)
}

/// Pages leave a working set only to be paged out, which OpOS does not do; the
/// program sees no difference.
#[unsafe(no_mangle)]
pub extern "system" fn K32EmptyWorkingSet(process: usize) -> i32 {
    i32::from(basic(process).is_some())
}

// ------------------------------------------------------------- hints ----

/// PROCESS_INFORMATION_CLASS.
const MEMORY_PRIORITY: u32 = 0;
const POWER_THROTTLING: u32 = 4;
const PROTECTION_LEVEL: u32 = 7;
const PROTECTION_LEVEL_NONE: u32 = 0xFFFF_FFFE;

const MEMORY_PRIORITY_NORMAL: u32 = 5;
/// This process's memory priority.
static PRIORITY: AtomicU32 = AtomicU32::new(MEMORY_PRIORITY_NORMAL);

/// Hints only: this process's memory priority is kept, power throttling is
/// checked and has no effect (OpOS does not throttle).
///
/// # Safety
/// `value` has `size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetProcessInformation(process: usize, class: u32, value: *const u32, size: u32) -> i32 {
    // Execution speed, and whether timers keep their resolution.
    const THROTTLES: u32 = 1 | 4;
    match (class, size) {
        (MEMORY_PRIORITY, 4) => {
            // SAFETY: the caller's contract.
            let v = unsafe { value.read_unaligned() };
            if !(1..=MEMORY_PRIORITY_NORMAL).contains(&v) {
                return refuse(ERROR_INVALID_PARAMETER);
            }
            if !is_own(process) {
                return 0;
            }
            PRIORITY.store(v, Ordering::Relaxed);
            1
        }
        (MEMORY_PRIORITY, _) => refuse(ERROR_BAD_LENGTH),
        // SAFETY: the caller's contract.
        (POWER_THROTTLING, _) => match unsafe { check_throttling(value, size, THROTTLES, ERROR_BAD_LENGTH) } {
            Ok(()) => i32::from(basic(process).is_some()),
            Err(e) => refuse(e),
        },
        _ => refuse(ERROR_INVALID_PARAMETER),
    }
}

/// The memory priority and the protection level (none) can be asked for.
///
/// # Safety
/// `out` has `size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetProcessInformation(process: usize, class: u32, out: *mut u32, size: u32) -> i32 {
    if !matches!(class, MEMORY_PRIORITY | PROTECTION_LEVEL) {
        return refuse(ERROR_INVALID_PARAMETER);
    }
    if size != 4 {
        return refuse(ERROR_BAD_LENGTH);
    }
    let v = if class == PROTECTION_LEVEL {
        if basic(process).is_none() {
            return 0;
        }
        PROTECTION_LEVEL_NONE
    } else {
        if !is_own(process) {
            return 0;
        }
        PRIORITY.load(Ordering::Relaxed)
    };
    // SAFETY: the caller's contract.
    unsafe { out.write_unaligned(v) };
    1
}
