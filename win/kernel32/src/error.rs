//! The thread's last-error value and NTSTATUS translation.

use crate::nt::teb;
use opos_winabi::teb as T;

#[unsafe(no_mangle)]
pub extern "system" fn GetLastError() -> u32 {
    // SAFETY: a TEB field.
    unsafe { (teb().add(T::LAST_ERROR_VALUE) as *const u32).read() }
}

#[unsafe(no_mangle)]
pub extern "system" fn SetLastError(e: u32) {
    // SAFETY: a TEB field.
    unsafe { (teb().add(T::LAST_ERROR_VALUE) as *mut u32).write(e) }
}

pub const ERROR_INVALID_HANDLE: u32 = 6;
pub const ERROR_NOT_ENOUGH_MEMORY: u32 = 8;
pub const ERROR_INVALID_PARAMETER: u32 = 87;
pub const ERROR_MOD_NOT_FOUND: u32 = 126;
pub const ERROR_PROC_NOT_FOUND: u32 = 127;
pub const ERROR_CALL_NOT_IMPLEMENTED: u32 = 120;

/// The Win32 error for an NTSTATUS (RtlNtStatusToDosError).
pub fn from_status(s: i32) -> u32 {
    opos_rtl::error::from_status(s)
}

/// Sets the last status and error from `s` and returns false (for BOOL
/// functions).
pub fn fail(s: i32) -> i32 {
    // SAFETY: a TEB field.
    unsafe { (teb().add(T::LAST_STATUS_VALUE) as *mut i32).write(s) };
    SetLastError(from_status(s));
    0
}

/// Sets the last error and returns false (for BOOL functions).
pub fn refuse(error: u32) -> i32 {
    SetLastError(error);
    0
}
