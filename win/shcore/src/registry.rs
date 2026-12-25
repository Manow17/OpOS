//! Registry shortcuts: one call for opening a key, working on it and closing
//! it.
//!
//! Measured on Windows 11 (win/tests/c/shreg.c): SHGetValue and
//! SHQueryValueEx are RegGetValue for any type (a string gets its NUL,
//! REG_EXPAND_SZ comes expanded as REG_SZ); SHSetValue makes the key;
//! SHDeleteKey deletes a key with all below it, for no name only what is
//! below; SHDeleteEmptyKey refuses a key that has keys or values.

use crate::sys::*;
use core::ptr::{null, null_mut};
use opos_shelltext::{narrow, wide, widen};

const RRF_RT_ANY: u32 = 0xFFFF;
const KEY_QUERY_VALUE: u32 = 0x1;
const KEY_SET_VALUE: u32 = 0x2;
const ERROR_DIR_NOT_EMPTY: u32 = 145;

/// SHGetValueW.
///
/// # Safety
/// The names are null or NUL-terminated; the rest as RegGetValueW has it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetValueW(key: usize, sub: *const u16, name: *const u16, kind: *mut u32, data: *mut u8, size: *mut u32) -> u32 {
    // SAFETY: the caller's word is the same.
    unsafe { RegGetValueW(key, sub, name, RRF_RT_ANY, kind, data, size) }
}

/// SHGetValueA.
///
/// # Safety
/// As SHGetValueW.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetValueA(key: usize, sub: *const u8, name: *const u8, kind: *mut u32, data: *mut u8, size: *mut u32) -> u32 {
    // SAFETY: the caller's word is the same.
    unsafe { RegGetValueA(key, sub, name, RRF_RT_ANY, kind, data, size) }
}

/// SHRegGetValueW: RegGetValueW.
///
/// # Safety
/// As RegGetValueW.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHRegGetValueW(key: usize, sub: *const u16, name: *const u16, flags: u32, kind: *mut u32, data: *mut u8, size: *mut u32) -> u32 {
    // SAFETY: the caller's word is the same.
    unsafe { RegGetValueW(key, sub, name, flags, kind, data, size) }
}

/// SHRegGetValueA: RegGetValueA.
///
/// # Safety
/// As RegGetValueA.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHRegGetValueA(key: usize, sub: *const u8, name: *const u8, flags: u32, kind: *mut u32, data: *mut u8, size: *mut u32) -> u32 {
    // SAFETY: the caller's word is the same.
    unsafe { RegGetValueA(key, sub, name, flags, kind, data, size) }
}

/// SHQueryValueExW.
///
/// # Safety
/// As RegGetValueW.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHQueryValueExW(key: usize, name: *const u16, _reserved: *mut u32, kind: *mut u32, data: *mut u8, size: *mut u32) -> u32 {
    // SAFETY: the caller's word is the same.
    unsafe { RegGetValueW(key, null(), name, RRF_RT_ANY, kind, data, size) }
}

/// SHQueryValueExA.
///
/// # Safety
/// As RegGetValueA.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHQueryValueExA(key: usize, name: *const u8, _reserved: *mut u32, kind: *mut u32, data: *mut u8, size: *mut u32) -> u32 {
    // SAFETY: the caller's word is the same.
    unsafe { RegGetValueA(key, null(), name, RRF_RT_ANY, kind, data, size) }
}

/// Runs `f` with key `sub` below `key` (itself for no name), made if it is
/// missing.
///
/// # Safety
/// `sub` is null or NUL-terminated.
unsafe fn with_made(key: usize, sub: *const u16, f: impl FnOnce(usize) -> u32) -> u32 {
    // SAFETY: the caller's word; the key opened here is closed here.
    unsafe {
        if wide(sub).is_empty() {
            return f(key);
        }
        let mut opened = 0;
        let e = RegCreateKeyExW(key, sub, 0, null(), 0, KEY_SET_VALUE, 0, &mut opened, null_mut());
        if e != 0 {
            return e;
        }
        let e = f(opened);
        RegCloseKey(opened);
        e
    }
}

/// SHSetValueW.
///
/// # Safety
/// The names are null or NUL-terminated; `data` has `size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHSetValueW(key: usize, sub: *const u16, name: *const u16, kind: u32, data: *const u8, size: u32) -> u32 {
    // SAFETY: the caller's word.
    unsafe { with_made(key, sub, |k| RegSetValueExW(k, name, 0, kind, data, size)) }
}

/// SHSetValueA.
///
/// # Safety
/// As SHSetValueW.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHSetValueA(key: usize, sub: *const u8, name: *const u8, kind: u32, data: *const u8, size: u32) -> u32 {
    // SAFETY: the caller's word.
    unsafe { with_made(key, widen(sub).as_ptr(), |k| RegSetValueExA(k, name, 0, kind, data, size)) }
}

/// Opens `sub` below `key` with `access` for `f`.
///
/// # Safety
/// `sub` is null or NUL-terminated.
unsafe fn with(key: usize, sub: *const u16, access: u32, f: impl FnOnce(usize) -> u32) -> u32 {
    let mut opened = 0;
    // SAFETY: the caller's word; the key opened here is closed here.
    unsafe {
        let e = RegOpenKeyExW(key, sub, 0, access, &mut opened);
        if e != 0 {
            return e;
        }
        let e = f(opened);
        RegCloseKey(opened);
        e
    }
}

/// SHDeleteValueW.
///
/// # Safety
/// The names are null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHDeleteValueW(key: usize, sub: *const u16, name: *const u16) -> u32 {
    // SAFETY: the caller's word.
    unsafe { with(key, sub, KEY_SET_VALUE, |k| RegDeleteValueW(k, name)) }
}

/// SHDeleteValueA.
///
/// # Safety
/// The names are null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHDeleteValueA(key: usize, sub: *const u8, name: *const u8) -> u32 {
    // SAFETY: the caller's word.
    unsafe { SHDeleteValueW(key, widen(sub).as_ptr(), widen(name).as_ptr()) }
}

/// SHDeleteKeyW.
///
/// # Safety
/// `sub` is null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHDeleteKeyW(key: usize, sub: *const u16) -> u32 {
    // SAFETY: the caller's word.
    unsafe { RegDeleteTreeW(key, if wide(sub).is_empty() { null() } else { sub }) }
}

/// SHDeleteKeyA.
///
/// # Safety
/// `sub` is null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHDeleteKeyA(key: usize, sub: *const u8) -> u32 {
    // SAFETY: the caller's word.
    unsafe {
        let name = widen(sub);
        RegDeleteTreeW(key, if narrow(sub).is_empty() { null() } else { name.as_ptr() })
    }
}

/// SHDeleteEmptyKeyW.
///
/// # Safety
/// `sub` is null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHDeleteEmptyKeyW(key: usize, sub: *const u16) -> u32 {
    let (mut keys, mut values) = (0, 0);
    let n = null_mut();
    // SAFETY: the caller's word, and the counts asked for.
    unsafe {
        let e = with(key, sub, KEY_QUERY_VALUE, |k| RegQueryInfoKeyW(k, null_mut(), n, 0, &mut keys, n, n, &mut values, n, n, n, null_mut()));
        match e {
            0 if keys == 0 && values == 0 => RegDeleteKeyW(key, sub),
            0 => ERROR_DIR_NOT_EMPTY,
            e => e,
        }
    }
}

/// SHDeleteEmptyKeyA.
///
/// # Safety
/// `sub` is null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHDeleteEmptyKeyA(key: usize, sub: *const u8) -> u32 {
    // SAFETY: the caller's word.
    unsafe { SHDeleteEmptyKeyW(key, widen(sub).as_ptr()) }
}
