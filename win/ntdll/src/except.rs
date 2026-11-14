//! Software exceptions. `RtlRaiseException` records where it was called
//! from and offers the exception, in this order, to
//!
//! 1. the vectored exception handlers (`RtlAddVectoredExceptionHandler`),
//!    first to last, until one returns EXCEPTION_CONTINUE_EXECUTION;
//! 2. (not yet: the frame-based handlers of the functions on the stack,
//!    `__try`/`__except` and the C++ runtime's; see [`dispatch`]);
//! 3. the top-level filter (`RtlSetUnhandledExceptionFilter`: kernel32's
//!    `UnhandledExceptionFilter`, which asks the program's own filter).
//!
//! When a handler or the filter lets execution continue, the vectored
//! continue handlers run (first to last, until one returns
//! EXCEPTION_CONTINUE_EXECUTION) and the thread resumes from the context,
//! which handlers may have changed, with NtContinue. When nothing does,
//! NtRaiseException without first chance ends the process with the
//! exception code. All of this is what Windows does (compared in
//! win/tests/c/raise.c), including the parts that are easy to get wrong:
//! a vectored handler may continue a noncontinuable exception, and the
//! continue handlers also run after the filter continues.
//!
//! CPU exceptions (which the kernel sends to `KiUserExceptionDispatcher`)
//! are not dispatched yet.

use crate::nt::{NtContinue, NtRaiseException, NtTerminateProcess};
use crate::sync::Lock;
use crate::unwind::{RtlCaptureContext, RtlLookupFunctionEntry, RtlVirtualUnwind};
use core::alloc::Layout;
use core::cell::UnsafeCell;
use core::ptr::{self, null_mut};
use core::sync::atomic::{AtomicUsize, Ordering};
use opos_rtl::unwind::{Context, Function, UNW_FLAG_NHANDLER};
use opos_winabi::context as cx;
use opos_winabi::exception::{self as ex, Record};

const STATUS_NONCONTINUABLE_EXCEPTION: u32 = 0xC000_0025;

/// Ends the process with `status`, as an exception nothing handles does.
/// For failures inside ntdll itself (malformed unwind data); these are not
/// offered to handlers yet.
pub fn raise_status(status: i32) -> ! {
    opos_dllrt::log(format_args!("exception {:#010x} in ntdll: ending the process", status as u32));
    end_process(status as u32)
}

fn end_process(code: u32) -> ! {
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
struct AlignedContext(Context);

fn get(c: &Context, at: usize) -> u64 {
    u64::from_le_bytes(c[at..at + 8].try_into().unwrap())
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
fn resume(context: *mut Context) -> ! {
    // SAFETY: a complete CONTEXT; on success the call does not return.
    let status = unsafe { NtContinue(context as usize, 0) };
    raise_status(status)
}

/// Offers the exception to the handlers (see the module comment). Resumes
/// the thread if one takes it; otherwise ends the process.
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

    // The frame-based handlers go here, in a later step: walk the stack
    // from `context` with RtlLookupFunctionEntry and RtlVirtualUnwind and
    // call each frame's exception handler (UNW_FLAG_EHANDLER), such as
    // __C_specific_handler for __try/__except. The top-level filter is
    // then what is left when none takes it.

    let filter = FILTER.load(Ordering::Acquire);
    if filter != 0 {
        // SAFETY: registered by kernel32: LONG WINAPI f(EXCEPTION_POINTERS*).
        let filter: Handler = unsafe { core::mem::transmute(filter) };
        // SAFETY: as above.
        if unsafe { filter(&mut pointers) } == ex::CONTINUE_EXECUTION {
            // SAFETY: the caller's record.
            if unsafe { (*record).flags } & ex::NONCONTINUABLE != 0 {
                // As on Windows: a new, noncontinuable exception about it.
                let mut nested = Record::new(STATUS_NONCONTINUABLE_EXCEPTION, ex::NONCONTINUABLE);
                nested.record = record;
                // SAFETY: a valid record.
                unsafe { RtlRaiseException(&mut nested) };
                end_process(STATUS_NONCONTINUABLE_EXCEPTION);
            }
            call(CONTINUE_HANDLERS, &mut pointers);
            resume(context);
        }
    }

    // Nothing took it: the second chance, which ends the process with the
    // exception code.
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
