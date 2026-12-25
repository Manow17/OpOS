//! BSTR: a string that knows its length. In front of the characters lie the
//! length in bytes and, before that, how often the string is held; behind
//! them lies a NUL the length does not count. A null BSTR is an empty string
//! everywhere.

use crate::sys;
use core::sync::atomic::{AtomicU32, Ordering};
use opos_com::{E_INVALIDARG, E_OUTOFMEMORY, S_OK};

/// The count and the length.
const HEAD: usize = 8;
/// A NUL character, wherever an odd length ends.
const TAIL: usize = 3;

/// A string of `bytes` bytes that `from`, if not null, gives the contents;
/// null when it is too long or there is no memory.
///
/// # Safety
/// `from` is null or has `bytes` bytes.
pub unsafe fn from_bytes(from: *const u8, bytes: usize) -> *mut u16 {
    if bytes > i32::MAX as usize {
        return core::ptr::null_mut();
    }
    let block = opos_com::alloc(HEAD + bytes + TAIL) as *mut u8;
    if block.is_null() {
        return core::ptr::null_mut();
    }
    // SAFETY: a new block of that size, aligned to 16; the caller's bytes.
    unsafe {
        (block as *mut u32).write(1);
        (block as *mut u32).add(1).write(bytes as u32);
        let text = block.add(HEAD);
        if !from.is_null() {
            core::ptr::copy_nonoverlapping(from, text, bytes);
        }
        text.add(bytes).write_bytes(0, TAIL);
        text as *mut u16
    }
}

/// A new string of these characters, null without memory.
pub fn new(s: &[u16]) -> *mut u16 {
    // SAFETY: the slice's own bytes.
    unsafe { from_bytes(s.as_ptr() as *const u8, s.len() * 2) }
}

/// A copy of the string, bytes and all; null stays null.
///
/// # Safety
/// `s` is null or a BSTR.
pub unsafe fn copy(s: *const u16) -> Result<*mut u16, i32> {
    if s.is_null() {
        return Ok(core::ptr::null_mut());
    }
    // SAFETY: the caller's word.
    let new = unsafe { from_bytes(s as *const u8, SysStringByteLen(s) as usize) };
    if new.is_null() { Err(E_OUTOFMEMORY) } else { Ok(new) }
}

/// The string's characters.
///
/// # Safety
/// `s` is null or a BSTR that lives as long as `'a`.
pub unsafe fn text<'a>(s: *const u16) -> &'a [u16] {
    if s.is_null() {
        return &[];
    }
    // SAFETY: the caller's word.
    unsafe { core::slice::from_raw_parts(s, SysStringLen(s) as usize) }
}

/// # Safety
/// `s` is null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SysAllocString(s: *const u16) -> *mut u16 {
    if s.is_null() {
        return core::ptr::null_mut();
    }
    // SAFETY: the caller's string.
    new(unsafe { opos_shelltext::wide(s) })
}

/// Without `s` the characters are whatever was in memory.
///
/// # Safety
/// `s` is null or has `n` characters.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SysAllocStringLen(s: *const u16, n: u32) -> *mut u16 {
    // SAFETY: the caller's characters.
    unsafe { from_bytes(s as *const u8, n as usize * 2) }
}

/// # Safety
/// `s` is null or has `bytes` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SysAllocStringByteLen(s: *const u8, bytes: u32) -> *mut u16 {
    // SAFETY: the caller's bytes.
    unsafe { from_bytes(s, bytes as usize) }
}

/// # Safety
/// `held` holds null or a BSTR, which it gives up; `s` as
/// [`SysAllocString`] wants it, perhaps from that very BSTR.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SysReAllocString(held: *mut *mut u16, s: *const u16) -> i32 {
    // SAFETY: the caller's words, passed on.
    unsafe { replace(held, SysAllocString(s), s.is_null()) }
}

/// Without `s` the old characters stay, as far as they reach.
///
/// # Safety
/// As [`SysReAllocString`]; `s` is null or has `n` characters.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SysReAllocStringLen(held: *mut *mut u16, s: *const u16, n: u32) -> i32 {
    // SAFETY: the caller's words; no more is copied than both strings have.
    unsafe {
        let new = SysAllocStringLen(s, n);
        if s.is_null() && !new.is_null() {
            let old = text(*held);
            core::ptr::copy_nonoverlapping(old.as_ptr(), new, old.len().min(n as usize));
        }
        replace(held, new, false)
    }
}

/// Puts `new` where the old string was; a null one only if `null` is meant.
///
/// # Safety
/// `held` holds null or a BSTR.
unsafe fn replace(held: *mut *mut u16, new: *mut u16, null: bool) -> i32 {
    if new.is_null() && !null {
        return 0;
    }
    // SAFETY: the caller's word.
    unsafe { SysFreeString(held.replace(new)) };
    1
}

/// The count of who holds the string.
///
/// # Safety
/// `s` is a living BSTR.
unsafe fn holders<'a>(s: *const u16) -> &'a AtomicU32 {
    // SAFETY: the caller's word: the head lies in front.
    unsafe { AtomicU32::from_ptr(s.byte_sub(HEAD) as *mut u32) }
}

/// # Safety
/// `s` is null or a BSTR its caller gives up.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SysFreeString(s: *mut u16) {
    // SAFETY: the caller's word; the last holder frees the block `from_bytes`
    // took.
    unsafe {
        if !s.is_null() && holders(s).fetch_sub(1, Ordering::AcqRel) == 1 {
            opos_com::free(s.byte_sub(HEAD).cast());
        }
    }
}

/// Holds the string once more: it outlives SysFreeString until
/// [`SysReleaseString`].
///
/// # Safety
/// `s` is null or a BSTR.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SysAddRefString(s: *mut u16) -> i32 {
    if !s.is_null() {
        // SAFETY: the caller's word.
        unsafe { holders(s).fetch_add(1, Ordering::Relaxed) };
    }
    S_OK
}

/// # Safety
/// `s` is null or a BSTR held with [`SysAddRefString`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SysReleaseString(s: *mut u16) {
    // SAFETY: the caller's word.
    unsafe { SysFreeString(s) };
}

/// # Safety
/// `s` is null or a BSTR.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SysStringLen(s: *const u16) -> u32 {
    // SAFETY: the caller's word.
    unsafe { SysStringByteLen(s) / 2 }
}

/// # Safety
/// `s` is null or a BSTR.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SysStringByteLen(s: *const u16) -> u32 {
    if s.is_null() {
        return 0;
    }
    // SAFETY: the caller's word: the length lies in front.
    unsafe { (s as *const u32).sub(1).read() }
}

/// Both strings in one new one.
///
/// # Safety
/// `a` and `b` are null or BSTRs; `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn VarBstrCat(a: *const u16, b: *const u16, out: *mut *mut u16) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's strings; the new one has room for both.
    unsafe {
        let (first, second) = (SysStringByteLen(a) as usize, SysStringByteLen(b) as usize);
        let new = from_bytes(core::ptr::null(), first + second);
        if new.is_null() {
            return E_OUTOFMEMORY;
        }
        core::ptr::copy(a as *const u8, new as *mut u8, first);
        core::ptr::copy(b as *const u8, (new as *mut u8).add(first), second);
        out.write(new);
    }
    S_OK
}

/// VARCMP_LT, _EQ or _GT (0, 1, 2), in the locale's order.
///
/// # Safety
/// `a` and `b` are null or BSTRs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn VarBstrCmp(a: *const u16, b: *const u16, lcid: u32, flags: u32) -> i32 {
    // SAFETY: the caller's strings.
    let (a, b) = unsafe { (text(a), text(b)) };
    if a.is_empty() || b.is_empty() {
        return 1 + i32::from(!a.is_empty()) - i32::from(!b.is_empty());
    }
    // SAFETY: both slices with their lengths.
    match unsafe { sys::CompareStringW(lcid, flags, a.as_ptr(), a.len() as i32, b.as_ptr(), b.len() as i32) } {
        0 => E_INVALIDARG,
        order => order - 1,
    }
}
