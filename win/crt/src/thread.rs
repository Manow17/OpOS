//! `_beginthreadex` and `_endthreadex`: threads that start in C code. The
//! per-thread C runtime data (errno, `strtok`) is allocated on first use,
//! so these are `CreateThread` and `ExitThread` with the runtime's calling
//! rules (the start function's `unsigned` result is the exit code; failure
//! is 0 and `errno`).

use crate::state::{self, EAGAIN, EINVAL, set_errno};
use crate::sys;
use core::ffi::c_void;

/// `unsigned __stdcall start(void *)`.
type ThreadProc = unsafe extern "system" fn(*mut c_void) -> u32;

/// What the new thread is to run.
struct Start {
    func: ThreadProc,
    arg: *mut c_void,
}

/// The thread's real start function: takes the caller's out of its box and
/// returns the caller's function's result as the exit code.
unsafe extern "system" fn thunk(param: *mut c_void) -> u32 {
    // SAFETY: the box `_beginthreadex` made for this thread alone.
    let s = unsafe { alloc::boxed::Box::from_raw(param.cast::<Start>()) };
    let (func, arg) = (s.func, s.arg);
    drop(s);
    // SAFETY: the caller's thread function.
    unsafe { func(arg) }
}

/// Starts a thread running `start(arg)`; returns its handle, or 0 with
/// `errno` EAGAIN (EINVAL without a function).
///
/// # Safety
/// `security` is null or a SECURITY_ATTRIBUTES; `id` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _beginthreadex(security: *mut c_void, stack: u32, start: Option<ThreadProc>, arg: *mut c_void, flags: u32, id: *mut u32) -> usize {
    let Some(func) = start else {
        set_errno(EINVAL);
        return 0;
    };
    let boxed = alloc::boxed::Box::into_raw(alloc::boxed::Box::new(Start { func, arg }));
    // SAFETY: the caller's pointers; the thread owns the box.
    let h = unsafe { sys::CreateThread(security, stack as usize, thunk, boxed.cast(), flags, id) };
    if h == 0 {
        // SAFETY: the thread did not start, so the box is still ours.
        drop(unsafe { alloc::boxed::Box::from_raw(boxed) });
        // SAFETY: plain call.
        state::thread().doserrno = unsafe { sys::GetLastError() };
        set_errno(EAGAIN);
    }
    h
}

/// Ends the calling thread with exit code `code`.
#[unsafe(no_mangle)]
pub extern "C" fn _endthreadex(code: u32) -> ! {
    // SAFETY: ends this thread.
    unsafe { sys::ExitThread(code) }
}
