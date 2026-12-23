//! What DirectSound uses from kernel32 and user32, and its lock.

use core::cell::UnsafeCell;
use core::ops::{Deref, DerefMut};

pub const INFINITE: u32 = u32::MAX;
pub const WAIT_TIMEOUT: u32 = 258;
/// THREAD_PRIORITY_TIME_CRITICAL.
pub const TIME_CRITICAL: i32 = 15;
/// GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS.
pub const FROM_ADDRESS: u32 = 4;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn CreateThread(sa: usize, stack: usize, start: unsafe extern "system" fn(usize) -> u32, param: usize, flags: u32, id: *mut u32) -> usize;
    pub fn SetThreadPriority(thread: usize, priority: i32) -> i32;
    pub fn CreateEventW(sa: usize, manual: i32, initial: i32, name: *const u16) -> usize;
    pub fn SetEvent(h: usize) -> i32;
    pub fn WaitForSingleObject(h: usize, ms: u32) -> u32;
    pub fn CloseHandle(h: usize) -> i32;
    pub fn GetModuleHandleExW(flags: u32, name: *const u16, module: *mut usize) -> i32;
    pub fn FreeLibrary(module: usize) -> i32;
    pub fn FreeLibraryAndExitThread(module: usize, code: u32) -> !;
    pub fn GetCurrentProcessId() -> u32;
    pub fn WideCharToMultiByte(page: u32, flags: u32, from: *const u16, units: i32, to: *mut u8, bytes: i32, default: *const u8, used: *mut i32) -> i32;
    fn QueryPerformanceCounter(count: *mut i64) -> i32;
    fn QueryPerformanceFrequency(rate: *mut i64) -> i32;
    fn AcquireSRWLockExclusive(lock: *mut usize);
    fn ReleaseSRWLockExclusive(lock: *mut usize);
    #[cfg(test)]
    fn TryAcquireSRWLockExclusive(lock: *mut usize) -> u8;
}

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn GetForegroundWindow() -> usize;
    pub fn GetDesktopWindow() -> usize;
    pub fn GetWindowThreadProcessId(window: usize, process: *mut u32) -> u32;
}

/// The counter WASAPI's times are counted in: units of 100 ns.
pub fn now() -> u64 {
    let (mut count, mut rate) = (0i64, 0i64);
    // SAFETY: plain calls that fill our variables.
    unsafe {
        QueryPerformanceCounter(&mut count);
        QueryPerformanceFrequency(&mut rate);
    }
    (count.max(0) as u128 * 10_000_000 / rate.max(1) as u128) as u64
}

/// A value behind a slim lock (never taken twice by one thread).
pub struct Lock<T> {
    lock: UnsafeCell<usize>,
    value: UnsafeCell<T>,
}

// SAFETY: the value is reached only while the lock is held.
unsafe impl<T: Send> Sync for Lock<T> {}

pub struct Held<'a, T>(&'a Lock<T>);

impl<T> Lock<T> {
    pub const fn new(value: T) -> Lock<T> {
        Lock { lock: UnsafeCell::new(0), value: UnsafeCell::new(value) }
    }

    pub fn hold(&self) -> Held<'_, T> {
        // SAFETY: an SRWLOCK that lives as long as `self`.
        unsafe { AcquireSRWLockExclusive(self.lock.get()) };
        Held(self)
    }

    /// Whether nobody holds it, this thread included.
    #[cfg(test)]
    pub fn is_free(&self) -> bool {
        // SAFETY: as in `hold`; what is taken is given back at once.
        unsafe { TryAcquireSRWLockExclusive(self.lock.get()) != 0 }.then(|| Held(self)).is_some()
    }
}

impl<T> Deref for Held<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        // SAFETY: the lock is held for as long as `self` lives.
        unsafe { &*self.0.value.get() }
    }
}

impl<T> DerefMut for Held<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: the lock is held for as long as `self` lives.
        unsafe { &mut *self.0.value.get() }
    }
}

impl<T> Drop for Held<'_, T> {
    fn drop(&mut self) {
        // SAFETY: taken in `hold`.
        unsafe { ReleaseSRWLockExclusive(self.0.lock.get()) };
    }
}
