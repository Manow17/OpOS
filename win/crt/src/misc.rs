//! `errno` and its messages, invalid-parameter handling, the translation
//! and commit mode variables, `_lock`, and the exception-handling entry
//! points (stubs until OpOS dispatches exceptions).

use crate::state::{self, EINVAL, set_errno};
use crate::stdio::{LOCKS, LOCK_COUNT};
use core::sync::atomic::{AtomicUsize, Ordering};

#[unsafe(no_mangle)]
pub extern "C" fn _errno() -> *mut i32 {
    &raw mut state::thread().errno
}

#[unsafe(no_mangle)]
pub extern "C" fn __doserrno() -> *mut u32 {
    &raw mut state::thread().doserrno
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _get_errno(out: *mut i32) -> i32 {
    if out.is_null() {
        return EINVAL;
    }
    // SAFETY: the caller's out pointer.
    unsafe { *out = state::thread().errno };
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn _set_errno(v: i32) -> i32 {
    set_errno(v);
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _get_doserrno(out: *mut u32) -> i32 {
    if out.is_null() {
        return EINVAL;
    }
    // SAFETY: as above.
    unsafe { *out = state::thread().doserrno };
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn _set_doserrno(v: u32) -> i32 {
    state::thread().doserrno = v;
    0
}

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

/// `perror(s)`: "s: message\n" on stderr.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perror(s: *const u8) {
    let e = state::thread().errno;
    // SAFETY: the caller's string.
    unsafe {
        if !s.is_null() && *s != 0 {
            crate::lowio::write(2, crate::sys::cstr(s));
            crate::lowio::write(2, b": ");
        }
    }
    let m = message(e);
    crate::lowio::write(2, &m[..m.len() - 1]);
    crate::lowio::write(2, b"\n");
}

// --------------------------------------------------- invalid parameters ----

type Handler = unsafe extern "C" fn(*const u16, *const u16, *const u16, u32, usize);

static INVALID_HANDLER: AtomicUsize = AtomicUsize::new(0);

#[unsafe(no_mangle)]
pub extern "C" fn _set_invalid_parameter_handler(h: usize) -> usize {
    INVALID_HANDLER.swap(h, Ordering::AcqRel)
}

#[unsafe(no_mangle)]
pub extern "C" fn _get_invalid_parameter_handler() -> usize {
    INVALID_HANDLER.load(Ordering::Acquire)
}

#[unsafe(no_mangle)]
pub extern "C" fn _set_thread_local_invalid_parameter_handler(h: usize) -> usize {
    _set_invalid_parameter_handler(h)
}

#[unsafe(no_mangle)]
pub extern "C" fn _get_thread_local_invalid_parameter_handler() -> usize {
    _get_invalid_parameter_handler()
}

/// A bad argument: the program's handler is called; without one the
/// process ends at once (STATUS_INVALID_CRUNTIME_PARAMETER in Windows,
/// reported here as a fast fail).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _invalid_parameter(expr: *const u16, func: *const u16, file: *const u16, line: u32, reserved: usize) {
    match INVALID_HANDLER.load(Ordering::Acquire) {
        // FAST_FAIL_INVALID_ARG
        0 => crate::exit::fast_fail(5),
        h => {
            // SAFETY: the handler the program installed.
            let f: Handler = unsafe { core::mem::transmute(h) };
            unsafe { f(expr, func, file, line, reserved) }
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn _invalid_parameter_noinfo() {
    // SAFETY: no strings are passed.
    unsafe { _invalid_parameter(core::ptr::null(), core::ptr::null(), core::ptr::null(), 0, 0) }
}

#[unsafe(no_mangle)]
pub extern "C" fn _invalid_parameter_noinfo_noreturn() -> ! {
    _invalid_parameter_noinfo();
    crate::exit::fast_fail(5)
}

#[unsafe(no_mangle)]
pub extern "C" fn _invoke_watson(_e: *const u16, _f: *const u16, _file: *const u16, _line: u32, _r: usize) -> ! {
    crate::exit::fast_fail(5)
}

// --------------------------------------------- translation, commit modes ----

/// The default for files opened without "b" or "t": 0 (text) in msvcrt,
/// `_O_TEXT` in UCRT.
#[unsafe(no_mangle)]
pub static mut _fmode: i32 = 0;
/// The default commit mode of streams (`_O_COMMIT` = 0x4000 or 0).
#[unsafe(no_mangle)]
pub static mut _commode: i32 = 0;

pub fn init() {
    if state::ucrt() {
        // SAFETY: process attach.
        unsafe { _fmode = crate::lowio::O_TEXT };
    }
}

/// The default translation mode for new descriptors.
pub fn fmode() -> i32 {
    // SAFETY: a plain load of the program-visible variable.
    unsafe { core::ptr::read_volatile(&raw const _fmode) }
}

#[unsafe(no_mangle)]
pub extern "C" fn __p__fmode() -> *mut i32 {
    &raw mut _fmode
}

#[unsafe(no_mangle)]
pub extern "C" fn __p__commode() -> *mut i32 {
    &raw mut _commode
}

#[unsafe(no_mangle)]
pub extern "C" fn _set_fmode(mode: i32) -> i32 {
    use crate::lowio::{O_BINARY, O_TEXT};
    if !matches!(mode, O_TEXT | O_BINARY | 0x10000 | 0x20000 | 0x40000) {
        set_errno(EINVAL);
        return EINVAL;
    }
    // SAFETY: a plain store.
    unsafe { core::ptr::write_volatile(&raw mut _fmode, mode) };
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _get_fmode(out: *mut i32) -> i32 {
    if out.is_null() {
        set_errno(EINVAL);
        return EINVAL;
    }
    // SAFETY: the caller's out pointer.
    unsafe { *out = fmode() };
    0
}

// ------------------------------------------------------------- _lock ----

#[unsafe(no_mangle)]
pub extern "C" fn _lock(n: i32) {
    if let Some(l) = usize::try_from(n).ok().filter(|&n| n < LOCK_COUNT) {
        LOCKS[l].enter();
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn _unlock(n: i32) {
    if let Some(l) = usize::try_from(n).ok().filter(|&n| n < LOCK_COUNT) {
        LOCKS[l].leave();
    }
}

// ------------------------------------------------- exception handling ----

/// The language handler of `__try` blocks. OpOS does not dispatch
/// exceptions yet (an exception ends the process), so it is never called
/// for real; it answers "keep searching" (ExceptionContinueSearch).
#[unsafe(no_mangle)]
pub extern "C" fn __C_specific_handler(_record: usize, _frame: usize, _context: usize, _dispatch: usize) -> i32 {
    1
}

/// The exception filter around `main` in UCRT programs: maps hardware
/// exceptions to signals when the program installed a handler; here it
/// lets every exception go on (EXCEPTION_CONTINUE_SEARCH).
#[unsafe(no_mangle)]
pub extern "C" fn _seh_filter_exe(_code: u32, _pointers: usize) -> i32 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn _seh_filter_dll(_code: u32, _pointers: usize) -> i32 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn _XcptFilter(_code: u32, _pointers: usize) -> i32 {
    0
}

/// UCRT's `__current_exception`/`__current_exception_context` (also
/// vcruntime's): per-thread slots.
#[unsafe(no_mangle)]
pub extern "C" fn __current_exception() -> *mut *mut core::ffi::c_void {
    &raw mut state::thread().exception
}

#[unsafe(no_mangle)]
pub extern "C" fn __current_exception_context() -> *mut *mut core::ffi::c_void {
    &raw mut state::thread().exception_context
}
