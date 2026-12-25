//! The Str functions that look for something in a string, or cut at it.
//!
//! Measured on Windows 11: an empty text to look for is found nowhere; a
//! character looked for is never the NUL at the end; StrRStrI finds the last
//! place that starts before the given end, even if the text goes on past
//! it.

use crate::unit::{Unit, both};
use alloc::vec::Vec;
use core::ptr::null;
use opos_rtl::nls::upper;
use opos_shelltext::from_ansi;

both! {
    StrChrA StrChrW = chr(s: *const C, c: CharOf<C>) -> *const C;
    StrChrIA StrChrIW = chr_i(s: *const C, c: CharOf<C>) -> *const C;
    StrRChrA StrRChrW = rchr(s: *const C, end: *const C, c: CharOf<C>) -> *const C;
    StrRChrIA StrRChrIW = rchr_i(s: *const C, end: *const C, c: CharOf<C>) -> *const C;
    StrStrA StrStrW = strstr(s: *const C, what: *const C) -> *const C;
    StrStrIA StrStrIW = strstr_i(s: *const C, what: *const C) -> *const C;
    StrRStrIA StrRStrIW = strrstr_i(s: *const C, end: *const C, what: *const C) -> *const C;
    StrPBrkA StrPBrkW = pbrk(s: *const C, set: *const C) -> *const C;
    StrSpnA StrSpnW = spn(s: *const C, set: *const C) -> i32;
    StrCSpnA StrCSpnW = cspn(s: *const C, set: *const C) -> i32;
    StrCSpnIA StrCSpnIW = cspn_i(s: *const C, set: *const C) -> i32;
    StrTrimA StrTrimW = trim(s: *mut C, set: *const C) -> i32;
}

/// A character argument: WORD for the A functions, WCHAR for the W ones.
/// Both arrive as 16 bits.
#[repr(transparent)]
pub struct CharOf<C>(u16, core::marker::PhantomData<C>);

impl<C: Unit> CharOf<C> {
    fn wide(&self) -> u16 {
        if size_of::<C>() == 1 { from_ansi(&[self.0 as u8])[0] } else { self.0 }
    }
}

type Same = fn(u16, u16) -> bool;

fn exact(a: u16, b: u16) -> bool {
    a == b
}

fn any_case(a: u16, b: u16) -> bool {
    upper(a) == upper(b)
}

/// The place of a character.
fn char_in(s: &[u16], c: u16, same: Same) -> Option<usize> {
    s.iter().position(|&x| same(x, c))
}

/// Whether `s` has `what` at `at`.
fn at(s: &[u16], at: usize, what: &[u16], same: Same) -> bool {
    s.len() - at >= what.len() && s[at..].iter().zip(what).all(|(&x, &y)| same(x, y))
}

/// The first place of a text that is not empty.
fn text_in(s: &[u16], what: &[u16], same: Same) -> Option<usize> {
    if what.is_empty() { None } else { (0..s.len()).find(|&i| at(s, i, what, same)) }
}

/// The found place as a pointer.
///
/// # Safety
/// `i` is inside the string `s`.
unsafe fn pointer<C>(s: *const C, i: Option<usize>) -> *const C {
    // SAFETY: the caller's word.
    i.map_or(null(), |i| unsafe { s.add(i) })
}

unsafe fn chr<C: Unit>(s: *const C, c: CharOf<C>) -> *const C {
    // SAFETY: the caller's string.
    unsafe { pointer(s, char_in(&C::text(s), c.wide(), exact)) }
}

unsafe fn chr_i<C: Unit>(s: *const C, c: CharOf<C>) -> *const C {
    // SAFETY: the caller's string.
    unsafe { pointer(s, char_in(&C::text(s), c.wide(), any_case)) }
}

/// What of a string stands before `end`; all of it if that is null.
///
/// # Safety
/// `s` is null or NUL-terminated, `end` null or a place in it.
unsafe fn before<C: Unit>(s: *const C, end: *const C) -> usize {
    if end.is_null() { usize::MAX } else { (end as usize).saturating_sub(s as usize) / size_of::<C>() }
}

/// The last place of a character before `end`.
///
/// # Safety
/// As [`before`].
unsafe fn last_char<C: Unit>(s: *const C, end: *const C, c: u16, same: Same) -> *const C {
    // SAFETY: the caller's word.
    unsafe {
        let text = C::text(s);
        let text = &text[..before(s, end).min(text.len())];
        pointer(s, text.iter().rposition(|&x| same(x, c)))
    }
}

unsafe fn rchr<C: Unit>(s: *const C, end: *const C, c: CharOf<C>) -> *const C {
    // SAFETY: the caller's string and end.
    unsafe { last_char(s, end, c.wide(), exact) }
}

unsafe fn rchr_i<C: Unit>(s: *const C, end: *const C, c: CharOf<C>) -> *const C {
    // SAFETY: the caller's string and end.
    unsafe { last_char(s, end, c.wide(), any_case) }
}

unsafe fn strstr<C: Unit>(s: *const C, what: *const C) -> *const C {
    // SAFETY: the caller's strings.
    unsafe { pointer(s, text_in(&C::text(s), &C::text(what), exact)) }
}

unsafe fn strstr_i<C: Unit>(s: *const C, what: *const C) -> *const C {
    // SAFETY: the caller's strings.
    unsafe { pointer(s, text_in(&C::text(s), &C::text(what), any_case)) }
}

unsafe fn strrstr_i<C: Unit>(s: *const C, end: *const C, what: *const C) -> *const C {
    // SAFETY: the caller's strings and end.
    unsafe {
        let (text, what) = (C::text(s), C::text(what));
        let starts = before(s, end).min(text.len());
        pointer(s, if what.is_empty() { None } else { (0..starts).rfind(|&i| at(&text, i, &what, any_case)) })
    }
}

/// The place of the first character that is in `set`, or is not.
fn first_in(s: &[u16], set: &[u16], inside: bool, same: Same) -> Option<usize> {
    s.iter().position(|&c| set.iter().any(|&x| same(x, c)) == inside)
}

unsafe fn pbrk<C: Unit>(s: *const C, set: *const C) -> *const C {
    // SAFETY: the caller's strings.
    unsafe { pointer(s, first_in(&C::text(s), &C::text(set), true, exact)) }
}

/// How many characters at the start are all in `set`, or all not.
///
/// # Safety
/// Both are null or NUL-terminated.
unsafe fn span<C: Unit>(s: *const C, set: *const C, until: bool, same: Same) -> i32 {
    // SAFETY: the caller's word.
    let (s, set) = unsafe { (C::text(s), C::text(set)) };
    first_in(&s, &set, until, same).unwrap_or(s.len()) as i32
}

unsafe fn spn<C: Unit>(s: *const C, set: *const C) -> i32 {
    // SAFETY: the caller's strings.
    unsafe { span(s, set, false, exact) }
}

unsafe fn cspn<C: Unit>(s: *const C, set: *const C) -> i32 {
    // SAFETY: the caller's strings.
    unsafe { span(s, set, true, exact) }
}

unsafe fn cspn_i<C: Unit>(s: *const C, set: *const C) -> i32 {
    // SAFETY: the caller's strings.
    unsafe { span(s, set, true, any_case) }
}

/// Takes the characters of `set` off both ends. Whether there were any.
unsafe fn trim<C: Unit>(s: *mut C, set: *const C) -> i32 {
    if s.is_null() || set.is_null() {
        return 0;
    }
    // SAFETY: the caller's strings; `s` only gets shorter.
    unsafe {
        let (text, set) = (C::text(s), C::text(set));
        let inside = |c: &&u16| set.contains(c);
        let start = text.iter().take_while(inside).count();
        let end = text.len() - text[start..].iter().rev().take_while(inside).count();
        if end - start == text.len() {
            return 0;
        }
        C::put(s, &text[start..end]);
        1
    }
}

/// The first `n` units of a string, less if it ends before.
///
/// # Safety
/// `s` is null or readable up to its NUL or for `n` units.
unsafe fn first_units(s: *const u16, n: u32) -> Vec<u16> {
    if s.is_null() {
        return Vec::new();
    }
    // SAFETY: the caller's word; reading stops at the NUL.
    (0..n as usize).map(|i| unsafe { s.add(i).read() }).take_while(|&c| c != 0).collect()
}

/// A character in the first `n` units.
///
/// # Safety
/// As [`first_units`].
unsafe fn char_within(s: *const u16, c: u16, n: u32, same: Same) -> *const u16 {
    // SAFETY: the caller's word.
    unsafe { pointer(s, char_in(&first_units(s, n), c, same)) }
}

/// A text that starts in the first `n` units.
///
/// # Safety
/// `s` is null or readable up to its NUL or for as many units as the text
/// has after the first `n`; `what` is null or NUL-terminated.
unsafe fn text_within(s: *const u16, what: *const u16, n: u32, same: Same) -> *const u16 {
    // SAFETY: the caller's word.
    unsafe {
        let what = u16::text(what);
        let units = n.saturating_add(what.len() as u32).saturating_sub(1);
        pointer(s, text_in(&first_units(s, units), &what, same))
    }
}

/// StrChrNW: a character in the first `n` units.
///
/// # Safety
/// `s` is null or readable up to its NUL or for `n` units.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrChrNW(s: *const u16, c: u16, n: u32) -> *const u16 {
    // SAFETY: the caller's string.
    unsafe { char_within(s, c, n, exact) }
}

/// StrChrNIW: a character of either case in the first `n` units.
///
/// # Safety
/// As [`StrChrNW`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrChrNIW(s: *const u16, c: u16, n: u32) -> *const u16 {
    // SAFETY: the caller's string.
    unsafe { char_within(s, c, n, any_case) }
}

/// StrStrNW: a text that starts in the first `n` units.
///
/// # Safety
/// The strings are null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrStrNW(s: *const u16, what: *const u16, n: u32) -> *const u16 {
    // SAFETY: the caller's strings.
    unsafe { text_within(s, what, n, exact) }
}

/// StrStrNIW: a text of either case that starts in the first `n` units.
///
/// # Safety
/// The strings are null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrStrNIW(s: *const u16, what: *const u16, n: u32) -> *const u16 {
    // SAFETY: the caller's strings.
    unsafe { text_within(s, what, n, any_case) }
}
