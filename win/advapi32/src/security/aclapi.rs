//! Lists by trustee: EXPLICIT_ACCESS and TRUSTEE. These functions return
//! their error.

use super::accounts::sid_of;
use super::*;
use crate::text::{astr, wstr};
use alloc::vec::Vec;
use opos_rtl::security::accounts;
use opos_rtl::security::descriptor::{DACL_PRESENT, Descriptor};
use opos_rtl::security::entries::{Change, Mode, change};
use opos_rtl::security::{access, raw};

const ERROR_NOT_ENOUGH_MEMORY: u32 = 8;

/// TRUSTEE; `name` is a string or, by the form, a SID.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Trustee {
    multiple: usize,
    operation: u32,
    form: u32,
    kind: u32,
    name: *const u8,
}

/// TRUSTEE_FORM.
const IS_SID: u32 = 0;
const IS_NAME: u32 = 1;

/// EXPLICIT_ACCESS.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Entry {
    mask: u32,
    mode: u32,
    inheritance: u32,
    trustee: Trustee,
}

/// The strings of a W or an A function.
type Read = unsafe fn(*const u8) -> Vec<u16>;

unsafe fn wide(name: *const u8) -> Vec<u16> {
    // SAFETY: the caller's string.
    unsafe { wstr(name.cast()) }.to_vec()
}

unsafe fn ansi(name: *const u8) -> Vec<u16> {
    // SAFETY: the caller's string.
    unsafe { astr(name) }
}

impl Trustee {
    /// Whom it means. Objects of a directory have no trustees here.
    ///
    /// # Safety
    /// `name` is what the form says.
    unsafe fn sid(&self, read: Read) -> Result<Vec<u8>, u32> {
        // SAFETY: the caller's contract.
        unsafe {
            match self.form {
                IS_SID => sid_at(self.name).map(<[u8]>::to_vec).ok_or(ERROR_INVALID_SID),
                IS_NAME if !self.name.is_null() => {
                    let name = read(self.name);
                    let is_user = name.iter().copied().eq("CURRENT_USER".encode_utf16());
                    let sid = if is_user { Some(accounts::user()) } else { sid_of(&name) };
                    sid.ok_or(ERROR_NONE_MAPPED)
                }
                _ => Err(ERROR_INVALID_PARAMETER),
            }
        }
    }
}

/// The changes a program describes. Entries that record uses (for a SACL)
/// are refused: nothing is recorded.
///
/// # Safety
/// `entries` points at `count` structures, or `count` is 0.
unsafe fn changes(count: u32, entries: *const Entry, read: Read) -> Result<Vec<Change>, u32> {
    if count == 0 {
        return Ok(Vec::new());
    }
    if entries.is_null() {
        return Err(ERROR_INVALID_PARAMETER);
    }
    // SAFETY: the caller's contract.
    let entries = unsafe { core::slice::from_raw_parts(entries, count as usize) };
    let one = |e: &Entry| {
        let mode = match e.mode {
            1 => Mode::Grant,
            2 => Mode::Set,
            3 => Mode::Deny,
            4 => Mode::Revoke,
            5 | 6 => return Err(ERROR_NOT_SUPPORTED),
            _ => return Err(ERROR_INVALID_PARAMETER),
        };
        // SAFETY: the caller's trustee.
        Ok(Change { mode, mask: e.mask, inheritance: e.inheritance as u8, sid: unsafe { e.trustee.sid(read) }? })
    };
    entries.iter().map(one).collect()
}

/// # Safety
/// As for `SetEntriesInAclW`.
unsafe fn set_entries(count: u32, entries: *const Entry, old: *const u8, new: *mut *mut u8, read: Read) -> Result<(), u32> {
    if new.is_null() {
        return Err(ERROR_INVALID_PARAMETER);
    }
    // SAFETY: the caller's contract.
    unsafe {
        let changes = changes(count, entries, read)?;
        let list = acl_at(old);
        if list.is_none() && !old.is_null() {
            return Err(ERROR_INVALID_ACL);
        }
        *new = match list {
            None if changes.is_empty() => core::ptr::null_mut(),
            Some(old) if changes.is_empty() => given(old)?,
            _ => given(&change(list, &changes).ok_or(ERROR_INVALID_PARAMETER)?)?,
        };
    }
    Ok(())
}

/// A copy for the program.
fn given(bytes: &[u8]) -> Result<*mut u8, u32> {
    let copy = local(bytes);
    if copy.is_null() { Err(ERROR_NOT_ENOUGH_MEMORY) } else { Ok(copy) }
}

/// # Safety
/// `entries` points at `count` structures, `old` is null or an ACL, `new`
/// is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetEntriesInAclW(count: u32, entries: *const Entry, old: *const u8, new: *mut *mut u8) -> u32 {
    // SAFETY: the caller's contract.
    unsafe { set_entries(count, entries, old, new, wide) }.err().unwrap_or(0)
}

/// # Safety
/// As for `SetEntriesInAclW`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetEntriesInAclA(count: u32, entries: *const Entry, old: *const u8, new: *mut *mut u8) -> u32 {
    // SAFETY: the caller's contract.
    unsafe { set_entries(count, entries, old, new, ansi) }.err().unwrap_or(0)
}

/// # Safety
/// As for `GetEffectiveRightsFromAclW`.
unsafe fn effective(acl: *const u8, trustee: *const Trustee, mask: *mut u32, read: Read) -> Result<(), u32> {
    if trustee.is_null() || mask.is_null() {
        return Err(ERROR_INVALID_PARAMETER);
    }
    // SAFETY: the caller's contract.
    unsafe {
        let who = (*trustee).sid(read)?;
        let list = acl_at(acl);
        if list.is_none() && !acl.is_null() {
            return Err(ERROR_INVALID_ACL);
        }
        let is_user = who == accounts::user();
        let world = opos_rtl::security::sid::new(1, &[0]);
        *mask = access::effective(list, |s| s == who || s == world || is_user && accounts::is_member(s)).ok_or(ERROR_INVALID_ACL)?;
    }
    Ok(())
}

/// What a list grants someone, with the groups the user is in (of others
/// no groups but Everyone are known).
///
/// # Safety
/// `acl` is null or an ACL, `trustee` points at one, `mask` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetEffectiveRightsFromAclW(acl: *const u8, trustee: *const Trustee, mask: *mut u32) -> u32 {
    // SAFETY: the caller's contract.
    unsafe { effective(acl, trustee, mask, wide) }.err().unwrap_or(0)
}

/// # Safety
/// As for `GetEffectiveRightsFromAclW`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetEffectiveRightsFromAclA(acl: *const u8, trustee: *const Trustee, mask: *mut u32) -> u32 {
    // SAFETY: the caller's contract.
    unsafe { effective(acl, trustee, mask, ansi) }.err().unwrap_or(0)
}

// -------------------------------------------------------------- building ----

/// # Safety
/// `out` is writable.
unsafe fn build_trustee(out: *mut Trustee, form: u32, name: *const u8) {
    // SAFETY: the caller's structure.
    unsafe { out.write(Trustee { multiple: 0, operation: 0, form, kind: 0, name }) };
}

/// # Safety
/// `out` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BuildTrusteeWithSidW(out: *mut Trustee, sid: *const u8) {
    // SAFETY: the caller's contract.
    unsafe { build_trustee(out, IS_SID, sid) };
}

/// # Safety
/// `out` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BuildTrusteeWithSidA(out: *mut Trustee, sid: *const u8) {
    // SAFETY: the caller's contract.
    unsafe { build_trustee(out, IS_SID, sid) };
}

/// # Safety
/// `out` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BuildTrusteeWithNameW(out: *mut Trustee, name: *const u16) {
    // SAFETY: the caller's contract.
    unsafe { build_trustee(out, IS_NAME, name.cast()) };
}

/// # Safety
/// `out` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BuildTrusteeWithNameA(out: *mut Trustee, name: *const u8) {
    // SAFETY: the caller's contract.
    unsafe { build_trustee(out, IS_NAME, name) };
}

/// # Safety
/// `out` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BuildExplicitAccessWithNameW(out: *mut Entry, name: *const u16, mask: u32, mode: u32, inheritance: u32) {
    let trustee = Trustee { multiple: 0, operation: 0, form: IS_NAME, kind: 0, name: name.cast() };
    // SAFETY: the caller's structure.
    unsafe { out.write(Entry { mask, mode, inheritance, trustee }) };
}

/// # Safety
/// As for `BuildExplicitAccessWithNameW`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BuildExplicitAccessWithNameA(out: *mut Entry, name: *const u8, mask: u32, mode: u32, inheritance: u32) {
    // SAFETY: the caller's contract; only the pointer is kept.
    unsafe { BuildExplicitAccessWithNameW(out, name.cast(), mask, mode, inheritance) };
}

/// A self-relative descriptor from an old one and changes to it.
///
/// # Safety
/// The trustees and `old` are null or valid, the entries are as many as
/// said, `size` and `new` are writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BuildSecurityDescriptorW(
    owner: *const Trustee,
    group: *const Trustee,
    count: u32,
    entries: *const Entry,
    audits: u32,
    _audit_entries: *const Entry,
    old: *const u8,
    size: *mut u32,
    new: *mut *mut u8,
) -> u32 {
    if size.is_null() || new.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    if audits != 0 {
        return ERROR_NOT_SUPPORTED;
    }
    let build = || {
        // SAFETY: the caller's contract.
        unsafe {
            let mut d = if old.is_null() { Descriptor::default() } else { raw::read(old).ok_or(ERROR_INVALID_SECURITY_DESCR)? };
            if !owner.is_null() {
                d.owner = Some((*owner).sid(wide)?);
            }
            if !group.is_null() {
                d.group = Some((*group).sid(wide)?);
            }
            let changes = changes(count, entries, wide)?;
            if !changes.is_empty() {
                d.dacl = Some(change(d.dacl.as_deref(), &changes).ok_or(ERROR_INVALID_PARAMETER)?);
                d.control |= DACL_PRESENT;
            }
            let bytes = d.to_bytes();
            *new = given(&bytes)?;
            *size = bytes.len() as u32;
            Ok(())
        }
    };
    build().err().unwrap_or(0)
}
