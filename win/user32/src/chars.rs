//! Characters one by one: CharUpper and CharLower, CharNext and CharPrev,
//! and the OEM code page's (OemToChar, CharToOem).
//!
//! A pointer below 0x10000 is a character itself, as Windows has it.

use crate::sys::*;
use alloc::vec::Vec;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn LCMapStringEx(locale: *const u16, flags: u32, from: *const u16, n: i32, to: *mut u16, room: i32, version: usize, reserved: usize, sort: isize) -> i32;
    fn MultiByteToWideChar(page: u32, flags: u32, from: *const u8, n: i32, to: *mut u16, room: i32) -> i32;
    fn WideCharToMultiByte(page: u32, flags: u32, from: *const u16, n: i32, to: *mut u8, room: i32, default: *const u8, used: *mut i32) -> i32;
}

const LCMAP_LOWERCASE: u32 = 0x100;
const LCMAP_UPPERCASE: u32 = 0x200;
const CP_OEMCP: u32 = 1;

/// Maps `n` units in place.
///
/// # Safety
/// `s` has `n` units.
unsafe fn map(s: *mut u16, n: usize, flag: u32) {
    // SAFETY: the caller's units, read before they are written.
    unsafe {
        let from = core::slice::from_raw_parts(s, n).to_vec();
        if !from.is_empty() {
            LCMapStringEx([0u16].as_ptr(), flag, from.as_ptr(), n as i32, s, n as i32, 0, 0, 0);
        }
    }
}

/// # Safety
/// `s` is a character or a terminated string.
unsafe fn map_wide(s: usize, flag: u32) -> usize {
    if s < 0x10000 {
        let mut c = s as u16;
        // SAFETY: one unit.
        unsafe { map(&mut c, 1, flag) };
        return usize::from(c);
    }
    // SAFETY: the caller's string.
    unsafe { map(s as *mut u16, wide_z(s as *const u16).len(), flag) };
    s
}

/// Maps `n` bytes in place, if they are as many afterwards.
///
/// # Safety
/// `s` has `n` bytes.
unsafe fn map_bytes(s: *mut u8, n: usize, flag: u32) {
    // SAFETY: the caller's bytes.
    let bytes = unsafe { core::slice::from_raw_parts_mut(s, n) };
    let mut w = to_wide(bytes);
    // SAFETY: our own units.
    unsafe { map(w.as_mut_ptr(), w.len(), flag) };
    let a = to_ansi(&w);
    if a.len() == n {
        bytes.copy_from_slice(&a);
    }
}

/// # Safety
/// `s` is a character or a terminated string.
unsafe fn map_ansi(s: usize, flag: u32) -> usize {
    if s < 0x10000 {
        let mut c = s as u8;
        // SAFETY: one byte.
        unsafe { map_bytes(&mut c, 1, flag) };
        return usize::from(c);
    }
    // SAFETY: the caller's string.
    unsafe { map_bytes(s as *mut u8, bytes_z(s as *const u8).len(), flag) };
    s
}

/// The functions for one case: whole strings and counted ones.
macro_rules! case {
    ($flag:expr, $w:ident, $a:ident, $bw:ident, $ba:ident) => {
        /// # Safety
        /// `s` is a character or a terminated string.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $w(s: usize) -> usize {
            // SAFETY: forwarded.
            unsafe { map_wide(s, $flag) }
        }

        /// # Safety
        /// `s` is a character or a terminated string.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $a(s: usize) -> usize {
            // SAFETY: forwarded.
            unsafe { map_ansi(s, $flag) }
        }

        /// # Safety
        /// `s` has `n` characters.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $bw(s: *mut u16, n: u32) -> u32 {
            if s.is_null() {
                return 0;
            }
            // SAFETY: the caller's units.
            unsafe { map(s, n as usize, $flag) };
            n
        }

        /// # Safety
        /// `s` has `n` bytes.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $ba(s: *mut u8, n: u32) -> u32 {
            if s.is_null() {
                return 0;
            }
            // SAFETY: the caller's bytes.
            unsafe { map_bytes(s, n as usize, $flag) };
            n
        }
    };
}

case!(LCMAP_UPPERCASE, CharUpperW, CharUpperA, CharUpperBuffW, CharUpperBuffA);
case!(LCMAP_LOWERCASE, CharLowerW, CharLowerA, CharLowerBuffW, CharLowerBuffA);

/// # Safety
/// `s` is a terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CharNextW(s: *const u16) -> *const u16 {
    // SAFETY: the caller's string; its end is not passed.
    unsafe { if s.is_null() || s.read() == 0 { s } else { s.add(1) } }
}

/// # Safety
/// `s` is a terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CharNextA(s: *const u8) -> *const u8 {
    // SAFETY: as above.
    unsafe { if s.is_null() || s.read() == 0 { s } else { s.add(1) } }
}

/// # Safety
/// `s` points into the string that begins at `start`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CharPrevW(start: *const u16, s: *const u16) -> *const u16 {
    if s > start { s.wrapping_sub(1) } else { start }
}

/// # Safety
/// `s` points into the string that begins at `start`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CharPrevA(start: *const u8, s: *const u8) -> *const u8 {
    if s > start { s.wrapping_sub(1) } else { start }
}

/// `n` bytes of the OEM code page as UTF-16.
unsafe fn from_oem(s: *const u8, n: usize) -> Vec<u16> {
    let mut w = alloc::vec![0u16; n];
    // SAFETY: the caller's bytes, a buffer of as many units.
    let k = if n == 0 { 0 } else { unsafe { MultiByteToWideChar(CP_OEMCP, 0, s, n as i32, w.as_mut_ptr(), n as i32) } };
    w.truncate(k.max(0) as usize);
    w
}

/// `n` units in the OEM code page.
unsafe fn oem_from(s: &[u16]) -> Vec<u8> {
    let mut b = alloc::vec![0u8; 2 * s.len()];
    // SAFETY: the units, a buffer of twice as many bytes.
    let k = if s.is_empty() { 0 } else { unsafe { WideCharToMultiByte(CP_OEMCP, 0, s.as_ptr(), s.len() as i32, b.as_mut_ptr(), b.len() as i32, core::ptr::null(), core::ptr::null_mut()) } };
    b.truncate(k.max(0) as usize);
    b
}

/// Copies `n` bytes through `f`, which gives as many.
macro_rules! convert {
    ($whole:ident, $part:ident, $from:ty, $to:ty, $len:ident, $f:expr) => {
        /// # Safety
        /// `from` has `n` characters, `to` room for them.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $part(from: *const $from, to: *mut $to, n: u32) -> i32 {
            if from.is_null() || to.is_null() {
                return 0;
            }
            let n = n as usize;
            // SAFETY: the caller's buffers; no more than `n` is written.
            unsafe {
                let out: Vec<$to> = $f(from, n);
                core::ptr::copy_nonoverlapping(out.as_ptr(), to, out.len().min(n));
            }
            1
        }

        /// # Safety
        /// `from` is a terminated string, `to` has room for it.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $whole(from: *const $from, to: *mut $to) -> i32 {
            // SAFETY: forwarded, with the string's end.
            unsafe { $part(from, to, $len(from).len() as u32 + 1) }
        }
    };
}

convert!(OemToCharA, OemToCharBuffA, u8, u8, bytes_z, |s, n| to_ansi(&from_oem(s, n)));
convert!(OemToCharW, OemToCharBuffW, u8, u16, bytes_z, |s, n| from_oem(s, n));
convert!(CharToOemA, CharToOemBuffA, u8, u8, bytes_z, |s, n| oem_from(&to_wide(core::slice::from_raw_parts(s, n))));
convert!(CharToOemW, CharToOemBuffW, u16, u8, wide_z, |s, n| oem_from(core::slice::from_raw_parts(s, n)));
