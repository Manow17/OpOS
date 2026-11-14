//! Exception-related exports. OpOS does not dispatch exceptions to
//! handlers yet (see STATUS.md), so these exist for programs to load and
//! behave as Windows does when no handler is installed: raising an
//! exception ends the process with the exception's code.
//!
//! The C runtimes only call the unwinding functions on paths that end the
//! process anyway (error reports after a failed check); reaching one here
//! ends the process with STATUS_NOT_IMPLEMENTED and a log line naming it.

use crate::nt;
use core::sync::atomic::{AtomicUsize, Ordering};

const STATUS_NOT_IMPLEMENTED: i32 = 0xC000_0002u32 as i32;
const EXCEPTION_EXECUTE_HANDLER: i32 = 1;

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    #[link_name = "RtlPcToFileHeader"]
    fn ntdll_pc_to_file_header(pc: usize, base: *mut usize) -> usize;
}

fn end_process(code: i32) -> ! {
    loop {
        // SAFETY: ends the calling process.
        unsafe { nt::NtTerminateProcess(usize::MAX, code) };
    }
}

fn unsupported(name: &str) -> ! {
    opos_dllrt::log(format_args!("{name} is not supported yet: ending the process"));
    end_process(STATUS_NOT_IMPLEMENTED)
}

/// Ends the process with `code` (no handler can take it yet).
#[unsafe(no_mangle)]
pub extern "system" fn RaiseException(code: u32, _flags: u32, _count: u32, _args: *const usize) {
    opos_dllrt::log(format_args!("exception {code:#010x} raised: no handlers yet, ending the process"));
    end_process(code as i32)
}

/// The program's top-level filter; returned by the next call, and called
/// by [`UnhandledExceptionFilter`].
static FILTER: AtomicUsize = AtomicUsize::new(0);

#[unsafe(no_mangle)]
pub extern "system" fn SetUnhandledExceptionFilter(filter: usize) -> usize {
    FILTER.swap(filter, Ordering::AcqRel)
}

/// Asks the program's filter, if any; otherwise the exception is to end
/// the process (EXCEPTION_EXECUTE_HANDLER).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn UnhandledExceptionFilter(pointers: usize) -> i32 {
    let f = FILTER.load(Ordering::Acquire);
    if f != 0 {
        // SAFETY: the program's filter: LONG WINAPI f(EXCEPTION_POINTERS*).
        let f: unsafe extern "system" fn(usize) -> i32 = unsafe { core::mem::transmute(f) };
        let r = unsafe { f(pointers) };
        if r != 0 {
            return r;
        }
    }
    EXCEPTION_EXECUTE_HANDLER
}

/// The base of the image containing `pc` (0 if none).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlPcToFileHeader(pc: usize, base: *mut usize) -> usize {
    // SAFETY: forwarded.
    unsafe { ntdll_pc_to_file_header(pc, base) }
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlCaptureContext(_context: usize) {
    unsupported("RtlCaptureContext")
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlLookupFunctionEntry(_pc: u64, _base: usize, _history: usize) -> usize {
    unsupported("RtlLookupFunctionEntry")
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlVirtualUnwind(_kind: u32, _base: u64, _pc: u64, _entry: usize, _context: usize, _data: usize, _frame: usize, _pointers: usize) -> usize {
    unsupported("RtlVirtualUnwind")
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlUnwind(_frame: usize, _ip: usize, _record: usize, _value: usize) {
    unsupported("RtlUnwind")
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlUnwindEx(_frame: usize, _ip: usize, _record: usize, _value: usize, _context: usize, _history: usize) {
    unsupported("RtlUnwindEx")
}
