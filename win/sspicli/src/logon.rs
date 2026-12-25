//! The local security authority. OpOS has one user, who is always logged
//! on, and no process that logs anybody on: there is nothing to connect to.

use crate::Any;

const STATUS_INVALID_HANDLE: i32 = 0xC000_0008_u32 as i32;
const STATUS_MEMORY_NOT_ALLOCATED: i32 = 0xC000_00A0_u32 as i32;
const STATUS_NOT_SUPPORTED: i32 = 0xC000_00BB_u32 as i32;

/// No connection.
///
/// # Safety
/// `handle` is null or takes a handle.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LsaConnectUntrusted(handle: *mut usize) -> i32 {
    if !handle.is_null() {
        // SAFETY: the caller's place.
        unsafe { handle.write(0) };
    }
    STATUS_NOT_SUPPORTED
}

/// The sessions are not told.
///
/// # Safety
/// `count` is null or takes a number, `list` is null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LsaEnumerateLogonSessions(count: *mut u32, list: *mut Any) -> i32 {
    // SAFETY: the caller's places.
    unsafe {
        if !count.is_null() {
            count.write(0);
        }
        if !list.is_null() {
            list.write(core::ptr::null());
        }
    }
    STATUS_NOT_SUPPORTED
}

opos_shelltext::refused! {
    STATUS_NOT_SUPPORTED => i32;
    LsaGetLogonSessionData(Any, Any);
}

// Whoever has a connection has it from elsewhere.
opos_shelltext::refused! {
    STATUS_INVALID_HANDLE => i32;
    LsaDeregisterLogonProcess(usize);
    LsaLogonUser(usize, Any, u32, u32, Any, u32, Any, Any, Any, Any, Any, Any, Any, Any);
    LsaCallAuthenticationPackage(usize, u32, Any, u32, Any, Any, Any);
    LsaLookupAuthenticationPackage(usize, Any, Any);
}

// Nothing was ever given that could be freed.
opos_shelltext::refused! {
    STATUS_MEMORY_NOT_ALLOCATED => i32;
    LsaFreeReturnBuffer(Any);
}
