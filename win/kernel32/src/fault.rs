//! Exception-related exports. `RaiseException` builds the exception record
//! and hands it to ntdll's `RtlRaiseException`, which offers it to the
//! vectored handlers, the frame-based handlers (`__try` filters) and then
//! the top-level filter (see ntdll's except.rs).
//!
//! Export forwarders to ntdll (see build.rs): the stack-walking functions
//! (`RtlCaptureContext`, `RtlLookupFunctionEntry`, `RtlPcToFileHeader`,
//! `RtlVirtualUnwind`, `RtlCaptureStackBackTrace`), the unwinding functions (`RtlUnwind`,
//! `RtlUnwindEx`, `RtlRestoreContext`, `_local_unwind`; MSVC's static C
//! runtime calls them from here), `RtlRaiseException`, and the vectored handler functions
//! (`AddVectoredExceptionHandler` is `RtlAddVectoredExceptionHandler`, and
//! so on).

use core::sync::atomic::{AtomicUsize, Ordering};
use opos_winabi::exception::{self as ex, Record};

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn RtlRaiseException(record: *mut Record);
    fn RtlSetUnhandledExceptionFilter(filter: unsafe extern "system" fn(usize) -> i32);
}

/// Raises a software exception. Of `flags` only EXCEPTION_NONCONTINUABLE
/// is kept; at most 15 arguments are, and none without `args` (as on
/// Windows). Returns if a handler lets execution continue.
///
/// # Safety
/// `args` is null or points to `count` values.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RaiseException(code: u32, flags: u32, count: u32, args: *const usize) {
    let mut r = Record::new(code, flags & ex::NONCONTINUABLE);
    if !args.is_null() {
        let n = (count as usize).min(ex::MAXIMUM_PARAMETERS);
        r.number_parameters = n as u32;
        // SAFETY: the caller's arguments.
        r.information[..n].copy_from_slice(unsafe { core::slice::from_raw_parts(args, n) });
    }
    // SAFETY: a valid record; RtlRaiseException sets its address.
    unsafe { RtlRaiseException(&mut r) }
}

/// The program's top-level filter; returned by the next call, and called
/// by [`UnhandledExceptionFilter`].
static FILTER: AtomicUsize = AtomicUsize::new(0);

/// Sets the program's top-level filter; returns the previous one. ntdll
/// asks kernel32's [`UnhandledExceptionFilter`], which asks this one.
#[unsafe(no_mangle)]
pub extern "system" fn SetUnhandledExceptionFilter(filter: usize) -> usize {
    // SAFETY: plain call; the filter is this DLL's, which stays loaded.
    unsafe { RtlSetUnhandledExceptionFilter(UnhandledExceptionFilter) };
    FILTER.swap(filter, Ordering::AcqRel)
}

/// Asks the program's filter, if any, and returns its answer; without a
/// filter, or when it says to keep searching, the exception is to end the
/// process (EXCEPTION_EXECUTE_HANDLER), as on Windows without a debugger.
///
/// # Safety
/// `pointers` is a valid EXCEPTION_POINTERS.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn UnhandledExceptionFilter(pointers: usize) -> i32 {
    let f = FILTER.load(Ordering::Acquire);
    if f != 0 {
        // SAFETY: the program's filter: LONG WINAPI f(EXCEPTION_POINTERS*).
        let f: unsafe extern "system" fn(usize) -> i32 = unsafe { core::mem::transmute(f) };
        let r = unsafe { f(pointers) };
        if r != ex::CONTINUE_SEARCH {
            return r;
        }
    }
    ex::EXECUTE_HANDLER
}
