//! The messages of `errno`: `strerror`, `perror` and their kin.
//!
//! `strerror` gives a constant text; `_wcserror`, `_strerror` and
//! `__wcserror` build theirs in the thread's buffer. The `_s` forms cut a
//! text that does not fit, without an error (measured on Windows).

use crate::misc::invalid;
use crate::state::{self, EINVAL};
use crate::string::Ch;
use crate::strsafe::{fill, slice};
use alloc::vec::Vec;

/// The messages of errno 0-43 (msvcrt's `_sys_errlist`, which UCRT shares).
const MESSAGES: [&[u8]; 44] = [
    b"No error\0",
    b"Operation not permitted\0",
    b"No such file or directory\0",
    b"No such process\0",
    b"Interrupted function call\0",
    b"Input/output error\0",
    b"No such device or address\0",
    b"Arg list too long\0",
    b"Exec format error\0",
    b"Bad file descriptor\0",
    b"No child processes\0",
    b"Resource temporarily unavailable\0",
    b"Not enough space\0",
    b"Permission denied\0",
    b"Bad address\0",
    b"Unknown error\0",
    b"Resource device\0",
    b"File exists\0",
    b"Improper link\0",
    b"No such device\0",
    b"Not a directory\0",
    b"Is a directory\0",
    b"Invalid argument\0",
    b"Too many open files in system\0",
    b"Too many open files\0",
    b"Inappropriate I/O control operation\0",
    b"Unknown error\0",
    b"File too large\0",
    b"No space left on device\0",
    b"Invalid seek\0",
    b"Read-only file system\0",
    b"Too many links\0",
    b"Broken pipe\0",
    b"Domain error\0",
    b"Result too large\0",
    b"Unknown error\0",
    b"Resource deadlock avoided\0",
    b"Unknown error\0",
    b"Filename too long\0",
    b"No locks available\0",
    b"Function not implemented\0",
    b"Directory not empty\0",
    b"Illegal byte sequence\0",
    b"Unknown error\0",
];

/// UCRT's messages for its POSIX supplement, errno 100-140.
const POSIX_MESSAGES: [&[u8]; 41] = [
    b"address in use\0",
    b"address not available\0",
    b"address family not supported\0",
    b"connection already in progress\0",
    b"bad message\0",
    b"operation canceled\0",
    b"connection aborted\0",
    b"connection refused\0",
    b"connection reset\0",
    b"destination address required\0",
    b"host unreachable\0",
    b"identifier removed\0",
    b"operation in progress\0",
    b"already connected\0",
    b"too many symbolic link levels\0",
    b"message size\0",
    b"network down\0",
    b"network reset\0",
    b"network unreachable\0",
    b"no buffer space\0",
    b"no message available\0",
    b"no link\0",
    b"no message\0",
    b"no protocol option\0",
    b"no stream resources\0",
    b"not a stream\0",
    b"not connected\0",
    b"state not recoverable\0",
    b"not a socket\0",
    b"not supported\0",
    b"operation not supported\0",
    b"Unknown error\0",
    b"value too large\0",
    b"owner dead\0",
    b"protocol error\0",
    b"protocol not supported\0",
    b"wrong protocol type\0",
    b"stream timeout\0",
    b"timed out\0",
    b"text file busy\0",
    b"operation would block\0",
];

/// The message for errno `n` (NUL-terminated).
pub fn message(n: i32) -> &'static [u8] {
    match n {
        0..=43 => MESSAGES[n as usize],
        100..=140 if state::ucrt() => POSIX_MESSAGES[n as usize - 100],
        _ => b"Unknown error\0",
    }
}

/// The message without its terminator, as characters of either width.
fn text<C: Ch>(n: i32) -> Vec<C> {
    let m = message(n);
    m[..m.len() - 1].iter().map(|&b| C::from_u32(b.into())).collect()
}

#[unsafe(no_mangle)]
pub extern "C" fn strerror(n: i32) -> *const u8 {
    message(n).as_ptr()
}

/// `_sys_nerr` and `_sys_errlist` (msvcrt's data exports).
#[unsafe(no_mangle)]
pub static _sys_nerr: i32 = 43;

#[repr(transparent)]
pub struct ErrList([*const u8; 44]);
// SAFETY: read-only pointers to static strings.
unsafe impl Sync for ErrList {}

#[unsafe(no_mangle)]
pub static _sys_errlist: ErrList = {
    let mut t = [core::ptr::null(); 44];
    let mut i = 0;
    while i < 44 {
        t[i] = MESSAGES[i].as_ptr();
        i += 1;
    }
    ErrList(t)
};

#[unsafe(no_mangle)]
pub extern "C" fn __sys_nerr() -> *const i32 {
    &_sys_nerr
}

#[unsafe(no_mangle)]
pub extern "C" fn __sys_errlist() -> *const *const u8 {
    _sys_errlist.0.as_ptr()
}

/// The size of the thread's buffers for messages, as the runtimes have it.
pub const TEXT: usize = 134;

/// The characters before errno's message: `given: `, or none.
///
/// # Safety
/// `given` is null or a string.
unsafe fn prefix<C: Ch>(given: *const C) -> Vec<C> {
    // SAFETY: the caller's contract.
    if given.is_null() || unsafe { *given } == C::NUL {
        return Vec::new();
    }
    // SAFETY: as above.
    let mut p = unsafe { slice(given) }.to_vec();
    p.extend([b':', b' '].map(|b| C::from_u32(b.into())));
    p
}

/// `strerror_s` and `_strerror_s`: `before` and the message of `n`.
///
/// # Safety
/// `buf` is null or has room for `size` characters.
unsafe fn text_s<C: Ch>(buf: *mut C, size: usize, before: &[C], n: i32) -> i32 {
    if buf.is_null() || size == 0 {
        return invalid(EINVAL);
    }
    // SAFETY: the caller's buffer.
    unsafe { fill(buf, size, &[before, &text(n)]) };
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn strerror_s(buf: *mut u8, size: usize, n: i32) -> i32 {
    // SAFETY: the caller's buffer.
    unsafe { text_s(buf, size, &[], n) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wcserror_s(buf: *mut u16, size: usize, n: i32) -> i32 {
    // SAFETY: the caller's buffer.
    unsafe { text_s(buf, size, &[], n) }
}

/// `_strerror_s`: the message of the current errno after `given: `.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _strerror_s(buf: *mut u8, size: usize, given: *const u8) -> i32 {
    let n = state::thread().errno;
    // SAFETY: the caller's buffer and string.
    unsafe { text_s(buf, size, &prefix(given), n) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __wcserror_s(buf: *mut u16, size: usize, given: *const u16) -> i32 {
    let n = state::thread().errno;
    // SAFETY: the caller's buffer and string.
    unsafe { text_s(buf, size, &prefix(given), n) }
}

#[unsafe(no_mangle)]
pub extern "C" fn _wcserror(n: i32) -> *mut u16 {
    let buf = (&raw mut state::thread().error_wtext).cast::<u16>();
    // SAFETY: the thread's buffer.
    unsafe { fill(buf, TEXT, &[&text(n)]) };
    buf
}

/// `_strerror`: as [`_strerror_s`], and a line feed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _strerror(given: *const u8) -> *mut u8 {
    let t = state::thread();
    let buf = (&raw mut t.error_text).cast::<u8>();
    // SAFETY: the caller's string; the thread's buffer.
    unsafe { fill(buf, TEXT, &[&prefix(given), &text(t.errno), b"\n"]) };
    buf
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __wcserror(given: *const u16) -> *mut u16 {
    let t = state::thread();
    let buf = (&raw mut t.error_wtext).cast::<u16>();
    // SAFETY: as above.
    unsafe { fill(buf, TEXT, &[&prefix(given), &text(t.errno), &[u16::from(b'\n')]]) };
    buf
}

/// `perror(s)`: "s: message\n" on stderr.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perror(s: *const u8) {
    let e = state::thread().errno;
    // SAFETY: the caller's string.
    let before = unsafe { prefix(s) };
    for part in [&before[..], &text(e), b"\n"] {
        crate::lowio::write(2, part);
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wperror(s: *const u16) {
    let narrow = if s.is_null() {
        alloc::vec![0]
    } else {
        // SAFETY: the caller's string.
        crate::sys::wide_to_ansi(unsafe { slice(s) })
    };
    // SAFETY: a NUL-terminated string.
    unsafe { perror(narrow.as_ptr()) }
}
