//! OpOS's vcruntime140.dll: the compiler support library of MSVC `/MD`
//! programs. The C++ runtime is here: `throw` ([`throw`]), the frame
//! handlers that find a `catch` and run destructors ([`engine`]), run-time
//! type information ([`rtti`]) and the exception classes the runtime throws
//! itself.
//!
//! Its string functions are forwarders to ucrtbase.dll, which has the same
//! functions, and the `__try` handler (`__C_specific_handler`),
//! `_local_unwind`, `setjmp` and `longjmp` are forwarders to ntdll's (see
//! build.rs). The newer frame handler, `__CxxFrameHandler4`, is
//! vcruntime140_1.dll's export in Windows; there it is a forwarder to
//! [`engine::__opos_CxxFrameHandler4`] here, so that both layouts share one
//! copy of the runtime's state.

#![no_std]
#![allow(unsafe_op_in_unsafe_fn)]

extern crate alloc;

use core::alloc::{GlobalAlloc, Layout};
use core::ffi::c_void;
use opos_dllmem as _;
use opos_dllrt as _;

/// What the runtime allocates through Rust (only the undecorators of names
/// do) comes from the C runtime's heap, whose
/// blocks are 16-byte aligned.
struct CrtAllocator;

// SAFETY: malloc's blocks are aligned to 16 and at least the size asked
// for; larger alignments are refused.
unsafe impl GlobalAlloc for CrtAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if layout.align() > 16 {
            return core::ptr::null_mut();
        }
        abi::malloc(layout.size().max(1)).cast()
    }
    unsafe fn dealloc(&self, p: *mut u8, _: Layout) {
        abi::free(p.cast());
    }
}

#[global_allocator]
static ALLOCATOR: CrtAllocator = CrtAllocator;

mod abi;
mod engine;
mod guard;
mod ptd;
mod rtti;
mod throw;
mod undname;

use abi::Record;
use ptd::ptd;

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, reason: u32, _reserved: usize) -> i32 {
    match reason {
        // DLL_PROCESS_ATTACH
        1 => ptd::init(),
        // DLL_THREAD_DETACH, DLL_PROCESS_DETACH (on the exiting thread)
        3 | 0 => ptd::thread_detach(),
        _ => {}
    }
    1
}

/// `__current_exception`: where `std::current_exception` finds the exception
/// a `catch` block is handling.
#[unsafe(no_mangle)]
pub extern "C" fn __current_exception() -> *mut *mut Record {
    // SAFETY: this thread's state.
    unsafe { &raw mut (*ptd()).cur_exception }
}

/// `__current_exception_context`: the context it was thrown from.
#[unsafe(no_mangle)]
pub extern "C" fn __current_exception_context() -> *mut *mut c_void {
    // SAFETY: this thread's state.
    unsafe { &raw mut (*ptd()).cur_context }
}

/// `__processing_throw`: the count `std::uncaught_exceptions` reads.
#[unsafe(no_mangle)]
pub extern "C" fn __processing_throw() -> *mut i32 {
    // SAFETY: this thread's state.
    unsafe { &raw mut (*ptd()).processing_throw }
}

/// `__uncaught_exceptions` (`std::uncaught_exceptions`).
#[unsafe(no_mangle)]
pub extern "C" fn __uncaught_exceptions() -> i32 {
    // SAFETY: this thread's state.
    unsafe { (*ptd()).processing_throw }
}

/// `__uncaught_exception` (`std::uncaught_exception`).
#[unsafe(no_mangle)]
pub extern "C" fn __uncaught_exception() -> bool {
    __uncaught_exceptions() > 0
}

/// `__FrameUnwindFilter`: the filter of the compiler's `__try` blocks around
/// destructor calls (see [`guard::frame_unwind_filter`]).
///
/// # Safety
/// `pointers` is an EXCEPTION_POINTERS.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __FrameUnwindFilter(pointers: *const [*mut c_void; 2]) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { guard::frame_unwind_filter((*pointers)[0].cast(), (*pointers)[1]) }
}

/// `_is_exception_typeof`: whether the exception's type is `type_info` (the
/// type descriptor), by name.
///
/// # Safety
/// `type_info` is a TypeDescriptor; `pointers` an EXCEPTION_POINTERS.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _is_exception_typeof(type_info: usize, pointers: *const [*mut Record; 2]) -> i32 {
    // SAFETY: the caller's contract.
    unsafe {
        let r = (*pointers)[0];
        if !guard::is_cxx_exception(r) {
            return 0;
        }
        let info = (*r).information[2] as *const opos_rtl::cxxeh::ThrowInfo;
        if info.is_null() {
            return 0;
        }
        let base = (*r).information[3];
        for ct in (*info).catchable(base) {
            let ct = opos_rtl::cxxeh::CatchableType::read(ct);
            if opos_rtl::cxxeh::same_type(type_info, opos_rtl::cxxeh::at(base, ct.type_descriptor)) {
                return 1;
            }
        }
        0
    }
}

/// `__report_gsfailure`: a stack buffer overrun was found (the cookie
/// check): the process ends at once.
#[unsafe(no_mangle)]
pub extern "C" fn __report_gsfailure(_cookie: usize) -> ! {
    abi::fast_fail(2)
}

/// `_set_se_translator`: records the translator (SEH exceptions are not
/// turned into C++ ones here); returns the one before.
#[unsafe(no_mangle)]
pub extern "C" fn _set_se_translator(translator: usize) -> usize {
    // SAFETY: this thread's state.
    unsafe { core::mem::replace(&mut (*ptd()).se_translator, translator) }
}

/// `set_unexpected`: records the handler (exception specifications are not
/// enforced, so it is never called); returns the one before.
#[unsafe(no_mangle)]
pub extern "C" fn set_unexpected(handler: usize) -> usize {
    // SAFETY: this thread's state.
    unsafe { core::mem::replace(&mut (*ptd()).unexpected, handler) }
}

/// `_get_unexpected`.
#[unsafe(no_mangle)]
pub extern "C" fn _get_unexpected() -> usize {
    // SAFETY: this thread's state.
    unsafe { (*ptd()).unexpected }
}

/// `unexpected`: calls the handler, then `terminate`.
#[unsafe(no_mangle)]
pub extern "C" fn unexpected() -> ! {
    // SAFETY: this thread's state; the handler is the program's.
    unsafe {
        let h = (*ptd()).unexpected;
        if h != 0 {
            core::mem::transmute::<usize, extern "C" fn()>(h)();
        }
        abi::terminate()
    }
}

/// `__std_exception_data`: a `std::exception`'s message and whether the
/// exception owns it.
#[repr(C)]
pub struct ExceptionData {
    pub what: *const u8,
    pub do_free: u8,
}

/// `__std_exception_copy`: copies a `std::exception`'s message data.
///
/// # Safety
/// `from` and `to` are `__std_exception_data`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __std_exception_copy(from: *const ExceptionData, to: *mut ExceptionData) {
    // SAFETY: the caller's contract.
    unsafe {
        let f = &*from;
        if f.do_free != 0 && !f.what.is_null() {
            let n = c_strlen(f.what) + 1;
            let p = abi::malloc(n) as *mut u8;
            if !p.is_null() {
                core::ptr::copy_nonoverlapping(f.what, p, n);
                (*to).what = p;
                (*to).do_free = 1;
            }
            // Without memory the message is not kept.
        } else {
            (*to).what = f.what;
            (*to).do_free = 0;
        }
    }
}

/// `__std_exception_destroy`: frees what a copy owns.
///
/// # Safety
/// `data` is a `__std_exception_data`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __std_exception_destroy(data: *mut ExceptionData) {
    // SAFETY: the caller's contract.
    unsafe {
        if (*data).do_free != 0 {
            abi::free((*data).what as *mut c_void);
        }
        (*data).do_free = 0;
        (*data).what = core::ptr::null();
    }
}

/// `strlen`.
///
/// # Safety
/// `s` is NUL-terminated.
pub(crate) unsafe fn c_strlen(s: *const u8) -> usize {
    let mut n = 0;
    // SAFETY: the caller's contract.
    while unsafe { *s.add(n) } != 0 {
        n += 1;
    }
    n
}

/// `__NLG_Dispatch2` and `__NLG_Return2`: debugger hooks the compiler's
/// code calls around `goto`s out of funclets; they do nothing.
#[unsafe(no_mangle)]
pub extern "C" fn __NLG_Dispatch2() {}

/// See [`__NLG_Dispatch2`].
#[unsafe(no_mangle)]
pub extern "C" fn __NLG_Return2() {}

/// `__telemetry_main_invoke_trigger` and `__telemetry_main_return_trigger`:
/// the start-up code of some compilers calls them around `main` to report
/// that the program runs; nothing is reported here.
#[unsafe(no_mangle)]
pub extern "C" fn __telemetry_main_invoke_trigger(_module: usize) {}

/// See [`__telemetry_main_invoke_trigger`].
#[unsafe(no_mangle)]
pub extern "C" fn __telemetry_main_return_trigger(_module: usize) {}
