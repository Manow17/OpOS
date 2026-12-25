//! What uxtheme calls (kernel32, user32, gdi32), the errors, the lock.

use core::cell::UnsafeCell;
use core::ops::{Deref, DerefMut};

/// RECT.
pub type Rect = [i32; 4];

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn SetLastError(e: u32);
    pub fn GetCurrentThreadId() -> u32;
    fn AcquireSRWLockExclusive(lock: *mut usize);
    fn ReleaseSRWLockExclusive(lock: *mut usize);
}

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn IsWindow(window: usize) -> i32;
    pub fn GetParent(window: usize) -> usize;
    pub fn GetWindowRect(window: usize, rect: *mut Rect) -> i32;
    pub fn GetClientRect(window: usize, rect: *mut Rect) -> i32;
    pub fn MapWindowPoints(from: usize, to: usize, points: *mut [i32; 2], n: u32) -> i32;
    pub fn SendMessageW(window: usize, message: u32, w: usize, l: isize) -> isize;
    pub fn FillRect(dc: usize, rect: *const Rect, brush: usize) -> i32;
    pub fn GetSysColor(index: i32) -> u32;
    pub fn GetSysColorBrush(index: i32) -> usize;
    pub fn GetSystemMetrics(index: i32) -> i32;
    pub fn SystemParametersInfoW(action: u32, param: u32, data: *mut u8, change: u32) -> i32;
}

#[link(name = "gdi32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn CreateCompatibleDC(dc: usize) -> usize;
    pub fn CreateCompatibleBitmap(dc: usize, width: i32, height: i32) -> usize;
    pub fn CreateDIBSection(dc: usize, info: *const u8, usage: u32, bits: *mut *mut u32, section: usize, offset: u32) -> usize;
    pub fn SelectObject(dc: usize, object: usize) -> usize;
    pub fn DeleteDC(dc: usize) -> i32;
    pub fn DeleteObject(object: usize) -> i32;
    pub fn GdiFlush() -> i32;
    pub fn SaveDC(dc: usize) -> i32;
    pub fn RestoreDC(dc: usize, level: i32) -> i32;
    pub fn SetWindowOrgEx(dc: usize, x: i32, y: i32, old: *mut [i32; 2]) -> i32;
    pub fn OffsetViewportOrgEx(dc: usize, x: i32, y: i32, old: *mut [i32; 2]) -> i32;
    pub fn IntersectClipRect(dc: usize, left: i32, top: i32, right: i32, bottom: i32) -> i32;
    pub fn ExcludeClipRect(dc: usize, left: i32, top: i32, right: i32, bottom: i32) -> i32;
    pub fn BitBlt(to: usize, x: i32, y: i32, width: i32, height: i32, from: usize, from_x: i32, from_y: i32, rop: u32) -> i32;
    pub fn PatBlt(dc: usize, x: i32, y: i32, width: i32, height: i32, rop: u32) -> i32;
}

pub const S_OK: i32 = 0;
pub const S_FALSE: i32 = 1;
pub const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
pub const E_POINTER: u32 = 0x8000_4003;
pub const E_FAIL: i32 = 0x8000_4005_u32 as i32;
/// HRESULTs of ERROR_INVALID_HANDLE, ERROR_INVALID_PARAMETER and
/// ERROR_NOT_FOUND.
pub const E_HANDLE: i32 = 0x8007_0006_u32 as i32;
pub const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;
pub const E_NOT_FOUND: i32 = 0x8007_0490_u32 as i32;

/// Whether `window` is one.
pub fn is_window(window: usize) -> bool {
    // SAFETY: a plain call.
    window != 0 && unsafe { IsWindow(window) } != 0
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
