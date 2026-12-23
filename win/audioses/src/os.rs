//! What audioses uses from kernel32: a lock, events, threads, memory, the
//! clock.

use core::cell::UnsafeCell;
use core::ffi::c_void;
use core::ops::{Deref, DerefMut};
use core::sync::atomic::{AtomicBool, Ordering};

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn AcquireSRWLockExclusive(lock: *mut usize);
    fn ReleaseSRWLockExclusive(lock: *mut usize);
    fn SleepConditionVariableSRW(condition: *mut usize, lock: *mut usize, ms: u32, flags: u32) -> i32;
    fn WakeAllConditionVariable(condition: *mut usize);
    fn SetEvent(h: usize) -> i32;
    fn CreateThread(sa: usize, stack: usize, start: unsafe extern "system" fn(*mut c_void) -> u32, param: *mut c_void, flags: u32, id: *mut u32) -> usize;
    fn CloseHandle(h: usize) -> i32;
    fn QueryPerformanceCounter(out: *mut u64) -> i32;
    fn QueryPerformanceFrequency(out: *mut u64) -> i32;
    fn GetCurrentProcessId() -> u32;
    fn GetCurrentThreadId() -> u32;
    fn DuplicateHandle(from: isize, h: usize, to: isize, out: *mut usize, access: u32, inherit: i32, options: u32) -> i32;
    fn Sleep(ms: u32);
    fn VirtualAlloc(at: usize, bytes: usize, kind: u32, protect: u32) -> *mut u8;
    fn VirtualFree(at: *mut u8, bytes: usize, kind: u32) -> i32;
}

#[link(name = "ole32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CoIncrementMTAUsage(cookie: *mut usize) -> i32;
}

const CURRENT_PROCESS: isize = -1;
const DUPLICATE_SAME_ACCESS: u32 = 2;
const MEM_COMMIT_RESERVE: u32 = 0x3000;
const MEM_RELEASE: u32 = 0x8000;
const PAGE_READWRITE: u32 = 4;

/// A value behind a slim lock. It is not recursive: nothing of a program
/// (a callback, a release that may end an object) is called while one is
/// held.
pub struct Lock<T> {
    lock: UnsafeCell<usize>,
    value: UnsafeCell<T>,
}

// SAFETY: the value is reached only through the lock.
unsafe impl<T: Send> Send for Lock<T> {}
// SAFETY: as above.
unsafe impl<T: Send> Sync for Lock<T> {}

impl<T> Lock<T> {
    pub const fn new(value: T) -> Lock<T> {
        Lock { lock: UnsafeCell::new(0), value: UnsafeCell::new(value) }
    }

    pub fn lock(&self) -> Guard<'_, T> {
        // SAFETY: SRWLOCK_INIT is 0, and a `Lock` in use does not move.
        unsafe { AcquireSRWLockExclusive(self.lock.get()) };
        Guard { of: self }
    }
}

/// The value while the lock is held.
pub struct Guard<'a, T> {
    of: &'a Lock<T>,
}

impl<T> Guard<'_, T> {
    /// Lets go of the lock until `condition` is woken, at most `ms`, and
    /// takes it again; false when the time was up. It may wake for nothing.
    pub fn wait(&mut self, condition: &Condition, ms: u32) -> bool {
        // SAFETY: the lock is held, and is again when this returns; the
        // exclusive borrow says that nobody has a reference to the value.
        unsafe { SleepConditionVariableSRW(condition.0.get(), self.of.lock.get(), ms, 0) != 0 }
    }
}

impl<T> Deref for Guard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        // SAFETY: the lock is held.
        unsafe { &*self.of.value.get() }
    }
}

impl<T> DerefMut for Guard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: the lock is held.
        unsafe { &mut *self.of.value.get() }
    }
}

impl<T> Drop for Guard<'_, T> {
    fn drop(&mut self) {
        // SAFETY: held since `lock`.
        unsafe { ReleaseSRWLockExclusive(self.of.lock.get()) };
    }
}

/// A condition variable, for [`Guard::wait`].
pub struct Condition(UnsafeCell<usize>);

// SAFETY: only the system's calls touch the word.
unsafe impl Sync for Condition {}

impl Condition {
    pub const fn new() -> Condition {
        Condition(UnsafeCell::new(0)) // CONDITION_VARIABLE_INIT
    }

    pub fn wake_all(&self) {
        // SAFETY: a plain call on our variable.
        unsafe { WakeAllConditionVariable(self.0.get()) };
    }
}

/// A handle of ours to a program's event, closed when dropped.
pub struct Event(usize);

impl Event {
    /// The event behind a program's handle, by a handle of our own: the
    /// program may close its one. None: it is no handle.
    pub fn of(theirs: usize) -> Option<Event> {
        let mut h = 0;
        // SAFETY: a plain call; whatever `theirs` is, it is only looked up.
        let ok = unsafe { DuplicateHandle(CURRENT_PROCESS, theirs, CURRENT_PROCESS, &mut h, 0, 0, DUPLICATE_SAME_ACCESS) };
        (ok != 0).then_some(Event(h))
    }

    /// The handle, which stays ours.
    pub fn raw(&self) -> usize {
        self.0
    }

    pub fn set(&self) {
        // SAFETY: a plain call on our event.
        unsafe { SetEvent(self.0) };
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: ours, and closed only here.
        unsafe { CloseHandle(self.0) };
    }
}

/// Zeroed memory that begins with a page. It is reached through its address
/// only, since a program writes to it at the same time.
pub struct Pages(*mut u8);

// SAFETY: plain memory; whoever uses `start` says who may touch it when.
unsafe impl Send for Pages {}
// SAFETY: as above.
unsafe impl Sync for Pages {}

impl Pages {
    /// None: there is no memory left.
    pub fn new(bytes: usize) -> Option<Pages> {
        // SAFETY: new memory wherever there is room.
        let at = unsafe { VirtualAlloc(0, bytes, MEM_COMMIT_RESERVE, PAGE_READWRITE) };
        (!at.is_null()).then_some(Pages(at))
    }

    pub fn start(&self) -> *mut u8 {
        self.0
    }
}

impl Drop for Pages {
    fn drop(&mut self) {
        // SAFETY: ours, whole, and freed only here.
        unsafe { VirtualFree(self.0, 0, MEM_RELEASE) };
    }
}

pub fn sleep(ms: u32) {
    // SAFETY: a plain call.
    unsafe { Sleep(ms) };
}

/// Starts a thread nobody waits for; whether there is one.
pub fn spawn(run: unsafe extern "system" fn(*mut c_void) -> u32, param: *mut c_void) -> bool {
    // SAFETY: `run` is the DLL's, which stays loaded (DllCanUnloadNow says
    // so), and takes `param`.
    unsafe {
        let h = CreateThread(0, 0, run, param, 0, core::ptr::null_mut());
        if h != 0 {
            CloseHandle(h);
        }
        h != 0
    }
}

/// Gives the process a multithreaded apartment, which every thread that
/// entered none is in from then on. It stays: what a callback made there may
/// be used for as long as the program likes.
pub fn keep_apartment() {
    static KEPT: AtomicBool = AtomicBool::new(false);
    if !KEPT.swap(true, Ordering::Relaxed) {
        let mut cookie = 0;
        // SAFETY: takes a cookie, which is never given back. Without memory
        // for it callbacks are in no apartment.
        unsafe { CoIncrementMTAUsage(&mut cookie) };
    }
}

/// QueryPerformanceCounter in units of 100 ns, as WASAPI gives times.
pub fn now() -> u64 {
    let (mut count, mut frequency) = (0, 0);
    // SAFETY: plain calls; neither fails since Windows XP.
    unsafe {
        QueryPerformanceCounter(&mut count);
        QueryPerformanceFrequency(&mut frequency);
    }
    let f = frequency.max(1);
    count / f * 10_000_000 + count % f * 10_000_000 / f
}

pub fn process_id() -> u32 {
    // SAFETY: a plain call.
    unsafe { GetCurrentProcessId() }
}

pub fn thread_id() -> u32 {
    // SAFETY: a plain call.
    unsafe { GetCurrentThreadId() }
}
