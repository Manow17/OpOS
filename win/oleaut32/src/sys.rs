//! What oleaut32 calls (kernel32, user32), and the lock.

use core::cell::UnsafeCell;
use core::ops::{Deref, DerefMut};

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn GetCurrentThreadId() -> u32;
    pub fn GetLocaleInfoW(lcid: u32, what: u32, to: *mut u16, size: i32) -> i32;
    pub fn GetDateFormatW(lcid: u32, flags: u32, time: *const [u16; 8], format: *const u16, to: *mut u16, size: i32) -> i32;
    pub fn GetTimeFormatW(lcid: u32, flags: u32, time: *const [u16; 8], format: *const u16, to: *mut u16, size: i32) -> i32;
    pub fn CompareStringW(lcid: u32, flags: u32, a: *const u16, a_len: i32, b: *const u16, b_len: i32) -> i32;
    fn AcquireSRWLockExclusive(lock: *mut usize);
    fn ReleaseSRWLockExclusive(lock: *mut usize);
}

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn GetSysColor(index: i32) -> u32;
}

/// Data behind a lock. No program code may run while it is held: it could
/// come back here on the same thread.
pub struct Lock<T> {
    lock: UnsafeCell<usize>,
    data: UnsafeCell<T>,
}

// SAFETY: the data is reached only through a Guard, one at a time.
unsafe impl<T: Send> Sync for Lock<T> {}

pub struct Guard<'a, T>(&'a Lock<T>);

impl<T> Lock<T> {
    pub const fn new(data: T) -> Self {
        Self { lock: UnsafeCell::new(0), data: UnsafeCell::new(data) }
    }
    pub fn lock(&self) -> Guard<'_, T> {
        // SAFETY: an SRW lock that lives as long as `self`.
        unsafe { AcquireSRWLockExclusive(self.lock.get()) };
        Guard(self)
    }
}

impl<T> Deref for Guard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        // SAFETY: the lock is held.
        unsafe { &*self.0.data.get() }
    }
}

impl<T> DerefMut for Guard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: the lock is held, and by this guard alone.
        unsafe { &mut *self.0.data.get() }
    }
}

impl<T> Drop for Guard<'_, T> {
    fn drop(&mut self) {
        // SAFETY: taken by `lock`.
        unsafe { ReleaseSRWLockExclusive(self.0.lock.get()) };
    }
}
