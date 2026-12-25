//! Which runtime this is, per-thread data and `errno`.

use crate::{cvt, strerror, sys};
use core::ffi::c_void;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use opos_rtl::time::{ASCTIME_LEN, Tm};

/// `_MAX_PATH`: the longest path the C runtimes' fixed buffers hold.
pub const MAX_PATH: usize = 260;

static UCRT: AtomicBool = AtomicBool::new(false);
static TLS: AtomicU32 = AtomicU32::new(u32::MAX);

/// True in ucrtbase.dll, false in msvcrt.dll: the two differ in details
/// (printf output, overflow results, NaN signs) that programs can see.
pub fn ucrt() -> bool {
    UCRT.load(Ordering::Relaxed)
}

/// What each thread has of its own.
#[repr(C)]
pub struct ThreadData {
    pub errno: i32,
    pub doserrno: u32,
    /// Where `strtok` continues.
    pub strtok: *mut u8,
    pub wcstok: *mut u16,
    pub rand: u32,
    /// `__current_exception` and `__current_exception_context`.
    pub exception: *mut c_void,
    pub exception_context: *mut c_void,
    /// The thread's `set_terminate` handler (0: none).
    pub terminate: usize,
    /// What `gmtime` and `localtime` return.
    pub tm: Tm,
    /// What `asctime`, `ctime` and their wide forms return.
    pub time_text: [u8; ASCTIME_LEN + 1],
    pub time_wtext: [u16; ASCTIME_LEN + 1],
    /// What `tmpnam` and `_wtmpnam` return.
    pub name_text: [u8; MAX_PATH],
    pub name_wtext: [u16; MAX_PATH],
    /// What `_strerror` and `_wcserror` return.
    pub error_text: [u8; strerror::TEXT],
    pub error_wtext: [u16; strerror::TEXT],
    /// What `_ecvt` and `_fcvt` return.
    pub digits: [u8; cvt::BUFFER],
}

const fn fresh() -> ThreadData {
    ThreadData {
        errno: 0,
        doserrno: 0,
        strtok: core::ptr::null_mut(),
        wcstok: core::ptr::null_mut(),
        rand: 1,
        exception: core::ptr::null_mut(),
        exception_context: core::ptr::null_mut(),
        terminate: 0,
        tm: Tm::INVALID,
        time_text: [0; ASCTIME_LEN + 1],
        time_wtext: [0; ASCTIME_LEN + 1],
        name_text: [0; MAX_PATH],
        name_wtext: [0; MAX_PATH],
        error_text: [0; strerror::TEXT],
        error_wtext: [0; strerror::TEXT],
        digits: [0; cvt::BUFFER],
    }
}

/// Used when a thread's own block cannot be allocated.
static mut FALLBACK: ThreadData = fresh();

/// Process attach: records the flavour and sets up the rest.
pub fn init(ucrt: bool) {
    UCRT.store(ucrt, Ordering::Relaxed);
    // SAFETY: plain call.
    TLS.store(unsafe { sys::TlsAlloc() }, Ordering::Release);
    crate::misc::init();
    crate::lowio::init();
    crate::stdio::init();
    crate::startup::init();
    crate::time::init();
}

/// This thread's data, allocated on first use.
pub fn thread() -> &'static mut ThreadData {
    let index = TLS.load(Ordering::Acquire);
    if index == u32::MAX {
        // SAFETY: before initialisation only one thread runs.
        return unsafe { &mut *core::ptr::addr_of_mut!(FALLBACK) };
    }
    // TlsGetValue clears the last error when it succeeds; the C runtimes
    // keep the program's (a printf between a failing call and its
    // GetLastError must not change it).
    // SAFETY: plain calls; our slot.
    let p = unsafe {
        let saved = sys::GetLastError();
        let p = sys::TlsGetValue(index) as *mut ThreadData;
        sys::SetLastError(saved);
        p
    };
    if !p.is_null() {
        // SAFETY: this thread's block.
        return unsafe { &mut *p };
    }
    // SAFETY: plain allocation.
    let p = unsafe { sys::HeapAlloc(sys::GetProcessHeap(), 0, size_of::<ThreadData>()) } as *mut ThreadData;
    if p.is_null() {
        // SAFETY: a last resort shared block (errno may then be shared).
        return unsafe { &mut *core::ptr::addr_of_mut!(FALLBACK) };
    }
    // SAFETY: a fresh block for this thread.
    unsafe {
        p.write(fresh());
        sys::TlsSetValue(index, p.cast());
        &mut *p
    }
}

/// Thread detach: frees the thread's block.
pub fn thread_detach() {
    let index = TLS.load(Ordering::Acquire);
    if index == u32::MAX {
        return;
    }
    // SAFETY: our slot; the block came from HeapAlloc.
    unsafe {
        let p = sys::TlsGetValue(index);
        if !p.is_null() {
            sys::TlsSetValue(index, core::ptr::null_mut());
            sys::HeapFree(sys::GetProcessHeap(), 0, p.cast());
        }
    }
}

// errno values.
pub const EPERM: i32 = 1;
pub const ENOENT: i32 = 2;
pub const EINTR: i32 = 4;
pub const EIO: i32 = 5;
pub const EBADF: i32 = 9;
pub const ECHILD: i32 = 10;
pub const EAGAIN: i32 = 11;
pub const ENOMEM: i32 = 12;
pub const EACCES: i32 = 13;
pub const EEXIST: i32 = 17;
pub const EXDEV: i32 = 18;
pub const ENOTDIR: i32 = 20;
pub const EISDIR: i32 = 21;
pub const EINVAL: i32 = 22;
pub const EMFILE: i32 = 24;
pub const ENOSPC: i32 = 28;
pub const ESPIPE: i32 = 29;
pub const EPIPE: i32 = 32;
pub const EDOM: i32 = 33;
pub const ERANGE: i32 = 34;
pub const EDEADLOCK: i32 = 36;
pub const ENAMETOOLONG: i32 = 38;
pub const ENOTEMPTY: i32 = 41;
pub const EILSEQ: i32 = 42;

pub fn set_errno(e: i32) {
    thread().errno = e;
}

/// Sets errno and gives it back, for functions that return their error.
pub fn fail(e: i32) -> i32 {
    set_errno(e);
    e
}

/// Sets errno (and _doserrno) from a Win32 error, as the runtimes'
/// `_dosmaperr` does.
pub fn set_win32_error(e: u32) {
    let t = thread();
    t.doserrno = e;
    t.errno = match e {
        2 | 3 | 15 | 18 | 53 | 67 | 161 | 206 => ENOENT,
        4 => EMFILE,
        5 | 16 | 65 | 82 | 83 | 108 | 132 | 158 | 167 => EACCES,
        6 | 114 | 130 => EBADF,
        7 | 8 | 9 | 1816 => ENOMEM,
        10 => E2BIG,
        11 => ENOEXEC,
        17 => EXDEV,
        80 | 183 => EEXIST,
        89 | 164 | 215 => EAGAIN,
        109 => EPIPE,
        112 => ENOSPC,
        128 | 129 => ECHILD,
        145 => ENOTEMPTY,
        // Write protection, sharing and lock violations.
        19..=36 => EACCES,
        // Bad executable formats.
        188..=202 => ENOEXEC,
        _ => EINVAL,
    };
}

pub const E2BIG: i32 = 7;
pub const ENOEXEC: i32 = 8;

/// Sets errno from the last Win32 error.
pub fn set_last_error() {
    // SAFETY: plain call.
    set_win32_error(unsafe { sys::GetLastError() });
}
