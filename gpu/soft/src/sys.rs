//! What the software GPU needs of the system beside its memory and fences:
//! a lock, a thread, stacks and a clock, from kernel32 alone, so that it runs
//! in OpOS and in host tests on Windows.

use alloc::boxed::Box;
use core::cell::UnsafeCell;
use core::ffi::c_void;
use core::ops::{Deref, DerefMut, Range};
use opos_gputypes::Error;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn AcquireSRWLockExclusive(lock: *mut usize);
    fn ReleaseSRWLockExclusive(lock: *mut usize);
    fn CreateThread(security: usize, stack: usize, start: unsafe extern "system" fn(*mut c_void) -> u32, param: *mut c_void, flags: u32, id: *mut u32) -> usize;
    fn WaitForSingleObject(h: usize, ms: u32) -> u32;
    fn CloseHandle(h: usize) -> i32;
    fn VirtualAlloc(at: usize, size: usize, kind: u32, protect: u32) -> usize;
    fn VirtualProtect(at: usize, size: usize, protect: u32, before: *mut u32) -> i32;
    fn VirtualFree(at: usize, size: usize, kind: u32) -> i32;
    fn QueryPerformanceCounter(out: *mut i64) -> i32;
    fn QueryPerformanceFrequency(out: *mut i64) -> i32;
}

/// A value one thread at a time may touch.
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

type Work = Box<dyn FnOnce() + Send>;

/// A thread; dropping it waits for its end.
pub struct Thread(usize);

impl Thread {
    pub fn start(work: impl FnOnce() + Send + 'static) -> Result<Thread, Error> {
        unsafe extern "system" fn run(work: *mut c_void) -> u32 {
            // SAFETY: `start` made it for this one call.
            let work = unsafe { Box::from_raw(work.cast::<Work>()) };
            work();
            0
        }
        let work: *mut Work = Box::into_raw(Box::new(Box::new(work)));
        // SAFETY: `run` gets the work it expects, once.
        let handle = unsafe { CreateThread(0, 0, run, work.cast(), 0, core::ptr::null_mut()) };
        if handle == 0 {
            // SAFETY: no thread took it.
            drop(unsafe { Box::from_raw(work) });
            return Err(Error::NoMemory);
        }
        Ok(Thread(handle))
    }
}

impl Drop for Thread {
    fn drop(&mut self) {
        // SAFETY: our handle, closed only here.
        unsafe {
            WaitForSingleObject(self.0, u32::MAX);
            CloseHandle(self.0);
        }
    }
}

const PAGE: usize = 4096;

/// Stacks of one size, each above a page nobody can touch.
pub struct Stacks {
    base: usize,
    size: usize,
    count: usize,
}

impl Stacks {
    /// `size`: bytes of each, a whole number of pages.
    pub fn new(count: usize, size: usize) -> Result<Stacks, Error> {
        const COMMIT_RESERVE: u32 = 0x3000;
        const READWRITE: u32 = 4;
        const NOACCESS: u32 = 1;
        debug_assert!(size.is_multiple_of(PAGE));
        // SAFETY: a plain call.
        let base = unsafe { VirtualAlloc(0, count * (size + PAGE), COMMIT_RESERVE, READWRITE) };
        if base == 0 {
            return Err(Error::NoMemory);
        }
        let stacks = Stacks { base, size, count };
        for i in 0..count {
            let mut before = 0;
            // SAFETY: a page of the memory just made, which nobody uses.
            if unsafe { VirtualProtect(stacks.get(i).start - PAGE, PAGE, NOACCESS, &mut before) } == 0 {
                return Err(Error::NoMemory);
            }
        }
        Ok(stacks)
    }

    /// The addresses of stack `i`.
    pub fn get(&self, i: usize) -> Range<usize> {
        assert!(i < self.count);
        let start = self.base + i * (self.size + PAGE) + PAGE;
        start..start + self.size
    }
}

impl Drop for Stacks {
    fn drop(&mut self) {
        const RELEASE: u32 = 0x8000;
        // SAFETY: ours, and nobody runs on them any more.
        unsafe { VirtualFree(self.base, 0, RELEASE) };
    }
}

/// The clock's ticks, and how many a second has.
pub fn now() -> u64 {
    let mut ticks = 0;
    // SAFETY: writes the one number.
    unsafe { QueryPerformanceCounter(&mut ticks) };
    ticks as u64
}

pub fn frequency() -> u64 {
    let mut ticks = 0;
    // SAFETY: writes the one number.
    unsafe { QueryPerformanceFrequency(&mut ticks) };
    ticks as u64
}
