//! Strings that programs pass to OpOS's shell DLLs and get back: reading
//! them where they end, the ANSI code page, copies into the caller's
//! buffer.
//!
//! Every function takes null for an empty string, so that a DLL checks for
//! null only where the answer to it differs.
//!
//! Beside them [`Lock`], and the macros [`both`] and [`refused`] for exports
//! that differ only in their name.

#![no_std]

extern crate alloc;

mod lock;
mod refused;
mod unit;

use alloc::vec::Vec;
use opos_rtl::nls;

pub use lock::{Guard, Lock};
pub use unit::{Unit, ended, fill};

/// The units of a NUL-terminated string, without the NUL.
///
/// # Safety
/// `p` is null or a NUL-terminated string that lives as long as `'a`.
pub unsafe fn wide<'a>(p: *const u16) -> &'a [u16] {
    if p.is_null() {
        return &[];
    }
    let mut n = 0;
    // SAFETY: the caller's word: the string goes on until its NUL.
    unsafe {
        while p.add(n).read() != 0 {
            n += 1;
        }
        core::slice::from_raw_parts(p, n)
    }
}

/// The bytes of a NUL-terminated string, without the NUL.
///
/// # Safety
/// `p` is null or a NUL-terminated string that lives as long as `'a`.
pub unsafe fn narrow<'a>(p: *const u8) -> &'a [u8] {
    if p.is_null() {
        return &[];
    }
    let mut n = 0;
    // SAFETY: the caller's word: the string goes on until its NUL.
    unsafe {
        while p.add(n).read() != 0 {
            n += 1;
        }
        core::slice::from_raw_parts(p, n)
    }
}

/// ANSI bytes as UTF-16. The ANSI code page has one unit for each byte, so
/// a place in one string is the same place in the other.
pub fn from_ansi(s: &[u8]) -> Vec<u16> {
    s.iter().map(|&b| nls::sb_to_wide(nls::ANSI, b)).collect()
}

/// UTF-16 as ANSI bytes, `?` for what the code page has not.
pub fn to_ansi(s: &[u16]) -> Vec<u8> {
    s.iter().map(|&c| nls::wide_to_sb(nls::ANSI, c).unwrap_or(b'?')).collect()
}

/// A NUL-terminated ANSI string as UTF-16 with its NUL.
///
/// # Safety
/// As [`narrow`].
pub unsafe fn widen(p: *const u8) -> Vec<u16> {
    // SAFETY: the caller's word.
    zero_ended(&from_ansi(unsafe { narrow(p) }))
}

/// `s` with a NUL after it.
pub fn zero_ended(s: &[u16]) -> Vec<u16> {
    s.iter().copied().chain([0]).collect()
}

/// A text of the program's own code as UTF-16, without a NUL.
pub fn utf16(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// Copies `s` and a NUL to `to`.
///
/// # Safety
/// `to` takes `s.len() + 1` units.
pub unsafe fn put(to: *mut u16, s: &[u16]) {
    // SAFETY: the caller's word. `s` may lie in the same buffer.
    unsafe {
        core::ptr::copy(s.as_ptr(), to, s.len());
        to.add(s.len()).write(0);
    }
}

/// Copies `s` and a NUL to `to`.
///
/// # Safety
/// `to` takes `s.len() + 1` bytes.
pub unsafe fn put_ansi(to: *mut u8, s: &[u8]) {
    // SAFETY: the caller's word. `s` may lie in the same buffer.
    unsafe {
        core::ptr::copy(s.as_ptr(), to, s.len());
        to.add(s.len()).write(0);
    }
}

/// Whether two strings differ at most in their letters' case.
pub fn same(a: &[u16], b: &[u16]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(&x, &y)| nls::upper(x) == nls::upper(y))
}
