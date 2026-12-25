//! Property keys: a GUID and a number, as text `{GUID} number`.
//!
//! Measured: between the two any spaces, one comma or minus and more spaces
//! may stand; the number ends at the first character that is no digit, and
//! is 0 without one; it runs over at 2^32. A text that is no key gives a key
//! of zeros. A buffer too small stays as it
//! is.

use crate::sys::*;
use crate::text::braces;
use alloc::format;
use core::ffi::c_void;
use opos_com::{CO_E_NOTINITIALIZED, E_INVALIDARG, E_POINTER, Guid, S_OK};
use opos_shelltext::{put, utf16, wide, zero_ended};

/// PROPERTYKEY.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Key {
    group: Guid,
    id: u32,
}

/// Units of a GUID with its braces.
const BRACES: usize = 38;

/// # Safety
/// `key` is null or a key, `to` is null or takes `room` units.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PSStringFromPropertyKey(key: *const Key, to: *mut u16, room: u32) -> i32 {
    if to.is_null() {
        return E_POINTER;
    }
    if key.is_null() {
        return E_INSUFFICIENT_BUFFER;
    }
    // SAFETY: the caller's key; a buffer that is large enough.
    unsafe {
        let key = key.read_unaligned();
        let mut text = braces(&key.group);
        text.extend(utf16(&format!(" {}", key.id)));
        if text.len() >= room as usize {
            return E_INSUFFICIENT_BUFFER;
        }
        put(to, &text);
    }
    S_OK
}

/// The number after a GUID.
fn number(mut rest: &[u16]) -> Option<u32> {
    let is = |c: &u16, of: &[u8]| of.iter().any(|&b| *c == u16::from(b));
    let past_spaces = |t: &[u16]| t.iter().take_while(|c| is(c, b" ")).count();
    rest = &rest[past_spaces(rest)..];
    if rest.first().is_some_and(|c| is(c, b",-")) {
        rest = &rest[1..];
        rest = &rest[past_spaces(rest)..];
    }
    if rest.is_empty() {
        return None;
    }
    let digits = rest.iter().map_while(|&c| char::from_u32(c.into())?.to_digit(10));
    Some(digits.fold(0u32, |n, d| n.wrapping_mul(10).wrapping_add(d)))
}

/// # Safety
/// `text` is null or a string with a NUL, `key` is null or takes a key.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PSPropertyKeyFromString(text: *const u16, key: *mut Key) -> i32 {
    if text.is_null() || key.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller's string.
    let text = unsafe { wide(text) };
    let mut id = Guid { a: 0, b: 0, c: 0, d: [0; 8] };
    // SAFETY: a string with its NUL, a place for the GUID; the caller's place.
    unsafe {
        key.write_unaligned(Key { group: id, id: 0 });
        let Some((group, rest)) = text.split_at_checked(BRACES) else { return E_INVALIDARG };
        if IIDFromString(zero_ended(group).as_ptr(), &mut id) < 0 {
            return E_INVALIDARG;
        }
        let number = number(rest);
        key.write_unaligned(Key { group: id, id: number.unwrap_or(0) });
        if number.is_some() { S_OK } else { E_INVALIDARG }
    }
}

/// What asking for a property by its name comes to: COM must run in the
/// thread, and then there is none of that name.
pub fn no_name() -> i32 {
    let (mut kind, mut qualifier) = (0, 0);
    // SAFETY: places for both answers.
    match unsafe { CoGetApartmentType(&mut kind, &mut qualifier) } {
        CO_E_NOTINITIALIZED => CO_E_NOTINITIALIZED,
        _ => TYPE_E_ELEMENTNOTFOUND,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn PSGetPropertyKeyFromName(_name: *const u16, _key: *mut Key) -> i32 {
    no_name()
}

/// # Safety
/// `out` is null or takes a pointer.
unsafe fn no_description(out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller's place.
    unsafe { out.write(core::ptr::null_mut()) };
    no_name()
}

/// # Safety
/// `out` is null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PSGetPropertyDescriptionByName(_name: *const u16, _iid: *const Guid, out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    unsafe { no_description(out) }
}

/// # Safety
/// `out` is null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PSGetPropertyDescriptionListFromString(_list: *const u16, _iid: *const Guid, out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    unsafe { no_description(out) }
}
