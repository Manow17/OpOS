//! The credential manager (`Cred*`). It would keep passwords encrypted with
//! a key only the user has; OpOS has no such place, so nothing is stored:
//! writing fails with ERROR_NO_SUCH_LOGON_SESSION, the documented error of
//! a logon without a set of credentials, and a program asks its user again
//! instead. Reading, deleting and listing find nothing.

use crate::fail;

const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_NOT_FOUND: u32 = 1168;
const ERROR_NO_SUCH_LOGON_SESSION: u32 = 1312;

/// CRED_TYPE_GENERIC to CRED_TYPE_DOMAIN_EXTENDED.
const TYPES: core::ops::RangeInclusive<u32> = 1..=6;

/// # Safety
/// `target` is null or points at a character.
unsafe fn find<T: Copy + Into<u32>>(target: *const T, kind: u32) -> i32 {
    // SAFETY: the caller's string.
    let named = !target.is_null() && unsafe { *target }.into() != 0;
    fail(if named && TYPES.contains(&kind) { ERROR_NOT_FOUND } else { ERROR_INVALID_PARAMETER })
}

/// # Safety
/// `target` is null or a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CredReadW(target: *const u16, kind: u32, _flags: u32, _out: *mut *mut u8) -> i32 {
    // SAFETY: the caller's string.
    unsafe { find(target, kind) }
}

/// # Safety
/// `target` is null or a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CredReadA(target: *const u8, kind: u32, _flags: u32, _out: *mut *mut u8) -> i32 {
    // SAFETY: the caller's string.
    unsafe { find(target, kind) }
}

/// # Safety
/// `target` is null or a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CredDeleteW(target: *const u16, kind: u32, _flags: u32) -> i32 {
    // SAFETY: the caller's string.
    unsafe { find(target, kind) }
}

/// # Safety
/// `target` is null or a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CredDeleteA(target: *const u8, kind: u32, _flags: u32) -> i32 {
    // SAFETY: the caller's string.
    unsafe { find(target, kind) }
}

#[unsafe(no_mangle)]
pub extern "system" fn CredEnumerateW(_filter: *const u16, _flags: u32, _count: *mut u32, _out: *mut *mut *mut u8) -> i32 {
    fail(ERROR_NOT_FOUND)
}

#[unsafe(no_mangle)]
pub extern "system" fn CredEnumerateA(_filter: *const u8, _flags: u32, _count: *mut u32, _out: *mut *mut *mut u8) -> i32 {
    fail(ERROR_NOT_FOUND)
}

/// The fields of CREDENTIAL that are checked.
#[repr(C)]
pub struct Credential {
    _flags: u32,
    kind: u32,
    target: *const u8,
}

/// # Safety
/// `credential` is null or points at a CREDENTIAL.
unsafe fn write(credential: *const Credential) -> i32 {
    // SAFETY: the caller's structure.
    let right = unsafe { credential.as_ref() }.is_some_and(|c| !c.target.is_null() && TYPES.contains(&c.kind));
    fail(if right { ERROR_NO_SUCH_LOGON_SESSION } else { ERROR_INVALID_PARAMETER })
}

/// # Safety
/// `credential` is null or points at a CREDENTIALW.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CredWriteW(credential: *const Credential, _flags: u32) -> i32 {
    // SAFETY: the caller's structure.
    unsafe { write(credential) }
}

/// # Safety
/// `credential` is null or points at a CREDENTIALA.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CredWriteA(credential: *const Credential, _flags: u32) -> i32 {
    // SAFETY: the caller's structure.
    unsafe { write(credential) }
}

/// Nothing was handed out, so there is nothing to free.
#[unsafe(no_mangle)]
pub extern "system" fn CredFree(_buffer: *const u8) {}
