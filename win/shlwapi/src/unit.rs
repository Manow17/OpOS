//! One body for a function's A and W names.
//!
//! The body is generic over the unit of the caller's strings, takes them as
//! UTF-16 and writes the answer back in the caller's kind. The ANSI code
//! page has one byte for each character, so a place in a string is the same
//! place in both.

use alloc::vec::Vec;
use opos_rtl::nls;
use opos_shelltext::{from_ansi, narrow, put, put_ansi, to_ansi, wide};

/// The most units of a path with its NUL.
pub const MAX_PATH: usize = 260;

/// What a string is made of: u8 (ANSI) or u16.
pub trait Unit: Copy {
    /// The string as UTF-16, without its NUL; empty for null.
    ///
    /// # Safety
    /// `p` is null or a NUL-terminated string.
    unsafe fn text(p: *const Self) -> Vec<u16>;

    /// Writes `s` and a NUL.
    ///
    /// # Safety
    /// `to` takes `s.len() + 1` units.
    unsafe fn put(to: *mut Self, s: &[u16]);

    /// One character as UTF-16.
    fn wide(self) -> u16;
}

impl Unit for u16 {
    unsafe fn text(p: *const u16) -> Vec<u16> {
        // SAFETY: the caller's word.
        unsafe { wide(p) }.to_vec()
    }

    unsafe fn put(to: *mut u16, s: &[u16]) {
        // SAFETY: the caller's word.
        unsafe { put(to, s) };
    }

    fn wide(self) -> u16 {
        self
    }
}

impl Unit for u8 {
    unsafe fn text(p: *const u8) -> Vec<u16> {
        // SAFETY: the caller's word.
        from_ansi(unsafe { narrow(p) })
    }

    unsafe fn put(to: *mut u8, s: &[u16]) {
        // SAFETY: the caller's word.
        unsafe { put_ansi(to, &to_ansi(s)) };
    }

    fn wide(self) -> u16 {
        nls::sb_to_wide(nls::ANSI, self)
    }
}

/// Writes `s` if it fits in `size` units with its NUL; else what fits.
/// Whether all of it did.
///
/// # Safety
/// `to` is null or takes `size` units.
pub unsafe fn put_within<C: Unit>(to: *mut C, size: usize, s: &[u16]) -> bool {
    if !to.is_null() && size != 0 {
        // SAFETY: at most `size - 1` units and the NUL.
        unsafe { C::put(to, &s[..s.len().min(size - 1)]) };
    }
    s.len() < size
}

/// Defines pairs of exports, `NameA NameW = body(arguments) -> result;`,
/// where `C` in the types stands for the unit: u8 in the first, u16 in the
/// second.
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
pub(crate) use both;
