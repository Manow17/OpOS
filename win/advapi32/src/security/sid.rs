//! SIDs in the programs' memory.
//!
//! Measured on Windows: `EqualSid`, `GetLengthSid` and the other questions
//! that have no way to fail leave 0 as the last error.

use super::*;
use crate::fail;
use crate::text::{astr, wstr};
use alloc::string::String;
use alloc::vec::Vec;
use opos_rtl::security::{accounts, sddl};

const ERROR_NOT_ENOUGH_MEMORY: u32 = 8;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsValidSid(sid: *const u8) -> i32 {
    // SAFETY: the caller's pointer.
    if unsafe { sid_at(sid) }.is_some() { 1 } else { fail(ERROR_INVALID_SID) }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetSidLengthRequired(subs: u8) -> u32 {
    sids::length(subs.into()) as u32
}

/// # Safety
/// `sid` points at a SID.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetLengthSid(sid: *const u8) -> u32 {
    fail(0);
    // SAFETY: the caller's SID.
    sids::length(unsafe { sid.add(1).read() }.into()) as u32
}

/// # Safety
/// `sid` points at a SID.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSidSubAuthorityCount(sid: *const u8) -> *const u8 {
    fail(0);
    // SAFETY: a field of the caller's SID.
    unsafe { sid.add(1) }
}

/// # Safety
/// `sid` points at a SID.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSidIdentifierAuthority(sid: *const u8) -> *const u8 {
    fail(0);
    // SAFETY: a field of the caller's SID.
    unsafe { sid.add(2) }
}

/// # Safety
/// `sid` points at a SID with that sub-authority.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSidSubAuthority(sid: *const u8, index: u32) -> *const u32 {
    fail(0);
    // SAFETY: a field of the caller's SID.
    unsafe { sid.add(sids::length(index as usize)).cast() }
}

/// The sub-authorities stay what they are; the program sets them.
///
/// # Safety
/// `sid` has room for a SID with `subs` sub-authorities, `authority` points
/// at 6 bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitializeSid(sid: *mut u8, authority: *const [u8; 6], subs: u8) -> i32 {
    if usize::from(subs) > sids::MAX_SUBS {
        return fail(ERROR_INVALID_PARAMETER);
    }
    // SAFETY: the caller's memory.
    unsafe {
        sid.write(1);
        sid.add(1).write(subs);
        sid.add(2).cast::<[u8; 6]>().write(*authority);
    }
    1
}

/// # Safety
/// `authority` points at 6 bytes, `out` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn AllocateAndInitializeSid(
    authority: *const [u8; 6],
    count: u8,
    a: u32,
    b: u32,
    c: u32,
    d: u32,
    e: u32,
    f: u32,
    g: u32,
    h: u32,
    out: *mut *mut u8,
) -> i32 {
    let all = [a, b, c, d, e, f, g, h];
    let Some(subs) = all.get(..count.into()) else { return fail(ERROR_INVALID_SID) };
    // SAFETY: the caller's authority and variable.
    unsafe {
        let number = (*authority).iter().fold(0, |v, &b| v << 8 | u64::from(b));
        give(&sids::new(number, subs), out)
    }
}

/// Hands a copy of a SID to the program.
///
/// # Safety
/// `out` is writable.
unsafe fn give(sid: &[u8], out: *mut *mut u8) -> i32 {
    let copy = local(sid);
    if copy.is_null() {
        return fail(ERROR_NOT_ENOUGH_MEMORY);
    }
    // SAFETY: the caller's variable.
    unsafe { *out = copy };
    1
}

/// # Safety
/// `sid` is null or from `AllocateAndInitializeSid`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn FreeSid(sid: *mut u8) -> usize {
    // SAFETY: memory of `local`.
    unsafe { crate::nt::LocalFree(sid) };
    0
}

/// # Safety
/// `from` points at a SID, `to` has `size` writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CopySid(size: u32, to: *mut u8, from: *const u8) -> i32 {
    // SAFETY: the caller's memory; the room is checked.
    unsafe {
        let length = sids::length(from.add(1).read().into());
        if length > size as usize {
            return fail(ERROR_INSUFFICIENT_BUFFER);
        }
        from.copy_to(to, length);
    }
    1
}

/// # Safety
/// Both point at SIDs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EqualSid(a: *const u8, b: *const u8) -> i32 {
    fail(0);
    // SAFETY: the caller's SIDs.
    unsafe { sid_at(a).is_some_and(|a| Some(a) == sid_at(b)).into() }
}

/// Whether two SIDs differ in the last sub-authority at most.
///
/// # Safety
/// Both point at SIDs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EqualPrefixSid(a: *const u8, b: *const u8) -> i32 {
    fail(0);
    // SAFETY: the caller's SIDs.
    let (Some(a), Some(b)) = (unsafe { sid_at(a) }, unsafe { sid_at(b) }) else { return 0 };
    let prefix = |sid: &[u8]| sid.len().saturating_sub(4).max(sids::length(0));
    (a.len() == b.len() && a[..prefix(a)] == b[..prefix(b)]).into()
}

/// # Safety
/// `domain` is null or points at a SID, `sid` has room for `*size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateWellKnownSid(kind: u32, domain: *const u8, sid: *mut u8, size: *mut u32) -> i32 {
    // SAFETY: the caller's SID, variable and buffer.
    unsafe {
        let Some(known) = sids::well_known(kind, sid_at(domain)) else { return fail(ERROR_INVALID_PARAMETER) };
        let room = core::mem::replace(&mut *size, known.len() as u32);
        if sid.is_null() || (room as usize) < known.len() {
            return fail(ERROR_INSUFFICIENT_BUFFER);
        }
        sid.copy_from_nonoverlapping(known.as_ptr(), known.len());
    }
    1
}

/// # Safety
/// `sid` points at a SID.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsWellKnownSid(sid: *const u8, kind: u32) -> i32 {
    fail(0);
    // SAFETY: the caller's SID.
    unsafe { sid_at(sid).is_some_and(|sid| sids::well_known(kind, None).as_deref() == Some(sid)).into() }
}

// ----------------------------------------------------------------- text ----

/// Hands the text of a SID to the program.
///
/// # Safety
/// `sid` is null or points at a SID, `out` is null or writable.
unsafe fn to_text<T: Copy>(sid: *const u8, out: *mut *mut T, convert: fn(&str) -> Vec<T>) -> i32 {
    if sid.is_null() || out.is_null() {
        return fail(ERROR_INVALID_PARAMETER);
    }
    // SAFETY: the caller's SID and variable.
    unsafe {
        let Some(sid) = sid_at(sid) else { return fail(ERROR_INVALID_SID) };
        *out = local(&convert(&sids::format(sid)));
        if (*out).is_null() { fail(ERROR_NOT_ENOUGH_MEMORY) } else { 1 }
    }
}

/// # Safety
/// `sid` is null or points at a SID, `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ConvertSidToStringSidW(sid: *const u8, out: *mut *mut u16) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { to_text(sid, out, |text| text.encode_utf16().chain([0]).collect()) }
}

/// # Safety
/// `sid` is null or points at a SID, `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ConvertSidToStringSidA(sid: *const u8, out: *mut *mut u8) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { to_text(sid, out, |text| text.bytes().chain([0]).collect()) }
}

/// Hands the SID of a text to the program.
///
/// # Safety
/// `out` is null or writable.
unsafe fn from_text(text: &[u16], out: *mut *mut u8) -> i32 {
    if out.is_null() {
        return fail(ERROR_INVALID_PARAMETER);
    }
    let Some(sid) = sddl::parse_sid(&String::from_utf16_lossy(text), &accounts::machine()) else { return fail(ERROR_INVALID_SID) };
    fail(0);
    // SAFETY: the caller's variable.
    unsafe { give(&sid, out) }
}

/// # Safety
/// `text` is null or NUL-terminated, `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ConvertStringSidToSidW(text: *const u16, out: *mut *mut u8) -> i32 {
    if text.is_null() {
        return fail(ERROR_INVALID_PARAMETER);
    }
    // SAFETY: the caller's contract.
    unsafe { from_text(wstr(text), out) }
}

/// # Safety
/// `text` is null or NUL-terminated, `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ConvertStringSidToSidA(text: *const u8, out: *mut *mut u8) -> i32 {
    if text.is_null() {
        return fail(ERROR_INVALID_PARAMETER);
    }
    // SAFETY: the caller's contract.
    unsafe { from_text(&astr(text), out) }
}
