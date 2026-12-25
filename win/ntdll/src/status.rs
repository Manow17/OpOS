//! The thread's last status and last error, and the Win32 error a status
//! stands for.

use crate::teb::{get, set, teb};
use opos_rtl::error::from_status;
use opos_winabi::teb as T;

/// The Win32 error for `status`, which becomes the thread's last status.
#[unsafe(no_mangle)]
pub extern "system" fn RtlNtStatusToDosError(status: i32) -> u32 {
    // SAFETY: a TEB field.
    unsafe { set(teb(), T::LAST_STATUS_VALUE, status) };
    from_status(status)
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlNtStatusToDosErrorNoTeb(status: i32) -> u32 {
    from_status(status)
}

/// The last status that became a Win32 error.
#[unsafe(no_mangle)]
pub extern "system" fn RtlGetLastNtStatus() -> i32 {
    // SAFETY: a TEB field.
    unsafe { get(teb(), T::LAST_STATUS_VALUE) }
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlGetLastWin32Error() -> u32 {
    // SAFETY: a TEB field.
    unsafe { get(teb(), T::LAST_ERROR_VALUE) }
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlSetLastWin32Error(error: u32) {
    // SAFETY: a TEB field.
    unsafe { set(teb(), T::LAST_ERROR_VALUE, error) }
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlSetLastWin32ErrorAndNtStatusFromNtStatus(status: i32) {
    RtlSetLastWin32Error(RtlNtStatusToDosError(status));
}
