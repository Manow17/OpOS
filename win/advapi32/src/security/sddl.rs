//! Security descriptors from and to text; the grammar is in
//! `opos_rtl::security::sddl`.

use super::*;
use crate::fail;
use crate::text::{astr, wstr};
use alloc::string::String;
use alloc::vec::Vec;
use opos_rtl::security::{accounts, raw, sddl};

const ERROR_NOT_ENOUGH_MEMORY: u32 = 8;
const SDDL_REVISION_1: u32 = 1;

/// # Safety
/// `out` is null or writable, `size` too.
unsafe fn parse(text: &[u16], revision: u32, out: *mut *mut u8, size: *mut u32) -> i32 {
    if out.is_null() {
        return fail(ERROR_INVALID_PARAMETER);
    }
    if revision != SDDL_REVISION_1 {
        return fail(ERROR_UNKNOWN_REVISION);
    }
    let bytes = match sddl::parse(&String::from_utf16_lossy(text), &accounts::machine()) {
        Ok(d) => d.to_bytes(),
        Err(error) => return fail(error),
    };
    let copy = local(&bytes);
    if copy.is_null() {
        return fail(ERROR_NOT_ENOUGH_MEMORY);
    }
    // SAFETY: the caller's variables.
    unsafe {
        *out = copy;
        if !size.is_null() {
            *size = bytes.len() as u32;
        }
    }
    1
}

/// # Safety
/// `text` is null or NUL-terminated, `out` is null or writable, `size` too.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ConvertStringSecurityDescriptorToSecurityDescriptorW(text: *const u16, revision: u32, out: *mut *mut u8, size: *mut u32) -> i32 {
    if text.is_null() {
        return fail(ERROR_INVALID_PARAMETER);
    }
    // SAFETY: the caller's contract.
    unsafe { parse(wstr(text), revision, out, size) }
}

/// # Safety
/// `text` is null or NUL-terminated, `out` is null or writable, `size` too.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ConvertStringSecurityDescriptorToSecurityDescriptorA(text: *const u8, revision: u32, out: *mut *mut u8, size: *mut u32) -> i32 {
    if text.is_null() {
        return fail(ERROR_INVALID_PARAMETER);
    }
    // SAFETY: the caller's contract.
    unsafe { parse(&astr(text), revision, out, size) }
}

/// No descriptor at all is an empty text.
///
/// # Safety
/// `sd` is null or points at a descriptor, `out` is null or writable,
/// `size` too.
unsafe fn format<T: Copy>(sd: *const u8, revision: u32, what: u32, out: *mut *mut T, size: *mut u32, convert: fn(&str) -> Vec<T>) -> i32 {
    if out.is_null() {
        return fail(ERROR_INVALID_PARAMETER);
    }
    if revision != SDDL_REVISION_1 {
        return fail(ERROR_UNKNOWN_REVISION);
    }
    // SAFETY: the caller's contract.
    unsafe {
        let text = if sd.is_null() {
            String::new()
        } else {
            let Some(d) = raw::read(sd) else { return fail(ERROR_INVALID_SECURITY_DESCR) };
            let Some(text) = sddl::format(&d, what, &accounts::machine()) else { return fail(ERROR_INVALID_ACL) };
            text
        };
        let text = convert(&text);
        *out = local(&text);
        if (*out).is_null() {
            return fail(ERROR_NOT_ENOUGH_MEMORY);
        }
        if !size.is_null() {
            *size = text.len() as u32;
        }
    }
    1
}

/// # Safety
/// `sd` is null or points at a descriptor, `out` is null or writable,
/// `size` too.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ConvertSecurityDescriptorToStringSecurityDescriptorW(sd: *const u8, revision: u32, what: u32, out: *mut *mut u16, size: *mut u32) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { format(sd, revision, what, out, size, |text| text.encode_utf16().chain([0]).collect()) }
}

/// # Safety
/// `sd` is null or points at a descriptor, `out` is null or writable,
/// `size` too.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ConvertSecurityDescriptorToStringSecurityDescriptorA(sd: *const u8, revision: u32, what: u32, out: *mut *mut u8, size: *mut u32) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { format(sd, revision, what, out, size, |text| text.bytes().chain([0]).collect()) }
}
