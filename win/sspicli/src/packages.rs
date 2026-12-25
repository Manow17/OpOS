//! Security packages: there are none, whatever name is asked for.

use crate::{Any, SEC_E_INVALID_HANDLE, SEC_E_OK, SEC_E_SECPKG_NOT_FOUND};

opos_shelltext::refused! {
    SEC_E_SECPKG_NOT_FOUND => i32;
    AcquireCredentialsHandleA(*const u8, *const u8, u32, Any, Any, Any, Any, Any, Any);
    AcquireCredentialsHandleW(*const u16, *const u16, u32, Any, Any, Any, Any, Any, Any);
    QuerySecurityPackageInfoA(*const u8, Any);
    QuerySecurityPackageInfoW(*const u16, Any);
    ImportSecurityContextA(*const u8, Any, Any, Any);
    ImportSecurityContextW(*const u16, Any, Any, Any);
}

/// The list of packages, which is empty.
///
/// # Safety
/// `count` takes a number and `list` a pointer.
unsafe fn none(count: *mut u32, list: *mut Any) -> i32 {
    // SAFETY: the caller's places.
    unsafe {
        count.write(0);
        list.write(core::ptr::null());
    }
    SEC_E_OK
}

/// # Safety
/// `count` takes a number and `list` a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumerateSecurityPackagesA(count: *mut u32, list: *mut Any) -> i32 {
    // SAFETY: the caller's word.
    unsafe { none(count, list) }
}

/// # Safety
/// `count` takes a number and `list` a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumerateSecurityPackagesW(count: *mut u32, list: *mut Any) -> i32 {
    // SAFETY: the caller's word.
    unsafe { none(count, list) }
}

/// Frees what these functions gave, which is only ever null.
#[unsafe(no_mangle)]
pub extern "system" fn FreeContextBuffer(buffer: Any) -> i32 {
    if buffer.is_null() { SEC_E_OK } else { SEC_E_INVALID_HANDLE }
}
