//! Counters: whether a name is well formed, `\object(instance)\counter` with
//! or without a computer in front. None of the well formed ones exists.

use crate::query::find;
use crate::{Any, PDH_CSTATUS_BAD_COUNTERNAME, PDH_CSTATUS_NO_OBJECT, PDH_INVALID_ARGUMENT, PDH_INVALID_HANDLE};
use opos_shelltext::Unit;

const BACKSLASH: u16 = b'\\' as u16;
const CLOSING: u16 = b')' as u16;

/// Measured: there must be an object and a counter, even if empty, and
/// nothing between an instance's bracket and the counter.
fn well_formed(path: &[u16]) -> bool {
    let Some(rest) = path.strip_prefix(&[BACKSLASH]) else { return false };
    let object = match rest.strip_prefix(&[BACKSLASH]) {
        Some(computer) => computer.iter().position(|&c| c == BACKSLASH).map(|i| &computer[i + 1..]),
        None => Some(rest),
    };
    let Some(object) = object else { return false };
    let Some(end) = object.iter().position(|&c| c == BACKSLASH) else { return false };
    let object = &object[..end];
    object.iter().position(|&c| c == CLOSING).is_none_or(|i| i + 1 == object.len())
}

opos_shelltext::both! {
    PdhAddCounterA PdhAddCounterW = add(query: usize, path: *const C, user: usize, counter: *mut usize) -> i32;
    PdhAddEnglishCounterA PdhAddEnglishCounterW = add(query: usize, path: *const C, user: usize, counter: *mut usize) -> i32;
    PdhGetFormattedCounterArrayA PdhGetFormattedCounterArrayW =
        array(counter: usize, format: u32, size: *mut u32, count: *mut u32, items: *mut C) -> i32;
}

/// # Safety
/// `path` is null or a string with a NUL.
unsafe fn add<C: Unit>(query: usize, path: *const C, _user: usize, counter: *mut usize) -> i32 {
    // SAFETY: the caller's string.
    let path = unsafe { C::read(path) };
    if path.is_empty() || counter.is_null() {
        return PDH_INVALID_ARGUMENT;
    }
    match find(query) {
        Err(e) => e,
        Ok(_) if well_formed(&path) => PDH_CSTATUS_NO_OBJECT,
        Ok(_) => PDH_CSTATUS_BAD_COUNTERNAME,
    }
}

opos_shelltext::refused! {
    PDH_INVALID_HANDLE => i32;
    PdhRemoveCounter(usize);
}

/// Nobody has a counter; what else is wrong comes first.
fn no_counter(format: u32, missing: bool) -> i32 {
    /// PDH_FMT_LONG, PDH_FMT_DOUBLE, PDH_FMT_LARGE.
    const FORMATS: u32 = 0x700;
    if missing || format & FORMATS == 0 { PDH_INVALID_ARGUMENT } else { PDH_INVALID_HANDLE }
}

#[unsafe(no_mangle)]
pub extern "system" fn PdhGetFormattedCounterValue(_counter: usize, format: u32, _kind: Any, value: Any) -> i32 {
    no_counter(format, value.is_null())
}

unsafe fn array<C>(_counter: usize, format: u32, size: *mut u32, count: *mut u32, _items: *mut C) -> i32 {
    no_counter(format, size.is_null() || count.is_null())
}
