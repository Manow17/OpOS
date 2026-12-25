//! Group policy and app containers.
//!
//! OpOS has no group policy: a program can ask to be told of changes, and
//! none come. It has no app containers either: the name's SID can be
//! computed, but no profile is made, so no program believes that it has put
//! another into one.
//!
//! Measured on Windows 11 (win/tests/c/shprofile.c): a container's SID is
//! S-1-15-2 and the first 28 bytes of the SHA-256 of its name in lower case
//! (UTF-16), as seven numbers; the name has 1 to 64 characters.

use crate::sys::*;
use alloc::vec::Vec;
use opos_rtl::nls::lower;
use opos_shelltext::wide;

const S_OK: i32 = 0;
const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
const E_FAIL: i32 = 0x8000_4005_u32 as i32;
const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;

/// The events of RegisterGPNotification.
static EVENTS: Lock<Vec<usize>> = Lock::new(Vec::new());

/// RegisterGPNotification: the event would be set when a policy changes.
#[unsafe(no_mangle)]
pub extern "system" fn RegisterGPNotification(event: usize, _machine: i32) -> i32 {
    if event == 0 {
        return fail(ERROR_INVALID_PARAMETER);
    }
    EVENTS.lock().push(event);
    1
}

/// UnregisterGPNotification.
#[unsafe(no_mangle)]
pub extern "system" fn UnregisterGPNotification(event: usize) -> i32 {
    let mut events = EVENTS.lock();
    let found = events.iter().position(|&e| e == event).map(|at| events.swap_remove(at));
    drop(events);
    if found.is_some() { 1 } else { fail(ERROR_FILE_NOT_FOUND) }
}

/// EnterCriticalPolicySection: nobody changes policies while this handle is
/// open, nor at any other time.
#[unsafe(no_mangle)]
pub extern "system" fn EnterCriticalPolicySection(_machine: i32) -> usize {
    // SAFETY: a plain call: an event of nobody's, for a handle to give back.
    unsafe { CreateEventW(0, 0, 0, core::ptr::null()) }
}

/// LeaveCriticalPolicySection.
#[unsafe(no_mangle)]
pub extern "system" fn LeaveCriticalPolicySection(section: usize) -> i32 {
    if section == 0 {
        return fail(ERROR_INVALID_PARAMETER);
    }
    // SAFETY: a plain call.
    unsafe { CloseHandle(section) }
}

/// DeriveAppContainerSidFromAppContainerName: a SID for FreeSid.
///
/// # Safety
/// `name` is null or NUL-terminated, `sid` null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DeriveAppContainerSidFromAppContainerName(name: *const u16, sid: *mut *mut u8) -> i32 {
    /// SECURITY_APP_PACKAGE_AUTHORITY and its SECURITY_APP_PACKAGE_BASE_RID.
    const AUTHORITY: [u8; 6] = [0, 0, 0, 0, 0, 15];
    const BASE: u32 = 2;
    /// BCRYPT_SHA256_ALG_HANDLE.
    const SHA256: usize = 0x41;
    if name.is_null() || sid.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's string.
    let name: Vec<u16> = unsafe { wide(name) }.iter().map(|&c| lower(c)).collect();
    if !(1..=64).contains(&name.len()) {
        return E_INVALIDARG;
    }
    let mut n = [0_u32; 8];
    // SAFETY: the name's bytes and 32 bytes for the hash; then a SID of
    // eight numbers into the caller's pointer.
    let made = unsafe {
        BCryptHash(SHA256, core::ptr::null(), 0, name.as_ptr().cast(), size_of_val(&name[..]) as u32, n.as_mut_ptr().cast(), 32) >= 0
            && AllocateAndInitializeSid(&AUTHORITY, 8, BASE, n[0], n[1], n[2], n[3], n[4], n[5], n[6], sid) != 0
    };
    if made { S_OK } else { E_FAIL }
}

/// CreateAppContainerProfile: programs cannot be put into containers.
///
/// # Safety
/// `sid` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateAppContainerProfile(_name: *const u16, _shown: *const u16, _text: *const u16, _capabilities: usize, _count: u32, sid: *mut *mut u8) -> i32 {
    if sid.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's pointer.
    unsafe { sid.write(core::ptr::null_mut()) };
    E_NOTIMPL
}

/// DeleteAppContainerProfile: there are none.
#[unsafe(no_mangle)]
pub extern "system" fn DeleteAppContainerProfile(_name: *const u16) -> i32 {
    E_NOTIMPL
}
