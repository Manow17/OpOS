//! The Windows Runtime's strings (HSTRING).
//!
//! A string is a pointer to its [`Header`], or null for the empty one. It is
//! laid out as Microsoft's C++/WinRT (winrt/base.h) lays out its own, since
//! that library makes and frees strings itself and hands them over. A string
//! made by a reference lies in the caller's memory: a copy of it is one of
//! its own, a copy of any other is the same one, counted.
//!
//! Measured on Windows 11 (`win/tests/c/winrtstr.c`).

use crate::sys::*;
use core::ffi::c_void;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicI32, Ordering};

/// HRESULT_FROM_WIN32(ERROR_ARITHMETIC_OVERFLOW).
const E_OVERFLOW: i32 = 0x8007_0216_u32 as i32;
const E_BOUNDS: i32 = 0x8000_000B_u32 as i32;
const E_STRING_NOT_NULL_TERMINATED: i32 = 0x8000_0017_u32 as i32;

/// The characters are the caller's.
const REFERENCE: u32 = 1;
/// A buffer of WindowsPreallocateStringBuffer, not yet a string.
const BUFFER: u32 = 0x8000_0000;

#[repr(C)]
pub struct Header {
    flags: u32,
    length: u32,
    padding: [u32; 2],
    text: *const u16,
}

/// A string with its characters behind it.
#[repr(C)]
struct Shared {
    header: Header,
    count: AtomicI32,
    first: [u16; 1],
}

type HString = *mut Header;

static EMPTY: u16 = 0;

/// The characters of a string.
///
/// # Safety
/// `s` is null or a string.
pub unsafe fn text<'a>(s: HString) -> &'a [u16] {
    // SAFETY: a string's header names that many characters.
    unsafe { if s.is_null() { &[] } else { core::slice::from_raw_parts((*s).text, (*s).length as usize) } }
}

/// Room for `length` characters and the zero, with a count of 1.
fn room(length: usize, flags: u32) -> Result<*mut Shared, i32> {
    let bytes = size_of::<Shared>() + 2 * length;
    let length = u32::try_from(length).ok().filter(|&l| l < u32::MAX / 2).ok_or(E_OVERFLOW)?;
    let p = opos_com::alloc(bytes) as *mut Shared;
    if p.is_null() {
        return Err(E_OUTOFMEMORY);
    }
    // SAFETY: a block of that size.
    unsafe {
        let first = &raw mut (*p).first as *mut u16;
        first.write_bytes(0, length as usize + 1);
        p.write(Shared { header: Header { flags, length, padding: [0; 2], text: first }, count: AtomicI32::new(1), first: [0] });
    }
    Ok(p)
}

/// A new string of the parts, one after the other.
fn make(parts: &[&[u16]]) -> Result<HString, i32> {
    let length = parts.iter().map(|p| p.len()).sum();
    if length == 0 {
        return Ok(null_mut());
    }
    let p = room(length, 0)?;
    // SAFETY: room for `length` characters.
    unsafe {
        let mut at = &raw mut (*p).first as *mut u16;
        for part in parts {
            at.copy_from_nonoverlapping(part.as_ptr(), part.len());
            at = at.add(part.len());
        }
    }
    Ok(p as HString)
}

/// Gives `r` out: a failure gives none.
///
/// # Safety
/// `out` is null or the caller's.
unsafe fn give(out: *mut HString, r: impl FnOnce() -> Result<HString, i32>) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    let (s, hr) = match r() {
        Ok(s) => (s, S_OK),
        Err(e) => (null_mut(), e),
    };
    // SAFETY: the caller's word.
    unsafe { out.write_unaligned(s) };
    hr
}

/// `length` characters at `source`, which may be null for none.
///
/// # Safety
/// As it says.
unsafe fn given<'a>(source: *const u16, length: u32) -> Result<&'a [u16], i32> {
    match (source.is_null(), length) {
        (_, 0) => Ok(&[]),
        (true, _) => Err(E_POINTER),
        // SAFETY: the caller's word.
        _ => Ok(unsafe { core::slice::from_raw_parts(source, length as usize) }),
    }
}

/// # Safety
/// `source` has `length` characters; `out` is the caller's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WindowsCreateString(source: *const u16, length: u32, out: *mut HString) -> i32 {
    // SAFETY: passed on.
    unsafe { give(out, || make(&[given(source, length)?])) }
}

/// # Safety
/// `source` has `length` characters and a zero behind them, and stays; the
/// header and `out` are the caller's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WindowsCreateStringReference(source: *const u16, length: u32, header: *mut Header, out: *mut HString) -> i32 {
    if header.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's word.
    unsafe {
        give(out, || {
            let text = given(source, length)?;
            if !source.is_null() && source.add(text.len()).read() != 0 {
                return Err(E_STRING_NOT_NULL_TERMINATED);
            }
            if text.is_empty() {
                return Ok(null_mut());
            }
            header.write(Header { flags: REFERENCE, length, padding: [0; 2], text: source });
            Ok(header)
        })
    }
}

/// # Safety
/// `s` is a string, `out` the caller's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WindowsDuplicateString(s: HString, out: *mut HString) -> i32 {
    // SAFETY: the caller's word.
    unsafe {
        give(out, || {
            if s.is_null() || (*s).flags & REFERENCE != 0 {
                return make(&[text(s)]);
            }
            (*(s as *const Shared)).count.fetch_add(1, Ordering::Relaxed);
            Ok(s)
        })
    }
}

/// # Safety
/// `s` is a string that the caller gives up.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WindowsDeleteString(s: HString) -> i32 {
    // SAFETY: the caller's word; a counted string lies in COM's memory.
    unsafe {
        if !s.is_null() && (*s).flags & REFERENCE == 0 && (*(s as *const Shared)).count.fetch_sub(1, Ordering::AcqRel) == 1 {
            opos_com::free(s.cast());
        }
    }
    S_OK
}

/// # Safety
/// `s` is a string; `length` is null or the caller's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WindowsGetStringRawBuffer(s: HString, length: *mut u32) -> *const u16 {
    // SAFETY: the caller's word.
    unsafe {
        if !length.is_null() {
            length.write_unaligned(WindowsGetStringLen(s));
        }
        if s.is_null() { &raw const EMPTY } else { (*s).text }
    }
}

/// # Safety
/// `s` is a string.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WindowsGetStringLen(s: HString) -> u32 {
    // SAFETY: the caller's word.
    unsafe { text(s).len() as u32 }
}

/// # Safety
/// `s` is a string.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WindowsIsStringEmpty(s: HString) -> i32 {
    // SAFETY: the caller's word.
    i32::from(unsafe { text(s) }.is_empty())
}

/// # Safety
/// `s` is a string; `out` is null or the caller's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WindowsStringHasEmbeddedNull(s: HString, out: *mut i32) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's word.
    unsafe { out.write_unaligned(i32::from(text(s).contains(&0))) };
    S_OK
}

/// # Safety
/// The strings are strings; `out` is null or the caller's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WindowsCompareStringOrdinal(a: HString, b: HString, out: *mut i32) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's word.
    unsafe { out.write_unaligned(text(a).cmp(text(b)) as i32) };
    S_OK
}

/// # Safety
/// The strings are strings; `out` is null or the caller's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WindowsConcatString(a: HString, b: HString, out: *mut HString) -> i32 {
    // SAFETY: the caller's word.
    unsafe { give(out, || make(&[text(a), text(b)])) }
}

/// # Safety
/// `s` is a string; `out` is null or the caller's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WindowsSubstring(s: HString, start: u32, out: *mut HString) -> i32 {
    // SAFETY: the caller's word.
    unsafe { give(out, || make(&[text(s).get(start as usize..).ok_or(E_BOUNDS)?])) }
}

/// # Safety
/// `s` is a string; `out` is null or the caller's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WindowsSubstringWithSpecifiedLength(s: HString, start: u32, length: u32, out: *mut HString) -> i32 {
    // SAFETY: the caller's word.
    unsafe {
        give(out, || {
            let end = start.checked_add(length).ok_or(E_OVERFLOW)?;
            make(&[text(s).get(start as usize..end as usize).ok_or(E_BOUNDS)?])
        })
    }
}

/// The characters to trim: none are no answer.
///
/// # Safety
/// `s` is a string.
unsafe fn some<'a>(s: HString) -> Result<&'a [u16], i32> {
    // SAFETY: the caller's word.
    let t = unsafe { text(s) };
    if t.is_empty() { Err(E_INVALIDARG) } else { Ok(t) }
}

/// # Safety
/// The strings are strings; `out` is null or the caller's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WindowsTrimStringStart(s: HString, trim: HString, out: *mut HString) -> i32 {
    // SAFETY: the caller's word.
    unsafe {
        give(out, || {
            let (t, trim) = (text(s), some(trim)?);
            make(&[&t[t.iter().take_while(|c| trim.contains(c)).count()..]])
        })
    }
}

/// # Safety
/// The strings are strings; `out` is null or the caller's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WindowsTrimStringEnd(s: HString, trim: HString, out: *mut HString) -> i32 {
    // SAFETY: the caller's word.
    unsafe {
        give(out, || {
            let (t, trim) = (text(s), some(trim)?);
            make(&[&t[..t.len() - t.iter().rev().take_while(|c| trim.contains(c)).count()]])
        })
    }
}

/// # Safety
/// The strings are strings; `out` is null or the caller's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WindowsReplaceString(s: HString, old: HString, new: HString, out: *mut HString) -> i32 {
    // SAFETY: the caller's word.
    unsafe {
        give(out, || {
            let (mut rest, old, new) = (text(s), some(old)?, text(new));
            let mut parts: alloc::vec::Vec<&[u16]> = alloc::vec::Vec::new();
            while let Some(at) = rest.windows(old.len()).position(|w| w == old) {
                parts.extend([&rest[..at], new]);
                rest = &rest[at + old.len()..];
            }
            parts.push(rest);
            make(&parts)
        })
    }
}

// --------------------------------------------------------- buffers ----

/// # Safety
/// The pointers are null or the caller's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WindowsPreallocateStringBuffer(length: u32, chars: *mut *mut u16, out: *mut *mut c_void) -> i32 {
    if chars.is_null() || out.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller's word; our own block.
    unsafe {
        match room(length as usize, BUFFER) {
            Ok(p) => {
                chars.write_unaligned(&raw mut (*p).first as *mut u16);
                out.write_unaligned(p.cast());
                S_OK
            }
            Err(e) => {
                chars.write_unaligned(null_mut());
                out.write_unaligned(null_mut());
                e
            }
        }
    }
}

/// The buffer becomes a string, if its end is still there; if not, it stays
/// a buffer.
///
/// # Safety
/// `buffer` is one of [`WindowsPreallocateStringBuffer`]; `out` is null or
/// the caller's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WindowsPromoteStringBuffer(buffer: *mut c_void, out: *mut HString) -> i32 {
    // SAFETY: the caller's word.
    unsafe {
        give(out, || {
            let h = buffer as HString;
            if h.is_null() {
                return Ok(h);
            }
            if (*h).flags != BUFFER || (*h).text.add((*h).length as usize).read() != 0 {
                return Err(E_INVALIDARG);
            }
            (*h).flags = 0;
            if (*h).length == 0 {
                WindowsDeleteString(h);
                return Ok(null_mut());
            }
            Ok(h)
        })
    }
}

/// # Safety
/// `buffer` is null or a buffer that did not become a string.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WindowsDeleteStringBuffer(buffer: *mut c_void) -> i32 {
    // SAFETY: the caller's word; freed as a string with one owner.
    unsafe { WindowsDeleteString(buffer as HString) }
}
