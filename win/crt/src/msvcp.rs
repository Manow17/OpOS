//! What the C++ standard library DLL (msvcp140.dll, which programs ship)
//! imports of the C runtime and has no better place: a string length,
//! wide characters on narrow streams, the streams' buffer pointers.

use crate::stdio::{self, File};

/// WEOF.
const WEOF: u32 = 0xFFFF;

/// `__strncnt`: the length of `s`, at most `n`.
///
/// # Safety
/// `s` is readable up to its NUL or `n` characters.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __strncnt(s: *const u8, n: usize) -> usize {
    let mut i = 0;
    // SAFETY: the caller's contract.
    while i < n && unsafe { *s.add(i) } != 0 {
        i += 1;
    }
    i
}

/// `_lock_locales` and `_unlock_locales`: the locale is never changed
/// while threads run here, so there is nothing to hold.
#[unsafe(no_mangle)]
pub extern "C" fn _lock_locales() {}

/// See [`_lock_locales`].
#[unsafe(no_mangle)]
pub extern "C" fn _unlock_locales() {}

/// `fgetwc` on a narrow stream in the C locale: each byte is the
/// character of the same value.
///
/// # Safety
/// `file` is null or a stream.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fgetwc(file: *mut File) -> u32 {
    // SAFETY: the caller's stream.
    unsafe { stdio::with(file, WEOF, |f| { let c = stdio::getc(f); if c == stdio::EOF { WEOF } else { c as u32 } }) }
}

/// `ungetwc`: a character with a byte of its own goes back as that byte.
///
/// # Safety
/// `file` is null or a stream.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ungetwc(c: u32, file: *mut File) -> u32 {
    if c > 0xFF {
        return WEOF;
    }
    // SAFETY: the caller's stream.
    unsafe { stdio::with(file, WEOF, |f| if stdio::ungetc(c as i32, f) == stdio::EOF { WEOF } else { c }) }
}

/// The cells `_get_stream_buffer_pointers` hands out.
static mut STREAM_CELLS: [usize; 3] = [0; 3];

/// `_get_stream_buffer_pointers`: the C++ library's file buffers (the
/// `cin`, `cout` and `cerr` ones it makes when it starts) keep the addresses
/// of a stream's buffer pointers to read and write the stream's buffer
/// directly. A stream here has no such pointers, so they get three cells of
/// no meaning (and so iostreams do not go through the C streams' buffers);
/// what the C++ library does with them when it ends is harmless.
///
/// # Safety
/// The three out pointers are writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _get_stream_buffer_pointers(_file: *mut File, base: *mut *mut usize, ptr: *mut *mut usize, count: *mut *mut usize) -> i32 {
    // SAFETY: the caller's contract; the cells are for this only.
    unsafe {
        let cells = (&raw mut STREAM_CELLS).cast::<usize>();
        if !base.is_null() {
            *base = cells;
        }
        if !ptr.is_null() {
            *ptr = cells.add(1);
        }
        if !count.is_null() {
            *count = cells.add(2);
        }
    }
    0
}

// The math functions it imports (`_dclass`, `powf`, `lgamma`, ...) are in
// math.rs.

/// `wcstof`: rounded once, to single precision (not to a double first),
/// with ERANGE past the range, as `strtof`.
///
/// # Safety
/// As for `wcstod`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wcstof(s: *const u16, end: *mut *mut u16) -> f32 {
    // SAFETY: the caller's contract; no locale (the current one).
    unsafe { crate::convert::_wcstof_l(s, end, core::ptr::null()) }
}
