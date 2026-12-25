//! Giving a string to the caller's buffer, in the ways the Win32 functions
//! do. `T` is `u8` for an A function, `u16` for a W one.

use crate::error::{ERROR_INVALID_PARAMETER, SetLastError};

pub const ERROR_INSUFFICIENT_BUFFER: u32 = 122;

/// Copies `s` and a NUL.
///
/// # Safety
/// `buf` has room for them.
unsafe fn copy<T: Copy + Default>(s: &[T], buf: *mut T) {
    // SAFETY: the caller's contract.
    unsafe {
        core::ptr::copy_nonoverlapping(s.as_ptr(), buf, s.len());
        buf.add(s.len()).write(T::default());
    }
}

/// As GetSystemDirectory: the length of `s`, or if the buffer is too short
/// (nothing is written then) what it must hold, the NUL included. The last
/// error is left alone.
///
/// # Safety
/// `buf` is null or has `size` units.
pub unsafe fn length<T: Copy + Default>(s: &[T], buf: *mut T, size: u32) -> u32 {
    if buf.is_null() || s.len() >= size as usize {
        return s.len() as u32 + 1;
    }
    // SAFETY: it fits.
    unsafe { copy(s, buf) };
    s.len() as u32
}

/// As the locale functions: the length of `s` with its NUL; size 0 asks for
/// it, and a buffer that is too short is ERROR_INSUFFICIENT_BUFFER.
///
/// # Safety
/// `buf` has `size` units.
pub unsafe fn counted<T: Copy + Default>(s: &[T], buf: *mut T, size: i32) -> i32 {
    let n = s.len() as i32 + 1;
    if size == 0 {
        return n;
    }
    if size < 0 || buf.is_null() {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    }
    if size < n {
        SetLastError(ERROR_INSUFFICIENT_BUFFER);
        return 0;
    }
    // SAFETY: it fits.
    unsafe { copy(s, buf) };
    n
}

/// As GetComputerName: `*size` is the buffer's size, and becomes the length
/// of `s`, or if it does not fit what the buffer must hold, the NUL
/// included; the last error is then `too_short`.
///
/// # Safety
/// `size` is writable; `buf` is null or has `*size` units.
pub unsafe fn sized<T: Copy + Default>(s: &[T], buf: *mut T, size: *mut u32, too_short: u32) -> i32 {
    // SAFETY: the caller's contract.
    unsafe {
        let have = size.read_unaligned() as usize;
        if buf.is_null() || have <= s.len() {
            size.write_unaligned(s.len() as u32 + 1);
            SetLastError(too_short);
            return 0;
        }
        copy(s, buf);
        size.write_unaligned(s.len() as u32);
    }
    1
}
