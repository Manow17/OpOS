//! The calls the frame handlers make into the program's code: unwind
//! funclets and destructors, the copy constructor of a `catch` parameter,
//! and the `catch` block itself. Microsoft's runtime protects each with a
//! `__try` block; here the call goes through a small assembly function that
//! has a language handler of its own for it (an exception handler that does
//! what the `__try`'s filter and `__except` or `__finally` block do).
//!
//! * [`call`]: an unwind funclet or destructor run while unwinding
//!   ([`Guard::Unwind`]): a C++ exception leaving it ends the program
//!   (`terminate`). The destructor of an exception object
//!   ([`Guard::Object`]) is the same. The copy constructor of a `catch`
//!   parameter ([`Guard::Abort`]): any exception leaving it is `abort()`.
//! * The RTTI walks of `typeid` and `dynamic_cast` ([`Guard::AccessViolation`]):
//!   an access violation leaving them is taken, and the call returns
//!   [`FAULTED`].
//! * [`call_catch`]: a `catch` block. If it rethrows (`throw;`) the unwind goes
//!   to the call's landing code, which raises the exception being handled
//!   again from there, so that the search continues in the function the
//!   `try` was in. Leaving it by another exception, the active-`catch`
//!   bookkeeping is cleaned up as the unwind passes ([`CatchState::finish`]).
//!
//! Both leave the pointer or number their handler needs at the establisher
//! frame + 0x20 (the first word above the home area of the frame they
//! allocate).

use crate::abi::{self, Context, Dc, Record};
use crate::ptd::{FrameInfo, NO_STATE, Ptd, ptd};
use crate::throw;
use core::arch::global_asm;
use opos_rtl::cxxeh::{EH_EXCEPTION_NUMBER, EH_MAGIC_NUMBER1};
use opos_winabi::exception as ex;

/// What a protected call guards against (see the module comment).
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub enum Guard {
    /// An exception leaving it is `terminate` (C++) or goes on (others).
    Unwind = 0,
    /// The destructor of an exception object: any C++ exception leaving it
    /// is `terminate`.
    Object = 1,
    /// Any exception leaving it is `abort`.
    Abort = 2,
    /// No protection: what leaves it goes on.
    None = 3,
    /// An access violation leaving it is taken (the frames between are
    /// unwound) and the call returns [`FAULTED`]; anything else goes on.
    AccessViolation = 4,
}

/// What a call guarded by [`Guard::AccessViolation`] returns when an
/// access violation left it (no pointer is all ones).
pub const FAULTED: usize = usize::MAX;

const STATUS_ACCESS_VIOLATION: u32 = 0xC000_0005;

unsafe extern "system" {
    /// `f(args[0], args[1], args[2])` as the compiler's code calls its
    /// funclets (`rcx`, `rdx`, `r8`; an unwind funclet gets the frame in
    /// `rdx`), `guard` protecting the call. Returns what `f` returns.
    fn opos_cxx_call(f: usize, args: *const [usize; 3], guard: usize) -> usize;
    /// The same for a `catch` block: `rdx` = `frame`, `state` is what the
    /// guard needs.
    fn opos_cxx_call_catch(f: usize, a: usize, frame: u64, state: *mut CatchState) -> usize;
    /// The code after `opos_cxx_call`'s call that `abort`s (the target of the
    /// unwind its handler starts).
    fn opos_cxx_abort_landing();
    /// `opos_cxx_call`'s epilogue: where it returns from after its handler
    /// took an access violation (the value is the unwind's).
    fn opos_cxx_return_landing();
    /// The code of `opos_cxx_call_catch` that raises the exception being
    /// handled again.
    fn opos_cxx_catch_landing();
}

/// Calls the funclet or function `f` with `rcx` = `a` and `rdx` = `b`.
///
/// # Safety
/// `f` is compiler-generated code taking these arguments.
pub unsafe fn call(f: usize, a: usize, b: usize, guard: Guard) -> usize {
    // SAFETY: the caller's contract.
    unsafe { call3(f, a, b, 0, guard) }
}

/// Calls `f(a, b, c)`.
///
/// # Safety
/// As for [`call`].
pub unsafe fn call3(f: usize, a: usize, b: usize, c: usize, guard: Guard) -> usize {
    let args = [a, b, c];
    // SAFETY: the caller's contract.
    unsafe { opos_cxx_call(f, &args, guard as usize) }
}

// `opos_cxx_call(f, args, guard)`. Its frame is 0x28 bytes: the home area,
// then the guard at 0x20.
global_asm!(
    ".text",
    ".globl opos_cxx_call",
    ".def opos_cxx_call; .scl 2; .type 32; .endef",
    ".seh_proc opos_cxx_call",
    "opos_cxx_call:",
    ".seh_handler {guard}, @except",
    "sub rsp, 0x28",
    ".seh_stackalloc 0x28",
    ".seh_endprologue",
    "mov [rsp + 0x20], r8",
    "mov rax, rcx",
    "mov rcx, [rdx]",
    "mov r8, [rdx + 16]",
    "mov rdx, [rdx + 8]",
    "call rax",
    // A return address that is the start of an epilogue is not in the
    // function as far as the unwinder is concerned (no handler is offered).
    "nop",
    ".globl opos_cxx_return_landing",
    ".def opos_cxx_return_landing; .scl 2; .type 32; .endef",
    "opos_cxx_return_landing:",
    "add rsp, 0x28",
    "ret",
    ".globl opos_cxx_abort_landing",
    ".def opos_cxx_abort_landing; .scl 2; .type 32; .endef",
    "opos_cxx_abort_landing:",
    "call {abort}",
    "int3",
    ".seh_endproc",
    guard = sym call_guard,
    abort = sym abi::abort,
);

/// The language handler of `opos_cxx_call`: the filter of its `__try`.
unsafe extern "system" fn call_guard(record: *mut Record, frame: u64, _context: *mut Context, dc: *mut Dc) -> i32 {
    // SAFETY: the dispatcher's arguments; the guard word is in the frame
    // `opos_cxx_call` allocated.
    unsafe {
        if (*record).flags & (ex::UNWINDING | ex::EXIT_UNWIND) != 0 {
            return ex::DISPOSITION_CONTINUE_SEARCH;
        }
        let guard = *((frame + 0x20) as *const usize);
        let ctx = (*dc).context;
        match guard {
            g if g == Guard::Unwind as usize => {
                frame_unwind_filter(record, ctx.cast());
            }
            g if g == Guard::Object as usize => {
                if is_cxx_exception(record) {
                    let p = ptd();
                    (*p).cur_exception = record;
                    (*p).cur_context = ctx.cast();
                    abi::terminate();
                }
            }
            g if g == Guard::Abort as usize => {
                // Unwind to the `abort`: the frames between run their
                // cleanups first.
                abi::RtlUnwindEx(frame, opos_cxx_abort_landing as *const () as usize as u64, record, 0, ctx, (*dc).history_table);
            }
            g if g == Guard::AccessViolation as usize && (*record).code == STATUS_ACCESS_VIOLATION => {
                abi::RtlUnwindEx(frame, opos_cxx_return_landing as *const () as usize as u64, record, FAULTED as u64, ctx, (*dc).history_table);
            }
            _ => {}
        }
    }
    ex::DISPOSITION_CONTINUE_SEARCH
}

/// Whether the record is a C++ exception from a compiler of this runtime's
/// kind: the exception code, four parameters, and one of the three table
/// versions as the first.
///
/// # Safety
/// `record` is valid.
pub unsafe fn is_cxx_exception(record: *const Record) -> bool {
    // SAFETY: the caller's contract.
    unsafe {
        let r = &*record;
        r.code == EH_EXCEPTION_NUMBER && r.number_parameters == 4 && matches!(r.information[0] as u32, EH_MAGIC_NUMBER1..=0x1993_0522)
    }
}

/// `__FrameUnwindFilter`: the filter around an unwind funclet. A C++
/// exception leaving one ends the program; the exceptions of the managed
/// runtime only take a count back.
///
/// # Safety
/// `record` is valid; `context` is where it was raised.
pub unsafe fn frame_unwind_filter(record: *mut Record, context: *mut core::ffi::c_void) -> i32 {
    // SAFETY: the caller's contract.
    unsafe {
        let p = ptd();
        match (*record).code {
            0xE043_4352 | 0xE043_4F4D => {
                if (*p).processing_throw > 0 {
                    (*p).processing_throw -= 1;
                }
            }
            EH_EXCEPTION_NUMBER => {
                (*p).cur_exception = record;
                (*p).cur_context = context;
                abi::terminate();
            }
            _ => {}
        }
    }
    ex::CONTINUE_SEARCH
}

// ------------------------------------------------------------- catch ----

/// What a `catch` block's protection needs, and what it leaves for the
/// cleanup.
#[repr(C)]
pub struct CatchState {
    /// The exception being handled.
    pub exception: *mut Record,
    /// Set (to 1) when the exception object is the one being thrown again,
    /// or the `catch` block ended by rethrowing: the object lives on.
    pub rethrown: i32,
    /// The `catch` block's entry in the active list.
    pub frame_info: *mut FrameInfo,
    /// What `std::current_exception` read before this block.
    pub old_exception: *mut Record,
    pub old_context: *mut core::ffi::c_void,
    /// Newer compilers' tables: the states of the `try` block this `catch`
    /// belongs to (`try_low` is where unwinding the function goes on, and
    /// `catch_high` where a search that follows a rethrow starts).
    pub v4: bool,
    pub try_low: i32,
    pub catch_high: i32,
}

impl CatchState {
    /// The end of a `catch` block, however it ends: takes it off the active
    /// list, destroys the exception object when nothing else uses it, and
    /// restores the exception the thread was handling before. `exceptional`
    /// is an exception leaving the block (the unwind is passing).
    ///
    /// # Safety
    /// The pieces of `self` are what the block's start made.
    pub unsafe fn finish(&mut self, exceptional: bool) {
        // SAFETY: the caller's contract.
        unsafe {
            throw::find_and_unlink_frame(self.frame_info);
            if self.rethrown == 0 && is_cxx_exception(self.exception) && throw::is_exception_object_to_be_destroyed((*self.exception).information[1]) {
                throw::destruct_exception_object(self.exception, true);
            }
            let p = ptd();
            (*p).cur_exception = self.old_exception;
            (*p).cur_context = self.old_context;
            if self.v4 {
                (*p).unwind_state = if exceptional { self.try_low } else { NO_STATE };
            }
        }
    }
}

/// `ExFilterRethrow`: whether an exception leaving a `catch` block is a
/// `throw;` of the exception being handled, which this block's call handles
/// itself. Also notes that the exception object is the same one (then it is
/// not destroyed with the block).
///
/// # Safety
/// `new` is valid; `st` is the block's state.
unsafe fn ex_filter_rethrow(new: *const Record, st: *mut CatchState) -> bool {
    // SAFETY: the caller's contract.
    unsafe {
        (*st).rethrown = 0;
        if is_cxx_exception(new) && (*new).information[1] == (*(*st).exception).information[1] {
            (*st).rethrown = 1;
        }
        if is_cxx_exception(new) && (*new).information[2] == 0 {
            (*ptd()).rethrow = 1;
            (*st).rethrown = 1;
            return true;
        }
        false
    }
}

/// Calls the `catch` block `funclet` (the parent function's frame is
/// `frame`), protected as the module comment says. Returns where the
/// function goes on.
///
/// # Safety
/// `funclet` is a catch funclet of the function whose frame this is; `state`
/// is set up.
pub unsafe fn call_catch(funclet: usize, frame: u64, state: *mut CatchState) -> usize {
    // SAFETY: the caller's contract.
    unsafe { opos_cxx_call_catch(funclet, funclet, frame, state) }
}

// `opos_cxx_call_catch(f, a, frame, state)`: the frame is 0x28 bytes, the
// state pointer at 0x20. Its handler runs for both phases (the `__try` has
// an `__except` and the whole is in a `__finally`). Landing code is where
// the unwind that a rethrow starts ends.
global_asm!(
    ".text",
    ".globl opos_cxx_call_catch",
    ".def opos_cxx_call_catch; .scl 2; .type 32; .endef",
    ".seh_proc opos_cxx_call_catch",
    "opos_cxx_call_catch:",
    ".seh_handler {guard}, @unwind, @except",
    "sub rsp, 0x28",
    ".seh_stackalloc 0x28",
    ".seh_endprologue",
    "mov [rsp + 0x20], r9",
    "mov rax, rcx",
    "mov rcx, rdx",
    "mov rdx, r8",
    "call rax",
    // A return address that is the start of an epilogue is not in the
    // function as far as the unwinder is concerned (no handler is offered).
    "nop",
    "add rsp, 0x28",
    "ret",
    ".globl opos_cxx_catch_landing",
    ".def opos_cxx_catch_landing; .scl 2; .type 32; .endef",
    "opos_cxx_catch_landing:",
    "mov rcx, [rsp + 0x20]",
    "call {reraise}",
    "xor eax, eax",
    "add rsp, 0x28",
    "ret",
    ".seh_endproc",
    guard = sym catch_guard,
    reraise = sym reraise,
);

/// The language handler of `opos_cxx_call_catch`.
unsafe extern "system" fn catch_guard(record: *mut Record, frame: u64, _context: *mut Context, dc: *mut Dc) -> i32 {
    // SAFETY: the dispatcher's or unwinder's arguments; the state pointer is
    // in the frame `opos_cxx_call_catch` allocated.
    unsafe {
        let st = *((frame + 0x20) as *const *mut CatchState);
        let landing = opos_cxx_catch_landing as *const () as usize as u64;
        if (*record).flags & (ex::UNWINDING | ex::EXIT_UNWIND) == 0 {
            let handled = ex_filter_rethrow(record, st);
            if !handled && (*st).v4 {
                (*ptd()).unwind_state = (*st).catch_high;
            }
            if handled {
                // The `throw;` leaves the `catch` block: unwind to the code
                // that raises the exception again.
                abi::RtlUnwindEx(frame, landing, record, u64::from((*record).code), (*dc).context, (*dc).history_table);
            }
            return ex::DISPOSITION_CONTINUE_SEARCH;
        }
        // Unwinding: unless the unwind ends in our landing code (then the
        // block continues), another exception is leaving the `catch` block.
        if (*record).flags & ex::TARGET_UNWIND != 0 && (*dc).target_ip == landing {
            return ex::DISPOSITION_CONTINUE_SEARCH;
        }
        (*st).finish(true);
    }
    ex::DISPOSITION_CONTINUE_SEARCH
}

/// What the landing code does: the exception being handled is raised
/// again (a rethrown exception continues to the frames around the `try`,
/// as if the `catch` block were not there).
///
/// # Safety
/// `st` is the state of the block that rethrew.
unsafe extern "system" fn reraise(st: *mut CatchState) {
    // SAFETY: the caller's state.
    unsafe {
        let p: *mut Ptd = ptd();
        (*st).rethrown = 1;
        (*p).rethrow = 0;
        if (*st).v4 {
            (*p).unwind_state = (*st).catch_high;
        }
        let r = &*(*st).exception;
        abi::RaiseException(r.code, r.flags, r.number_parameters, r.information.as_ptr());
    }
}
