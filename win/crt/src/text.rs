//! Strings that pass between a program and the file functions: both widths
//! as UTF-16 (narrow ones are in the ANSI code page), and results put into
//! the program's buffers.

use crate::state::{self, EINVAL, ERANGE};
use crate::string::{Ch, len};
use crate::{heap, misc, sys};
use alloc::vec::Vec;

/// The units of a program's string.
pub(crate) trait Text: Ch + From<u8> {
    /// A program's string as UTF-16 with its terminator; the empty string
    /// for a null pointer.
    ///
    /// # Safety
    /// `s` is null or a NUL-terminated string.
    unsafe fn to_wide(s: *const Self) -> Vec<u16>;

    /// UTF-16 (without a terminator) as the program gets it, with one.
    fn from_wide(s: &[u16]) -> Vec<Self>;
}

impl Text for u8 {
    unsafe fn to_wide(s: *const u8) -> Vec<u16> {
        if s.is_null() {
            return alloc::vec![0];
        }
        // SAFETY: the caller's string.
        unsafe { sys::ansi_to_wide(s) }
    }

    fn from_wide(s: &[u16]) -> Vec<u8> {
        sys::wide_to_ansi(s)
    }
}

impl Text for u16 {
    unsafe fn to_wide(s: *const u16) -> Vec<u16> {
        if s.is_null() {
            return alloc::vec![0];
        }
        // SAFETY: the caller's string with its terminator.
        unsafe { core::slice::from_raw_parts(s, len(s) + 1) }.to_vec()
    }

    fn from_wide(s: &[u16]) -> Vec<u16> {
        s.iter().copied().chain([0]).collect()
    }
}

/// [`Text::to_wide`] for an argument that must not be null: an invalid
/// parameter otherwise.
///
/// # Safety
/// `s` is null or a NUL-terminated string.
pub(crate) unsafe fn required<C: Text>(s: *const C) -> Result<Vec<u16>, i32> {
    if s.is_null() {
        return Err(misc::invalid(EINVAL));
    }
    // SAFETY: the caller's string.
    Ok(unsafe { C::to_wide(s) })
}

/// Copies `text` (with its terminator) to a buffer of `size` units if it
/// fits; ERANGE and an untouched buffer otherwise.
///
/// # Safety
/// `buf` has room for `size` units.
pub(crate) unsafe fn put<C: Text>(text: &[C], buf: *mut C, size: usize) -> Result<(), i32> {
    if text.len() > size {
        return Err(state::fail(ERANGE));
    }
    // SAFETY: the text fits.
    unsafe { core::ptr::copy_nonoverlapping(text.as_ptr(), buf, text.len()) };
    Ok(())
}

/// Copies `text` (with its terminator) to a new block for the program,
/// which frees it: at least `size` units. Null and ENOMEM without memory.
pub(crate) fn give<C: Text>(text: &[C], size: usize) -> *mut C {
    let block = heap::alloc(text.len().max(size).saturating_mul(size_of::<C>()), false).cast::<C>();
    if !block.is_null() {
        // SAFETY: a fresh block of at least the text's size.
        unsafe { core::ptr::copy_nonoverlapping(text.as_ptr(), block, text.len()) };
    }
    block
}

/// A UTF-16 string without its terminator.
pub(crate) fn trimmed(s: &[u16]) -> &[u16] {
    s.strip_suffix(&[0]).unwrap_or(s)
}

/// Runs a Win32 function that fills a UTF-16 buffer and returns the length
/// (or the size it needs), as `GetFullPathNameW` does. None if it fails.
pub(crate) fn filled(mut call: impl FnMut(u32, *mut u16) -> u32) -> Option<Vec<u16>> {
    let mut buf = alloc::vec![0u16; 261];
    loop {
        let n = call(buf.len() as u32, buf.as_mut_ptr()) as usize;
        if n == 0 {
            return None;
        }
        if n < buf.len() {
            buf.truncate(n);
            return Some(buf);
        }
        buf.resize(n + 1, 0);
    }
}

/// The full form of a path (without a terminator).
pub(crate) fn full_path(name: &[u16]) -> Option<Vec<u16>> {
    // SAFETY: a NUL-terminated name and a buffer of n units.
    filled(|n, buf| unsafe { sys::GetFullPathNameW(name.as_ptr(), n, buf, core::ptr::null_mut()) })
}

/// The current directory (without a terminator).
pub(crate) fn current_directory() -> Option<Vec<u16>> {
    // SAFETY: a buffer of n units.
    filled(|n, buf| unsafe { sys::GetCurrentDirectoryW(n, buf) })
}
