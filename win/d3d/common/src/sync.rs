//! A lock, a condition and threads, from kernel32 alone: this runs in
//! programs without a C runtime or Rust's std.

use alloc::boxed::Box;
use core::cell::UnsafeCell;
use core::ffi::c_void;
use core::ops::{Deref, DerefMut};

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn AcquireSRWLockExclusive(lock: *mut usize);
    fn ReleaseSRWLockExclusive(lock: *mut usize);
    fn SleepConditionVariableSRW(condition: *mut usize, lock: *mut usize, ms: u32, flags: u32) -> i32;
    fn WakeConditionVariable(condition: *mut usize);
    fn WakeAllConditionVariable(condition: *mut usize);
    fn CreateThread(security: usize, stack: usize, start: unsafe extern "system" fn(*mut c_void) -> u32, param: *mut c_void, flags: u32, id: *mut u32) -> usize;
    fn GetCurrentProcess() -> usize;
    fn GetCurrentThread() -> usize;
    fn GetCurrentThreadId() -> u32;
    fn DuplicateHandle(from: usize, h: usize, to: usize, copy: *mut usize, access: u32, inherit: i32, options: u32) -> i32;
    fn GetThreadPriority(thread: usize) -> i32;
    fn GetActiveProcessorCount(group: u16) -> u32;
    fn SetThreadPriority(thread: usize, level: i32) -> i32;
    fn WaitForSingleObject(h: usize, ms: u32) -> u32;
    fn CloseHandle(h: usize) -> i32;
}

const INFINITE: u32 = u32::MAX;

/// A value one thread at a time may touch (an SRW lock).
#[derive(Default)]
pub struct Lock<T> {
    word: UnsafeCell<usize>,
    value: UnsafeCell<T>,
}

// SAFETY: `lock` gives the value to one thread at a time.
unsafe impl<T: Send> Send for Lock<T> {}
// SAFETY: as above.
unsafe impl<T: Send> Sync for Lock<T> {}

pub struct Locked<'a, T>(&'a Lock<T>);

impl<T> Lock<T> {
    pub const fn new(value: T) -> Lock<T> {
        Lock { word: UnsafeCell::new(0), value: UnsafeCell::new(value) }
    }

    pub fn lock(&self) -> Locked<'_, T> {
        // SAFETY: the word is an SRW lock and nothing else touches it.
        unsafe { AcquireSRWLockExclusive(self.word.get()) };
        Locked(self)
    }
}

impl<T> Deref for Locked<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        // SAFETY: we hold the lock.
        unsafe { &*self.0.value.get() }
    }
}

impl<T> DerefMut for Locked<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: we hold the lock.
        unsafe { &mut *self.0.value.get() }
    }
}

impl<T> Drop for Locked<'_, T> {
    fn drop(&mut self) {
        // SAFETY: we hold the lock.
        unsafe { ReleaseSRWLockExclusive(self.0.word.get()) };
    }
}

/// Where threads sleep until what a lock guards has changed.
#[derive(Default)]
pub struct Condition(UnsafeCell<usize>);

// SAFETY: the word is a condition variable, made for many threads.
unsafe impl Send for Condition {}
// SAFETY: as above.
unsafe impl Sync for Condition {}

impl Condition {
    /// Gives the lock back while it sleeps. It may wake for no reason.
    pub fn sleep<T>(&self, held: &mut Locked<'_, T>) {
        // SAFETY: a condition variable, and a lock this thread holds.
        unsafe { SleepConditionVariableSRW(self.0.get(), held.0.word.get(), INFINITE, 0) };
    }

    pub fn wake_one(&self) {
        // SAFETY: a condition variable.
        unsafe { WakeConditionVariable(self.0.get()) };
    }

    pub fn wake_all(&self) {
        // SAFETY: a condition variable.
        unsafe { WakeAllConditionVariable(self.0.get()) };
    }
}

/// A thread at a piece of work that others may come to wait for. It gets their
/// priority while they do, and its own back when this goes: else one below
/// normal could stand still for as long as others keep the processors busy.
pub struct Turn {
    /// The thread's, for any thread to use. 0: there is none to be had.
    thread: usize,
    was: i32,
    now: i32,
}

impl Turn {
    /// The calling thread's.
    pub fn begin() -> Turn {
        const SAME_ACCESS: u32 = 2;
        let mut thread = 0;
        // SAFETY: a copy of this thread's handle goes into a local.
        let was = unsafe {
            DuplicateHandle(GetCurrentProcess(), GetCurrentThread(), GetCurrentProcess(), &mut thread, 0, 0, SAME_ACCESS);
            GetThreadPriority(GetCurrentThread())
        };
        Turn { thread, was, now: was }
    }

    /// The calling thread waits for it from now on.
    pub fn lift(&mut self) {
        // SAFETY: plain calls, with a handle of ours.
        unsafe {
            let mine = GetThreadPriority(GetCurrentThread());
            if self.thread != 0 && mine > self.now && SetThreadPriority(self.thread, mine) != 0 {
                self.now = mine;
            }
        }
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        if self.thread == 0 {
            return;
        }
        // SAFETY: our handle, closed only here.
        unsafe {
            if self.now != self.was {
                SetThreadPriority(self.thread, self.was);
            }
            CloseHandle(self.thread);
        }
    }
}

pub fn processors() -> usize {
    const ALL_GROUPS: u16 = 0xFFFF;
    // SAFETY: a plain call.
    unsafe { GetActiveProcessorCount(ALL_GROUPS) as usize }.max(1)
}

type Work = Box<dyn FnOnce() + Send>;

/// A thread. Dropping it waits for its end, but on that thread itself.
pub struct Thread {
    handle: usize,
    id: u32,
}

impl Thread {
    /// One that runs below the threads the program made. None: there is no room for it.
    pub fn start_below(work: impl FnOnce() + Send + 'static) -> Option<Thread> {
        const BELOW_NORMAL: i32 = -1;
        unsafe extern "system" fn run(work: *mut c_void) -> u32 {
            // SAFETY: `start_below` made it for this one call.
            let work = unsafe { Box::from_raw(work.cast::<Work>()) };
            work();
            0
        }
        let work: *mut Work = Box::into_raw(Box::new(Box::new(work)));
        let mut id = 0;
        // SAFETY: `run` gets the work it expects, once.
        let handle = unsafe { CreateThread(0, 0, run, work.cast(), 0, &mut id) };
        if handle == 0 {
            // SAFETY: no thread took it.
            drop(unsafe { Box::from_raw(work) });
            return None;
        }
        // SAFETY: our handle.
        unsafe { SetThreadPriority(handle, BELOW_NORMAL) };
        Some(Thread { handle, id })
    }
}

impl Drop for Thread {
    fn drop(&mut self) {
        // SAFETY: our handle, closed only here.
        unsafe {
            if GetCurrentThreadId() != self.id {
                WaitForSingleObject(self.handle, INFINITE);
            }
            CloseHandle(self.handle);
        }
    }
}
