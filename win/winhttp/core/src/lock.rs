//! A lock around what it guards (a slim lock of kernel32's).

use core::cell::UnsafeCell;
use core::ops::{Deref, DerefMut};

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn AcquireSRWLockExclusive(lock: *mut usize);
    fn ReleaseSRWLockExclusive(lock: *mut usize);
}

#[derive(Default)]
pub struct Lock<T> {
    word: UnsafeCell<usize>,
    value: UnsafeCell<T>,
}

// SAFETY: the value is only reached by who holds the lock.
unsafe impl<T: Send> Send for Lock<T> {}
// SAFETY: the same.
unsafe impl<T: Send> Sync for Lock<T> {}

pub struct Held<'a, T>(&'a Lock<T>);

impl<T> Lock<T> {
    pub const fn new(value: T) -> Lock<T> {
        Lock { word: UnsafeCell::new(0), value: UnsafeCell::new(value) }
    }

    /// Waits for the lock. Not for a thread that holds it already.
    pub fn lock(&self) -> Held<'_, T> {
        // SAFETY: a slim lock of our own, zero at first.
        unsafe { AcquireSRWLockExclusive(self.word.get()) };
        Held(self)
    }
}

impl<T> Deref for Held<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        // SAFETY: this holds the lock.
        unsafe { &*self.0.value.get() }
    }
}

impl<T> DerefMut for Held<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: this holds the lock.
        unsafe { &mut *self.0.value.get() }
    }
}

impl<T> Drop for Held<'_, T> {
    fn drop(&mut self) {
        // SAFETY: taken by `lock`.
        unsafe { ReleaseSRWLockExclusive(self.0.word.get()) };
    }
}
