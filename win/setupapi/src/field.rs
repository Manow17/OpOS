//! The fields of an INF file's line: 0 is its key, the values count from 1.

use crate::inf::{Place, at, find};
use crate::parse::Line;
use crate::sys::{ERROR_INVALID_DATA, ERROR_INVALID_PARAMETER, give, or, status};
use alloc::vec::Vec;
use opos_shelltext::Unit;

/// # Safety
/// `place` is null or readable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupGetFieldCount(place: *const Place) -> u32 {
    // SAFETY: the caller's word.
    or(unsafe { at(place, |line| Ok(line.values().len() as u32)) }, 0)
}

/// A copy of what a place's line has, so that no lock is held while the
/// caller's memory is written.
///
/// # Safety
/// `place` is null or readable.
unsafe fn read(place: *const Place, f: impl FnOnce(&Line) -> Option<Vec<u16>>) -> Result<Vec<u16>, u32> {
    // SAFETY: the caller's word.
    unsafe { at(place, |line| f(line).ok_or(ERROR_INVALID_PARAMETER)) }
}

fn one(index: u32) -> impl FnOnce(&Line) -> Option<Vec<u16>> {
    move |line| line.field(index as usize).map(<[u16]>::to_vec)
}

/// # Safety
/// `place` is null or readable; `to` is null or has `room` bytes; `needed`
/// is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupGetStringFieldA(place: *const Place, index: u32, to: *mut u8, room: u32, needed: *mut u32) -> i32 {
    // SAFETY: the caller's word.
    status(unsafe { read(place, one(index)).and_then(|text| give(&text, to, room, needed)) })
}

/// # Safety
/// As [`SetupGetStringFieldA`], in units.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupGetStringFieldW(place: *const Place, index: u32, to: *mut u16, room: u32, needed: *mut u32) -> i32 {
    // SAFETY: the caller's word.
    status(unsafe { read(place, one(index)).and_then(|text| give(&text, to, room, needed)) })
}

/// A number, decimal with a sign or behind `0x`; nothing is 0.
fn number(text: &[u16]) -> Option<i32> {
    let text = alloc::string::String::from_utf16(text).ok()?;
    let digits = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X"));
    match digits {
        Some(digits) => u32::from_str_radix(digits, 16).ok().map(u32::cast_signed),
        None if text.is_empty() => Some(0),
        None => text.parse().ok(),
    }
}

/// # Safety
/// `place` is null or readable; `to` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupGetIntField(place: *const Place, index: u32, to: *mut i32) -> i32 {
    // SAFETY: the caller's word.
    let text = unsafe { read(place, one(index)) };
    status(text.and_then(|text| {
        let value = number(&text).ok_or(ERROR_INVALID_DATA)?;
        if to.is_null() {
            return Err(ERROR_INVALID_PARAMETER);
        }
        // SAFETY: the caller's word.
        unsafe { to.write(value) };
        Ok(())
    }))
}

/// The values from one on, each with a NUL; [`give`] adds the last. An empty
/// one would end the list, so it does.
fn several(index: u32) -> impl FnOnce(&Line) -> Option<Vec<u16>> {
    move |line| {
        let values = line.values().get((index as usize).checked_sub(1)?..)?;
        let values = values.iter().take_while(|value| !value.is_empty());
        Some(values.flat_map(|value| value.iter().copied().chain([0])).collect())
    }
}

/// # Safety
/// As [`SetupGetStringFieldA`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupGetMultiSzFieldA(place: *const Place, index: u32, to: *mut u8, room: u32, needed: *mut u32) -> i32 {
    // SAFETY: the caller's word.
    status(unsafe { read(place, several(index)).and_then(|text| give(&text, to, room, needed)) })
}

/// # Safety
/// As [`SetupGetStringFieldW`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupGetMultiSzFieldW(place: *const Place, index: u32, to: *mut u16, room: u32, needed: *mut u32) -> i32 {
    // SAFETY: the caller's word.
    status(unsafe { read(place, several(index)).and_then(|text| give(&text, to, room, needed)) })
}

/// All values of a line, commas between them: a place's, or else the first
/// with the key in the section.
///
/// # Safety
/// `place` is null or readable; the strings are null or NUL-terminated; the
/// rest as [`give`] wants it.
unsafe fn whole<T: Unit>(
    place: *const Place,
    (inf, section, key): (usize, *const T, *const T),
    (to, room, needed): (*mut T, u32, *mut u32),
) -> i32 {
    let all = |line: &Line| Some(line.values().join(&u16::from(b',')));
    // SAFETY: the caller's word.
    let text = unsafe {
        if place.is_null() { find(inf, section, key, 0).and_then(|found| read(&found, all)) } else { read(place, all) }
    };
    // SAFETY: the caller's word.
    status(text.and_then(|text| unsafe { give(&text, to, room, needed) }))
}

/// # Safety
/// `place` is null or readable; the strings are null or NUL-terminated; `to`
/// is null or has `room` bytes; `needed` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupGetLineTextA(
    place: *const Place,
    inf: usize,
    section: *const u8,
    key: *const u8,
    to: *mut u8,
    room: u32,
    needed: *mut u32,
) -> i32 {
    // SAFETY: the caller's word.
    unsafe { whole(place, (inf, section, key), (to, room, needed)) }
}

/// # Safety
/// As [`SetupGetLineTextA`], in units.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupGetLineTextW(
    place: *const Place,
    inf: usize,
    section: *const u16,
    key: *const u16,
    to: *mut u16,
    room: u32,
    needed: *mut u32,
) -> i32 {
    // SAFETY: the caller's word.
    unsafe { whole(place, (inf, section, key), (to, room, needed)) }
}
