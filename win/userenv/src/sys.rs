//! What userenv calls (kernel32, advapi32, bcrypt), the errors, one
//! variable of the environment, the lock.

use alloc::vec::Vec;
use core::cell::UnsafeCell;
use core::ops::{Deref, DerefMut};
use opos_shelltext::{utf16, zero_ended};

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn SetLastError(e: u32);
    pub fn CloseHandle(handle: usize) -> i32;
    pub fn CreateEventW(security: usize, manual: i32, set: i32, name: *const u16) -> usize;
    fn GetEnvironmentVariableW(name: *const u16, buffer: *mut u16, size: u32) -> u32;
    pub fn GetEnvironmentStringsW() -> *mut u16;
    pub fn FreeEnvironmentStringsW(block: *mut u16) -> i32;
    pub fn LocalAlloc(flags: u32, size: usize) -> *mut u16;
    pub fn LocalFree(p: *mut u16) -> *mut u16;
    fn AcquireSRWLockExclusive(lock: *mut usize);
    fn ReleaseSRWLockExclusive(lock: *mut usize);
}

#[link(name = "advapi32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn GetTokenInformation(token: usize, class: u32, out: *mut u8, size: u32, needed: *mut u32) -> i32;
    pub fn AllocateAndInitializeSid(authority: *const [u8; 6], count: u8, a: u32, b: u32, c: u32, d: u32, e: u32, f: u32, g: u32, h: u32, sid: *mut *mut u8) -> i32;
}

#[link(name = "bcrypt", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn BCryptHash(algorithm: usize, key: *const u8, key_size: u32, data: *const u8, size: u32, out: *mut u8, out_size: u32) -> i32;
}

pub const ERROR_FILE_NOT_FOUND: u32 = 2;
pub const ERROR_INVALID_HANDLE: u32 = 6;
pub const ERROR_INVALID_PARAMETER: u32 = 87;
pub const ERROR_INSUFFICIENT_BUFFER: u32 = 122;

/// FALSE with this last error.
pub fn fail(e: u32) -> i32 {
    // SAFETY: a plain call.
    unsafe { SetLastError(e) };
    0
}

/// A variable of this process's environment; None if it is not set or
/// empty.
pub fn variable(name: &str) -> Option<Vec<u16>> {
    let name = zero_ended(&utf16(name));
    let mut buffer = alloc::vec![0_u16; 256];
    loop {
        // SAFETY: a NUL-terminated name and a buffer of the size given.
        let n = unsafe { GetEnvironmentVariableW(name.as_ptr(), buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
        if n == 0 {
            return None;
        }
        if n < buffer.len() {
            buffer.truncate(n);
            return Some(buffer);
        }
        buffer.resize(n + 1, 0);
    }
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
