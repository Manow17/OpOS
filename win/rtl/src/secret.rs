//! Bytes that must not stay in memory once they are done with: keys, and what
//! they encrypt.

use alloc::vec::Vec;
use core::ops::{Deref, DerefMut};

/// Fills `count` things with zero bytes, by stores that stay although nobody
/// reads them again.
///
/// # Safety
/// The memory is writable, and nothing uses it as a `T` again.
pub unsafe fn wipe<T>(at: *mut T, count: usize) {
    for i in 0..count * size_of::<T>() {
        // SAFETY: the caller's word.
        unsafe { at.cast::<u8>().add(i).write_volatile(0) };
    }
}

/// Secret bytes. Their number stays, so that no copy is left behind by
/// growing.
#[derive(Clone)]
pub struct Secret(Vec<u8>);

impl Secret {
    /// Drops all but the first `len` bytes, which are wiped with the rest.
    pub fn truncate(&mut self, len: usize) {
        self.0.truncate(len);
    }
}

impl From<Vec<u8>> for Secret {
    fn from(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }
}

impl Deref for Secret {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        &self.0
    }
}

impl DerefMut for Secret {
    fn deref_mut(&mut self) -> &mut [u8] {
        &mut self.0
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        // SAFETY: all of the vector's own memory, whose bytes are freed next.
        unsafe { wipe(self.0.as_mut_ptr(), self.0.capacity()) };
    }
}
