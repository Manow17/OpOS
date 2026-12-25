//! UTF-8 to UTF-16 and back: `RtlUTF8ToUnicodeN` and `RtlUnicodeToUTF8N`.
//!
//! Measured on Windows 11 (k32ntstr.c): what is no character becomes U+FFFD,
//! which STATUS_SOME_NOT_MAPPED tells. Without a place for the result the
//! size it needs is told. What does not fit is cut (STATUS_BUFFER_TOO_SMALL),
//! UTF-8 between two characters, UTF-16 even between two surrogates.

use alloc::vec::Vec;
use opos_rtl::nls;

const STATUS_SUCCESS: i32 = 0;
const STATUS_SOME_NOT_MAPPED: i32 = 0x107;
const STATUS_INVALID_PARAMETER: i32 = 0xC000_000Du32 as i32;
const STATUS_BUFFER_TOO_SMALL: i32 = 0xC000_0023u32 as i32;
/// STATUS_INVALID_PARAMETER_4 and _5, the text and its size.
const STATUS_NO_TEXT: i32 = 0xC000_00F2u32 as i32;
const STATUS_ODD_SIZE: i32 = 0xC000_00F3u32 as i32;

/// Writes `text` (`exact`: nothing in it was replaced) to the `size` bytes at
/// `out`, cut before an element of which `starts` says that it may come first.
///
/// # Safety
/// `out` is null or has room for `size` bytes; `written` is null or writable.
unsafe fn give<T: Copy>(out: *mut T, size: u32, written: *mut u32, text: &[T], exact: bool, starts: fn(T) -> bool) -> i32 {
    let room = if out.is_null() { text.len() } else { size as usize / size_of::<T>() };
    let mut n = text.len().min(room);
    while n < text.len() && !starts(text[n]) {
        n -= 1;
    }
    // SAFETY: the caller's contract.
    unsafe {
        if !out.is_null() {
            out.copy_from_nonoverlapping(text.as_ptr(), n);
        }
        if !written.is_null() {
            written.write((n * size_of::<T>()) as u32);
        }
    }
    match (n < text.len(), exact) {
        (true, _) => STATUS_BUFFER_TOO_SMALL,
        (_, false) => STATUS_SOME_NOT_MAPPED,
        _ => STATUS_SUCCESS,
    }
}

/// # Safety
/// `out` is null or has room for `size` bytes, `text` holds `length`;
/// `written` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlUTF8ToUnicodeN(out: *mut u16, size: u32, written: *mut u32, text: *const u8, length: u32) -> i32 {
    if text.is_null() {
        return STATUS_NO_TEXT;
    }
    if out.is_null() && written.is_null() {
        return STATUS_INVALID_PARAMETER;
    }
    // SAFETY: the caller's contract.
    let text = unsafe { core::slice::from_raw_parts(text, length as usize) };
    let mut wide = Vec::with_capacity(text.len());
    // (UTF-8 is a code page it has, and without flags nothing is refused.)
    let _ = nls::decode(nls::UTF8, text, 0, |c| wide.push(c));
    let exact = core::str::from_utf8(text).is_ok();
    // SAFETY: the caller's contract.
    unsafe { give(out, size, written, &wide, exact, |_| true) }
}

/// # Safety
/// As [`RtlUTF8ToUnicodeN`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlUnicodeToUTF8N(out: *mut u8, size: u32, written: *mut u32, text: *const u16, length: u32) -> i32 {
    if text.is_null() {
        return STATUS_NO_TEXT;
    }
    if out.is_null() && written.is_null() {
        return STATUS_INVALID_PARAMETER;
    }
    if !length.is_multiple_of(2) {
        return STATUS_ODD_SIZE;
    }
    // SAFETY: the caller's contract.
    let text = unsafe { core::slice::from_raw_parts(text, length as usize / 2) };
    let mut narrow = Vec::with_capacity(text.len());
    let mut exact = true;
    for c in char::decode_utf16(text.iter().copied()) {
        exact &= c.is_ok();
        narrow.extend_from_slice(c.unwrap_or(char::REPLACEMENT_CHARACTER).encode_utf8(&mut [0; 4]).as_bytes());
    }
    // SAFETY: the caller's contract.
    unsafe { give(out, size, written, &narrow, exact, |b| b & 0xC0 != 0x80) }
}
