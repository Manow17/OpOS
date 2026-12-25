//! A text in other characters: FoldString, and the ASCII form of a domain
//! name. The work is `opos_rtl::nls::{fold, idn}`.
//!
//! Measured on Windows (k32fold.c): FoldString refuses marks both joined and
//! apart, and ligatures expanded together with either. MAP_FOLDCZONE joins
//! marks to their letters, unless they are to be apart.

use crate::error::{ERROR_INVALID_PARAMETER, refuse};
use crate::nls::{from_ansi, to_ansi};
use crate::out::ERROR_INSUFFICIENT_BUFFER;
use alloc::vec::Vec;
use opos_rtl::nls::{fold, idn};

const ERROR_INVALID_NAME: u32 = 123;
const ERROR_INVALID_FLAGS: u32 = 1004;

const MAP_FOLDCZONE: u32 = 0x10;
const MAP_PRECOMPOSED: u32 = 0x20;
const MAP_COMPOSITE: u32 = 0x40;
const MAP_FOLDDIGITS: u32 = 0x80;
const MAP_EXPAND_LIGATURES: u32 = 0x2000;

/// Characters newer than the system's Unicode are allowed; all are, here.
const IDN_ALLOW_UNASSIGNED: u32 = 1;
const IDN_USE_STD3_ASCII_RULES: u32 = 2;

/// The caller's text: `len` units, or for -1 all up to the NUL, which counts.
///
/// # Safety
/// `s` has as many units as said.
unsafe fn text<'a, T: Copy + Default + PartialEq>(s: *const T, len: i32) -> &'a [T] {
    let len = usize::try_from(len).unwrap_or_else(|_| {
        // SAFETY: the caller's string ends with a NUL.
        (0..).take_while(|&i| unsafe { s.add(i).read() } != T::default()).count() + 1
    });
    // SAFETY: the caller's contract.
    unsafe { core::slice::from_raw_parts(s, len) }
}

/// Gives `s` to the caller, or for size 0 its length.
///
/// # Safety
/// `out` has `size` units.
unsafe fn give<T: Copy>(s: &[T], out: *mut T, size: i32) -> i32 {
    if size == 0 {
        return s.len() as i32;
    }
    if (size as usize) < s.len() {
        return refuse(ERROR_INSUFFICIENT_BUFFER);
    }
    // SAFETY: it fits.
    unsafe { core::ptr::copy_nonoverlapping(s.as_ptr(), out, s.len()) };
    s.len() as i32
}

/// What is wrong with the arguments that all functions here have.
fn bad_buffers<T>(s: *const T, len: i32, out: *const T, size: i32) -> bool {
    s.is_null() || size < 0 || size > 0 && (out.is_null() || core::ptr::eq(s, out)) || len == 0
}

fn folded(s: &[u16], flags: u32) -> Option<Vec<u16>> {
    let known = MAP_FOLDCZONE | MAP_PRECOMPOSED | MAP_COMPOSITE | MAP_FOLDDIGITS | MAP_EXPAND_LIGATURES;
    let marks = flags & (MAP_PRECOMPOSED | MAP_COMPOSITE);
    if flags == 0 || flags & !known != 0 || marks == MAP_PRECOMPOSED | MAP_COMPOSITE || marks != 0 && flags & MAP_EXPAND_LIGATURES != 0 {
        return None;
    }
    let mut s = s.to_vec();
    // Digits first: some are compatibility characters as well.
    if flags & MAP_FOLDDIGITS != 0 {
        s = fold::fold_digits(&s);
    }
    if flags & MAP_EXPAND_LIGATURES != 0 {
        s = fold::expand_ligatures(&s);
    }
    let compatible = flags & MAP_FOLDCZONE != 0;
    if compatible {
        s = fold::fold_compatible(&s);
    }
    if marks == MAP_COMPOSITE {
        s = fold::decompose(&s);
    } else if marks == MAP_PRECOMPOSED || compatible {
        s = fold::compose(&s);
    }
    Some(s)
}

/// # Safety
/// `s` has `len` units, or ends with a NUL; `out` has `size` units.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn FoldStringW(flags: u32, s: *const u16, len: i32, out: *mut u16, size: i32) -> i32 {
    if bad_buffers(s, len, out, size) {
        return refuse(ERROR_INVALID_PARAMETER);
    }
    // SAFETY: the caller's contract.
    unsafe {
        match folded(text(s, len), flags) {
            Some(new) => give(&new, out, size),
            None => refuse(ERROR_INVALID_FLAGS),
        }
    }
}

/// # Safety
/// `s` has `len` bytes, or ends with a NUL; `out` has `size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn FoldStringA(flags: u32, s: *const u8, len: i32, out: *mut u8, size: i32) -> i32 {
    if bad_buffers(s, len, out, size) {
        return refuse(ERROR_INVALID_PARAMETER);
    }
    // SAFETY: the caller's contract.
    unsafe {
        match folded(&from_ansi(text(s, len)), flags) {
            Some(new) => give(&to_ansi(&new), out, size),
            None => refuse(ERROR_INVALID_FLAGS),
        }
    }
}

/// Converts a name, without the NUL that it may end with, and gives it back
/// with one if it did.
///
/// # Safety
/// `name` has `len` units, or ends with a NUL; `out` has `size` units.
unsafe fn convert(flags: u32, name: *const u16, len: i32, out: *mut u16, size: i32, to: fn(&[u16], bool) -> Option<Vec<u16>>) -> i32 {
    if name.is_null() || len < -1 || size < 0 || size > 0 && out.is_null() {
        return refuse(ERROR_INVALID_PARAMETER);
    }
    if flags & !(IDN_ALLOW_UNASSIGNED | IDN_USE_STD3_ASCII_RULES) != 0 {
        return refuse(ERROR_INVALID_FLAGS);
    }
    // SAFETY: the caller's contract.
    let whole = unsafe { text(name, len) };
    let bare = whole.strip_suffix(&[0]).unwrap_or(whole);
    let Some(mut new) = to(bare, flags & IDN_USE_STD3_ASCII_RULES != 0) else { return refuse(ERROR_INVALID_NAME) };
    if bare.len() < whole.len() {
        new.push(0);
    }
    // SAFETY: the caller's contract.
    unsafe { give(&new, out, size) }
}

/// # Safety
/// `name` has `len` units, or ends with a NUL; `out` has `size` units.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn IdnToAscii(flags: u32, name: *const u16, len: i32, out: *mut u16, size: i32) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { convert(flags, name, len, out, size, idn::to_ascii) }
}

/// # Safety
/// `name` has `len` units, or ends with a NUL; `out` has `size` units.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn IdnToUnicode(flags: u32, name: *const u16, len: i32, out: *mut u16, size: i32) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { convert(flags, name, len, out, size, idn::to_unicode) }
}
