//! `AccessCheck` and the helpers for access masks. The one who asks is
//! always the user: every token is the user's.

use super::*;
use crate::fail;
use crate::token::{self, Kind};
use opos_rtl::security::access::{GENERIC, Mapping, check, map};
use opos_rtl::security::{accounts, raw};

const ERROR_ACCESS_DENIED: u32 = 5;
const ERROR_NO_IMPERSONATION_TOKEN: u32 = 1309;
const ERROR_GENERIC_NOT_MAPPED: u32 = 1360;

/// The size of a PRIVILEGE_SET with one privilege.
const PRIVILEGE_SET: u32 = 20;

/// # Safety
/// Both are readable, the mask is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MapGenericMask(mask: *mut u32, mapping: *const Mapping) {
    // SAFETY: the caller's contract.
    unsafe { *mask = map(*mask, &*mapping) };
}

#[unsafe(no_mangle)]
pub extern "system" fn AreAllAccessesGranted(granted: u32, desired: u32) -> i32 {
    (desired & !granted == 0).into()
}

#[unsafe(no_mangle)]
pub extern "system" fn AreAnyAccessesGranted(granted: u32, desired: u32) -> i32 {
    (desired & granted != 0).into()
}

/// The privileges used are always none.
///
/// # Safety
/// `sd` is null or points at a descriptor; the others are readable or
/// writable, the privileges for as many bytes as their size says.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn AccessCheck(
    sd: *const u8,
    token: usize,
    desired: u32,
    mapping: *const Mapping,
    privileges: *mut u32,
    size: *mut u32,
    granted: *mut u32,
    status: *mut i32,
) -> i32 {
    match token::with(token, |t| t.kind()) {
        Ok(Kind::Impersonation) => {}
        Ok(Kind::Primary) => return fail(ERROR_NO_IMPERSONATION_TOKEN),
        Err(error) => return fail(error),
    }
    if GENERIC.iter().any(|g| desired & g != 0) {
        return fail(ERROR_GENERIC_NOT_MAPPED);
    }
    // SAFETY: the caller's contract.
    unsafe {
        let Some(d) = raw::read(sd) else { return fail(if raw::has_broken_dacl(sd) { ERROR_INVALID_ACL } else { ERROR_INVALID_SECURITY_DESCR }) };
        let (Some(owner), Some(_)) = (&d.owner, &d.group) else { return fail(ERROR_INVALID_SECURITY_DESCR) };
        if *size < PRIVILEGE_SET {
            *size = PRIVILEGE_SET;
            return fail(ERROR_INSUFFICIENT_BUFFER);
        }
        privileges.write_bytes(0, (PRIVILEGE_SET / 4) as usize);
        let rights = check(d.dacl.as_deref(), accounts::is_member(owner), desired, (*mapping)[3], accounts::is_member);
        *granted = rights.unwrap_or(0);
        *status = rights.is_some().into();
        if rights.is_none() {
            fail(ERROR_ACCESS_DENIED);
        }
    }
    1
}
