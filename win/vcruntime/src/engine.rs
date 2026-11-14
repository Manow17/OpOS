//! The frame handlers of C++ code: what `__CxxFrameHandler3` (older
//! compilers, and `/d2FH4-`) and `__CxxFrameHandler4` (current ones) do when
//! the exception dispatcher or the unwinder calls them for a function with
//! `try` blocks or objects with destructors.
//!
//! Searching (the first pass), a handler looks for a `catch` block of the
//! frame's function that takes the exception: the `try` blocks around the
//! point the function was left from (`catch_it`), tried in order, each
//! `catch` against each type the exception can be caught as. Finding one,
//! it does what the language needs before the block runs: copies the
//! exception into the `catch` parameter, then unwinds everything between
//! the throw and the function (`RtlUnwindEx` with STATUS_UNWIND_CONSOLIDATE,
//! which runs the destructors of the frames on the way and then calls
//! [`catch_block_v3`]/[`catch_block_v4`] from the function's context, on
//! the stack as it is). The callback runs the block and returns the address
//! the function continues at; the function's own objects from inside the
//! `try` are destroyed before (the target frame's handler is asked to
//! unwind to the `try`'s state).
//!
//! Unwinding (the second pass), a handler destroys the objects the frame
//! had constructed: the unwind map says, state by state, what to run.
//!
//! Where the two table layouts differ ([`Info`]) is where the frame keeps the
//! state it is unwound to (a slot in the frame for the older ones, the
//! dispatcher context and the thread's data for the newer) and how a
//! `catch` funclet finds its parent's frame; the rest is the same.

use crate::abi::{self, Context, Dc, Record};
use crate::guard::{self, CatchState, Guard};
use crate::ptd::{FrameInfo, NO_STATE, Ptd, ptd};
use crate::throw;
use opos_rtl::cxxeh::{self as eh, CatchCopy, CatchableType, EH_MAGIC_NUMBER1, EH_MAGIC_NUMBER2, EH_MAGIC_NUMBER3, Handler, FuncInfo3, FuncInfo4, ThrowInfo, TryBlock};
use opos_winabi::exception as ex;

const ANY_UNWIND: u32 = ex::UNWINDING | ex::EXIT_UNWIND | ex::TARGET_UNWIND | ex::COLLIDED_UNWIND;

/// The function table of the frame being handled, in either layout.
#[derive(Clone, Copy)]
pub enum Info {
    /// `FuncInfo` at the address (the callback of a `catch` needs it).
    V3 { f: FuncInfo3, addr: usize },
    /// `FuncInfo4` of the function or funclet that starts at `start` (an RVA).
    V4 { f: FuncInfo4, start: u32 },
}

impl Info {
    unsafe fn max_state(&self, base: usize) -> i32 {
        match self {
            Info::V3 { f, .. } => f.max_state,
            // SAFETY: the table of the image at `base`.
            Info::V4 { f, .. } => (unsafe { f.states(base) }) as i32,
        }
    }

    fn is_ehs(&self) -> bool {
        match self {
            Info::V3 { f, .. } => f.is_ehs(),
            Info::V4 { f, .. } => f.is_ehs(),
        }
    }

    unsafe fn state_from_ip(&self, base: usize, ip: usize) -> i32 {
        match self {
            // SAFETY: the table of the image at `base`.
            Info::V3 { f, .. } => unsafe { f.state_from_ip(base, ip) },
            // SAFETY: as above.
            Info::V4 { f, start } => unsafe { f.state_from_ip(base, *start, ip) },
        }
    }

    /// Whether the frame is a `catch` funclet (only the newer tables say so
    /// of themselves; the older ones' handler finds out from the frame's
    /// state).
    unsafe fn in_catch(&self, base: usize, dc: &Dc) -> bool {
        match self {
            Info::V3 { f, .. } => {
                // SAFETY: the table of the image at `base`.
                unsafe { f.catch_try_block(base, f.state_from_ip(base, dc.control_pc as usize)) }.is_some()
            }
            Info::V4 { f, .. } => f.is_catch(),
        }
    }

    /// The frame of the function itself: for a `catch` funclet, the
    /// function's, which the funclet keeps at a known place in its own.
    unsafe fn establisher(&self, base: usize, dc: &Dc, p_rn: *const u64) -> u64 {
        // SAFETY: the dispatcher's frame; the funclets' slots are in it.
        unsafe {
            match self {
                Info::V3 { f, .. } => {
                    let state = f.state_from_ip(base, dc.control_pc as usize);
                    let funclet = dc.function_start();
                    for i in (0..f.try_blocks).rev() {
                        let t = f.try_block(base, i);
                        if state <= t.try_high || state > t.catch_high {
                            continue;
                        }
                        for k in 0..t.catches {
                            if f.handler(base, &t, k).handler as u32 == funclet {
                                let h = f.handler(base, &t, k);
                                return ((*p_rn).wrapping_add(h.frame as i64 as u64) as *const u64).read_unaligned();
                            }
                        }
                    }
                    *p_rn
                }
                Info::V4 { f, .. } => {
                    if f.is_catch() {
                        ((*p_rn).wrapping_add(u64::from(f.frame)) as *const u64).read_unaligned()
                    } else {
                        *p_rn
                    }
                }
            }
        }
    }
}

// ------------------------------------------------------------- unwinding ----

/// `FrameUnwindToState`: runs the unwind actions of the frame's objects from
/// the state it is in down to (not including) state `target`.
///
/// # Safety
/// The dispatcher's arguments; `p_rn` points at the frame of the function
/// `info` describes (or, in a `catch` funclet, the function's).
unsafe fn unwind_to_state(p_rn: *mut u64, dc: *mut Dc, info: &Info, target: i32) {
    // SAFETY: the caller's contract; the table's and the frame's memory.
    unsafe {
        let p = ptd();
        let d = &mut *dc;
        let base = d.image_base as usize;
        let saved_base = (*p).image_base;
        match info {
            Info::V3 { f, .. } => {
                let help = ((*p_rn).wrapping_add(f.unwind_help as i64 as u64)) as *mut i32;
                let mut cur = *help;
                if cur == -2 {
                    cur = f.state_from_ip(base, d.control_pc as usize);
                }
                (*p).processing_throw += 1;
                while cur != -1 && cur > target {
                    if cur < -1 || cur >= f.max_state {
                        abi::abort();
                    }
                    let (next, action) = f.unwind_entry(base, cur);
                    cur = next;
                    if action != 0 {
                        *help = cur;
                        guard::call(eh::at(base, action), eh::at(base, action), *p_rn as usize, Guard::Unwind);
                        (*p).image_base = saved_base;
                    }
                }
                if (*p).processing_throw > 0 {
                    (*p).processing_throw -= 1;
                }
                if cur != -1 && cur > target {
                    abi::abort();
                }
                *help = cur;
            }
            Info::V4 { f, start } => {
                let mut cur = f.state_from_ip(base, *start, d.control_pc as usize);
                if d.scope_index != 0 {
                    if (*p).unwind_state != NO_STATE {
                        abi::abort();
                    }
                    cur = d.scope_index as i32 - 2;
                } else if (*p).unwind_state != NO_STATE {
                    cur = (*p).unwind_state;
                    (*p).unwind_state = NO_STATE;
                }
                (*p).processing_throw += 1;
                let frame = *p_rn as usize;
                let map = f.unwind(base);
                for (e, next) in map.walk(cur, target) {
                    if e.kind == eh::UW4_NONE {
                        continue;
                    }
                    d.scope_index = (next + 2) as u32;
                    let funclet = eh::at(base, e.action);
                    match e.kind {
                        eh::UW4_RVA => {
                            guard::call(funclet, funclet, frame, Guard::Unwind);
                        }
                        kind => {
                            let at = frame.wrapping_add(e.object as usize);
                            // SAFETY: the frame's slot (it holds the object's address).
                            let object = if kind == eh::UW4_DTOR_WITH_PTR_TO_OBJ { (at as *const usize).read_unaligned() } else { at };
                            guard::call(funclet, object, p_rn as usize, Guard::Unwind);
                        }
                    }
                    (*p).image_base = saved_base;
                }
                if (*p).processing_throw > 0 {
                    (*p).processing_throw -= 1;
                }
            }
        }
    }
}

/// `FrameUnwindToEmptyState`: unwinds the frame to nothing (in a `catch`
/// block of an older layout's function, to the state the `try` was left in).
///
/// # Safety
/// As for [`unwind_to_state`].
unsafe fn unwind_to_empty(p_rn: *mut u64, dc: *mut Dc, info: &Info) {
    // SAFETY: the caller's contract.
    unsafe {
        let d = &*dc;
        let base = d.image_base as usize;
        let mut frame = info.establisher(base, d, p_rn);
        let target = match info {
            Info::V3 { f, .. } => f.catch_try_block(base, f.state_from_ip(base, d.control_pc as usize)).map_or(-1, |t| t.try_high),
            Info::V4 { .. } => -1,
        };
        unwind_to_state(&mut frame, dc, info, target);
    }
}

// ------------------------------------------------------------- handlers ----

/// `__InternalCxxFrameHandler`: the part of both handlers that does not
/// depend on the table layout. Returns an EXCEPTION_DISPOSITION.
///
/// # Safety
/// The dispatcher's or unwinder's arguments.
pub unsafe fn internal_handler(rec: *mut Record, p_rn: *mut u64, ctx: *mut Context, dc: *mut Dc, info: &Info) -> i32 {
    // SAFETY: the caller's contract.
    unsafe {
        abi::validate_context(ctx);
        let r = &*rec;
        let d = &*dc;
        let base = d.image_base as usize;
        let p = ptd();
        // Other exceptions (SEH) in code that is compiled to leave them
        // alone (/EHs) are not a C++ frame's business, except the two
        // records the runtime itself makes.
        if (*p).rethrow == 0 && r.code != eh::EH_EXCEPTION_NUMBER {
            let special = if r.code == ex::STATUS_UNWIND_CONSOLIDATE {
                r.number_parameters == 15 && r.information[8] as u32 == EH_MAGIC_NUMBER1
            } else {
                r.code == ex::STATUS_LONGJUMP
            };
            if !special && info.is_ehs() {
                return ex::DISPOSITION_CONTINUE_SEARCH;
            }
        }
        if r.flags & ANY_UNWIND != 0 {
            let max = info.max_state(base);
            if max == 0 {
                return ex::DISPOSITION_CONTINUE_SEARCH;
            }
            if r.flags & ex::TARGET_UNWIND != 0 && r.code == ex::STATUS_LONGJUMP {
                let state = info.state_from_ip(base, d.target_ip as usize);
                if state < -1 || state >= max {
                    abi::abort();
                }
                unwind_to_state(p_rn, dc, info, state);
            } else if r.flags & ex::TARGET_UNWIND != 0 && r.code == ex::STATUS_UNWIND_CONSOLIDATE {
                // The unwind to the function a `catch` block continues in:
                // the objects built inside its `try` are destroyed.
                let state = r.information[3] as i32;
                if state < -1 || state >= max {
                    abi::abort();
                }
                unwind_to_state(r.information[1] as *mut u64, dc, info, state);
            } else {
                unwind_to_empty(p_rn, dc, info);
            }
            return ex::DISPOSITION_CONTINUE_SEARCH;
        }
        // Searching. A function with no `try` has nothing to find, unless it
        // is `noexcept`.
        let tries = match info {
            Info::V3 { f, .. } => f.try_blocks,
            Info::V4 { f, .. } => f.try_block_count(base),
        };
        if tries == 0 {
            let spec = match info {
                Info::V3 { f, .. } => f.es_types(base).is_some(),
                Info::V4 { .. } => false,
            };
            let noexcept = match info {
                Info::V3 { f, .. } => f.is_noexcept(),
                Info::V4 { f, .. } => f.is_noexcept(),
            };
            if !spec && !noexcept {
                return ex::DISPOSITION_CONTINUE_SEARCH;
            }
        }
        // An exception from a newer compiler names its own handler.
        if r.code == eh::EH_EXCEPTION_NUMBER && r.number_parameters >= 3 && r.information[0] as u32 > EH_MAGIC_NUMBER3 {
            let ti = r.information[2] as *const ThrowInfo;
            if !ti.is_null() && (*ti).forward_compat != 0 {
                let target = eh::at((*p).throw_image_base, (*ti).forward_compat);
                if target != 0 {
                    type Forward = unsafe extern "C" fn(*mut Record, *mut u64, *mut Context, *mut Dc, usize, i32, usize, u8) -> i32;
                    let f: Forward = core::mem::transmute(target);
                    let table = match info {
                        Info::V3 { addr, .. } => *addr,
                        Info::V4 { .. } => 0,
                    };
                    return f(rec, p_rn, ctx, dc, table, 0, 0, 0);
                }
            }
        }
        find_handler(rec, p_rn, ctx, dc, info);
        ex::DISPOSITION_CONTINUE_SEARCH
    }
}

/// The state a search starts from: where the function is, unless an exception
/// raised from a `catch` block of it is passing (then past that block's
/// `try`).
///
/// # Safety
/// As for [`unwind_to_state`].
unsafe fn search_state(p_rn: *mut u64, dc: *mut Dc, info: &Info) -> i32 {
    // SAFETY: the caller's contract.
    unsafe {
        let d = &*dc;
        let base = d.image_base as usize;
        let p = ptd();
        match info {
            Info::V3 { f, .. } => {
                let state = f.state_from_ip(base, d.control_pc as usize);
                let frame = info.establisher(base, d, p_rn);
                let help = frame.wrapping_add(f.unwind_help as i64 as u64) as *mut i32;
                let seen = *help.add(1);
                if state > seen {
                    *help = state;
                    *help.add(1) = state;
                    state
                } else {
                    seen
                }
            }
            Info::V4 { f, start } => {
                let mut state = f.state_from_ip(base, *start, d.control_pc as usize);
                if d.scope_index != 0 {
                    if (*p).unwind_state != NO_STATE {
                        abi::abort();
                    }
                    state = d.scope_index as i32 - 2;
                } else if (*p).unwind_state != NO_STATE {
                    state = (*p).unwind_state;
                    (*p).unwind_state = NO_STATE;
                }
                state
            }
        }
    }
}

/// The `try` blocks of the function, innermost first as the table lists them.
unsafe fn for_each_try(info: &Info, base: usize, state: i32, control_state: i32, f: &mut dyn FnMut(&TryBlock) -> bool) {
    // SAFETY: the table of the image at `base`.
    unsafe {
        match info {
            Info::V3 { f: fi, .. } => {
                let (start, end) = fi.trys_to_check(base, state, control_state);
                for i in start..end {
                    let t = fi.try_block(base, i);
                    if state >= t.try_low && state <= t.try_high && f(&t) {
                        return;
                    }
                }
            }
            Info::V4 { f: fi, .. } => {
                for t in fi.try_blocks(base) {
                    if state >= t.try_low && state <= t.try_high && f(&t) {
                        return;
                    }
                }
            }
        }
    }
}

/// Ends the program with `terminate`, having made the exception the current
/// one (a terminate handler may ask for it).
unsafe fn terminate_with(rec: *mut Record, ctx: *mut Context) -> ! {
    // SAFETY: this thread's state.
    unsafe {
        let p = ptd();
        (*p).cur_exception = rec;
        (*p).cur_context = ctx.cast();
        abi::terminate()
    }
}

/// `FindHandler`: looks for a `catch` of the frame's function that takes the
/// exception, and runs it (this does not return then).
///
/// # Safety
/// As for [`internal_handler`].
unsafe fn find_handler(rec: *mut Record, p_rn: *mut u64, ctx: *mut Context, dc: *mut Dc, info: &Info) {
    // SAFETY: the caller's contract.
    unsafe {
        let p = ptd();
        let d = &*dc;
        let base = d.image_base as usize;
        let (mut rec, mut ctx) = (rec, ctx);
        let state = search_state(p_rn, dc, info);
        if state < -1 || state >= info.max_state(base) {
            abi::abort();
        }
        // `throw;`: the exception being handled is thrown again.
        if guard::is_cxx_exception(rec) && (*rec).information[2] == 0 {
            if (*p).cur_exception.is_null() {
                return;
            }
            rec = (*p).cur_exception;
            ctx = (*p).cur_context.cast();
            (*p).throw_image_base = (*rec).information[3];
            if guard::is_cxx_exception(rec) && (*rec).information[2] == 0 {
                abi::abort();
            }
        }
        if !guard::is_cxx_exception(rec) {
            // Another kind of exception (SEH) in a function compiled to let a
            // `catch (...)` take it is not supported.
            return;
        }
        let throw_base = (*p).throw_image_base;
        let ti = ThrowInfo::read((*rec).information[2]);
        let control = info.state_from_ip(base, d.control_pc as usize);
        for_each_try(info, base, state, control, &mut |t| {
            // The first `catch` that takes any of the types the exception can
            // be caught as.
            let mut found = None;
            let mut each = |h: Handler| -> bool {
                for ct_addr in ti.catchable(throw_base) {
                    let ct = CatchableType::read(ct_addr);
                    if eh::type_match(&h, &ct, &ti, base, throw_base) {
                        found = Some((h, ct));
                        return true;
                    }
                }
                false
            };
            match info {
                Info::V3 { f, .. } => {
                    for k in 0..t.catches {
                        if each(f.handler(base, t, k)) {
                            break;
                        }
                    }
                }
                Info::V4 { start, .. } => {
                    for h in eh::handlers4(base, t, *start) {
                        if each(h) {
                            break;
                        }
                    }
                }
            }
            if let Some((h, ct)) = found {
                // Does not return.
                catch_it(rec, p_rn, ctx, dc, info, &h, &ct, t);
            }
            false
        });
        // Nothing took it. A `noexcept` function (or one with an exception
        // specification the exception breaks) ends the program.
        let violated = match info {
            Info::V3 { f, .. } if f.magic() >= EH_MAGIC_NUMBER2 => match f.es_types(base) {
                None => f.is_noexcept() && !info.in_catch(base, d),
                Some(list) => f.is_noexcept() || !in_exception_spec(rec, list, base, throw_base),
            },
            Info::V3 { .. } => false,
            Info::V4 { f, .. } => f.is_noexcept() && !f.is_catch(),
        };
        if violated {
            terminate_with(rec, ctx);
        }
    }
}

/// `IsInExceptionSpec`: whether the exception is one of the types of an
/// exception specification's list (an `ESTypeList`: a count and the RVA of
/// that many handler-type entries).
unsafe fn in_exception_spec(rec: *mut Record, list: usize, base: usize, throw_base: usize) -> bool {
    // SAFETY: the table of the image at `base`; the exception is a C++ one.
    unsafe {
        let ti = ThrowInfo::read((*rec).information[2]);
        let count = (list as *const i32).read_unaligned();
        let types = eh::at(base, ((list + 4) as *const i32).read_unaligned());
        for i in 0..count.max(0) as usize {
            let e = types + 20 * i;
            let h = Handler {
                adjectives: (e as *const u32).read_unaligned(),
                type_descriptor: ((e + 4) as *const i32).read_unaligned(),
                catch_object: ((e + 8) as *const i32).read_unaligned(),
                handler: ((e + 12) as *const i32).read_unaligned(),
                frame: ((e + 16) as *const i32).read_unaligned(),
                continuation: [0; 2],
            };
            for ct_addr in ti.catchable(throw_base) {
                if eh::type_match(&h, &CatchableType::read(ct_addr), &ti, base, throw_base) {
                    return true;
                }
            }
        }
        false
    }
}

/// `CatchIt`: a `catch` has taken the exception: the parameter is built, the
/// frames down to the function unwound, and the block run.
///
/// # Safety
/// As for [`internal_handler`]; `h` and `ct` are of the `try` block `t`.
unsafe fn catch_it(rec: *mut Record, p_rn: *mut u64, ctx: *mut Context, dc: *mut Dc, info: &Info, h: &Handler, ct: &CatchableType, t: &TryBlock) {
    // SAFETY: the caller's contract.
    unsafe {
        let d = &*dc;
        let base = d.image_base as usize;
        let throw_base = (*ptd()).throw_image_base;
        let mut frame = info.establisher(base, d, p_rn);
        let object = (*rec).information[1];
        match eh::catch_copy(h, ct, object, frame as usize, base, throw_base) {
            Err(_) => abi::abort(),
            Ok(CatchCopy::Done) => {}
            Ok(CatchCopy::Ctor { dest, ctor, source }) => {
                guard::call(ctor, dest, source, Guard::Abort);
            }
            Ok(CatchCopy::CtorVirtualBase { dest, ctor, source }) => {
                guard::call3(ctor, dest, source, 1, Guard::Abort);
            }
        }
        // The consolidating unwind, to the frame's function at the `try`'s
        // state; the block is the callback.
        let mut record = Record::new(ex::STATUS_UNWIND_CONSOLIDATE, ex::NONCONTINUABLE);
        record.number_parameters = 15;
        record.information[1] = &mut frame as *mut u64 as usize;
        record.information[2] = eh::at(base, h.handler);
        record.information[3] = i64::from(t.try_low) as usize;
        record.information[4] = ctx as usize;
        record.information[6] = rec as usize;
        record.information[8] = EH_MAGIC_NUMBER1 as usize;
        match info {
            Info::V3 { addr, .. } => {
                record.information[0] = catch_block_v3 as *const () as usize;
                record.information[5] = *addr;
            }
            Info::V4 { .. } => {
                record.information[0] = catch_block_v4 as *const () as usize;
                record.information[5] = h.continuation[0];
                record.information[9] = h.continuation[1];
                record.information[11] = i64::from(t.catch_high) as usize;
            }
        }
        abi::RtlUnwindEx(*p_rn, d.control_pc, &mut record, 0, d.context, d.history_table);
        // An unwind that does not end is a corrupt stack.
        abi::abort();
    }
}

/// `__CxxCallCatchBlock` (older tables): the callback of the unwind `catch_it`
/// starts. Runs the `catch` block with the exception made the current one,
/// and returns where the function goes on.
///
/// # Safety
/// Called by `RtlRestoreContext` with the record `catch_it` made.
unsafe extern "system" fn catch_block_v3(record: *mut Record) -> usize {
    // SAFETY: the record is `catch_it`'s.
    unsafe { catch_block(record, false) }
}

/// The same for newer tables.
///
/// # Safety
/// As for [`catch_block_v3`].
unsafe extern "system" fn catch_block_v4(record: *mut Record) -> usize {
    // SAFETY: the record is `catch_it`'s.
    unsafe { catch_block(record, true) }
}

unsafe fn catch_block(record: *mut Record, v4: bool) -> usize {
    // SAFETY: the record is `catch_it`'s, whose frame is still there.
    unsafe {
        let r = &*record;
        let p: *mut Ptd = ptd();
        let frame = r.information[1] as *mut u64;
        let funclet = r.information[2];
        let context = r.information[4] as *mut Context;
        let exception = r.information[6] as *mut Record;
        let mut st = CatchState {
            exception,
            rethrown: 0,
            frame_info: core::ptr::null_mut(),
            old_exception: (*p).cur_exception,
            old_context: (*p).cur_context,
            v4,
            try_low: r.information[3] as i32,
            catch_high: if v4 { r.information[11] as i32 } else { 0 },
        };
        abi::validate_context(context);
        (*p).cur_exception = exception;
        (*p).cur_context = context.cast();
        let mut node = FrameInfo { exception_object: 0, next: core::ptr::null_mut() };
        st.frame_info = throw::_CreateFrameInfo(&mut node, (*exception).information[1]);
        let mut next = guard::call_catch(funclet, *frame, &mut st);
        if v4 {
            // The block returns which of the two places to go on at; or the
            // place itself.
            if next < 2 {
                next = r.information[if next == 0 { 5 } else { 9 }];
                if next == 0 {
                    abi::abort();
                }
            }
        }
        st.finish(false);
        if !v4 {
            // The function's unwind state starts afresh.
            let f = FuncInfo3::read(r.information[5]);
            ((*frame).wrapping_add(f.unwind_help as i64 as u64) as *mut u64).write_unaligned(0xFFFF_FFFF_FFFF_FFFE);
        }
        next
    }
}

// --------------------------------------------------------------- exports ----

/// `__CxxFrameHandler3` (and `2`, and the original): the handler of
/// functions whose tables are the older layout.
///
/// # Safety
/// Called by the exception dispatcher or the unwinder.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __CxxFrameHandler3(record: *mut Record, frame: u64, context: *mut Context, dc: *mut Dc) -> i32 {
    // SAFETY: the dispatcher's arguments; the handler data is the table's RVA.
    unsafe {
        let p = ptd();
        let d = &*dc;
        (*p).image_base = d.image_base as usize;
        (*p).throw_image_base = (*record).information[3];
        let addr = eh::at(d.image_base as usize, (d.handler_data as *const i32).read_unaligned());
        let info = Info::V3 { f: FuncInfo3::read(addr), addr };
        let mut rn = frame;
        internal_handler(record, &mut rn, context, dc, &info)
    }
}

/// `__CxxFrameHandler2`.
///
/// # Safety
/// As for [`__CxxFrameHandler3`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __CxxFrameHandler2(record: *mut Record, frame: u64, context: *mut Context, dc: *mut Dc) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { __CxxFrameHandler3(record, frame, context, dc) }
}

/// `__CxxFrameHandler`.
///
/// # Safety
/// As for [`__CxxFrameHandler3`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __CxxFrameHandler(record: *mut Record, frame: u64, context: *mut Context, dc: *mut Dc) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { __CxxFrameHandler3(record, frame, context, dc) }
}

/// The handler of functions whose tables are the newer layout:
/// vcruntime140_1.dll's `__CxxFrameHandler4` is this function.
///
/// # Safety
/// Called by the exception dispatcher or the unwinder.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __opos_CxxFrameHandler4(record: *mut Record, frame: u64, context: *mut Context, dc: *mut Dc) -> i32 {
    // SAFETY: the dispatcher's arguments; the handler data is the table's RVA.
    unsafe {
        let p = ptd();
        let d = &*dc;
        (*p).image_base = d.image_base as usize;
        (*p).throw_image_base = (*record).information[3];
        let base = d.image_base as usize;
        let start = d.function_start();
        let addr = eh::at(base, (d.handler_data as *const i32).read_unaligned());
        let info = Info::V4 { f: FuncInfo4::read(addr, base, start), start };
        let mut rn = frame;
        let answer = internal_handler(record, &mut rn, context, dc, &info);
        (*p).unwind_state = NO_STATE;
        answer
    }
}
