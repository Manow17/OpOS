//! Structures with pointers into one block, as crypt32 gives them out: the
//! structure first, what it points to behind it.
//!
//! [`Out`] is run twice: without room it only measures, then it writes.

use crate::sys::*;
use alloc::vec::Vec;

/// CRYPT_DATA_BLOB and its many names.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Blob {
    pub len: u32,
    pub data: *const u8,
}

impl Blob {
    /// # Safety
    /// It is a program's or our own, and its bytes are there.
    pub unsafe fn bytes<'a>(self) -> &'a [u8] {
        // SAFETY: the caller's word.
        unsafe { bytes(self.data, self.len) }
    }
}

/// CRYPT_BIT_BLOB.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Bits {
    pub len: u32,
    pub data: *const u8,
    pub unused: u32,
}

/// Where a structure goes.
pub struct Out {
    base: *mut u8,
    room: usize,
    used: usize,
}

impl Out {
    /// Into `room` bytes at `base`, which may be null for none.
    ///
    /// # Safety
    /// They are writable.
    pub unsafe fn new(base: *mut u8, room: usize) -> Out {
        Out { base, room: if base.is_null() { 0 } else { room }, used: 0 }
    }

    /// How much it takes, room or not.
    pub fn used(&self) -> usize {
        self.used
    }

    /// Takes place for `count` things; it may lie beyond the room.
    pub fn place<T>(&mut self, count: usize) -> *mut T {
        self.used = self.used.next_multiple_of(align_of::<T>());
        let p = self.base.wrapping_add(self.used).cast();
        self.used += count * size_of::<T>();
        p
    }

    /// Writes to a place, if it is within the room.
    pub fn put<T>(&mut self, p: *mut T, value: T) {
        let end = p as usize - self.base as usize + size_of::<T>();
        if end <= self.room {
            // SAFETY: within the caller's room; it may not be aligned.
            unsafe { p.write_unaligned(value) };
        }
    }

    /// A copy of the slice.
    pub fn slice<T: Copy>(&mut self, s: &[T]) -> *mut T {
        let p = self.place::<T>(s.len());
        for (i, &v) in s.iter().enumerate() {
            self.put(p.wrapping_add(i), v);
        }
        p
    }

    /// A copy of the bytes, with two zeros behind it for those who take
    /// text in it for a string.
    pub fn blob(&mut self, s: &[u8]) -> Blob {
        let data = self.place::<u16>(0) as *mut u8;
        self.slice(s);
        self.slice(&[0u8, 0]);
        self.used = self.used.next_multiple_of(8);
        Blob { len: s.len() as u32, data }
    }

    /// The bytes of a number, turned round: the lowest first.
    pub fn number(&mut self, s: &[u8]) -> Blob {
        self.blob(&s.iter().rev().copied().collect::<Vec<u8>>())
    }

    pub fn bits(&mut self, (s, unused): (&[u8], u8)) -> Bits {
        let b = self.blob(s);
        Bits { len: b.len, data: b.data, unused: u32::from(unused) }
    }

    /// Text with its zero.
    pub fn text(&mut self, s: &[u8]) -> *const u8 {
        let p = self.slice(s);
        self.slice(&[0u8]);
        p
    }

    /// The same in UTF-16.
    pub fn wide(&mut self, s: &[u16]) -> *const u16 {
        let p = self.slice(s);
        self.slice(&[0u16]);
        p
    }
}

/// `make`'s structure in memory of our own.
pub fn owned(make: impl Fn(&mut Out) -> Result<(), u32>) -> Result<Vec<u64>, u32> {
    // SAFETY: no room, then a vector's.
    unsafe {
        let mut measure = Out::new(core::ptr::null_mut(), 0);
        make(&mut measure)?;
        let mut block = alloc::vec![0u64; measure.used().div_ceil(8)];
        make(&mut Out::new(block.as_mut_ptr().cast(), block.len() * 8))?;
        Ok(block)
    }
}

/// Answers `data` the way crypt32's functions do: `size` is the room at
/// `out` and becomes what is needed; a null `out` only asks for that.
///
/// # Safety
/// `size` is the caller's, and `out` is null or has that much room.
pub unsafe fn answer(data: &[u8], out: *mut u8, size: *mut u32) -> Result<(), u32> {
    if size.is_null() {
        return Err(E_INVALIDARG);
    }
    // SAFETY: the caller's word.
    unsafe {
        let room = size.read_unaligned();
        size.write_unaligned(data.len() as u32);
        if out.is_null() {
            return Ok(());
        }
        if (room as usize) < data.len() {
            return Err(ERROR_MORE_DATA);
        }
        out.copy_from_nonoverlapping(data.as_ptr(), data.len());
    }
    Ok(())
}
