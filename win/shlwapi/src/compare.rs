//! The Str functions that compare and copy.
//!
//! StrCmp, StrCmpI and the N ones sort as the user's language does
//! (kernel32's CompareString, so `a` comes before `A`) and answer -1, 0 or
//! 1; the C ones take the units as numbers and answer the first two's
//! difference, with the ASCII letters lowered for the IC ones.
//! StrCmpLogicalW sorts digits as numbers, the one with more zeros in front
//! before its equal, at most 19 digits at a time. A null string is an empty
//! one.

use crate::sys::{CompareStringW, LocalAlloc};
use crate::unit::{Unit, both, put_within};
use alloc::vec::Vec;
use opos_rtl::nls::upper;

const LOCALE_USER_DEFAULT: u32 = 0x400;
const NORM_IGNORECASE: u32 = 0x1;
/// CompareString's answer for equal strings; one less or more else.
const CSTR_EQUAL: i32 = 2;

both! {
    StrCmpNA StrCmpNW = cmp_n(a: *const C, b: *const C, n: i32) -> i32;
    StrCmpNIA StrCmpNIW = cmp_n_i(a: *const C, b: *const C, n: i32) -> i32;
    StrCmpCA StrCmpCW = cmp_c(a: *const C, b: *const C) -> i32;
    StrCmpICA StrCmpICW = cmp_ic(a: *const C, b: *const C) -> i32;
    StrCmpNCA StrCmpNCW = cmp_nc(a: *const C, b: *const C, n: i32) -> i32;
    StrCmpNICA StrCmpNICW = cmp_nic(a: *const C, b: *const C, n: i32) -> i32;
    IntlStrEqWorkerA IntlStrEqWorkerW = intl_equal(exact_case: i32, a: *const C, b: *const C, n: i32) -> i32;
    StrIsIntlEqualA StrIsIntlEqualW = intl_equal(exact_case: i32, a: *const C, b: *const C, n: i32) -> i32;
    StrDupA StrDupW = duplicate(s: *const C) -> *mut C;
    StrNCatA StrNCatW = cat_n(to: *mut C, s: *const C, n: i32) -> *mut C;
    StrCatBuffA StrCatBuffW = cat_buffer(to: *mut C, s: *const C, units: i32) -> *mut C;
}

/// The order of two strings in the user's language.
fn order(a: &[u16], b: &[u16], flags: u32) -> i32 {
    // SAFETY: strings with their lengths.
    unsafe { CompareStringW(LOCALE_USER_DEFAULT, flags, a.as_ptr(), a.len() as i32, b.as_ptr(), b.len() as i32) - CSTR_EQUAL }
}

/// The first `n` units; all for a negative `n`.
fn first(mut s: Vec<u16>, n: i32) -> Vec<u16> {
    s.truncate(usize::try_from(n).unwrap_or(usize::MAX));
    s
}

/// The difference of the first two units that differ, a NUL at the ends.
fn difference(a: &[u16], b: &[u16], fold: fn(u16) -> i32) -> i32 {
    let mut a = a.iter().copied().chain([0]);
    let mut b = b.iter().copied().chain([0]);
    while let (Some(x), Some(y)) = (a.next(), b.next()) {
        if fold(x) != fold(y) {
            return fold(x) - fold(y);
        }
    }
    0
}

fn plain(c: u16) -> i32 {
    c.into()
}

fn lowered(c: u16) -> i32 {
    u8::try_from(c).map_or(c, |c| c.to_ascii_lowercase().into()).into()
}

unsafe fn cmp_n<C: Unit>(a: *const C, b: *const C, n: i32) -> i32 {
    // SAFETY: the caller's strings.
    unsafe { order(&first(C::text(a), n), &first(C::text(b), n), 0) }
}

unsafe fn cmp_n_i<C: Unit>(a: *const C, b: *const C, n: i32) -> i32 {
    // SAFETY: the caller's strings.
    unsafe { order(&first(C::text(a), n), &first(C::text(b), n), NORM_IGNORECASE) }
}

unsafe fn cmp_c<C: Unit>(a: *const C, b: *const C) -> i32 {
    // SAFETY: the caller's strings.
    unsafe { difference(&C::text(a), &C::text(b), plain) }
}

unsafe fn cmp_ic<C: Unit>(a: *const C, b: *const C) -> i32 {
    // SAFETY: the caller's strings.
    unsafe { difference(&C::text(a), &C::text(b), lowered) }
}

unsafe fn cmp_nc<C: Unit>(a: *const C, b: *const C, n: i32) -> i32 {
    // SAFETY: the caller's strings.
    unsafe { difference(&first(C::text(a), n), &first(C::text(b), n), plain) }
}

unsafe fn cmp_nic<C: Unit>(a: *const C, b: *const C, n: i32) -> i32 {
    // SAFETY: the caller's strings.
    unsafe { difference(&first(C::text(a), n), &first(C::text(b), n), lowered) }
}

unsafe fn intl_equal<C: Unit>(exact_case: i32, a: *const C, b: *const C, n: i32) -> i32 {
    // SAFETY: the caller's strings.
    let same = unsafe { order(&first(C::text(a), n), &first(C::text(b), n), if exact_case != 0 { 0 } else { NORM_IGNORECASE }) == 0 };
    i32::from(same)
}

/// StrCmpW: the order of two strings.
///
/// # Safety
/// The strings are null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrCmpW(a: *const u16, b: *const u16) -> i32 {
    // SAFETY: the caller's strings.
    unsafe { order(&u16::text(a), &u16::text(b), 0) }
}

/// StrCmpIW: the order of two strings of any case.
///
/// # Safety
/// The strings are null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrCmpIW(a: *const u16, b: *const u16) -> i32 {
    // SAFETY: the caller's strings.
    unsafe { order(&u16::text(a), &u16::text(b), NORM_IGNORECASE) }
}

/// Digits that make one number for StrCmpLogicalW; more are the next one.
const NUMBER: usize = 19;

/// A name whose digits, sorted one by one, are in the order of the numbers:
/// each number has a `9` in front for every digit after its first and then a
/// `0` (so longer ones come later), and behind it a `0` for every zero it
/// began with and then a `9` (so more of them come first). The same order as
/// Windows's for 300,000 random pairs.
fn counted(s: &[u16]) -> Vec<u16> {
    let (zero, nine) = (u16::from(b'0'), u16::from(b'9'));
    let digit = |c: &u16| (zero..=nine).contains(c);
    let mut out = Vec::with_capacity(s.len() * 2);
    for run in s.chunk_by(|a, b| digit(a) == digit(b)) {
        if !digit(&run[0]) {
            out.extend(run);
            continue;
        }
        for number in run.chunks(NUMBER) {
            let zeros = number[..number.len() - 1].iter().take_while(|&&c| c == zero).count();
            let digits = &number[zeros..];
            out.extend(core::iter::repeat_n(nine, digits.len() - 1));
            out.push(zero);
            out.extend(digits);
            out.extend(core::iter::repeat_n(zero, zeros));
            out.push(nine);
        }
    }
    out
}

/// StrCmpLogicalW: the order of two names as people count: `a2`, `a10`.
///
/// # Safety
/// The strings are null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrCmpLogicalW(a: *const u16, b: *const u16) -> i32 {
    // SAFETY: the caller's strings.
    unsafe { order(&counted(&u16::text(a)), &counted(&u16::text(b)), NORM_IGNORECASE) }
}

/// ChrCmpIW: 0 if two characters differ at most in case.
#[unsafe(no_mangle)]
pub extern "system" fn ChrCmpIW(a: u16, b: u16) -> i32 {
    if upper(a) == upper(b) { 0 } else { order(&[a], &[b], NORM_IGNORECASE) }
}

/// ChrCmpIA: 0 if two characters differ at most in case.
#[unsafe(no_mangle)]
pub extern "system" fn ChrCmpIA(a: u16, b: u16) -> i32 {
    ChrCmpIW((a as u8).wide(), (b as u8).wide())
}

/// A copy for LocalFree; null for null.
unsafe fn duplicate<C: Unit>(s: *const C) -> *mut C {
    if s.is_null() {
        return core::ptr::null_mut();
    }
    // SAFETY: the caller's string; the new block takes it with its NUL.
    unsafe {
        let text = C::text(s);
        let to: *mut C = LocalAlloc(0, (text.len() + 1) * size_of::<C>()).cast();
        if !to.is_null() {
            C::put(to, &text);
        }
        to
    }
}

/// Appends at most `n - 1` units.
unsafe fn cat_n<C: Unit>(to: *mut C, s: *const C, n: i32) -> *mut C {
    if !to.is_null() {
        // SAFETY: the caller's word: `to` takes `n` units more.
        unsafe { put_within(to.add(C::text(to).len()), usize::try_from(n).unwrap_or(0), &C::text(s)) };
    }
    to
}

/// Appends what fits in a buffer of `units` in all.
unsafe fn cat_buffer<C: Unit>(to: *mut C, s: *const C, units: i32) -> *mut C {
    if !to.is_null() {
        // SAFETY: the caller's word: `to` takes `units` units.
        unsafe {
            let used = C::text(to).len();
            put_within(to.add(used), usize::try_from(units).unwrap_or(0).saturating_sub(used), &C::text(s));
        }
    }
    to
}

/// StrCpyW: copies a string.
///
/// # Safety
/// `to` is null or takes the string, which is null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrCpyW(to: *mut u16, s: *const u16) -> *mut u16 {
    if !to.is_null() && !s.is_null() {
        // SAFETY: the caller's word.
        unsafe { u16::put(to, &u16::text(s)) };
    }
    to
}

/// StrCpyNW: copies what fits in `units` units with its NUL.
///
/// # Safety
/// `to` is null or takes `units` units; `s` is null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrCpyNW(to: *mut u16, s: *const u16, units: i32) -> *mut u16 {
    // SAFETY: the caller's word.
    unsafe { put_within(to, usize::try_from(units).unwrap_or(0), &u16::text(s)) };
    to
}

/// StrCatW: appends a string.
///
/// # Safety
/// `to` is null or takes both strings.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrCatW(to: *mut u16, s: *const u16) -> *mut u16 {
    if !to.is_null() {
        // SAFETY: the caller's word.
        unsafe { u16::put(to.add(u16::text(to).len()), &u16::text(s)) };
    }
    to
}

/// StrCatChainW: appends at place `at` what fits in a buffer of `units`
/// units; the place of the new end.
///
/// # Safety
/// `to` takes `units` units; `s` is null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrCatChainW(to: *mut u16, units: u32, at: u32, s: *const u16) -> u32 {
    if to.is_null() || at >= units {
        return at;
    }
    // SAFETY: the caller's word.
    unsafe {
        let s = u16::text(s);
        put_within(to.add(at as usize), (units - at) as usize, &s);
        at + (s.len() as u32).min(units - at - 1)
    }
}
