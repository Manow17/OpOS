//! Which errors Windows would tell the user of in a message box
//! (`SetErrorMode` and the thread's own mode). OpOS shows none, whatever is
//! set; programs set it all the same, look at it and hand it down.
//!
//! Measured on Windows 11 (errmode.c): the process keeps any bits, and
//! SEM_NOALIGNMENTFAULTEXCEPT for good once it is set; a child has its
//! parent's mode unless CREATE_DEFAULT_ERROR_MODE is given. A thread takes
//! three of the bits only, begins without any, and is not asked about when
//! the process's mode is.

use crate::error::SetLastError;
use crate::nt;

const CURRENT_PROCESS: usize = usize::MAX;
const PROCESS_DEFAULT_HARD_ERROR_MODE: u32 = 12;

const SEM_FAILCRITICALERRORS: u32 = 1;
const SEM_NOGPFAULTERRORBOX: u32 = 2;
const SEM_NOALIGNMENTFAULTEXCEPT: u32 = 4;
const SEM_NOOPENFILEERRORBOX: u32 = 0x8000;

const ERROR_INVALID_PARAMETER: u32 = 87;

/// A thread's bits as SetThreadErrorMode has them and as ntdll does.
const THREAD_MODES: [(u32, u32); 3] = [(SEM_FAILCRITICALERRORS, 0x10), (SEM_NOGPFAULTERRORBOX, 0x20), (SEM_NOOPENFILEERRORBOX, 0x40)];

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn RtlGetThreadErrorMode() -> u32;
    fn RtlSetThreadErrorMode(mode: u32, old: *mut u32) -> i32;
}

#[unsafe(no_mangle)]
pub extern "system" fn GetErrorMode() -> u32 {
    let mut native = SEM_FAILCRITICALERRORS;
    // SAFETY: a u32 for the current process's mode.
    unsafe { nt::NtQueryInformationProcess(CURRENT_PROCESS, PROCESS_DEFAULT_HARD_ERROR_MODE, (&raw mut native).cast(), 4, core::ptr::null_mut()) };
    // The kernel's bit says that such errors are shown.
    native ^ SEM_FAILCRITICALERRORS
}

#[unsafe(no_mangle)]
pub extern "system" fn SetErrorMode(mode: u32) -> u32 {
    let old = GetErrorMode();
    let native = (mode | old & SEM_NOALIGNMENTFAULTEXCEPT) ^ SEM_FAILCRITICALERRORS;
    // SAFETY: as above.
    unsafe { nt::NtSetInformationProcess(CURRENT_PROCESS, PROCESS_DEFAULT_HARD_ERROR_MODE, (&raw const native).cast(), 4) };
    old
}

#[unsafe(no_mangle)]
pub extern "system" fn GetThreadErrorMode() -> u32 {
    // SAFETY: plain call.
    let native = unsafe { RtlGetThreadErrorMode() };
    THREAD_MODES.iter().filter(|(_, n)| native & n != 0).map(|(m, _)| m).sum()
}

/// # Safety
/// `old` is null or points to a DWORD.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetThreadErrorMode(mode: u32, old: *mut u32) -> i32 {
    if mode & !(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX | SEM_NOOPENFILEERRORBOX) != 0 {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let before = GetThreadErrorMode();
    let native = THREAD_MODES.iter().filter(|(m, _)| mode & m != 0).map(|(_, n)| n).sum();
    // SAFETY: only known bits, and nothing to write to.
    unsafe { RtlSetThreadErrorMode(native, core::ptr::null_mut()) };
    if !old.is_null() {
        // SAFETY: the caller's DWORD.
        unsafe { old.write(before) };
    }
    1
}
