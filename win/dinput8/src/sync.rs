//! A lock around a value.

use crate::sys::{AcquireSRWLockExclusive, ReleaseSRWLockExclusive};
use core::cell::UnsafeCell;
use core::ops::{Deref, DerefMut};

/// A value behind a slim lock.
pub struct Lock<T> {
    lock: UnsafeCell<usize>,
    value: UnsafeCell<T>,
}
// SAFETY: the value is only reached through a Guard, one at a time.
unsafe impl<T: Send> Sync for Lock<T> {}
// SAFETY: a lock nobody holds is only its value.
unsafe impl<T: Send> Send for Lock<T> {}

impl<T> Lock<T> {
    pub const fn new(value: T) -> Self {
        Lock { lock: UnsafeCell::new(0), value: UnsafeCell::new(value) }
    }
    pub fn lock(&self) -> Guard<'_, T> {
        // SAFETY: an SRWLOCK that lives as long as `self`.
        unsafe { AcquireSRWLockExclusive(self.lock.get()) };
        Guard(self)
    }
}

pub struct Guard<'a, T>(&'a Lock<T>);
impl<T> Deref for Guard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        // SAFETY: the lock is held.
        unsafe { &*self.0.value.get() }
    }
}
impl<T> DerefMut for Guard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: the lock is held, by this guard alone.
        unsafe { &mut *self.0.value.get() }
    }
}
impl<T> Drop for Guard<'_, T> {
    fn drop(&mut self) {
        // SAFETY: taken in `lock`.
        unsafe { ReleaseSRWLockExclusive(self.0.lock.get()) };
    }
}
