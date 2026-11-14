//! APCs and thread suspension, for the kernel's self-tests (which run it
//! from the initrd and expect exit code 0; otherwise it is the number of
//! failed checks, each also printed). It checks the kernel's half: APC
//! arguments and the CONTEXT handed to the routine, the order of several
//! APCs, an alertable wait ended by an APC from another thread, NtTestAlert,
//! an APC queued to a thread before it starts, waitable timer completion
//! routines, and suspend counts with a busy thread that really stops.

#![no_std]
#![no_main]

use core::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};
use opos_dllmem as _;
use opos_dllrt as _;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetStdHandle(which: u32) -> usize;
    fn WriteFile(h: usize, buf: *const u8, len: u32, written: *mut u32, overlapped: usize) -> i32;
    fn ExitProcess(code: u32) -> !;
    fn GetCurrentThread() -> usize;
    fn GetCurrentThreadId() -> u32;
    fn CreateThread(sa: usize, stack: usize, start: extern "system" fn(usize) -> u32, parameter: usize, flags: u32, id: *mut u32) -> usize;
    fn CreateEventA(sa: usize, manual: i32, initial: i32, name: usize) -> usize;
    fn WaitForSingleObject(h: usize, ms: u32) -> u32;
    fn WaitForSingleObjectEx(h: usize, ms: u32, alertable: i32) -> u32;
    fn GetExitCodeThread(h: usize, code: *mut u32) -> i32;
    fn SleepEx(ms: u32, alertable: i32) -> u32;
    fn Sleep(ms: u32);
    fn QueueUserAPC(routine: extern "system" fn(usize), thread: usize, data: usize) -> u32;
    fn SuspendThread(h: usize) -> u32;
    fn ResumeThread(h: usize) -> u32;
    fn CreateWaitableTimerA(sa: usize, manual: i32, name: usize) -> usize;
    fn SetWaitableTimer(h: usize, due: *const i64, period: i32, routine: extern "system" fn(usize, u32, u32), arg: usize, resume: i32) -> i32;
    fn CancelWaitableTimer(h: usize) -> i32;
    fn CloseHandle(h: usize) -> i32;
}

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtQueueApcThread(thread: usize, routine: extern "system" fn(usize, usize, usize, usize), a1: usize, a2: usize, a3: usize) -> i32;
    fn NtTestAlert() -> i32;
}

const INFINITE: u32 = u32::MAX;
const WAIT_IO_COMPLETION: u32 = 0xC0;
const CREATE_SUSPENDED: u32 = 4;

static FAILURES: AtomicU32 = AtomicU32::new(0);

fn out(s: &[u8]) {
    let mut n = 0u32;
    // SAFETY: a valid buffer; the standard output handle.
    unsafe { WriteFile(GetStdHandle(-11i32 as u32), s.as_ptr(), s.len() as u32, &mut n, 0) };
}

fn check(ok: bool, what: &[u8]) {
    if !ok {
        FAILURES.fetch_add(1, Ordering::Relaxed);
        out(b"FAILED: ");
        out(what);
        out(b"\n");
    }
}

/// The APCs that ran, as digits, most recent last.
static ORDER: AtomicU64 = AtomicU64::new(0);

fn take_order() -> u64 {
    ORDER.swap(0, Ordering::AcqRel)
}

extern "system" fn note(digit: usize) {
    let _ = ORDER.try_update(Ordering::AcqRel, Ordering::Acquire, |v| Some(v * 10 + digit as u64));
}

/// What `three` saw: its arguments and whether the CONTEXT it got holds a
/// stack pointer above its own frame (the interrupted code's).
static SEEN: [AtomicUsize; 4] = [const { AtomicUsize::new(0) }; 4];

extern "system" fn three(a1: usize, a2: usize, a3: usize, context: usize) {
    SEEN[0].store(a1, Ordering::Relaxed);
    SEEN[1].store(a2, Ordering::Relaxed);
    SEEN[2].store(a3, Ordering::Relaxed);
    // CONTEXT.Rsp is at 0x98: the stack of the code the APC interrupted,
    // above the dispatcher's frame (and so above `context` itself).
    // SAFETY: the dispatcher passes the CONTEXT it runs on.
    let rsp = unsafe { ((context + 0x98) as *const usize).read() };
    SEEN[3].store(usize::from(context != 0 && rsp > context), Ordering::Relaxed);
}

static WAITER_ID: AtomicU32 = AtomicU32::new(0);
static RAN_IN: AtomicU32 = AtomicU32::new(0);

extern "system" fn in_waiter(digit: usize) {
    // SAFETY: plain call.
    RAN_IN.store(unsafe { GetCurrentThreadId() }, Ordering::Relaxed);
    note(digit);
}

/// Waits alertably for an event that is never set; returns the result.
extern "system" fn waiter(event: usize) -> u32 {
    // SAFETY: plain calls.
    unsafe {
        WAITER_ID.store(GetCurrentThreadId(), Ordering::Relaxed);
        WaitForSingleObjectEx(event, INFINITE, 1)
    }
}

extern "system" fn starts(_: usize) -> u32 {
    note(9);
    0
}

static SPINS: AtomicU64 = AtomicU64::new(0);
static STOP: AtomicU32 = AtomicU32::new(0);

extern "system" fn spin(_: usize) -> u32 {
    while STOP.load(Ordering::Relaxed) == 0 {
        SPINS.fetch_add(1, Ordering::Relaxed);
    }
    0
}

static TIMER_CALLS: AtomicU32 = AtomicU32::new(0);
static TIMER_ARG: AtomicUsize = AtomicUsize::new(0);

extern "system" fn on_timer(arg: usize, _low: u32, _high: u32) {
    TIMER_ARG.store(arg, Ordering::Relaxed);
    TIMER_CALLS.fetch_add(1, Ordering::Relaxed);
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    // SAFETY: plain kernel32 and ntdll calls with valid arguments.
    unsafe {
        let me = GetCurrentThread();

        // The arguments and the context.
        check(NtQueueApcThread(me, three, 11, 22, 33) == 0, b"NtQueueApcThread");
        check(NtTestAlert() == 0, b"NtTestAlert's status");
        let seen: [usize; 4] = core::array::from_fn(|i| SEEN[i].load(Ordering::Relaxed));
        check(seen == [11, 22, 33, 1], b"APC arguments and context");

        // Several, in order, by an alertable sleep.
        for d in [1, 2, 3] {
            QueueUserAPC(note, me, d);
        }
        Sleep(5);
        check(take_order() == 0, b"a sleep that is not alertable ran APCs");
        check(SleepEx(INFINITE, 1) == WAIT_IO_COMPLETION, b"SleepEx's result");
        check(take_order() == 123, b"APC order");

        // An APC from here ends another thread's wait.
        let never = CreateEventA(0, 1, 0, 0);
        let w = CreateThread(0, 0, waiter, never, 0, core::ptr::null_mut());
        while WAITER_ID.load(Ordering::Relaxed) == 0 {
            Sleep(1);
        }
        Sleep(50);
        QueueUserAPC(in_waiter, w, 4);
        check(WaitForSingleObject(w, 10_000) == 0, b"the waiter did not end");
        let mut code = 0;
        GetExitCodeThread(w, &mut code);
        check(code == WAIT_IO_COMPLETION, b"the waiter's wait result");
        check(RAN_IN.load(Ordering::Relaxed) == WAITER_ID.load(Ordering::Relaxed), b"the APC ran in the waiter");
        check(take_order() == 4, b"the waiter's APC");
        CloseHandle(w);

        // Queued before the thread starts: runs before its start routine.
        let t = CreateThread(0, 0, starts, 0, CREATE_SUSPENDED, core::ptr::null_mut());
        QueueUserAPC(note, t, 5);
        ResumeThread(t);
        WaitForSingleObject(t, 10_000);
        check(take_order() == 59, b"APC before the start routine");
        CloseHandle(t);

        // A timer's completion routine.
        let tm = CreateWaitableTimerA(0, 0, 0);
        let due: i64 = -20 * 10_000;
        check(SetWaitableTimer(tm, &due, 0, on_timer, 0x7777, 0) != 0, b"SetWaitableTimer with a routine");
        check(SleepEx(INFINITE, 1) == WAIT_IO_COMPLETION, b"timer routine's sleep");
        check(TIMER_CALLS.load(Ordering::Relaxed) == 1 && TIMER_ARG.load(Ordering::Relaxed) == 0x7777, b"timer routine");
        check(WaitForSingleObject(tm, 0) == 0, b"the timer was not signaled");
        CancelWaitableTimer(tm);
        CloseHandle(tm);

        // Suspension: a busy thread stops, and needs as many resumes.
        let s = CreateThread(0, 0, spin, 0, 0, core::ptr::null_mut());
        let c0 = SPINS.load(Ordering::Relaxed);
        while SPINS.load(Ordering::Relaxed) == c0 {
            Sleep(1);
        }
        check(SuspendThread(s) == 0, b"first SuspendThread");
        check(SuspendThread(s) == 1, b"second SuspendThread");
        Sleep(20);
        let c1 = SPINS.load(Ordering::Relaxed);
        Sleep(100);
        check(SPINS.load(Ordering::Relaxed) == c1, b"a suspended thread ran");
        check(ResumeThread(s) == 2, b"first ResumeThread");
        Sleep(30);
        check(SPINS.load(Ordering::Relaxed) == c1, b"a thread suspended once more ran");
        check(ResumeThread(s) == 1, b"second ResumeThread");
        let mut moved = false;
        for _ in 0..500 {
            Sleep(10);
            if SPINS.load(Ordering::Relaxed) != c1 {
                moved = true;
                break;
            }
        }
        check(moved, b"a resumed thread did not go on");
        check(ResumeThread(s) == 0, b"ResumeThread of a running thread");
        STOP.store(1, Ordering::Relaxed);
        WaitForSingleObject(s, 10_000);
        CloseHandle(s);

        let failures = FAILURES.load(Ordering::Relaxed);
        out(if failures == 0 { b"w32thread: all checks passed\n" } else { b"w32thread: some checks FAILED\n" });
        ExitProcess(failures)
    }
}
