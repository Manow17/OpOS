//! `errno`, invalid-parameter handling, the translation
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

/// A bad argument to a function that returns its error `e`: sets errno,
/// and in the UCRT calls the handler (msvcrt.dll has none).
pub fn invalid(e: i32) -> i32 {
    set_errno(e);
    if state::ucrt() {
        _invalid_parameter_noinfo();
    }
    e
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

// `__C_specific_handler`, the language handler of `__try` blocks, is
// ntdll's: each runtime DLL exports it as a forwarder (see their build.rs).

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
