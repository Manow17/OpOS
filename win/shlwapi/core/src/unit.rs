//! Strings in the ANSI code page (u8) and in UTF-16 (u16) alike, for
//! functions that come in both kinds.

use crate::{from_ansi, narrow, to_ansi, wide};
use alloc::vec::Vec;

/// What a string is made of.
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

/// Defines pairs of exports, `NameA NameW = body(arguments) -> result;`,
/// where `C` in the types stands for the unit: u8 in the first, u16 in the
/// second.
#[macro_export]
macro_rules! both {
    ($($a:ident $w:ident = $body:ident($($n:ident: $t:ty),*) $(-> $r:ty)?;)*) => {$(
        const _: () = {
            type C = u8;
            #[unsafe(no_mangle)]
            pub unsafe extern "system" fn $a($($n: $t),*) $(-> $r)? {
                // SAFETY: the caller's arguments, passed on.
                unsafe { $body::<C>($($n),*) }
            }
        };
        const _: () = {
            type C = u16;
            #[unsafe(no_mangle)]
            pub unsafe extern "system" fn $w($($n: $t),*) $(-> $r)? {
                // SAFETY: the caller's arguments, passed on.
                unsafe { $body::<C>($($n),*) }
            }
        };
    )*};
}
