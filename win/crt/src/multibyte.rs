//! Restartable multibyte conversions (`mbrtowc`, `wcrtomb`, `mbsrtowcs`)
//! in the "C" locale, the only one there is: every byte is a character, its
//! own value (as the runtimes do for bytes above 0x7F there), and the wide
//! characters above 0xFF have no multibyte form. The conversion state
//! (`mbstate_t`) is never used: nothing is ever left half converted.

use crate::state::{self, set_errno};

const EILSEQ: i32 = 42;
const MBSTATE_ERROR: usize = usize::MAX;

/// `mbrtowc`: the character at `s`, of at most `n` bytes. 0 for the NUL
/// character, else 1. A null `s` asks for the state to be reset (0). With
/// `n` of 0 no byte is there: the UCRT says 0, msvcrt "incomplete" (-2), as
/// compared with Windows.
///
/// # Safety
/// `pwc` is null or writable; `s` is null or has `n` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mbrtowc(pwc: *mut u16, s: *const u8, n: usize, _ps: *mut u8) -> usize {
    if s.is_null() {
        return 0;
    }
    if n == 0 {
        return if state::ucrt() { 0 } else { usize::MAX - 1 };
    }
    // SAFETY: the caller's string has at least one byte.
    let b = unsafe { *s };
    if !pwc.is_null() {
        // SAFETY: the caller's out pointer.
        unsafe { *pwc = u16::from(b) };
    }
    usize::from(b != 0)
}

/// `wcrtomb`: the multibyte form of `wc` at `s`: one byte (a null `s` only
/// asks for the length, 1), or -1 with EILSEQ for a character above 0xFF.
///
/// # Safety
/// `s` is null or has room for a multibyte character.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wcrtomb(s: *mut u8, wc: u16, _ps: *mut u8) -> usize {
    if s.is_null() {
        return 1;
    }
    if wc > 0xFF {
        set_errno(EILSEQ);
        return MBSTATE_ERROR;
    }
    // SAFETY: the caller's buffer.
    unsafe { *s = wc as u8 };
    1
}

/// `mbsrtowcs`: converts the string `*src` points to, at most `len` wide
/// characters into `dst`. Returns how many it converted (not counting the
/// NUL, which is written too if it fits). If `dst` is null it only counts
/// the string. Otherwise `*src` is left at the first byte not converted, or
/// set to null if the NUL was.
///
/// # Safety
/// `src` points to a pointer to a NUL-terminated string; `dst` is null or
/// has room for `len` characters.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mbsrtowcs(dst: *mut u16, src: *mut *const u8, len: usize, _ps: *mut u8) -> usize {
    // SAFETY: the caller's pointer to a string.
    let mut p = unsafe { *src };
    if dst.is_null() {
        // SAFETY: a NUL-terminated string.
        return unsafe { crate::sys::cstr_len(p) };
    }
    let mut n = 0;
    while n < len {
        // SAFETY: inside the string, up to its NUL.
        let b = unsafe { *p };
        // SAFETY: `n` is below `len`, which `dst` has room for.
        unsafe { *dst.add(n) = u16::from(b) };
        if b == 0 {
            // SAFETY: the caller's pointer.
            unsafe { *src = core::ptr::null() };
            return n;
        }
        // SAFETY: not past the NUL.
        p = unsafe { p.add(1) };
        n += 1;
    }
    // SAFETY: the caller's pointer.
    unsafe { *src = p };
    n
}
