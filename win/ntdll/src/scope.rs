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
//! to the next block and then the next frame, and EXCEPTION_EXECUTE_HANDLER
//! (any positive value) unwinds the stack to the `__except` block
//! (`RtlUnwindEx`), which then runs with the exception code in eax (what
//! `GetExceptionCode()` there reads). A filter is called as
//! `LONG f(EXCEPTION_POINTERS*, ULONG64 establisher_frame)`; it finds the
//! function's locals from the establisher frame.
//!
//! Unwinding, the termination handlers (`__finally`) of the blocks around
//! the frame's pc run in table order, called as
//! `void f(BOOLEAN abnormal = TRUE, ULONG64 establisher_frame)`. In the
//! target frame they stop at the block the unwind goes to: the `__except`
//! block that is the target, or a `__try` block the target address is still
//! in. The dispatcher context's ScopeIndex says where to start, and is set
//! past each block before its handler runs.

use crate::except::{DispatcherContext, Pointers};
use crate::unwinding::RtlUnwindEx;
use opos_rtl::unwind::Context;
use opos_winabi::exception::{self as ex, Record};

/// One SCOPE_TABLE record (see the module comment).
#[derive(Clone, Copy)]
#[repr(C)]
struct Scope {
    begin: u32,
    end: u32,
    handler: u32,
    target: u32,
}

impl Scope {
    fn covers(&self, rva: u64) -> bool {
        rva >= u64::from(self.begin) && rva < u64::from(self.end)
    }
}

/// A `__except` filter (see the module comment).
type Filter = unsafe extern "system" fn(*mut Pointers, u64) -> i32;

/// A `__finally` block (see the module comment).
type Termination = unsafe extern "system" fn(u8, u64);

/// A filter that is the constant EXCEPTION_EXECUTE_HANDLER (no code).
const EXECUTE_HANDLER_FILTER: u32 = 1;

/// The language handler of functions with `__try` blocks (see the module
/// comment). Returns an EXCEPTION_DISPOSITION, unless it unwinds to an
/// `__except` block (then it does not return).
///
/// # Safety
/// Called by the exception dispatcher or the unwinder for a frame whose
/// handler data is a scope table: valid record, context and dispatcher
/// context.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn __C_specific_handler(record: *mut Record, frame: u64, context: *mut Context, dispatch: *mut DispatcherContext) -> i32 {
    // SAFETY: the dispatcher's record and dispatcher context.
    let (flags, dc) = unsafe { ((*record).flags, &mut *dispatch) };
    let table = dc.handler_data as *const u32;
    // SAFETY: the scope table: a count, then that many records.
    let count = unsafe { table.read_unaligned() };
    let scopes = table.wrapping_add(1) as *const Scope;
    // SAFETY: as above, for i < count.
    let scope = |i: u32| unsafe { scopes.add(i as usize).read_unaligned() };
    let pc = dc.control_pc.wrapping_sub(dc.image_base);

    if flags & (ex::UNWINDING | ex::EXIT_UNWIND) != 0 {
        let target = dc.target_ip.wrapping_sub(dc.image_base);
        let in_target_frame = flags & ex::TARGET_UNWIND != 0;
        for i in dc.scope_index..count {
            let s = scope(i);
            if !s.covers(pc) {
                continue;
            }
            // The unwind ends in this block: either its `__except` block is
            // the target, or the target is a place inside it (not left, so
            // neither it nor the blocks around it are).
            if in_target_frame && ((s.target != 0 && target == u64::from(s.target)) || (s.target == 0 && s.covers(target))) {
                break;
            }
            if s.target == 0 {
                dc.scope_index = i + 1;
                // SAFETY: the termination handler's code in the frame's
                // image.
                let f: Termination = unsafe { core::mem::transmute((dc.image_base + u64::from(s.handler)) as usize) };
                // SAFETY: as above, with the frame.
                unsafe { f(1, frame) };
            }
        }
        return ex::DISPOSITION_CONTINUE_SEARCH;
    }

    let mut pointers = Pointers { record, context };
    for i in dc.scope_index..count {
        let s = scope(i);
        if !s.covers(pc) || s.target == 0 {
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
            // SAFETY: the frame is on the stack; the dispatcher's context
            // (the walk's copy) is free to be overwritten.
            unsafe { RtlUnwindEx(frame, dc.image_base + u64::from(s.target), record, u64::from((*record).code), dc.context, dc.history_table) };
        }
    }
    ex::DISPOSITION_CONTINUE_SEARCH
}
