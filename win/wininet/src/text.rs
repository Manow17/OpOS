//! Strings of both kinds, and answers in the caller's buffer.
//!
//! What goes over the wire is bytes. Inside this DLL such a text is a
//! String with a character for each byte, as the answers' heads have it. A
//! program's ANSI bytes go out as they are, its UTF-16 as UTF-8 (measured);
//! back in UTF-16 bytes are read as UTF-8, or in the ANSI code page if they
//! are none.
//!
//! The size of an answer (measured): when it fits, bytes without the NUL
//! (InternetQueryOptionW alone counts characters); when it does not, bytes
//! with the NUL.

use alloc::string::String;
use alloc::vec::Vec;
use opos_shelltext::{Unit, from_ansi};
use opos_webclient::ask::latin;
use opos_webclient::errors::{INSUFFICIENT_BUFFER, INVALID_PARAMETER};

/// u8 (ANSI) or u16.
pub trait Kind: Unit + PartialEq {
    const WIDE: bool;
    /// The units as bytes for the wire.
    fn bytes(text: &[Self]) -> Vec<u8>;
    /// Bytes of the wire in these units.
    fn show(bytes: &[u8]) -> Vec<Self>;
    /// The units in UTF-16, one for each.
    fn widen(text: &[Self]) -> Vec<u16>;
}

impl Kind for u8 {
    const WIDE: bool = false;
    fn bytes(text: &[u8]) -> Vec<u8> {
        text.to_vec()
    }
    fn show(bytes: &[u8]) -> Vec<u8> {
        bytes.to_vec()
    }
    fn widen(text: &[u8]) -> Vec<u16> {
        from_ansi(text)
    }
}

impl Kind for u16 {
    const WIDE: bool = true;
    fn bytes(text: &[u16]) -> Vec<u8> {
        String::from_utf16_lossy(text).into_bytes()
    }
    fn show(bytes: &[u8]) -> Vec<u16> {
        core::str::from_utf8(bytes).map_or_else(|_| from_ansi(bytes), |s| s.encode_utf16().collect())
    }
    fn widen(text: &[u16]) -> Vec<u16> {
        text.to_vec()
    }
}

/// The bytes of a text of the wire.
pub fn raw(text: &str) -> Vec<u8> {
    text.chars().map(|c| c as u8).collect()
}

/// A text of the wire in the caller's units.
pub fn show<C: Kind>(text: &str) -> Vec<C> {
    C::show(&raw(text))
}

/// The units of a program's string: `len` of them, or up to the NUL if it
/// is `u32::MAX`. None for null.
///
/// # Safety
/// `p` is null or such a string that lives as long as `'a`.
pub unsafe fn units<'a, C: Kind>(p: *const C, len: u32) -> &'a [C] {
    if p.is_null() {
        return &[];
    }
    // SAFETY: the caller's word, here and below.
    let n = if len == u32::MAX { (0..).find(|&i| unsafe { p.add(i).read() } == C::default()).unwrap_or(0) } else { len as usize };
    // SAFETY: the same.
    unsafe { core::slice::from_raw_parts(p, n) }
}

/// A program's string as a text of the wire.
///
/// # Safety
/// As [`units`].
pub unsafe fn wire<C: Kind>(p: *const C, len: u32) -> String {
    // SAFETY: the caller's word.
    latin(&C::bytes(unsafe { units(p, len) }))
}

/// Copies `data` to `to`, if it fits; its size is given either way.
///
/// # Safety
/// `size` is null or points to the size of `to`, which is null or that
/// large.
pub unsafe fn give(data: &[u8], to: *mut u8, size: *mut u32) -> Result<(), u32> {
    if size.is_null() {
        return Err(INVALID_PARAMETER);
    }
    // SAFETY: the caller's word.
    unsafe {
        let room = size.read() as usize;
        size.write(data.len() as u32);
        if to.is_null() || room < data.len() {
            return Err(INSUFFICIENT_BUFFER);
        }
        to.copy_from_nonoverlapping(data.as_ptr(), data.len());
    }
    Ok(())
}

/// Copies a text and its NUL, sizes as the module says.
///
/// # Safety
/// As [`give`].
pub unsafe fn give_text<C: Kind>(text: &[C], to: *mut u8, size: *mut u32) -> Result<(), u32> {
    let all: Vec<C> = text.iter().copied().chain([C::default()]).collect();
    let bytes = all.len() * size_of::<C>();
    // SAFETY: the bytes of a vector of integers; the caller's word.
    unsafe {
        give(core::slice::from_raw_parts(all.as_ptr().cast(), bytes), to, size)?;
        size.write((bytes - size_of::<C>()) as u32);
    }
    Ok(())
}
