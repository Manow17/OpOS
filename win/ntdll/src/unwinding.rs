//! Unwinding, as Microsoft's x64 exception-handling documentation
//! describes it:
//!
//! * `RtlUnwindEx` undoes the frames from its caller outwards to a target
//!   frame, calling the unwind handler (UNW_FLAG_UHANDLER) of each frame on
//!   the way with the record marked EXCEPTION_UNWINDING, and then resumes
//!   the target frame at a given address with RAX set to a given value. A
//!   `__try` function's handler (`__C_specific_handler`, scope.rs) runs the
//!   `__finally` blocks being left; it starts an unwind itself to reach an
//!   `__except` block.
//! * `RtlUnwind` is the same with a context of its own, and `_local_unwind`
//!   an unwind without a record (MSVC calls it when code leaves a `__try`
//!   block that has a `__finally` by `return`, `goto`, `break` or
//!   `continue`, so that the block runs).
//! * `RtlRestoreContext` resumes a context. For `longjmp`'s record
//!   (STATUS_LONGJUMP) it takes the registers from the jump buffer.
//! * [`unwind_unhandled`]: what Windows does when no handler takes an
//!   exception: the frames are unwound before the process ends.
//!
//! Not yet:
//!
//! * STATUS_UNWIND_CONSOLIDATE (C++): `RtlRestoreContext` with such a record
//!   calls the callback in ExceptionInformation[0], from a frame whose
//!   caller is the context being resumed, and resumes where it says. C++
//!   `catch` blocks need it; it comes with C++ exceptions. For now such a
//!   record ends the process with a log line (it is never produced yet).
//! * Collided unwinds (an unwind started while a handler called by another
//!   unwind runs, which on Windows takes over the first one where it was).
//!   They come from an unwinder frame with its own handler, which OpOS does
//!   not have yet; a handler answering ExceptionCollidedUnwind is treated as
//!   an invalid answer.

use crate::except::{AlignedContext, DispatcherContext, HISTORY_TABLE_SIZE, LanguageHandler, dispatcher_address, end_process, get, put, raise_noncontinuable, resume, stack_limits};
use crate::unwind::{RtlCaptureContext, RtlLookupFunctionEntry, RtlVirtualUnwind};
use core::ptr::null_mut;
use opos_rtl::unwind::{Context, Function, UNW_FLAG_UHANDLER};
use opos_winabi::context as cx;
use opos_winabi::exception::{self as ex, Record};

const STATUS_INVALID_DISPOSITION: u32 = 0xC000_0026;
const STATUS_BAD_FUNCTION_TABLE: u32 = 0xC000_00FF;
const STATUS_NOT_IMPLEMENTED: u32 = 0xC000_0002;

/// Where an unwind ends.
#[derive(Clone, Copy)]
enum Until {
    /// At the frame whose establisher frame this is.
    Frame(u64),
    /// Past the last frame of the stack.
    End,
}

/// Why a walk stopped.
enum Stop {
    /// At the target frame: the context is that frame's.
    Target,
    /// At the end of the stack.
    End,
    /// At a frame that cannot be: the exception code to raise.
    Bad(u32),
}

fn read_u64(c: *const Context, at: usize) -> u64 {
    // SAFETY: callers pass a valid CONTEXT and an offset inside it.
    get(unsafe { &*c }, at)
}

fn write_u64(c: *mut Context, at: usize, v: u64) {
    // SAFETY: as above.
    put(unsafe { &mut *c }, at, v)
}

/// Undoes frames from the context at `cur` outwards, as far as `until`,
/// calling each frame's unwind handler with `record`, the frame's context
/// (the one at `cur`, which the handler may change) and a
/// [`DispatcherContext`] whose TargetIp is `target_ip`. At the target frame
/// the record is also marked EXCEPTION_TARGET_UNWIND during the call, and
/// the walk stops with that frame's context at `cur`. `exact` says that
/// `cur` is where an exception happened (its pc is not a return address).
///
/// # Safety
/// `record` and `cur` are valid; `cur` is a context of this thread.
unsafe fn walk(until: Until, target_ip: u64, record: *mut Record, cur: *mut Context, history: *mut u8, mut exact: bool) -> Stop {
    let (low, high) = stack_limits();
    let mut next = AlignedContext([0; cx::SIZE]);
    // Handlers always get a history table, as on Windows.
    let mut own_history = [0u64; HISTORY_TABLE_SIZE / 8];
    let history = if history.is_null() { own_history.as_mut_ptr() as *mut u8 } else { history };
    let dispatcher = dispatcher_address();
    loop {
        let (pc, sp) = (read_u64(cur, cx::RIP), read_u64(cur, cx::RSP));
        // The end of the stack: the thread's first function "returns" to
        // the 0 the kernel left above its home area. (Where an exception
        // happened, the pc may be 0: a call through a null pointer.)
        if (pc == 0 && !exact) || sp >= high {
            return Stop::End;
        }
        let mut base = 0;
        // SAFETY: a valid out pointer.
        let entry = unsafe { RtlLookupFunctionEntry(pc, &mut base, history as usize) };
        if entry == 0 {
            // A leaf function: the return address is on top of the stack.
            if sp < low || sp & 7 != 0 {
                return Stop::Bad(ex::STATUS_BAD_STACK);
            }
            // SAFETY: inside the thread's stack.
            write_u64(cur, cx::RIP, unsafe { (sp as *const u64).read() });
            write_u64(cur, cx::RSP, sp + 8);
            exact = false;
            continue;
        }
        // Undoing KiUserExceptionDispatcher's frame leads to the context of
        // a CPU exception, whose pc is the faulting instruction's.
        // SAFETY: the entry RtlLookupFunctionEntry found.
        exact = base + u64::from(unsafe { (*(entry as *const Function)).begin }) == dispatcher;
        // SAFETY: the caller's context.
        next.0 = unsafe { *cur };
        let (mut data, mut frame) = (0usize, 0u64);
        // SAFETY: the entry covering `pc` and a context at `pc`; valid out
        // pointers.
        let handler = unsafe { RtlVirtualUnwind(UNW_FLAG_UHANDLER, base, pc, entry as *const Function, &mut next.0, &mut data, &mut frame, null_mut()) };
        if frame < low || frame > high || frame & 7 != 0 {
            return Stop::Bad(ex::STATUS_BAD_STACK);
        }
        let at_target = match until {
            Until::Frame(target) if frame > target => return Stop::Bad(ex::STATUS_INVALID_UNWIND_TARGET),
            Until::Frame(target) => frame == target,
            Until::End => false,
        };
        if handler != 0 {
            let mut dc = DispatcherContext {
                control_pc: pc,
                image_base: base,
                function_entry: entry as *const Function,
                establisher_frame: frame,
                target_ip,
                context: cur,
                language_handler: handler,
                handler_data: data,
                history_table: history,
                scope_index: 0,
                fill: 0,
            };
            // SAFETY: the frame's language handler: EXCEPTION_DISPOSITION
            // h(EXCEPTION_RECORD*, ULONG64, CONTEXT*, DISPATCHER_CONTEXT*).
            let handler: LanguageHandler = unsafe { core::mem::transmute(handler) };
            // SAFETY: the caller's record; then the call, with valid
            // arguments.
            let answer = unsafe {
                // As on Windows (measured), the flag stays set afterwards.
                if at_target {
                    (*record).flags |= ex::TARGET_UNWIND;
                }
                handler(record, frame, cur, &mut dc)
            };
            if answer != ex::DISPOSITION_CONTINUE_SEARCH {
                raise_noncontinuable(STATUS_INVALID_DISPOSITION);
                end_process(STATUS_INVALID_DISPOSITION);
            }
        }
        if at_target {
            return Stop::Target;
        }
        // SAFETY: as above.
        unsafe { *cur = next.0 };
    }
}

/// Raises `code` for an unwind that cannot go on; ends the process if a
/// vectored handler continues it.
fn unwind_failed(code: u32) -> ! {
    raise_noncontinuable(code);
    end_process(code)
}

/// Undoes the frames from the caller to the frame whose establisher frame
/// is `target_frame`, calling the unwind handler of each with `record`
/// (STATUS_UNWIND if null) marked EXCEPTION_UNWINDING, and resumes that
/// frame at `target_ip` with RAX = `return_value` (through
/// [`RtlRestoreContext`], so `longjmp`'s record works). `context` is where
/// the frames' contexts are kept meanwhile (the handlers get it). A null
/// `target_frame` is an exit unwind (EXCEPTION_EXIT_UNWIND): every frame is
/// undone, and at the end of the stack, as on Windows, STATUS_BAD_FUNCTION_TABLE
/// is raised (nothing is left to resume), which unwinds the frames once
/// more if nothing takes it. A target frame the walk passes, or a frame
/// outside the thread's stack, raises STATUS_INVALID_UNWIND_TARGET or
/// STATUS_BAD_STACK. The history table is passed on to the handlers (an
/// empty one if `history` is null).
///
/// # Safety
/// `record` is null or a valid record; `context` is a writable CONTEXT;
/// the target frame is a frame of this thread's stack.
#[unsafe(no_mangle)]
#[inline(never)]
pub unsafe extern "system" fn RtlUnwindEx(target_frame: u64, target_ip: u64, record: *mut Record, return_value: u64, context: *mut Context, history: *mut u8) {
    let mut here = AlignedContext([0; cx::SIZE]);
    // SAFETY: a 16-byte aligned CONTEXT.
    unsafe { RtlCaptureContext(&mut here.0) };
    let mut own = Record::new(ex::STATUS_UNWIND, 0);
    let record = if record.is_null() {
        own.address = get(&here.0, cx::RIP) as usize;
        &mut own as *mut Record
    } else {
        record
    };
    // SAFETY: the caller's record and context buffer; the walk starts in
    // this function, at the capture.
    unsafe {
        // As on Windows (measured): the caller's record becomes an unwind
        // record, except for the two kinds RtlRestoreContext reads.
        if !matches!((*record).code, ex::STATUS_LONGJUMP | ex::STATUS_UNWIND_CONSOLIDATE) {
            (*record).code = ex::STATUS_UNWIND;
        }
        (*record).flags |= ex::UNWINDING | if target_frame == 0 { ex::EXIT_UNWIND } else { 0 };
        *context = here.0;
        let until = if target_frame == 0 { Until::End } else { Until::Frame(target_frame) };
        match walk(until, target_ip, record, context, history, false) {
            Stop::Target => {
                write_u64(context, cx::RAX, return_value);
                write_u64(context, cx::RIP, target_ip);
                RtlRestoreContext(context, record)
            }
            // Nothing is left to resume.
            Stop::End if target_frame == 0 => unwind_failed(STATUS_BAD_FUNCTION_TABLE),
            Stop::End => unwind_failed(ex::STATUS_INVALID_UNWIND_TARGET),
            Stop::Bad(code) => unwind_failed(code),
        }
    }
}

/// `RtlUnwindEx` with a context of its own and no history table.
///
/// # Safety
/// As for [`RtlUnwindEx`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlUnwind(target_frame: u64, target_ip: u64, record: *mut Record, return_value: u64) {
    let mut context = AlignedContext([0; cx::SIZE]);
    // SAFETY: the caller's contract; a context buffer.
    unsafe { RtlUnwindEx(target_frame, target_ip, record, return_value, &mut context.0, null_mut()) }
}

/// Unwinds to `target_ip` in the frame `target_frame` (the caller's own),
/// with no record: the `__finally` blocks around the call run, and the
/// caller goes on at `target_ip`.
///
/// # Safety
/// As for [`RtlUnwindEx`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn _local_unwind(target_frame: u64, target_ip: u64) {
    // SAFETY: the caller's contract.
    unsafe { RtlUnwind(target_frame, target_ip, null_mut(), 0) }
}

/// Resumes the thread from `context`. With a STATUS_LONGJUMP `record`, the
/// registers `setjmp` saved in its jump buffer (ExceptionInformation[0])
/// replace the context's (nonvolatile integer registers, rsp, rip, MXCSR,
/// the x87 control word, XMM6-15).
///
/// # Safety
/// `context` is a complete context of this thread; `record` is null or a
/// valid record; for STATUS_LONGJUMP, its argument is a jump buffer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlRestoreContext(context: *mut Context, record: *mut Record) -> ! {
    // SAFETY: the caller's context.
    let mut c = AlignedContext(unsafe { *context });
    // SAFETY: the caller's record, if any.
    if let Some(r) = unsafe { record.as_ref() } {
        if r.code == ex::STATUS_LONGJUMP && r.number_parameters >= 1 {
            // SAFETY: setjmp's jump buffer.
            unsafe { crate::jump::load(&mut c.0, r.information[0]) };
        } else if r.code == ex::STATUS_UNWIND_CONSOLIDATE {
            // Resuming the context without the callback would be wrong
            // silently; nothing produces such a record yet.
            opos_dllrt::log(format_args!("RtlRestoreContext: STATUS_UNWIND_CONSOLIDATE is not supported yet: ending the process"));
            end_process(STATUS_NOT_IMPLEMENTED);
        }
    }
    resume(&mut c.0)
}

// ------------------------------------------------------------ unhandled ----

/// Unwinds every frame from `context` (where the exception was raised)
/// outwards, calling their unwind handlers with `record` marked
/// EXCEPTION_UNWINDING: what Windows does for an exception nothing takes,
/// before the process ends. Stops quietly at a frame outside the stack.
///
/// # Safety
/// `record` and `context` are valid; `context` is where the exception was
/// raised.
pub(crate) unsafe fn unwind_unhandled(record: *mut Record, context: *const Context) {
    // SAFETY: the caller's record and context; the walk works on copies
    // (the record's code is the process's exit code).
    unsafe {
        let mut walk_context = AlignedContext(*context);
        let mut unwinding = *record;
        unwinding.flags |= ex::UNWINDING;
        walk(Until::End, 0, &mut unwinding, &mut walk_context.0, null_mut(), true);
    }
}
