//! What shcore calls (kernel32, user32, advapi32), errors, the lock.

use core::cell::UnsafeCell;
use core::ops::{Deref, DerefMut};

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetLastError() -> u32;
    fn AcquireSRWLockExclusive(lock: *mut usize);
    fn ReleaseSRWLockExclusive(lock: *mut usize);
    pub fn GetCurrentProcess() -> usize;
    pub fn GetProcessId(process: usize) -> u32;
    pub fn CloseHandle(h: usize) -> i32;
    pub fn CreateFileW(name: *const u16, access: u32, share: u32, security: usize, disposition: u32, flags: u32, template: usize) -> usize;
    pub fn ReadFile(h: usize, buffer: *mut u8, size: u32, read: *mut u32, overlapped: usize) -> i32;
    pub fn WriteFile(h: usize, buffer: *const u8, size: u32, written: *mut u32, overlapped: usize) -> i32;
    pub fn FlushFileBuffers(h: usize) -> i32;
    pub fn SetEndOfFile(h: usize) -> i32;
    pub fn SetFilePointerEx(h: usize, distance: i64, new: *mut i64, from: u32) -> i32;
    pub fn GetFileSizeEx(h: usize, size: *mut u64) -> i32;
    pub fn GetFileTime(h: usize, created: *mut u64, read: *mut u64, written: *mut u64) -> i32;
}

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn SetProcessDpiAwarenessContext(value: usize) -> i32;
    pub fn GetDpiAwarenessContextForProcess(process: usize) -> usize;
    pub fn GetAwarenessFromDpiAwarenessContext(value: usize) -> i32;
    pub fn GetMonitorInfoW(monitor: usize, info: *mut [u32; 10]) -> i32;
}

#[link(name = "advapi32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn RegCloseKey(key: usize) -> u32;
    pub fn RegOpenKeyExW(key: usize, name: *const u16, options: u32, access: u32, out: *mut usize) -> u32;
    pub fn RegCreateKeyExW(key: usize, name: *const u16, reserved: u32, class: *const u16, options: u32, access: u32, security: usize, out: *mut usize, made: *mut u32) -> u32;
    pub fn RegGetValueW(key: usize, sub: *const u16, name: *const u16, flags: u32, kind: *mut u32, data: *mut u8, size: *mut u32) -> u32;
    pub fn RegGetValueA(key: usize, sub: *const u8, name: *const u8, flags: u32, kind: *mut u32, data: *mut u8, size: *mut u32) -> u32;
    pub fn RegSetValueExW(key: usize, name: *const u16, reserved: u32, kind: u32, data: *const u8, size: u32) -> u32;
    pub fn RegSetValueExA(key: usize, name: *const u8, reserved: u32, kind: u32, data: *const u8, size: u32) -> u32;
    pub fn RegDeleteValueW(key: usize, name: *const u16) -> u32;
    pub fn RegDeleteTreeW(key: usize, sub: *const u16) -> u32;
    pub fn RegDeleteKeyW(key: usize, sub: *const u16) -> u32;
    pub fn RegQueryInfoKeyW(key: usize, class: *mut u16, class_size: *mut u32, reserved: usize, keys: *mut u32, longest_key: *mut u32, longest_class: *mut u32, values: *mut u32, longest_name: *mut u32, longest_value: *mut u32, security: *mut u32, written: *mut u64) -> u32;
}

pub const INVALID_HANDLE_VALUE: usize = usize::MAX;

/// HRESULT_FROM_WIN32.
pub const fn hresult(e: u32) -> i32 {
    (0x8007_0000 | e) as i32
}

/// The calling thread's last error.
pub fn last_error() -> u32 {
    // SAFETY: a plain call.
    unsafe { GetLastError() }
}

/// Stores through an optional pointer of the caller's.
///
/// # Safety
/// `to` is null or writable.
pub unsafe fn give<T>(to: *mut T, value: T) {
    if !to.is_null() {
        // SAFETY: the caller's pointer.
        unsafe { to.write(value) };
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
