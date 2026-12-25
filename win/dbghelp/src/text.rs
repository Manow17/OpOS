//! Strings of programs in the ANSI code page (u8) and in UTF-16 (u16).

use alloc::vec::Vec;
use opos_shelltext::{from_ansi, narrow, to_ansi, wide};

pub trait Unit: Copy + Default {
    /// A text in these units.
    fn of(text: &[u16]) -> Vec<Self>;
    /// The units of a NUL-terminated string; none for null.
    ///
    /// # Safety
    /// `p` is null or NUL-terminated.
    unsafe fn read(p: *const Self) -> Vec<u16>;
}

impl Unit for u8 {
    fn of(text: &[u16]) -> Vec<u8> {
        to_ansi(text)
    }
    unsafe fn read(p: *const u8) -> Vec<u16> {
        // SAFETY: the caller's word.
        from_ansi(unsafe { narrow(p) })
    }
}

impl Unit for u16 {
    fn of(text: &[u16]) -> Vec<u16> {
        text.to_vec()
    }
    unsafe fn read(p: *const u16) -> Vec<u16> {
        // SAFETY: the caller's word.
        unsafe { wide(p) }.to_vec()
    }
}

/// Fills `to` with the text, cut where it does not fit, and a NUL.
pub fn fill<T: Unit>(text: &[u16], to: &mut [T]) -> usize {
    let text = T::of(text);
    let n = text.len().min(to.len().saturating_sub(1));
    to[..n].copy_from_slice(&text[..n]);
    if let Some(end) = to.get_mut(n) {
        *end = T::default();
    }
    n
}

/// The text with a NUL, for a call.
pub fn ended<T: Unit>(text: &[u16]) -> Vec<T> {
    let mut text = T::of(text);
    text.push(T::default());
    text
}

fn letter(c: u16, exact: bool) -> u16 {
    if exact { c } else { opos_rtl::nls::upper(c) }
}

/// Whether a name fits a pattern with `*` and `?`.
pub fn fits(name: &[u16], pattern: &[u16], exact: bool) -> bool {
    let (star, any) = (u16::from(b'*'), u16::from(b'?'));
    let (mut n, mut p) = (0, 0);
    // Where the last star stood, and what it has taken in so far.
    let mut back = None;
    while n < name.len() {
        match pattern.get(p) {
            Some(&c) if c == star => {
                back = Some((p, n));
                p += 1;
            }
            Some(&c) if c == any || letter(c, exact) == letter(name[n], exact) => {
                n += 1;
                p += 1;
            }
            _ => {
                let Some((at, taken)) = back else { return false };
                back = Some((at, taken + 1));
                (p, n) = (at + 1, taken + 1);
            }
        }
    }
    pattern[p..].iter().all(|&c| c == star)
}
