//! `atexit` tables and ending the process: `exit`, `_exit`, `_cexit`,
//! `_c_exit`, `quick_exit`, `abort`.
//!
//! `exit` runs the thread-local destructor callback a UCRT program
//! registered, then the `atexit` functions in reverse order (functions
//! registered while they run are run too), flushes every stream and ends
//! the process. `_exit` ends it at once; what streams still hold is written
//! when the DLL is detached (measured: in both DLLs of Windows, for
//! msvcrt's `abort` too; only a program with the runtime linked in loses it).
//!
//! `abort` raises SIGABRT if the program installed a handler. msvcrt
//! prints its "abnormal termination" message first and then exits with 3;
//! UCRT fails fast (STATUS_STACK_BUFFER_OVERRUN), as both do in release
//! builds.

use crate::signal;
use crate::state;
use core::arch::global_asm;
use opos_winabi::exception::{self as ex, Record};
use crate::stdio::{EXIT_LOCK, LOCKS};
use crate::sys;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

type Pvfv = Option<unsafe extern "C" fn()>;

/// The UCRT's `_onexit_table_t`: a growable array of functions.
#[repr(C)]
pub struct OnexitTable {
    first: *mut Pvfv,
    last: *mut Pvfv,
    end: *mut Pvfv,
}

static mut ATEXIT: OnexitTable = OnexitTable { first: null_mut(), last: null_mut(), end: null_mut() };
static mut QUICK: OnexitTable = OnexitTable { first: null_mut(), last: null_mut(), end: null_mut() };
static mut TLS_EXIT: Option<unsafe extern "system" fn(usize, u32, usize)> = None;
/// Set once the process is on its way out, so a second `exit` from an
/// atexit function does not run the tables again.
static EXITING: AtomicBool = AtomicBool::new(false);

/// # Safety
/// `t` is a table; the exit lock is held.
unsafe fn push(t: *mut OnexitTable, f: Pvfv) -> i32 {
    // SAFETY: the caller's contract.
    unsafe {
        let t = &mut *t;
        if t.last == t.end {
            let used = if t.first.is_null() { 0 } else { t.last.offset_from(t.first) as usize };
            let cap = (used * 2).max(32);
            let p = crate::heap::realloc(t.first.cast(), cap * size_of::<Pvfv>()) as *mut Pvfv;
            if p.is_null() {
                return -1;
            }
            t.first = p;
            t.last = p.add(used);
            t.end = p.add(cap);
        }
        *t.last = f;
        t.last = t.last.add(1);
    }
    0
}

/// Runs a table's functions last to first, then empties it.
///
/// # Safety
/// `t` is a table.
unsafe fn run(t: *mut OnexitTable) {
    loop {
        let f = LOCKS[EXIT_LOCK].with(|| {
            // SAFETY: the table under the exit lock.
            unsafe {
                let t = &mut *t;
                if t.first.is_null() || t.last == t.first {
                    return None;
                }
                t.last = t.last.sub(1);
                Some(*t.last)
            }
        });
        match f {
            None => break,
            // SAFETY: a function the program registered.
            Some(Some(f)) => unsafe { f() },
            Some(None) => {}
        }
    }
    LOCKS[EXIT_LOCK].with(|| {
        // SAFETY: as above.
        unsafe {
            let t = &mut *t;
            crate::heap::free(t.first.cast());
            *t = OnexitTable { first: null_mut(), last: null_mut(), end: null_mut() };
        }
    });
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _initialize_onexit_table(t: *mut OnexitTable) -> i32 {
    if t.is_null() {
        return -1;
    }
    // SAFETY: the caller's table; an initialised one is left alone.
    unsafe {
        if (*t).first.is_null() {
            *t = OnexitTable { first: null_mut(), last: null_mut(), end: null_mut() };
        }
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _register_onexit_function(t: *mut OnexitTable, f: Pvfv) -> i32 {
    if t.is_null() {
        return -1;
    }
    // SAFETY: the caller's table, under the lock.
    LOCKS[EXIT_LOCK].with(|| unsafe { push(t, f) })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _execute_onexit_table(t: *mut OnexitTable) -> i32 {
    if t.is_null() {
        return -1;
    }
    // SAFETY: the caller's table.
    unsafe { run(t) };
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn _crt_atexit(f: Pvfv) -> i32 {
    // SAFETY: the global table, under the lock.
    LOCKS[EXIT_LOCK].with(|| unsafe { push(&raw mut ATEXIT, f) })
}

#[unsafe(no_mangle)]
pub extern "C" fn _crt_at_quick_exit(f: Pvfv) -> i32 {
    // SAFETY: as above.
    LOCKS[EXIT_LOCK].with(|| unsafe { push(&raw mut QUICK, f) })
}

#[unsafe(no_mangle)]
pub extern "C" fn atexit(f: Pvfv) -> i32 {
    if _crt_atexit(f) == 0 { 0 } else { -1 }
}

#[unsafe(no_mangle)]
pub extern "C" fn at_quick_exit(f: Pvfv) -> i32 {
    if _crt_at_quick_exit(f) == 0 { 0 } else { -1 }
}

/// `_onexit`: returns the function, or null if it could not be registered.
#[unsafe(no_mangle)]
pub extern "C" fn _onexit(f: Pvfv) -> Pvfv {
    if _crt_atexit(f) == 0 { f } else { None }
}

/// msvcrt's `__dllonexit`: appends `f` to a DLL's own table, given as a
/// heap block `[*begin, *end)` that it grows as needed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __dllonexit(f: Pvfv, begin: *mut *mut Pvfv, end: *mut *mut Pvfv) -> Pvfv {
    if begin.is_null() || end.is_null() {
        return None;
    }
    LOCKS[EXIT_LOCK].with(|| {
        // SAFETY: the caller's table, a block of this heap.
        unsafe {
            let (b, e) = (*begin, *end);
            let used = if b.is_null() { 0 } else { e.offset_from(b) as usize };
            let cap = if b.is_null() { 0 } else { crate::heap::size(b.cast()) / size_of::<Pvfv>() };
            let b = if used >= cap {
                let p = crate::heap::realloc(b.cast(), (used + used.max(16)) * size_of::<Pvfv>()) as *mut Pvfv;
                if p.is_null() {
                    return None;
                }
                p
            } else {
                b
            };
            *b.add(used) = f;
            *begin = b;
            *end = b.add(used + 1);
            f
        }
    })
}

/// UCRT: the callback that runs `thread_local` destructors at exit.
#[unsafe(no_mangle)]
pub extern "C" fn _register_thread_local_exe_atexit_callback(f: Option<unsafe extern "system" fn(usize, u32, usize)>) {
    // SAFETY: a plain store during start-up.
    unsafe { TLS_EXIT = f };
}

/// Writes the streams' buffered output at the DLL's process detach, but for
/// the streams that a thread held when the process ended it.
pub fn flush_at_exit() {
    crate::stdio::flush_free();
}

/// The common end of `exit` and friends. `quick`: no atexit functions, and
/// streams are flushed only when the DLL is detached; `ret`: return to the caller instead of ending the process.
fn finish(code: i32, quick: bool, ret: bool) {
    if !quick && !EXITING.swap(true, Ordering::AcqRel) {
        // SAFETY: the callback and table the program registered.
        unsafe {
            if let Some(cb) = TLS_EXIT {
                cb(0, 0, 0);
            }
            run(&raw mut ATEXIT);
        }
        crate::stdio::flush_all();
    }
    if !ret {
        // SAFETY: plain call.
        unsafe { sys::ExitProcess(code as u32) }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn exit(code: i32) -> ! {
    finish(code, false, false);
    unreachable!()
}

#[unsafe(no_mangle)]
pub extern "C" fn _exit(code: i32) -> ! {
    finish(code, true, false);
    unreachable!()
}

#[unsafe(no_mangle)]
pub extern "C" fn _Exit(code: i32) -> ! {
    _exit(code)
}

#[unsafe(no_mangle)]
pub extern "C" fn quick_exit(code: i32) -> ! {
    // SAFETY: the quick-exit table.
    unsafe { run(&raw mut QUICK) };
    _exit(code)
}

#[unsafe(no_mangle)]
pub extern "C" fn _cexit() {
    finish(0, false, true);
}

#[unsafe(no_mangle)]
pub extern "C" fn _c_exit() {
    finish(0, true, true);
}

/// msvcrt's message for `abort`.
const ABORT_MESSAGE: &[u8] = b"\r\nThis application has requested the Runtime to terminate it in an unusual way.\nPlease contact the application's support team for more information.\r\n";

#[unsafe(no_mangle)]
pub extern "C" fn abort() -> ! {
    let behavior = ABORT_BEHAVIOR.load(Ordering::Relaxed);
    if !state::ucrt() && behavior & 1 != 0 {
        crate::lowio::write(2, ABORT_MESSAGE);
    }
    if signal::handler(signal::SIGABRT) != signal::SIG_DFL {
        signal::raise(signal::SIGABRT);
    }
    if state::ucrt() && behavior & 2 != 0 {
        fast_fail(7) // FAST_FAIL_FATAL_APP_EXIT
    }
    _exit(3)
}

/// What `assert` does when the condition is false: "Assertion failed:
/// <expression>, file <file>, line <line>" on standard error, then the
/// process ends as `abort` ends it in this runtime (measured on Windows:
/// msvcrt's with exit code 3 and no further message, the UCRT's by
/// `__fastfail`).
fn assertion_failed(expression: &[u8], file: &[u8], line: u32) -> ! {
    let mut msg = alloc::vec::Vec::new();
    msg.extend_from_slice(b"Assertion failed: ");
    msg.extend_from_slice(expression);
    msg.extend_from_slice(b", file ");
    msg.extend_from_slice(file);
    msg.extend_from_slice(b", line ");
    let mut digits = [0u8; 10];
    let mut n = digits.len();
    let mut v = line;
    loop {
        n -= 1;
        digits[n] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    msg.extend_from_slice(&digits[n..]);
    // Standard error is a text stream: the line break gets its CR.
    msg.extend_from_slice(b"\n");
    crate::lowio::write(2, &msg);
    if state::ucrt() {
        abort()
    }
    if signal::handler(signal::SIGABRT) != signal::SIG_DFL {
        signal::raise(signal::SIGABRT);
    }
    _exit(3)
}

/// MinGW's `assert` (and the old MSVC ones).
///
/// # Safety
/// `expression` and `file` are NUL-terminated strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _assert(expression: *const u8, file: *const u8, line: u32) -> ! {
    // SAFETY: the caller's strings.
    unsafe { assertion_failed(crate::sys::cstr(expression), crate::sys::cstr(file), line) }
}

/// MSVC's `assert`: the same with wide strings.
///
/// # Safety
/// `expression` and `file` are NUL-terminated wide strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wassert(expression: *const u16, file: *const u16, line: u32) -> ! {
    let narrow = |w: *const u16| {
        let mut n = 0;
        // SAFETY: a NUL-terminated wide string.
        while unsafe { *w.add(n) } != 0 {
            n += 1;
        }
        // SAFETY: as above, `n` units.
        let mut s = crate::sys::wide_to_ansi(unsafe { core::slice::from_raw_parts(w, n) });
        s.pop();
        s
    };
    assertion_failed(&narrow(expression), &narrow(file), line)
}

/// `__fastfail(code)`: ends the process at once with
/// STATUS_STACK_BUFFER_OVERRUN.
pub fn fast_fail(code: u32) -> ! {
    // SAFETY: int 0x29 never returns.
    unsafe { core::arch::asm!("int 0x29", in("ecx") code, options(noreturn, nostack)) }
}

/// msvcrt's `_amsg_exit`: a fatal runtime error.
#[unsafe(no_mangle)]
pub extern "C" fn _amsg_exit(n: i32) -> ! {
    let mut msg = *b"\r\nruntime error R6000\r\n";
    let n = n.clamp(0, 99) as u8;
    msg[19] = b'0' + n / 10;
    msg[20] = b'0' + n % 10;
    crate::lowio::write(2, &msg);
    _exit(255)
}

/// `terminate`: calls the thread's terminate handler, if it has one, then
/// ends the process as `abort` does. The handler runs inside the
/// equivalent of `__try { handler(); } __except (EXCEPTION_EXECUTE_HANDLER)
/// {}`, as in the UCRT and msvcrt.dll (measured with both: a handler that
/// faults or throws is called once, the exception goes no further, no
/// top-level filter sees it, and `abort` ends the process).
#[unsafe(no_mangle)]
pub extern "C" fn terminate() -> ! {
    let handler = state::thread().terminate;
    if handler != 0 {
        // SAFETY: the program's handler, a `void f(void)`.
        unsafe { opos_crt_call_guarded(handler) };
    }
    abort()
}

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn RtlUnwindEx(target_frame: u64, target_ip: u64, record: *mut Record, value: u64, context: *mut u8, history: *mut u8);
}

unsafe extern "C" {
    /// The assembly below: calls `f()`; an exception leaving it is taken
    /// (the frames between are unwound) and the call returns.
    fn opos_crt_call_guarded(f: usize);
    /// Where `opos_crt_call_guarded` goes on after its handler took an
    /// exception: its epilogue.
    fn opos_crt_guarded_return();
}

// `opos_crt_call_guarded(f)`: a frame of 0x28 bytes (the home area of the
// call) with a language handler, `guarded_call_handler`. The `nop` keeps
// the return address out of the epilogue, where no handler is offered.
global_asm!(
    ".text",
    ".globl opos_crt_call_guarded",
    ".def opos_crt_call_guarded; .scl 2; .type 32; .endef",
    ".seh_proc opos_crt_call_guarded",
    "opos_crt_call_guarded:",
    ".seh_handler {handler}, @except",
    "sub rsp, 0x28",
    ".seh_stackalloc 0x28",
    ".seh_endprologue",
    "call rcx",
    "nop",
    ".globl opos_crt_guarded_return",
    "opos_crt_guarded_return:",
    "add rsp, 0x28",
    "ret",
    ".seh_endproc",
    handler = sym guarded_call_handler,
);

/// DISPATCHER_CONTEXT's ContextRecord and HistoryTable.
const DC_CONTEXT: usize = 0x28;
const DC_HISTORY: usize = 0x40;

/// The language handler of `opos_crt_call_guarded`: an `__except` whose
/// filter is EXCEPTION_EXECUTE_HANDLER. Every exception (not an unwind
/// passing through) is taken: the frames from where it was raised up to
/// this one are unwound, and the call returns.
unsafe extern "system" fn guarded_call_handler(record: *mut Record, frame: u64, _context: *mut u8, dc: *mut u8) -> i32 {
    // SAFETY: the dispatcher's arguments.
    unsafe {
        if (*record).flags & (ex::UNWINDING | ex::EXIT_UNWIND) != 0 {
            return ex::DISPOSITION_CONTINUE_SEARCH;
        }
        let context = *(dc.add(DC_CONTEXT) as *const *mut u8);
        let history = *(dc.add(DC_HISTORY) as *const *mut u8);
        RtlUnwindEx(frame, opos_crt_guarded_return as *const () as u64, record, 0, context, history);
    }
    // RtlUnwindEx resumes the frame and does not come back.
    ex::DISPOSITION_CONTINUE_SEARCH
}

/// `set_terminate`: installs this thread's terminate handler; returns the
/// previous one (`abort` if none; measured on Windows).
#[unsafe(no_mangle)]
pub extern "C" fn set_terminate(handler: usize) -> usize {
    let old = _get_terminate();
    state::thread().terminate = handler;
    old
}

/// `_get_terminate`: this thread's terminate handler: `abort` if none was
/// installed or the last one installed was null (measured on Windows).
#[unsafe(no_mangle)]
pub extern "C" fn _get_terminate() -> usize {
    match state::thread().terminate {
        0 => abort as *const () as usize,
        handler => handler,
    }
}

/// `_set_purecall_handler`'s handler (0: none), one for the process.
static PURECALL: AtomicUsize = AtomicUsize::new(0);

/// `_purecall`, what the virtual table of a class has for a pure virtual
/// function: calls the program's handler, then ends the process (measured
/// on Windows: the UCRT as `abort` does, msvcrt.dll with an exception of
/// its own that cannot be continued).
#[unsafe(no_mangle)]
pub extern "C" fn _purecall() -> ! {
    const STATUS_NOT_IMPLEMENTED: u32 = 0xC000_0002;
    let handler = PURECALL.load(Ordering::Acquire);
    if handler != 0 {
        // SAFETY: the program's handler, a `void f(void)`.
        unsafe { core::mem::transmute::<usize, extern "C" fn()>(handler)() };
    }
    if !state::ucrt() {
        // SAFETY: plain call, without arguments.
        unsafe { sys::RaiseException(STATUS_NOT_IMPLEMENTED, ex::NONCONTINUABLE, 0, core::ptr::null()) };
    }
    abort()
}

/// `_set_purecall_handler`: returns the previous one.
#[unsafe(no_mangle)]
pub extern "C" fn _set_purecall_handler(handler: usize) -> usize {
    PURECALL.swap(handler, Ordering::AcqRel)
}

#[unsafe(no_mangle)]
pub extern "C" fn _get_purecall_handler() -> usize {
    PURECALL.load(Ordering::Acquire)
}

/// `_WRITE_ABORT_MSG` (1) and `_CALL_REPORTFAULT` (2). Only the second is
/// set by default (measured on Windows: `_set_abort_behavior(0, 0)` returns
/// 2 in the UCRT, and `abort` in msvcrt.dll, which has no such function,
/// writes nothing and ends the process with exit code 3).
static ABORT_BEHAVIOR: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(2);

#[unsafe(no_mangle)]
pub extern "C" fn _set_abort_behavior(flags: u32, mask: u32) -> u32 {
    let old = ABORT_BEHAVIOR.load(Ordering::Relaxed);
    ABORT_BEHAVIOR.store((old & !mask) | (flags & mask), Ordering::Relaxed);
    old
}
