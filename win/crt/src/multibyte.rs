//! Multibyte and wide character conversions (`mbtowc`, `wctomb`,
//! `mbstowcs`, `wcstombs`, `btowc`, `wctob` and the restartable `mbrtowc`,
//! `wcrtomb`, `mbsrtowcs`, `wcsrtombs`) in the locale's LC_CTYPE code
//! page.
//!
//! Every locale here is single-byte: each byte is one character. In the C
//! locale bytes are the characters 0-255 and characters above 0xFF have no
//! byte (EILSEQ); in a locale the code page maps them (in 1252 the five
//! undefined bytes give the C1 controls of the same value, as on Windows).
//! Windows's best-fit mappings (U+0100 to `A`) are not made: such
//! characters have no byte. The conversion state (`mbstate_t`) is never
//! used: nothing is ever left half converted.

use crate::locale::{self, LocaleT};
use crate::state::{self, EILSEQ, set_errno};

const WEOF: u16 = 0xFFFF;
const ERROR: usize = usize::MAX;

/// `mbtowc` in locale `l`.
///
/// # Safety
/// `pwc` is null or writable; `s` is null or has `n` readable bytes.
unsafe fn to_wide(l: &locale::Locale, pwc: *mut u16, s: *const u8, n: usize) -> i32 {
    if s.is_null() {
        return 0;
    }
    if n == 0 {
        return -1;
    }
    // SAFETY: the caller's string has a byte.
    let b = unsafe { *s };
    if !pwc.is_null() {
        // SAFETY: the caller's out pointer.
        unsafe { *pwc = l.mb_to_wide(b) };
    }
    i32::from(b != 0)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn mbtowc(pwc: *mut u16, s: *const u8, n: usize) -> i32 {
    // SAFETY: the caller's buffers.
    unsafe { to_wide(locale::current(), pwc, s, n) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _mbtowc_l(pwc: *mut u16, s: *const u8, n: usize, l: *const LocaleT) -> i32 {
    // SAFETY: the caller's buffers.
    unsafe { to_wide(locale::of(l), pwc, s, n) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn mblen(s: *const u8, n: usize) -> i32 {
    // SAFETY: the caller's string.
    unsafe { to_wide(locale::current(), core::ptr::null_mut(), s, n) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _mblen_l(s: *const u8, n: usize, l: *const LocaleT) -> i32 {
    // SAFETY: the caller's string.
    unsafe { to_wide(locale::of(l), core::ptr::null_mut(), s, n) }
}

/// `wctomb` in locale `l`.
///
/// # Safety
/// `s` is null or has room for a character.
unsafe fn to_narrow(l: &locale::Locale, s: *mut u8, wc: u16) -> i32 {
    if s.is_null() {
        return 0;
    }
    match l.wide_to_mb(wc) {
        Some(b) => {
            // SAFETY: the caller's buffer.
            unsafe { *s = b };
            1
        }
        None => {
            // In a locale, Windows's conversion writes its default
            // character first.
            if !l.is_c_ctype() {
                // SAFETY: the caller's buffer.
                unsafe { *s = b'?' };
            }
            set_errno(EILSEQ);
            -1
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn wctomb(s: *mut u8, wc: u16) -> i32 {
    // SAFETY: the caller's buffer.
    unsafe { to_narrow(locale::current(), s, wc) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wctomb_l(s: *mut u8, wc: u16, l: *const LocaleT) -> i32 {
    // SAFETY: the caller's buffer.
    unsafe { to_narrow(locale::of(l), s, wc) }
}

/// `btowc`: EOF is WEOF; other values convert their low byte.
#[unsafe(no_mangle)]
pub extern "C" fn btowc(c: i32) -> u16 {
    if c == -1 { WEOF } else { locale::current().mb_to_wide(c as u8) }
}

/// `wctob`: the byte as a (signed) `char`, so 0xFF is -1 like EOF; -1 for
/// a character without one.
#[unsafe(no_mangle)]
pub extern "C" fn wctob(wc: u16) -> i32 {
    locale::current().wide_to_mb(wc).map_or(-1, |b| i32::from(b as i8))
}

/// `mbstowcs` in locale `l`.
///
/// # Safety
/// `src` is a string; `dst` is null or has room for `n` characters.
unsafe fn mbs_to_wcs(l: &locale::Locale, dst: *mut u16, src: *const u8, n: usize) -> usize {
    // SAFETY: the caller's string.
    let s = unsafe { crate::sys::cstr(src) };
    if dst.is_null() {
        return s.len();
    }
    let mut k = 0;
    while k < n {
        let b = s.get(k).copied().unwrap_or(0);
        // SAFETY: k < n.
        unsafe { *dst.add(k) = l.mb_to_wide(b) };
        if b == 0 {
            return k;
        }
        k += 1;
    }
    k
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn mbstowcs(dst: *mut u16, src: *const u8, n: usize) -> usize {
    // SAFETY: the caller's buffers.
    unsafe { mbs_to_wcs(locale::current(), dst, src, n) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _mbstowcs_l(dst: *mut u16, src: *const u8, n: usize, l: *const LocaleT) -> usize {
    // SAFETY: the caller's buffers.
    unsafe { mbs_to_wcs(locale::of(l), dst, src, n) }
}

/// `wcstombs` in locale `l`: -1 with EILSEQ at a character without a byte
/// (what came before it is written). Only counting (a null `dst`), msvcrt
/// counts such characters as if they converted.
///
/// # Safety
/// `src` is a wide string; `dst` is null or has room for `n` bytes.
unsafe fn wcs_to_mbs(l: &locale::Locale, dst: *mut u8, src: *const u16, n: usize) -> usize {
    let mut i = 0;
    loop {
        // SAFETY: the caller's string, up to its NUL.
        let w = unsafe { *src.add(i) };
        if dst.is_null() {
            if w == 0 {
                return i;
            }
            if l.wide_to_mb(w).is_none() && state::ucrt() {
                set_errno(EILSEQ);
                return ERROR;
            }
            i += 1;
            continue;
        }
        if i >= n {
            return i;
        }
        let Some(b) = l.wide_to_mb(w) else {
            set_errno(EILSEQ);
            return ERROR;
        };
        // SAFETY: i < n.
        unsafe { *dst.add(i) = b };
        if w == 0 {
            return i;
        }
        i += 1;
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn wcstombs(dst: *mut u8, src: *const u16, n: usize) -> usize {
    // SAFETY: the caller's buffers.
    unsafe { wcs_to_mbs(locale::current(), dst, src, n) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wcstombs_l(dst: *mut u8, src: *const u16, n: usize, l: *const LocaleT) -> usize {
    // SAFETY: the caller's buffers.
    unsafe { wcs_to_mbs(locale::of(l), dst, src, n) }
}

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
        unsafe { *pwc = locale::current().mb_to_wide(b) };
    }
    usize::from(b != 0)
}

/// `wcrtomb`: the multibyte form of `wc` at `s`: one byte (a null `s` only
/// asks for the length, 1), or -1 with EILSEQ for a character without one.
///
/// # Safety
/// `s` is null or has room for a multibyte character.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wcrtomb(s: *mut u8, wc: u16, _ps: *mut u8) -> usize {
    if s.is_null() {
        return 1;
    }
    match locale::current().wide_to_mb(wc) {
        Some(b) => {
            // SAFETY: the caller's buffer.
            unsafe { *s = b };
            1
        }
        None => {
            set_errno(EILSEQ);
            ERROR
        }
    }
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
    let l = locale::current();
    let mut n = 0;
    while n < len {
        // SAFETY: inside the string, up to its NUL.
        let b = unsafe { *p };
        // SAFETY: `n` is below `len`, which `dst` has room for.
        unsafe { *dst.add(n) = l.mb_to_wide(b) };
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

/// `wcsrtombs`: the reverse of [`mbsrtowcs`]; -1 with EILSEQ at a
/// character without a byte (`*src` is left at it).
///
/// # Safety
/// `src` points to a pointer to a wide string; `dst` is null or has room
/// for `len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wcsrtombs(dst: *mut u8, src: *mut *const u16, len: usize, _ps: *mut u8) -> usize {
    // SAFETY: the caller's pointer to a string.
    let mut p = unsafe { *src };
    let l = locale::current();
    let mut n = 0;
    loop {
        if !dst.is_null() && n >= len {
            break;
        }
        // SAFETY: inside the string, up to its NUL.
        let w = unsafe { *p };
        let Some(b) = l.wide_to_mb(w) else {
            set_errno(EILSEQ);
            if !dst.is_null() {
                // SAFETY: the caller's pointer.
                unsafe { *src = p };
            }
            return ERROR;
        };
        if !dst.is_null() {
            // SAFETY: n < len.
            unsafe { *dst.add(n) = b };
        }
        if w == 0 {
            if !dst.is_null() {
                // SAFETY: the caller's pointer.
                unsafe { *src = core::ptr::null() };
            }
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
