//! The programs' strings, and ANSI text from and to UTF-16.

use crate::nt::{MultiByteToWideChar, WideCharToMultiByte};
use alloc::vec;
use alloc::vec::Vec;

/// The ANSI code page (CP_ACP).
const CP_ACP: u32 = 0;

/// A NUL-terminated wide string (none: empty).
///
/// # Safety
/// `p` is null or points at a NUL-terminated string.
pub unsafe fn wstr<'a>(p: *const u16) -> &'a [u16] {
    if p.is_null() {
        return &[];
    }
    let mut n = 0;
    // SAFETY: the caller's contract.
    unsafe {
        while *p.add(n) != 0 {
            n += 1;
        }
        core::slice::from_raw_parts(p, n)
    }
}

/// `len` ANSI bytes as UTF-16.
///
/// # Safety
/// `p` points at `len` readable bytes (or `len` is 0).
pub unsafe fn a2w_n(p: *const u8, len: usize) -> Vec<u16> {
    if len == 0 {
        return Vec::new();
    }
    let len = len.min(i32::MAX as usize) as i32;
    // SAFETY: the caller's contract; the output is sized by the first call.
    unsafe {
        let n = MultiByteToWideChar(CP_ACP, 0, p, len, core::ptr::null_mut(), 0);
        let mut out = vec![0u16; n.max(0) as usize];
        MultiByteToWideChar(CP_ACP, 0, p, len, out.as_mut_ptr(), n);
        out
    }
}

/// A NUL-terminated ANSI string (none: empty) as UTF-16, without the NUL.
///
/// # Safety
/// `p` is null or points at a NUL-terminated string.
pub unsafe fn astr(p: *const u8) -> Vec<u16> {
    if p.is_null() {
        return Vec::new();
    }
    let mut n = 0;
    // SAFETY: the caller's contract.
    unsafe {
        while *p.add(n) != 0 {
            n += 1;
        }
        a2w_n(p, n)
    }
}

/// UTF-16 as ANSI bytes.
pub fn w2a(w: &[u16]) -> Vec<u8> {
    if w.is_empty() {
        return Vec::new();
    }
    let len = w.len().min(i32::MAX as usize) as i32;
    // SAFETY: the output is sized by the first call.
    unsafe {
        let n = WideCharToMultiByte(CP_ACP, 0, w.as_ptr(), len, core::ptr::null_mut(), 0, core::ptr::null(), core::ptr::null_mut());
        let mut out = vec![0u8; n.max(0) as usize];
        WideCharToMultiByte(CP_ACP, 0, w.as_ptr(), len, out.as_mut_ptr(), n, core::ptr::null(), core::ptr::null_mut());
        out
    }
}

pub fn units(b: &[u8]) -> Vec<u16> {
    b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect()
}

pub fn bytes(w: &[u16]) -> Vec<u8> {
    w.iter().flat_map(|c| c.to_le_bytes()).collect()
}
