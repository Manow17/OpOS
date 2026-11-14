//! `__C_specific_handler`: the language handler MSVC gives functions with
//! `__try` blocks. Its handler data is a scope table, a count and then one
//! record per `__try` block, innermost first:
//!
//! ```text
//! u32 begin, end   the block's code (RVAs, end exclusive)
//! u32 handler      __except: its filter (RVA), or 1 for a filter that is
//!                  the constant EXCEPTION_EXECUTE_HANDLER;
//!                  __finally: the termination handler (RVA)
//! u32 target       __except: the __except block (RVA); __finally: 0
//! ```
//!
//! Dispatching an exception, the filters of the `__except` blocks around
//! the frame's pc run in table order: EXCEPTION_CONTINUE_EXECUTION (any
//! negative value) continues execution, EXCEPTION_CONTINUE_SEARCH goes on
//! to the next block and then the next frame. A filter is called as
//! `LONG f(EXCEPTION_POINTERS*, ULONG64 establisher_frame)`; it finds the
//! function's locals from the establisher frame.
//!
//! Not yet: EXCEPTION_EXECUTE_HANDLER, which unwinds the stack to the
//! `__except` block (`RtlUnwindEx`, running `__finally` blocks on the way):
//! for now it ends the process with STATUS_NOT_IMPLEMENTED and a log line.
//! When `RtlUnwindEx` exists, this handler also runs the termination
//! handlers (`__finally`) while unwinding.

use crate::except::{DispatcherContext, Pointers, end_process};
use opos_rtl::unwind::Context;
use opos_winabi::exception::{self as ex, Record};

const STATUS_NOT_IMPLEMENTED: u32 = 0xC000_0002;

/// One SCOPE_TABLE record (see the module comment).
#[derive(Clone, Copy)]
#[repr(C)]
struct Scope {
    begin: u32,
    end: u32,
    handler: u32,
    target: u32,
}

/// A `__except` filter (see the module comment).
type Filter = unsafe extern "system" fn(*mut Pointers, u64) -> i32;

/// A filter that is the constant EXCEPTION_EXECUTE_HANDLER (no code).
const EXECUTE_HANDLER_FILTER: u32 = 1;

/// The language handler of functions with `__try` blocks (see the module
/// comment). Returns an EXCEPTION_DISPOSITION.
///
/// # Safety
/// Called by the exception dispatcher for a frame whose handler data is a
/// scope table: valid record, context and dispatcher context.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn __C_specific_handler(record: *mut Record, frame: u64, context: *mut Context, dispatch: *mut DispatcherContext) -> i32 {
    // SAFETY: the dispatcher's record and dispatcher context.
    let (flags, dc) = unsafe { ((*record).flags, &*dispatch) };
    if flags & (ex::UNWINDING | ex::EXIT_UNWIND) != 0 {
        // The termination handlers run while unwinding, which comes with
        // RtlUnwindEx (not yet). Nothing unwinds before then.
        return ex::DISPOSITION_CONTINUE_SEARCH;
    }
    let table = dc.handler_data as *const u32;
    // SAFETY: the scope table: a count, then that many records.
    let count = unsafe { table.read_unaligned() };
    let scopes = table.wrapping_add(1) as *const Scope;
    let pc = dc.control_pc.wrapping_sub(dc.image_base);
    let mut pointers = Pointers { record, context };
    for i in dc.scope_index..count {
        // SAFETY: as above.
        let s = unsafe { scopes.add(i as usize).read_unaligned() };
        if pc < u64::from(s.begin) || pc >= u64::from(s.end) || s.target == 0 {
            continue;
        }
        let value = if s.handler == EXECUTE_HANDLER_FILTER {
            ex::EXECUTE_HANDLER
        } else {
            // SAFETY: the filter's code in the frame's image.
            let filter: Filter = unsafe { core::mem::transmute((dc.image_base + u64::from(s.handler)) as usize) };
            // SAFETY: as above, with the exception and the frame.
            unsafe { filter(&mut pointers, frame) }
        };
        if value < 0 {
            return ex::DISPOSITION_CONTINUE_EXECUTION;
        }
        if value > 0 {
            // Unwinding to the __except block comes with RtlUnwindEx (the
            // next step).
            opos_dllrt::log(format_args!(
                "exception {:#010x}: running an __except block needs unwinding, which is not supported yet: ending the process",
                // SAFETY: the dispatcher's record.
                unsafe { (*record).code }
            ));
            end_process(STATUS_NOT_IMPLEMENTED);
        }
    }
    ex::DISPOSITION_CONTINUE_SEARCH
}
