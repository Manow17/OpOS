//! What imm32 calls (kernel32, user32, gdi32), the errors, the lock.

use core::cell::UnsafeCell;
use core::ops::{Deref, DerefMut};

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn SetLastError(e: u32);
    pub fn GetCurrentThreadId() -> u32;
    pub fn GetCurrentProcessId() -> u32;
    fn AcquireSRWLockExclusive(lock: *mut usize);
    fn ReleaseSRWLockExclusive(lock: *mut usize);
}

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn GetWindowThreadProcessId(window: usize, process: *mut u32) -> u32;
    pub fn SetPropW(window: usize, name: *const u16, data: usize) -> i32;
    pub fn GetPropW(window: usize, name: *const u16) -> usize;
    pub fn RemovePropW(window: usize, name: *const u16) -> usize;
    pub fn EnumChildWindows(parent: usize, each: unsafe extern "system" fn(usize, isize) -> i32, data: isize) -> i32;
}

#[link(name = "gdi32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn GetStockObject(which: i32) -> usize;
    pub fn GetObjectW(object: usize, size: i32, to: *mut u8) -> i32;
}

pub const ERROR_ACCESS_DENIED: u32 = 5;
pub const ERROR_INVALID_HANDLE: u32 = 6;

/// FALSE with this last error.
pub fn fail(e: u32) -> i32 {
    // SAFETY: a plain call.
    unsafe { SetLastError(e) };
    0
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
