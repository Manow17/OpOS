//! A lock and a thread, from ntdll alone: the layer runs in programs
//! without a C runtime or Rust's std.

use alloc::boxed::Box;
use core::cell::UnsafeCell;
use core::ffi::c_void;
use core::ops::{Deref, DerefMut};
use opos_gputypes::Error;

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn RtlAcquireSRWLockExclusive(lock: *mut usize);
    fn RtlReleaseSRWLockExclusive(lock: *mut usize);
    fn NtCreateThreadEx(out: *mut usize, access: u32, oa: usize, process: usize, start: unsafe extern "system" fn(*mut c_void) -> u32, param: *mut c_void, flags: u32, zero_bits: usize, commit: usize, reserve: usize, attributes: usize) -> i32;
    fn NtWaitForSingleObject(h: usize, alertable: u8, timeout: *const i64) -> i32;
    fn NtClose(h: usize) -> i32;
}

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
        unsafe { RtlAcquireSRWLockExclusive(self.word.get()) };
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
        unsafe { RtlReleaseSRWLockExclusive(self.0.word.get()) };
    }
}

type Work = Box<dyn FnOnce() + Send>;

/// A thread; dropping it waits for its end.
pub struct Thread(usize);

impl Thread {
    pub fn start(work: impl FnOnce() + Send + 'static) -> Result<Thread, Error> {
        const THREAD_ALL_ACCESS: u32 = 0x1F_FFFF;
        const THIS_PROCESS: usize = usize::MAX;
        unsafe extern "system" fn run(work: *mut c_void) -> u32 {
            // SAFETY: `start` made it for this one call.
            let work = unsafe { Box::from_raw(work.cast::<Work>()) };
            work();
            0
        }
        let work: *mut Work = Box::into_raw(Box::new(Box::new(work)));
        let mut handle = 0;
        // SAFETY: `run` gets the work it expects, once.
        let status = unsafe { NtCreateThreadEx(&mut handle, THREAD_ALL_ACCESS, 0, THIS_PROCESS, run, work.cast(), 0, 0, 0, 0, 0) };
        if status < 0 {
            // SAFETY: no thread took it.
            drop(unsafe { Box::from_raw(work) });
            return Err(Error::Os(status));
        }
        Ok(Thread(handle))
    }
}

impl Drop for Thread {
    fn drop(&mut self) {
        // SAFETY: our handle, closed only here.
        unsafe {
            NtWaitForSingleObject(self.0, 0, core::ptr::null());
            NtClose(self.0);
        }
    }
}
