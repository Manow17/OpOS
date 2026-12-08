//! Software exceptions. `RtlRaiseException` records where it was called
//! from and offers the exception, in this order, to
//!
//! 1. the vectored exception handlers (`RtlAddVectoredExceptionHandler`),
//!    first to last, until one returns EXCEPTION_CONTINUE_EXECUTION;
//! 2. the frame-based handlers ([`RtlDispatchException`]): the language
//!    handler of each function on the stack, from the raiser outwards, such
//!    as `__C_specific_handler` for `__try`/`__except` (scope.rs), until one
//!    returns ExceptionContinueExecution;
//! 3. the top-level filter (`RtlSetUnhandledExceptionFilter`: kernel32's
//!    `UnhandledExceptionFilter`, which asks the program's own filter),
//!    when the search went through the whole stack (not when it stopped
//!    at a frame outside the thread's stack).
//!
//! When a handler or the filter lets execution continue, the vectored
//! continue handlers run (first to last, until one returns
//! EXCEPTION_CONTINUE_EXECUTION) and the thread resumes from the context,
//! which handlers may have changed, with NtContinue. A frame's handler may
//! instead unwind the stack to a place in its function (`__except` blocks:
//! `RtlUnwindEx`, unwinding.rs), which does not come back here. When
//! nothing takes the exception, the frames are unwound (their `__finally`
//! blocks run) and NtRaiseException without first chance ends the process
//! with the exception code. All of this is what Windows does (compared in
//! win/tests/c/raise.c, seh.c and unwind.c), including the parts that are
//! easy to get wrong: a vectored handler may continue a noncontinuable
//! exception, and the continue handlers also run after a frame's handler
//! or the filter continues.
//!
//! Exceptions the processor raises (an invalid memory access, a divide by
//! zero, an illegal instruction, a breakpoint) take the same way: the kernel
//! writes the exception's record and the thread's context on its stack and
//! continues the thread at `KiUserExceptionDispatcher` (assembly, at the end
//! of this file), which calls [`dispatch`] with them.

use crate::nt::{NtContinue, NtRaiseException, NtTerminateProcess};
use crate::sync::Lock;
use crate::teb;
use crate::unwind::{RtlCaptureContext, RtlLookupFunctionEntry, RtlVirtualUnwind};
use core::alloc::Layout;
use core::arch::global_asm;
use core::cell::UnsafeCell;
use core::ptr::{self, null_mut};
use core::sync::atomic::{AtomicUsize, Ordering};
use opos_rtl::unwind::{Context, Function, UNW_FLAG_EHANDLER, UNW_FLAG_NHANDLER};
use opos_winabi::context as cx;
use opos_winabi::exception::{self as ex, Record};
use opos_winabi::teb as T;

const STATUS_NONCONTINUABLE_EXCEPTION: u32 = 0xC000_0025;
const STATUS_INVALID_DISPOSITION: u32 = 0xC000_0026;

/// Ends the process with `status`, as an exception nothing handles does.
/// For failures inside ntdll itself (malformed unwind data); these are not
/// offered to handlers yet.
pub fn raise_status(status: i32) -> ! {
    opos_dllrt::log(format_args!("exception {:#010x} in ntdll: ending the process", status as u32));
    end_process(status as u32)
}

pub(crate) fn end_process(code: u32) -> ! {
    loop {
        // SAFETY: terminating ourselves.
        unsafe { NtTerminateProcess(usize::MAX, code as usize) };
    }
}

/// EXCEPTION_POINTERS: what handlers and filters are given.
#[repr(C)]
pub struct Pointers {
    pub record: *mut Record,
    pub context: *mut Context,
}

/// PVECTORED_EXCEPTION_HANDLER, and the top-level filter.
type Handler = unsafe extern "system" fn(*mut Pointers) -> i32;

/// A CONTEXT as RtlCaptureContext wants it.
#[repr(C, align(16))]
pub(crate) struct AlignedContext(pub(crate) Context);

pub(crate) fn get(c: &Context, at: usize) -> u64 {
    u64::from_le_bytes(c[at..at + 8].try_into().unwrap())
}

pub(crate) fn put(c: &mut Context, at: usize, v: u64) {
    c[at..at + 8].copy_from_slice(&v.to_le_bytes());
}

// ------------------------------------------------------ vectored handlers ----

/// A registered handler. While a call to it runs, it stays linked (marked
/// removed if it was removed meanwhile), so the caller can go on to the
/// next one; the last reference unlinks and frees it.
struct Entry {
    next: *mut Entry,
    prev: *mut Entry,
    /// One while registered, one per call running.
    refs: usize,
    removed: bool,
    handler: Handler,
}

#[derive(Clone, Copy)]
struct List {
    head: *mut Entry,
    tail: *mut Entry,
}

const EXCEPTION_HANDLERS: usize = 0;
const CONTINUE_HANDLERS: usize = 1;

struct Lists(UnsafeCell<[List; 2]>);

// SAFETY: only touched with LOCK held.
unsafe impl Sync for Lists {}

static LISTS: Lists = Lists(UnsafeCell::new([List { head: null_mut(), tail: null_mut() }; 2]));

/// Guards LISTS and every entry's links, `refs` and `removed`. Never held
/// while a handler runs, so handlers may add and remove handlers
/// (themselves too) and raise exceptions of their own.
static LOCK: Lock = Lock::new();

fn list(which: usize) -> *mut List {
    // SAFETY: in bounds; the caller holds LOCK to use it.
    unsafe { (LISTS.0.get() as *mut List).add(which) }
}

/// # Safety
/// LOCK is held; `e` is not linked.
unsafe fn link(l: *mut List, e: *mut Entry, first: bool) {
    // SAFETY: the caller's contract.
    unsafe {
        if first {
            (*e).next = (*l).head;
            if (*l).head.is_null() {
                (*l).tail = e;
            } else {
                (*(*l).head).prev = e;
            }
            (*l).head = e;
        } else {
            (*e).prev = (*l).tail;
            if (*l).tail.is_null() {
                (*l).head = e;
            } else {
                (*(*l).tail).next = e;
            }
            (*l).tail = e;
        }
    }
}

/// Drops one reference to `e`; the last one unlinks and frees it.
///
/// # Safety
/// LOCK is held; `e` is linked on `l` and the reference is the caller's.
unsafe fn release(l: *mut List, e: *mut Entry) {
    // SAFETY: the caller's contract.
    unsafe {
        (*e).refs -= 1;
        if (*e).refs > 0 {
            return;
        }
        let (prev, next) = ((*e).prev, (*e).next);
        if prev.is_null() {
            (*l).head = next;
        } else {
            (*prev).next = next;
        }
        if next.is_null() {
            (*l).tail = prev;
        } else {
            (*next).prev = prev;
        }
        alloc::alloc::dealloc(e as *mut u8, Layout::new::<Entry>());
    }
}

/// Registers `handler` first or last on list `which`; returns its handle
/// (null if `handler` is null or memory runs out).
fn add(which: usize, first: u32, handler: usize) -> usize {
    if handler == 0 {
        return 0;
    }
    // SAFETY: a non-zero layout.
    let e = unsafe { alloc::alloc::alloc(Layout::new::<Entry>()) } as *mut Entry;
    if e.is_null() {
        return 0;
    }
    // SAFETY: the program's handler: LONG CALLBACK h(EXCEPTION_POINTERS*).
    let handler: Handler = unsafe { core::mem::transmute(handler) };
    // SAFETY: fresh memory for one Entry, linked with LOCK held.
    unsafe {
        e.write(Entry { next: null_mut(), prev: null_mut(), refs: 1, removed: false, handler });
        LOCK.enter();
        link(list(which), e, first != 0);
        LOCK.leave();
    }
    e as usize
}

/// Unregisters the handler whose handle is `handle` from list `which`:
/// 1 if it was there, else 0.
fn remove(which: usize, handle: usize) -> u32 {
    LOCK.enter();
    let l = list(which);
    // SAFETY: LOCK is held; linked entries are live.
    let found = unsafe {
        let mut e = (*l).head;
        while !e.is_null() && (e as usize != handle || (*e).removed) {
            e = (*e).next;
        }
        if !e.is_null() {
            (*e).removed = true;
            release(l, e);
        }
        !e.is_null()
    };
    LOCK.leave();
    found as u32
}

/// Calls list `which`'s handlers in order until one returns
/// EXCEPTION_CONTINUE_EXECUTION (then true).
fn call(which: usize, pointers: *mut Pointers) -> bool {
    LOCK.enter();
    let l = list(which);
    // SAFETY: LOCK is held whenever entries are touched; the reference
    // taken on an entry keeps it linked, so its `next` is valid when the
    // call returns.
    unsafe {
        let mut e = (*l).head;
        while !e.is_null() {
            if (*e).removed {
                e = (*e).next;
                continue;
            }
            (*e).refs += 1;
            let handler = (*e).handler;
            LOCK.leave();
            let answer = handler(pointers);
            LOCK.enter();
            let next = (*e).next;
            release(l, e);
            if answer == ex::CONTINUE_EXECUTION {
                LOCK.leave();
                return true;
            }
            e = next;
        }
    }
    LOCK.leave();
    false
}

/// AddVectoredExceptionHandler: `first` non-zero puts it before the
/// others.
#[unsafe(no_mangle)]
pub extern "system" fn RtlAddVectoredExceptionHandler(first: u32, handler: usize) -> usize {
    add(EXCEPTION_HANDLERS, first, handler)
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlRemoveVectoredExceptionHandler(handle: usize) -> u32 {
    remove(EXCEPTION_HANDLERS, handle)
}

/// AddVectoredContinueHandler: called after a handler or the filter lets
/// execution continue.
#[unsafe(no_mangle)]
pub extern "system" fn RtlAddVectoredContinueHandler(first: u32, handler: usize) -> usize {
    add(CONTINUE_HANDLERS, first, handler)
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlRemoveVectoredContinueHandler(handle: usize) -> u32 {
    remove(CONTINUE_HANDLERS, handle)
}

// ---------------------------------------------------- top-level filter ----

/// The filter asked when no handler takes an exception (0: none).
static FILTER: AtomicUsize = AtomicUsize::new(0);

#[unsafe(no_mangle)]
pub extern "system" fn RtlSetUnhandledExceptionFilter(filter: usize) {
    FILTER.store(filter, Ordering::Release);
}

// ------------------------------------------------------------- dispatch ----

/// Resumes the thread from `context`.
pub(crate) fn resume(context: *mut Context) -> ! {
    // SAFETY: a complete CONTEXT; on success the call does not return.
    let status = unsafe { NtContinue(context as usize, 0) };
    raise_status(status)
}

/// Raises the noncontinuable exception `code` (as RtlRaiseStatus does), as
/// Windows does when a handler tries to continue a noncontinuable
/// exception. Windows links no nested record to it (measured: its
/// ExceptionRecord is null), so neither does this. Returns if a vectored
/// handler continues it.
pub(crate) fn raise_noncontinuable(code: u32) {
    let mut r = Record::new(code, ex::NONCONTINUABLE);
    // SAFETY: a valid record.
    unsafe { RtlRaiseException(&mut r) };
}

// ------------------------------------------------- frame-based handlers ----

/// DISPATCHER_CONTEXT: what a frame's language handler is told about the
/// frame (Microsoft's x64 exception-handling documentation; the layout is
/// winnt.h's).
#[repr(C)]
pub struct DispatcherContext {
    /// Where the frame's function is: the return address into it (or, for
    /// the frame that raised, the instruction that did).
    pub control_pc: u64,
    pub image_base: u64,
    /// Its RUNTIME_FUNCTION entry.
    pub function_entry: *const Function,
    pub establisher_frame: u64,
    /// Where an unwind continues (unwinding only).
    pub target_ip: u64,
    /// The context of the frame's caller: the frame undone.
    pub context: *mut Context,
    pub language_handler: usize,
    /// The handler's data in the unwind information (for
    /// `__C_specific_handler`, the scope table).
    pub handler_data: usize,
    pub history_table: *mut u8,
    /// The handler's entry to start from (0 when dispatching).
    pub scope_index: u32,
    pub fill: u32,
}

const _: () = assert!(core::mem::size_of::<DispatcherContext>() == 0x50);

/// PEXCEPTION_ROUTINE: a frame's language handler. Returns an
/// EXCEPTION_DISPOSITION.
pub(crate) type LanguageHandler = unsafe extern "system" fn(*mut Record, u64, *mut Context, *mut DispatcherContext) -> i32;

/// UNWIND_HISTORY_TABLE: a cache of function entries for
/// RtlLookupFunctionEntry. OpOS's does not use one, but handlers may pass
/// it on, so they get a zeroed table.
pub(crate) const HISTORY_TABLE_SIZE: usize = 0xD8;

/// The current thread's stack: (StackLimit, StackBase) from its TEB.
pub(crate) fn stack_limits() -> (u64, u64) {
    let t = teb::teb();
    // SAFETY: fields of the current thread's TEB.
    unsafe { (teb::get(t, T::STACK_LIMIT), teb::get(t, T::STACK_BASE)) }
}

/// The frame search: offers the exception to the language handler
/// (UNW_FLAG_EHANDLER) of each function on the stack, from the one
/// `context` is in outwards, as Microsoft's x64 exception-handling
/// documentation describes. Each handler gets the record, the frame's
/// establisher frame, `context` (the exception's, which it may change) and
/// a [`DispatcherContext`] about the frame. Returns [`Search::Continue`]
/// when one returns ExceptionContinueExecution: the thread is to resume
/// from `context`. Returns [`Search::End`] past the thread's first frame,
/// and [`Search::Stopped`] at a frame whose establisher frame is not in the
/// thread's stack (which marks the record EXCEPTION_STACK_INVALID) or when
/// the stack pointer leaves the stack. The first frame is always looked at,
/// as on Windows, so an exception raised on a stack outside the thread's
/// limits is marked.
///
/// On Windows this function also calls the vectored handlers; here
/// [`dispatch`] does, before it.
///
/// Not yet: ExceptionNestedException and ExceptionCollidedUnwind, which
/// come from the dispatcher's and the unwinder's own frames (an exception
/// raised while a handler runs, an unwind that meets another); OpOS has no
/// such frames yet, so for now these answers are treated as invalid. A
/// handler that raises an exception of its own works: that one is
/// dispatched from where it is raised, through all the frames again,
/// without EXCEPTION_NESTED_CALL.
///
/// # Safety
/// `record` and `context` are valid; `context` is where the exception was
/// raised.
#[allow(non_snake_case)]
unsafe fn RtlDispatchException(record: *mut Record, context: *mut Context) -> Search {
    let (low, high) = stack_limits();
    // Frames are undone on a copy; handlers get the original.
    // SAFETY: the caller's context.
    let mut walk = AlignedContext(unsafe { *context });
    let mut history = [0u8; HISTORY_TABLE_SIZE];
    // The first pc is where the exception happened, not a return address.
    let mut exact = true;
    let mut first = true;
    let dispatcher = dispatcher_address();
    loop {
        let (pc, sp) = (get(&walk.0, cx::RIP), get(&walk.0, cx::RSP));
        // The end of the stack: the thread's first function "returns" to
        // the 0 the kernel left above its home area. (Where an exception
        // happened, the pc may be 0: a call through a null pointer faults
        // there. That is also so for an earlier CPU exception whose
        // dispatch raised this one: the walk reaches it through
        // KiUserExceptionDispatcher's frame.)
        if pc == 0 && !exact {
            return Search::End;
        }
        if sp >= high && !first {
            return Search::Stopped;
        }
        exact = false;
        first = false;
        let mut base = 0;
        // SAFETY: a valid out pointer.
        let entry = unsafe { RtlLookupFunctionEntry(pc, &mut base, history.as_mut_ptr() as usize) };
        if entry == 0 {
            // A leaf function: the return address is on top of the stack.
            if sp < low || sp >= high || sp & 7 != 0 {
                // SAFETY: the caller's record.
                unsafe { (*record).flags |= ex::STACK_INVALID };
                return Search::Stopped;
            }
            // SAFETY: inside the thread's stack.
            put(&mut walk.0, cx::RIP, unsafe { (sp as *const u64).read() });
            put(&mut walk.0, cx::RSP, sp + 8);
            continue;
        }
        // Undoing KiUserExceptionDispatcher's frame leads to the context of
        // a CPU exception, whose pc is the faulting instruction's.
        // SAFETY: the entry RtlLookupFunctionEntry found.
        exact = base + u64::from(unsafe { (*(entry as *const Function)).begin }) == dispatcher;
        let (mut data, mut frame) = (0usize, 0u64);
        // SAFETY: the entry covering `pc` and a context at `pc`; valid out
        // pointers.
        let handler = unsafe { RtlVirtualUnwind(UNW_FLAG_EHANDLER, base, pc, entry as *const Function, &mut walk.0, &mut data, &mut frame, null_mut()) };
        if frame < low || frame > high || frame & 7 != 0 {
            // SAFETY: the caller's record.
            unsafe { (*record).flags |= ex::STACK_INVALID };
            return Search::Stopped;
        }
        if handler == 0 {
            continue;
        }
        let mut dc = DispatcherContext {
            control_pc: pc,
            image_base: base,
            function_entry: entry as *const Function,
            establisher_frame: frame,
            target_ip: 0,
            context: &mut walk.0,
            language_handler: handler,
            handler_data: data,
            history_table: history.as_mut_ptr(),
            scope_index: 0,
            fill: 0,
        };
        // SAFETY: the frame's language handler: EXCEPTION_DISPOSITION
        // h(EXCEPTION_RECORD*, ULONG64, CONTEXT*, DISPATCHER_CONTEXT*).
        let handler: LanguageHandler = unsafe { core::mem::transmute(handler) };
        // SAFETY: as above, with valid arguments.
        match unsafe { handler(record, frame, context, &mut dc) } {
            ex::DISPOSITION_CONTINUE_EXECUTION => {
                // SAFETY: the caller's record.
                if unsafe { (*record).flags } & ex::NONCONTINUABLE == 0 {
                    return Search::Continue;
                }
                // It cannot continue: a new exception says so. If a
                // vectored handler continues that one, the search goes on
                // with the next frame.
                raise_noncontinuable(STATUS_NONCONTINUABLE_EXCEPTION);
            }
            ex::DISPOSITION_CONTINUE_SEARCH => {}
            _ => {
                raise_noncontinuable(STATUS_INVALID_DISPOSITION);
                end_process(STATUS_INVALID_DISPOSITION);
            }
        }
    }
}

/// How the frame search ended.
#[derive(PartialEq, Eq)]
enum Search {
    /// A handler continues the exception: resume its context.
    Continue,
    /// Past the thread's first frame: on Windows, that frame's handler
    /// calls the top-level filter (`RtlUserThreadStart`'s `__except`).
    End,
    /// At a frame that is not in the thread's stack: the search never
    /// reaches the thread's first frame.
    Stopped,
}

/// Offers the exception to the handlers (see the module comment). Resumes
/// the thread if one takes it; otherwise ends the process. The top-level
/// filter runs, and the frames are unwound, only when the search went
/// through the whole stack (on Windows both come from the thread's first
/// frame); a search that stopped at a frame outside the stack goes
/// straight to the second chance (measured: an exception raised on a heap
/// block used as the stack reaches only the vectored handlers).
///
/// # Safety
/// `record` and `context` are valid; `context` is where the exception was
/// raised.
unsafe fn dispatch(record: *mut Record, context: *mut Context) -> ! {
    let mut pointers = Pointers { record, context };
    if call(EXCEPTION_HANDLERS, &mut pointers) {
        call(CONTINUE_HANDLERS, &mut pointers);
        resume(context);
    }

    // SAFETY: the caller's record and context.
    match unsafe { RtlDispatchException(record, context) } {
        Search::Continue => {
            call(CONTINUE_HANDLERS, &mut pointers);
            resume(context);
        }
        Search::End => {}
        // SAFETY: the caller's record and context.
        Search::Stopped => unsafe { second_chance(record, context) },
    }

    // Without a filter set, the answer is kernel32's without a program
    // filter: the exception ends the process.
    let filter = FILTER.load(Ordering::Acquire);
    let answer = if filter != 0 {
        // SAFETY: registered by kernel32: LONG WINAPI f(EXCEPTION_POINTERS*).
        let filter: Handler = unsafe { core::mem::transmute(filter) };
        // SAFETY: as above.
        unsafe { filter(&mut pointers) }
    } else {
        ex::EXECUTE_HANDLER
    };
    if answer == ex::CONTINUE_EXECUTION {
        // SAFETY: the caller's record.
        if unsafe { (*record).flags } & ex::NONCONTINUABLE != 0 {
            // As on Windows: a new, noncontinuable exception.
            raise_noncontinuable(STATUS_NONCONTINUABLE_EXCEPTION);
            end_process(STATUS_NONCONTINUABLE_EXCEPTION);
        }
        call(CONTINUE_HANDLERS, &mut pointers);
        resume(context);
    }
    if answer > 0 {
        // As on Windows (where the thread's first frame takes the exception
        // here and unwinds to itself): the frames are unwound, so their
        // `__finally` blocks run, before the process ends.
        // SAFETY: the caller's record and context.
        unsafe { crate::unwinding::unwind_unhandled(record, context) };
    }

    // SAFETY: the caller's record and context.
    unsafe { second_chance(record, context) }
}

/// Nothing took the exception: the second chance, which ends the process
/// with the exception code.
///
/// # Safety
/// `record` and `context` are valid.
unsafe fn second_chance(record: *mut Record, context: *mut Context) -> ! {
    // SAFETY: valid record and context.
    unsafe { NtRaiseException(record as usize, context as usize, 0) };
    // SAFETY: as above.
    end_process(unsafe { (*record).code })
}

/// Raises the exception `record` describes, as raised by the caller:
/// `record`'s ExceptionAddress becomes the return address, the handlers
/// see the caller's registers as they are when this function returns,
/// and EXCEPTION_SOFTWARE_ORIGINATE is added to its flags. Returns (to the
/// caller) only if a handler lets execution continue.
///
/// # Safety
/// `record` is a valid, writable EXCEPTION_RECORD.
#[unsafe(no_mangle)]
#[inline(never)]
pub unsafe extern "system" fn RtlRaiseException(record: *mut Record) {
    let mut context = AlignedContext([0; cx::SIZE]);
    // SAFETY: a 16-byte aligned CONTEXT.
    unsafe { RtlCaptureContext(&mut context.0) };
    // The context is this function's, at the return from the capture; one
    // step of unwinding makes it the caller's, at the return from here.
    let pc = get(&context.0, cx::RIP);
    let mut base = 0;
    // SAFETY: a valid out pointer.
    let entry = unsafe { RtlLookupFunctionEntry(pc, &mut base, 0) };
    // This function has a frame, so it has an entry.
    if entry != 0 {
        let (mut data, mut frame) = (0usize, 0u64);
        // SAFETY: this function's entry and context; valid out pointers.
        unsafe { RtlVirtualUnwind(UNW_FLAG_NHANDLER, base, pc, entry as *const Function, &mut context.0, &mut data, &mut frame, ptr::null_mut()) };
    }
    // SAFETY: the caller's record.
    unsafe {
        (*record).address = get(&context.0, cx::RIP) as usize;
        (*record).flags |= ex::SOFTWARE_ORIGINATE;
        dispatch(record, &mut context.0)
    }
}

// ------------------------------------------------------- CPU exceptions ----

/// Called by `KiUserExceptionDispatcher` with what the kernel wrote on the
/// stack: offers the processor's exception to the handlers, as
/// `RtlRaiseException` does for software ones.
///
/// # Safety
/// `record` and `context` are the kernel's, on this thread's stack.
unsafe extern "system" fn dispatch_cpu_exception(record: *mut Record, context: *mut Context) -> ! {
    // SAFETY: the caller's contract.
    unsafe { dispatch(record, context) }
}

// `KiUserExceptionDispatcher`: where the kernel continues a thread after a
// CPU exception. The stack pointer points at the frame the kernel wrote
// (opos_winabi::exception::FRAME_*): the thread's CONTEXT, the
// EXCEPTION_RECORD after it, then a machine frame (rip, cs, rflags, rsp, ss
// of the code that faulted).
//
// The unwind information says so, as Windows' does (the same codes, seen
// with `dumpbin /unwindinfo` on its ntdll.dll): the nonvolatile registers
// are in the CONTEXT, the machine frame is 0x590 bytes up, and the
// "prologue" is the kernel's, so it is empty. Unwinding from a handler (to
// an `__except` block, through `__finally` blocks) thus walks from this
// frame straight back into the code that faulted, with its registers.
//
// The CONTEXT's first 0x30 bytes (P1Home..P6Home) are the home area of the
// call below. The `int3` after it is never reached (`dispatch` does not
// return); it also keeps the return address from looking like an
// epilogue to the unwinder.
global_asm!(
    ".text",
    ".globl KiUserExceptionDispatcher",
    ".def KiUserExceptionDispatcher; .scl 2; .type 32; .endef",
    ".seh_proc KiUserExceptionDispatcher",
    "KiUserExceptionDispatcher:",
    ".seh_pushframe",
    ".seh_stackalloc {machine}",
    ".seh_savereg rbx, {rbx}",
    ".seh_savereg rbp, {rbp}",
    ".seh_savereg rsi, {rsi}",
    ".seh_savereg rdi, {rdi}",
    ".seh_savereg r12, {r12}",
    ".seh_savereg r13, {r13}",
    ".seh_savereg r14, {r14}",
    ".seh_savereg r15, {r15}",
    ".seh_savexmm xmm6, {xmm} + 6 * 16",
    ".seh_savexmm xmm7, {xmm} + 7 * 16",
    ".seh_savexmm xmm8, {xmm} + 8 * 16",
    ".seh_savexmm xmm9, {xmm} + 9 * 16",
    ".seh_savexmm xmm10, {xmm} + 10 * 16",
    ".seh_savexmm xmm11, {xmm} + 11 * 16",
    ".seh_savexmm xmm12, {xmm} + 12 * 16",
    ".seh_savexmm xmm13, {xmm} + 13 * 16",
    ".seh_savexmm xmm14, {xmm} + 14 * 16",
    ".seh_savexmm xmm15, {xmm} + 15 * 16",
    ".seh_endprologue",
    "lea rcx, [rsp + {record}]",
    "mov rdx, rsp",
    "call {dispatch}",
    "int3",
    ".seh_endproc",
    machine = const ex::FRAME_MACHINE,
    record = const ex::FRAME_RECORD,
    rbx = const cx::RBX,
    rbp = const cx::RBP,
    rsi = const cx::RSI,
    rdi = const cx::RDI,
    r12 = const cx::R12,
    r13 = const cx::R13,
    r14 = const cx::R14,
    r15 = const cx::R15,
    xmm = const cx::XMM0,
    dispatch = sym dispatch_cpu_exception,
);

// The CONTEXT is where the stack pointer points.
const _: () = assert!(ex::FRAME_CONTEXT == 0);

unsafe extern "system" {
    /// The assembly above (only its address is taken).
    fn KiUserExceptionDispatcher();
}

/// Where `KiUserExceptionDispatcher` starts: a walk that undoes the frame
/// of the function beginning there reaches the context of a CPU exception.
pub(crate) fn dispatcher_address() -> u64 {
    KiUserExceptionDispatcher as *const () as u64
}
