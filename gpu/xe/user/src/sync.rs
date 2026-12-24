//! A lock from ntdll alone: a back end runs in programs without a C runtime
//! or Rust's std.

use core::cell::UnsafeCell;
use core::ops::{Deref, DerefMut};

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn RtlAcquireSRWLockExclusive(lock: *mut usize);
    fn RtlReleaseSRWLockExclusive(lock: *mut usize);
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
