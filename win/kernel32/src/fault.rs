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

use crate::nt::NtTerminateProcess;
use crate::process::{ExitProcess, GetProcAddress, LoadLibraryW};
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

/// Ends the process at once, asking no handler: with the record's code, or
/// STATUS_FAIL_FAST_EXCEPTION without one.
///
/// # Safety
/// `record` is null or valid.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RaiseFailFastException(record: *const Record, _context: usize, _flags: u32) {
    const CURRENT_PROCESS: usize = usize::MAX;
    const STATUS_FAIL_FAST_EXCEPTION: u32 = 0xC000_0602;
    // SAFETY: the caller's contract; the call does not return.
    unsafe {
        let code = record.as_ref().map_or(STATUS_FAIL_FAST_EXCEPTION, |r| r.code);
        NtTerminateProcess(CURRENT_PROCESS, code as i32);
    }
}

/// Shows `text` in a message box, if there is a user32.dll to do so, and ends
/// the process with exit code 3.
fn exit_with_message(text: *const u16) -> ! {
    type MessageBox = unsafe extern "system" fn(window: usize, text: *const u16, title: *const u16, kind: u32) -> i32;
    const MB_ICONERROR: u32 = 0x10;
    const MB_SYSTEMMODAL: u32 = 0x1000;
    const USER32: [u16; 11] = [0x75, 0x73, 0x65, 0x72, 0x33, 0x32, 0x2E, 0x64, 0x6C, 0x6C, 0];
    let show = GetProcAddress(LoadLibraryW(USER32.as_ptr()), c"MessageBoxW".as_ptr().cast());
    if show != 0 {
        // SAFETY: user32's function of that type; the text is the caller's,
        // and without a title the box says "Error".
        unsafe { core::mem::transmute::<usize, MessageBox>(show)(0, text, core::ptr::null(), MB_ICONERROR | MB_SYSTEMMODAL) };
    }
    ExitProcess(3)
}

/// # Safety
/// `text` ends with a NUL.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn FatalAppExitW(_action: u32, text: *const u16) {
    exit_with_message(text)
}

/// # Safety
/// `text` ends with a NUL.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn FatalAppExitA(_action: u32, text: *const u8) {
    exit_with_message(crate::file::ansi_arg(text).as_ptr())
}
