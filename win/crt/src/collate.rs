//! Locale-dependent string comparison: `strcoll`, `_stricoll`, `strxfrm`
//! and their wide, counted and `_l` forms.
//!
//! In the C locale `strcoll` is `strcmp` (-1, 0 or 1), `_stricoll` the
//! difference of the first two characters that differ after ASCII
//! lowering, and `strxfrm` a copy. In a locale, both runtimes compare with
//! `CompareString(SORT_STRINGSORT)` (the hyphen and apostrophe weigh as
//! symbols; NORM_IGNORECASE for the `i` forms) and `strxfrm` gives the
//! `LCMapString(LCMAP_SORTKEY)` key, a word-sort key, as bytes (`wcsxfrm`
//! one byte per wide character): both through
//! [`opos_rtl::nls::collate`]. A buffer too small for the key gets an
//! empty string, ERANGE and the length needed.

use crate::locale::{self, LocaleT};
use crate::state::{ERANGE, set_errno};
use alloc::vec::Vec;
use core::ffi::c_char;
use opos_rtl::nls::collate::{self, Flags};

fn sign(o: core::cmp::Ordering) -> i32 {
    o as i32
}

fn lower(c: u32) -> u32 {
    if (0x41..=0x5A).contains(&c) { c + 0x20 } else { c }
}

/// The C locale's comparison: the sign of the first difference, or with
/// `fold` the difference itself after lowering.
fn c_compare(a: &[u32], b: &[u32], fold: bool) -> i32 {
    let at = |s: &[u32], i: usize| s.get(i).copied().unwrap_or(0);
    for i in 0..=a.len().max(b.len()) {
        let (x, y) = (at(a, i), at(b, i));
        if fold {
            let (x, y) = (lower(x), lower(y));
            if x != y {
                return x as i32 - y as i32;
            }
        } else if x != y {
            return sign(x.cmp(&y));
        }
    }
    0
}

/// Compares in locale `l`; `wide` units are UTF-16, narrow ones bytes of
/// the collation code page.
fn compare(l: &locale::Locale, a: &[u32], b: &[u32], wide: bool, ignore_case: bool) -> i32 {
    let Some((table, cp)) = l.collate else { return c_compare(a, b, ignore_case) };
    let to_wide = |s: &[u32]| -> Vec<u16> { s.iter().map(|&c| if wide { c as u16 } else { opos_rtl::nls::sb_to_wide(cp, c as u8) }).collect() };
    sign(collate::compare(&to_wide(a), &to_wide(b), table, Flags { string_sort: true, ignore_case }))
}

/// # Safety
/// Strings readable up to their NUL or `n` units.
unsafe fn coll<C: Copy + Into<Unit>>(l: *const LocaleT, a: *const C, b: *const C, n: usize, wide: bool, ignore_case: bool) -> i32 {
    // SAFETY: the caller's contract.
    let (a, b) = unsafe { (units_of(a, n), units_of(b, n)) };
    compare(locale::of(l), &a, &b, wide, ignore_case)
}

macro_rules! coll {
    ($($name:ident $lname:ident ($t:ty, $wide:expr, $icase:expr);)*) => {$(
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $name(a: *const $t, b: *const $t) -> i32 {
            // SAFETY: the caller's strings.
            unsafe { coll(core::ptr::null(), a, b, usize::MAX, $wide, $icase) }
        }
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $lname(a: *const $t, b: *const $t, l: *const LocaleT) -> i32 {
            // SAFETY: the caller's strings.
            unsafe { coll(l, a, b, usize::MAX, $wide, $icase) }
        }
    )*};
}

macro_rules! ncoll {
    ($($name:ident $lname:ident ($t:ty, $wide:expr, $icase:expr);)*) => {$(
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $name(a: *const $t, b: *const $t, n: usize) -> i32 {
            // SAFETY: the caller's strings.
            unsafe { coll(core::ptr::null(), a, b, n, $wide, $icase) }
        }
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $lname(a: *const $t, b: *const $t, n: usize, l: *const LocaleT) -> i32 {
            // SAFETY: the caller's strings.
            unsafe { coll(l, a, b, n, $wide, $icase) }
        }
    )*};
}

coll! {
    strcoll _strcoll_l (c_char, false, false);
    _stricoll _stricoll_l (c_char, false, true);
    wcscoll _wcscoll_l (u16, true, false);
    _wcsicoll _wcsicoll_l (u16, true, true);
}

ncoll! {
    _strncoll _strncoll_l (c_char, false, false);
    _strnicoll _strnicoll_l (c_char, false, true);
    _wcsncoll _wcsncoll_l (u16, true, false);
    _wcsnicoll _wcsnicoll_l (u16, true, true);
}

impl From<c_char> for Unit {
    fn from(c: c_char) -> Unit {
        Unit(u32::from(c as u8))
    }
}

/// A narrow unit read as unsigned.
#[derive(Clone, Copy)]
struct Unit(u32);


/// The transformed form of `s` in locale `l`: a copy in the C locale, else
/// the sort key without its final NUL.
fn transform(l: &locale::Locale, s: &[u32], wide: bool) -> Vec<u32> {
    let Some((table, cp)) = l.collate else { return s.to_vec() };
    let w: Vec<u16> = s.iter().map(|&c| if wide { c as u16 } else { opos_rtl::nls::sb_to_wide(cp, c as u8) }).collect();
    let mut key = Vec::new();
    collate::sort_key(&w, table, Flags::default(), &mut key);
    key.pop();
    key.into_iter().map(u32::from).collect()
}

/// # Safety
/// `s` is a string; `d` is null or has `n` units.
unsafe fn xfrm<C: Copy + Into<Unit>>(l: *const LocaleT, d: *mut C, s: *const C, n: usize, wide: bool, make: impl Fn(u32) -> C, zero: C) -> usize {
    // SAFETY: the caller's string.
    let src = unsafe { units_of(s, usize::MAX) };
    let loc = locale::of(l);
    let out = transform(loc, &src, wide);
    if loc.collate.is_none() && out.len() >= n {
        // The C locale copies what fits (no terminator).
        for (i, &c) in out.iter().take(n).enumerate() {
            // SAFETY: below `n`.
            unsafe { *d.add(i) = make(c) };
        }
        return out.len();
    }
    if out.len() < n {
        for (i, &c) in out.iter().enumerate() {
            // SAFETY: below `n`.
            unsafe { *d.add(i) = make(c) };
        }
        // SAFETY: as above.
        unsafe { *d.add(out.len()) = zero };
    } else if loc.collate.is_some() && n > 0 {
        // SAFETY: n > 0.
        unsafe { *d = zero };
        set_errno(ERANGE);
    }
    out.len()
}

impl From<u16> for Unit {
    fn from(c: u16) -> Unit {
        Unit(u32::from(c))
    }
}

/// # Safety
/// Units readable up to their NUL or `n` units.
unsafe fn units_of<C: Copy + Into<Unit>>(s: *const C, n: usize) -> Vec<u32> {
    let mut v = Vec::new();
    for i in 0..n {
        // SAFETY: the caller's contract.
        let c: u32 = Into::<Unit>::into(unsafe { *s.add(i) }).0;
        if c == 0 {
            break;
        }
        v.push(c);
    }
    v
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn strxfrm(d: *mut c_char, s: *const c_char, n: usize) -> usize {
    // SAFETY: the caller's buffers.
    unsafe { xfrm(core::ptr::null(), d, s, n, false, |c| c as u8 as c_char, 0) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _strxfrm_l(d: *mut c_char, s: *const c_char, n: usize, l: *const LocaleT) -> usize {
    // SAFETY: the caller's buffers.
    unsafe { xfrm(l, d, s, n, false, |c| c as u8 as c_char, 0) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn wcsxfrm(d: *mut u16, s: *const u16, n: usize) -> usize {
    // SAFETY: the caller's buffers.
    unsafe { xfrm(core::ptr::null(), d, s, n, true, |c| c as u16, 0) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wcsxfrm_l(d: *mut u16, s: *const u16, n: usize, l: *const LocaleT) -> usize {
    // SAFETY: the caller's buffers.
    unsafe { xfrm(l, d, s, n, true, |c| c as u16, 0) }
}
