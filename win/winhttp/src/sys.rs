//! What winhttp calls in kernel32, and answers to the caller.

use alloc::vec::Vec;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn SetLastError(e: u32);
    fn GetSystemTimeAsFileTime(time: *mut u64);
    fn GlobalAlloc(flags: u32, size: usize) -> usize;
}

/// FALSE (or no handle) with this last error.
pub fn fail(e: u32) -> i32 {
    // SAFETY: a plain call.
    unsafe { SetLastError(e) };
    0
}

/// The answer of a function that went well: the last error is 0 then,
/// whatever it was before (measured).
pub fn done<T>(value: T) -> T {
    // SAFETY: a plain call.
    unsafe { SetLastError(0) };
    value
}

/// TRUE, or FALSE with the error.
pub fn answer(r: Result<(), u32>) -> i32 {
    r.map_or_else(fail, |()| done(1))
}

/// The time as a FILETIME.
pub fn now() -> u64 {
    let mut t = 0;
    // SAFETY: a place for a FILETIME.
    unsafe { GetSystemTimeAsFileTime(&mut t) };
    t
}

/// A string for the program to free with GlobalFree; null for none.
pub fn given(text: Option<&[u16]>) -> *const u16 {
    let Some(text) = text else { return core::ptr::null() };
    // SAFETY: the memory has room for the text and its NUL.
    unsafe {
        let to = GlobalAlloc(0, (text.len() + 1) * 2) as *mut u16;
        if !to.is_null() {
            to.copy_from_nonoverlapping(text.as_ptr(), text.len());
            to.add(text.len()).write(0);
        }
        to
    }
}

/// A program's buffer and its size in bytes, for answers of any length.
pub struct Room {
    pub to: *mut u8,
    pub size: *mut u32,
}

impl Room {
    /// Copies `data`; ERROR_INSUFFICIENT_BUFFER with the size it needs when
    /// it does not fit. `text` counts no NUL in the size once it fits.
    ///
    /// # Safety
    /// `size` is null or points to the size of `to`, which is null or that
    /// large.
    pub unsafe fn fill(&self, data: &[u8], text: bool) -> Result<(), u32> {
        use opos_webclient::errors::{INSUFFICIENT_BUFFER, INVALID_PARAMETER};
        if self.size.is_null() {
            return Err(INVALID_PARAMETER);
        }
        // SAFETY: the caller's word.
        unsafe {
            let room = self.size.read() as usize;
            self.size.write(data.len() as u32);
            if self.to.is_null() || room < data.len() {
                return Err(INSUFFICIENT_BUFFER);
            }
            self.to.copy_from_nonoverlapping(data.as_ptr(), data.len());
            if text {
                self.size.write(data.len() as u32 - 2);
            }
        }
        Ok(())
    }

    /// [`Room::fill`] with a string and its NUL.
    ///
    /// # Safety
    /// As for `fill`.
    pub unsafe fn text(&self, text: &str) -> Result<(), u32> {
        let bytes: Vec<u8> = text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
        // SAFETY: the caller's word.
        unsafe { self.fill(&bytes, true) }
    }
}
