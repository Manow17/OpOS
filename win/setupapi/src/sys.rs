//! What setupapi calls, its errors, tables of handles.

use alloc::vec::Vec;
use opos_shelltext::{Unit, zero_ended};

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn SetLastError(e: u32);
    fn GetLastError() -> u32;
    fn GetWindowsDirectoryW(to: *mut u16, size: u32) -> u32;
    fn CreateFileW(path: *const u16, access: u32, share: u32, security: usize, how: u32, flags: u32, template: usize) -> usize;
    fn GetFileSizeEx(file: usize, size: *mut i64) -> i32;
    fn ReadFile(file: usize, to: *mut u8, size: u32, read: *mut u32, overlapped: usize) -> i32;
    fn CloseHandle(handle: usize) -> i32;
    fn GetUserDefaultLangID() -> u16;
}

pub const INVALID_HANDLE_VALUE: usize = usize::MAX;

pub const ERROR_INVALID_HANDLE: u32 = 6;
pub const ERROR_INVALID_DATA: u32 = 13;
pub const ERROR_INVALID_PARAMETER: u32 = 87;
pub const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
pub const ERROR_NO_MORE_ITEMS: u32 = 259;
pub const ERROR_INVALID_USER_BUFFER: u32 = 1784;

/// Sets the last error, 0 too: Windows does so here when all went well.
pub fn set_error(e: u32) {
    // SAFETY: a plain call.
    unsafe { SetLastError(e) };
}

/// The value and no error, or `none` with the error as the last one.
pub fn or<T>(result: Result<T, u32>, none: T) -> T {
    let (value, error) = match result {
        Ok(value) => (value, 0),
        Err(e) => (none, e),
    };
    set_error(error);
    value
}

pub fn status(result: Result<(), u32>) -> i32 {
    or(result.map(|()| 1), 0)
}

/// Writes a value if somebody wants it.
///
/// # Safety
/// `to` is null or writable.
pub unsafe fn tell<T>(to: *mut T, value: T) {
    if !to.is_null() {
        // SAFETY: the caller's word.
        unsafe { to.write_unaligned(value) };
    }
}

/// Copies a text and a NUL to a buffer, and tells how much room that takes.
/// Without a buffer telling is enough.
///
/// # Safety
/// `to` is null or has `room` units; `needed` is null or writable.
pub unsafe fn give<T: Unit>(text: &[u16], to: *mut T, room: u32, needed: *mut u32) -> Result<(), u32> {
    let mut text = T::of(text);
    text.push(T::default());
    // SAFETY: the caller's word.
    unsafe {
        tell(needed, text.len() as u32);
        if to.is_null() {
            return Ok(());
        }
        if (room as usize) < text.len() {
            return Err(ERROR_INSUFFICIENT_BUFFER);
        }
        core::ptr::copy_nonoverlapping(text.as_ptr(), to, text.len());
    }
    Ok(())
}

/// The language of the user's texts.
pub fn language() -> u16 {
    // SAFETY: a plain call.
    unsafe { GetUserDefaultLangID() }
}

/// The Windows directory's path.
pub fn windows() -> Vec<u16> {
    let mut path = alloc::vec![0_u16; 260];
    // SAFETY: the buffer with its size.
    let n = unsafe { GetWindowsDirectoryW(path.as_mut_ptr(), path.len() as u32) } as usize;
    path.truncate(n);
    path
}

/// All of a file.
pub fn file(path: &[u16]) -> Result<Vec<u8>, u32> {
    const GENERIC_READ: u32 = 0x8000_0000;
    const SHARE_READ: u32 = 1;
    const OPEN_EXISTING: u32 = 3;
    let path = zero_ended(path);
    // SAFETY: a NUL-terminated path; the buffer with its size.
    unsafe {
        let file = CreateFileW(path.as_ptr(), GENERIC_READ, SHARE_READ, 0, OPEN_EXISTING, 0, 0);
        if file == INVALID_HANDLE_VALUE {
            return Err(GetLastError());
        }
        let bytes = read(file);
        CloseHandle(file);
        bytes
    }
}

/// # Safety
/// `file` is a file's handle.
unsafe fn read(file: usize) -> Result<Vec<u8>, u32> {
    let (mut size, mut n) = (0, 0);
    // SAFETY: the caller's word; the buffer with its size.
    unsafe {
        if GetFileSizeEx(file, &mut size) == 0 {
            return Err(GetLastError());
        }
        let mut bytes = alloc::vec![0_u8; u32::try_from(size).map_err(|_| ERROR_INVALID_DATA)? as usize];
        if ReadFile(file, bytes.as_mut_ptr(), bytes.len() as u32, &mut n, 0) == 0 {
            return Err(GetLastError());
        }
        bytes.truncate(n as usize);
        Ok(bytes)
    }
}

/// Things that programs hold by a handle.
pub struct Table<T> {
    /// The handle after the last one given.
    next: usize,
    items: Vec<(usize, T)>,
}

impl<T> Table<T> {
    /// The handles begin at `first`, so that those of one table are none of
    /// another's.
    pub const fn new(first: usize) -> Self {
        Self { next: first, items: Vec::new() }
    }

    pub fn add(&mut self, item: T) -> usize {
        let handle = self.next;
        self.next += 16;
        self.items.push((handle, item));
        handle
    }

    pub fn get(&self, handle: usize) -> Result<&T, u32> {
        self.items.iter().find(|i| i.0 == handle).map(|i| &i.1).ok_or(ERROR_INVALID_HANDLE)
    }

    pub fn remove(&mut self, handle: usize) -> Result<(), u32> {
        let i = self.items.iter().position(|i| i.0 == handle).ok_or(ERROR_INVALID_HANDLE)?;
        self.items.swap_remove(i);
        Ok(())
    }
}
