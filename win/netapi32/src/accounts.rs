//! Users, groups and shares. OpOS has one user, no groups and no shares: a
//! name that is not there is not found, as on Windows, and the rest is
//! refused as to a user without the right to it.

use crate::station::here;
use crate::{Any, ERROR_INVALID_LEVEL, ERROR_INVALID_PARAMETER, NERR_SUCCESS};
use opos_shelltext::{same, wide};

const ERROR_ACCESS_DENIED: u32 = 5;
const NERR_BAD_USERNAME: u32 = 2202;
const NERR_GROUP_NOT_FOUND: u32 = 2220;
const NERR_USER_NOT_FOUND: u32 = 2221;
const NERR_NET_NAME_NOT_FOUND: u32 = 2310;

/// Room for a user's name.
const NAME: usize = 257;

#[link(name = "advapi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetUserNameW(to: *mut u16, size: *mut u32) -> i32;
}

/// Whether `name` is the user.
fn is_user(name: &[u16]) -> bool {
    let mut user = [0; NAME];
    let mut size = NAME as u32;
    // SAFETY: a buffer of the size told, which comes back with the NUL.
    unsafe { GetUserNameW(user.as_mut_ptr(), &mut size) };
    same(name, &user[..(size as usize).saturating_sub(1)])
}

/// What is said of an account: nothing.
///
/// # Safety
/// `server` and `name` are null or strings with a NUL.
unsafe fn account(server: *const u16, name: *const u16) -> u32 {
    // SAFETY: the caller's strings.
    unsafe {
        match here(server) {
            Err(e) => e,
            Ok(()) if name.is_null() => NERR_BAD_USERNAME,
            Ok(()) if is_user(wide(name)) => ERROR_ACCESS_DENIED,
            Ok(()) => NERR_USER_NOT_FOUND,
        }
    }
}

/// # Safety
/// `server` and `name` are null or strings with a NUL.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NetUserGetInfo(server: *const u16, name: *const u16, _level: u32, _out: Any) -> u32 {
    // SAFETY: the caller's word.
    unsafe { account(server, name) }
}

/// # Safety
/// `server` and `name` are null or strings with a NUL.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NetUserGetLocalGroups(
    server: *const u16,
    name: *const u16,
    _level: u32,
    _flags: u32,
    _out: Any,
    _most: u32,
    _read: Any,
    _all: Any,
) -> u32 {
    // SAFETY: the caller's word.
    unsafe { account(server, name) }
}

opos_shelltext::refused! {
    ERROR_ACCESS_DENIED => u32;
    NetUserAdd(*const u16, u32, Any, Any);
    NetUserDel(*const u16, *const u16);
    NetUserEnum(*const u16, u32, u32, Any, u32, Any, Any, Any);
    NetUserSetInfo(*const u16, *const u16, u32, Any, Any);
    NetUserChangePassword(*const u16, *const u16, *const u16, *const u16);
    NetUserModalsGet(*const u16, u32, Any);
    NetUserModalsSet(*const u16, u32, Any, Any);
    NetGroupEnum(*const u16, u32, Any, u32, Any, Any, Any);
    NetLocalGroupAdd(*const u16, u32, Any, Any);
    NetLocalGroupEnum(*const u16, u32, Any, u32, Any, Any, Any);
}

opos_shelltext::refused! {
    NERR_GROUP_NOT_FOUND => u32;
    NetGroupGetInfo(*const u16, *const u16, u32, Any);
    NetLocalGroupGetInfo(*const u16, *const u16, u32, Any);
    NetLocalGroupGetMembers(*const u16, *const u16, u32, Any, u32, Any, Any, Any);
    NetLocalGroupDel(*const u16, *const u16);
    NetLocalGroupAddMembers(*const u16, *const u16, u32, Any, u32);
    NetLocalGroupDelMembers(*const u16, *const u16, u32, Any, u32);
}

/// # Safety
/// `server` and `name` are null or strings with a NUL.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NetShareGetInfo(server: *const u16, name: *const u16, level: u32, _out: Any) -> u32 {
    // SAFETY: the caller's strings.
    unsafe {
        match here(server) {
            Err(e) => e,
            Ok(()) if wide(name).is_empty() => ERROR_INVALID_PARAMETER,
            Ok(()) if !matches!(level, 0..=2 | 501..=503 | 1005) => ERROR_INVALID_LEVEL,
            Ok(()) => NERR_NET_NAME_NOT_FOUND,
        }
    }
}

/// The list of shares, which is empty.
///
/// # Safety
/// `server` is null or a string with a NUL, `out`, `read` and `all` take a
/// pointer and two numbers.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NetShareEnum(
    server: *const u16,
    level: u32,
    out: *mut Any,
    _most: u32,
    read: *mut u32,
    all: *mut u32,
    _next: Any,
) -> u32 {
    if !matches!(level, 0..=2 | 501..=503) {
        return ERROR_INVALID_LEVEL;
    }
    if out.is_null() || read.is_null() || all.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    // SAFETY: the caller's string and places.
    unsafe {
        if let Err(e) = here(server) {
            return e;
        }
        out.write(core::ptr::null());
        read.write(0);
        all.write(0);
    }
    NERR_SUCCESS
}
