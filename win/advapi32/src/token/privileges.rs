//! Privileges: a token has some, and they are used only while they are on.
//! OpOS asks for none; what they allow, everyone may do.

use super::*;
use crate::text::{astr, w2a, wstr};
use crate::{fail, server_is_here};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

const ERROR_NOT_ALL_ASSIGNED: u32 = 1300;
const ERROR_NO_SUCH_PRIVILEGE: u32 = 1313;
const RPC_S_SERVER_UNAVAILABLE: u32 = 1722;

/// Attributes.
const SE_PRIVILEGE_ENABLED: u32 = 2;
const SE_PRIVILEGE_REMOVED: u32 = 4;
const SE_PRIVILEGE_USED_FOR_ACCESS: u32 = 0x8000_0000;

/// LUID_AND_ATTRIBUTES.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Privilege {
    luid: Luid,
    attributes: u32,
}

impl Privilege {
    /// The privilege's bit in a set; 0 if there is none of that number.
    fn bit(&self) -> privilege::Set {
        let known = self.luid.high == 0 && privilege::name(self.luid.low).is_some();
        if known { 1 << self.luid.low } else { 0 }
    }
}

/// The list after a TOKEN_PRIVILEGES' count.
///
/// # Safety
/// `list` points at a count and as many privileges.
unsafe fn read(list: *const u32) -> Vec<Privilege> {
    // SAFETY: the caller's contract.
    unsafe { core::slice::from_raw_parts(list.add(1).cast::<Privilege>(), list.read() as usize) }.to_vec()
}

// ---------------------------------------------------------------- names ----

/// # Safety
/// `luid` is writable.
unsafe fn lookup(system: &[u16], name: &[u16], luid: *mut Luid) -> i32 {
    if !server_is_here(system) {
        return fail(RPC_S_SERVER_UNAVAILABLE);
    }
    let Some(number) = privilege::number(&String::from_utf16_lossy(name)) else { return fail(ERROR_NO_SUCH_PRIVILEGE) };
    // SAFETY: the caller's variable.
    unsafe { *luid = Luid { low: number, high: 0 } };
    fail(0);
    1
}

/// # Safety
/// The names are null or NUL-terminated, `luid` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LookupPrivilegeValueW(system: *const u16, name: *const u16, luid: *mut Luid) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { lookup(wstr(system), wstr(name), luid) }
}

/// # Safety
/// The names are null or NUL-terminated, `luid` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LookupPrivilegeValueA(system: *const u8, name: *const u8, luid: *mut Luid) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { lookup(&astr(system), &astr(name), luid) }
}

/// # Safety
/// `luid` is readable, `out` is null or has `*size` characters.
unsafe fn name_of<T: Copy>(system: &[u16], luid: *const Luid, out: *mut T, size: *mut u32, convert: fn(&str) -> Vec<T>) -> i32 {
    if !server_is_here(system) {
        return fail(RPC_S_SERVER_UNAVAILABLE);
    }
    // SAFETY: the caller's contract.
    unsafe {
        let name = if (*luid).high == 0 { privilege::name((*luid).low) } else { None };
        let Some(name) = name else { return fail(ERROR_NO_SUCH_PRIVILEGE) };
        let name = convert(&format!("Se{name}Privilege\0"));
        if out.is_null() || (*size as usize) < name.len() {
            *size = name.len() as u32;
            return fail(ERROR_INSUFFICIENT_BUFFER);
        }
        out.copy_from_nonoverlapping(name.as_ptr(), name.len());
        *size = name.len() as u32 - 1;
    }
    fail(0);
    1
}

/// # Safety
/// `luid` is readable, `out` is null or has `*size` characters.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LookupPrivilegeNameW(system: *const u16, luid: *const Luid, out: *mut u16, size: *mut u32) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { name_of(wstr(system), luid, out, size, |name| name.encode_utf16().collect()) }
}

/// # Safety
/// `luid` is readable, `out` is null or has `*size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LookupPrivilegeNameA(system: *const u8, luid: *const Luid, out: *mut u8, size: *mut u32) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { name_of(&astr(system), luid, out, size, |name| w2a(&name.encode_utf16().collect::<Vec<u16>>())) }
}

// ----------------------------------------------------------- on and off ----

/// Turns privileges on or off, or takes them away. What the token does not
/// have is left out and told by the last error, the result stays TRUE; the
/// previous state lists only what changed.
///
/// # Safety
/// `new` is null or a TOKEN_PRIVILEGES, `old` is null or has `size` bytes,
/// `needed` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn AdjustTokenPrivileges(token: usize, all_off: i32, new: *const u32, size: u32, old: *mut u32, needed: *mut u32) -> i32 {
    if new.is_null() && all_off == 0 {
        return fail(ERROR_INVALID_PARAMETER);
    }
    if !old.is_null() && needed.is_null() {
        return fail(ERROR_NOACCESS);
    }
    let adjusted = with(token, |token| {
        let held = token.held.load(Ordering::Acquire);
        let changes: Vec<Privilege> = if all_off != 0 {
            privilege::numbers(held).map(|low| Privilege { luid: Luid { low, high: 0 }, attributes: 0 }).collect()
        } else {
            // SAFETY: the caller's list.
            unsafe { read(new) }
        };
        if !old.is_null() {
            let most = 4 + size_of::<Privilege>() * changes.len();
            // SAFETY: the caller's variable.
            unsafe { *needed = most as u32 };
            if (size as usize) < most {
                return Err(ERROR_INSUFFICIENT_BUFFER);
            }
        }
        let mut before = Vec::new();
        for change in changes.iter().filter(|c| c.bit() & held != 0) {
            let bit = change.bit();
            let was = token.enabled.load(Ordering::Acquire) & bit != 0;
            let on = change.attributes & SE_PRIVILEGE_ENABLED != 0;
            if change.attributes & SE_PRIVILEGE_REMOVED != 0 {
                token.held.fetch_and(!bit, Ordering::AcqRel);
                token.enabled.fetch_and(!bit, Ordering::AcqRel);
            } else if on {
                token.enabled.fetch_or(bit, Ordering::AcqRel);
            } else {
                token.enabled.fetch_and(!bit, Ordering::AcqRel);
            }
            if was != on {
                before.push(Privilege { luid: change.luid, attributes: if was { SE_PRIVILEGE_ENABLED } else { 0 } });
            }
        }
        token.changes.fetch_add(1, Ordering::AcqRel);
        if !old.is_null() {
            // SAFETY: the caller's buffer, whose size was checked for more.
            unsafe {
                *old = before.len() as u32;
                old.add(1).cast::<Privilege>().copy_from_nonoverlapping(before.as_ptr(), before.len());
            }
        }
        Ok(changes.iter().all(|c| c.bit() & held != 0))
    });
    match adjusted.and_then(|a| a) {
        Ok(all) => {
            fail(if all { 0 } else { ERROR_NOT_ALL_ASSIGNED });
            1
        }
        Err(error) => fail(error),
    }
}

/// Whether the privileges of a PRIVILEGE_SET are on: all, or one of them.
///
/// # Safety
/// `set` is a PRIVILEGE_SET, `result` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PrivilegeCheck(token: usize, set: *mut u32, result: *mut i32) -> i32 {
    const PRIVILEGE_SET_ALL_NECESSARY: u32 = 1;
    let enabled = match with(token, |t| t.enabled.load(Ordering::Acquire)) {
        Ok(enabled) => enabled,
        Err(error) => return fail(error),
    };
    // SAFETY: the caller's contract: a count, flags and the privileges.
    unsafe {
        let all = set.add(1).read() & PRIVILEGE_SET_ALL_NECESSARY != 0;
        let list = core::slice::from_raw_parts_mut(set.add(2).cast::<Privilege>(), set.read() as usize);
        let mut on = 0;
        for privilege in list.iter_mut().filter(|p| p.bit() & enabled != 0) {
            privilege.attributes |= SE_PRIVILEGE_USED_FOR_ACCESS;
            on += 1;
        }
        *result = (if all { on == list.len() } else { on > 0 }).into();
    }
    1
}
