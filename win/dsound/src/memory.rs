//! A buffer's bytes and the parts of them that programs hold with Lock.

use crate::E_INVALIDARG;
use crate::mix::Memory;
use crate::sys::Lock;
use alloc::alloc::{Layout, alloc_zeroed, dealloc};
use alloc::sync::Arc;
use alloc::vec::Vec;

/// A buffer's bytes. Duplicates share them, and the program writes them
/// while they are mixed.
pub struct Block {
    start: *mut u8,
    bytes: usize,
    held: Lock<Vec<Part>>,
}

/// A part of a block that Lock gave and Unlock has not taken back.
struct Part {
    /// The sound that locked it: only that one can unlock it.
    owner: u32,
    from: u32,
    to: u32,
}

// SAFETY: plain memory that is only ever copied from and to; the list has
// its lock.
unsafe impl Send for Block {}
// SAFETY: as above.
unsafe impl Sync for Block {}

impl Block {
    /// `bytes` (not 0) bytes of `value`.
    pub fn new(bytes: u32, value: u8) -> Option<Arc<Block>> {
        let layout = Layout::from_size_align(bytes as usize, 16).ok().filter(|l| l.size() != 0)?;
        // SAFETY: the size is not 0.
        let start = unsafe { alloc_zeroed(layout) };
        if start.is_null() {
            return None;
        }
        if value != 0 {
            // SAFETY: the block is that long.
            unsafe { start.write_bytes(value, layout.size()) };
        }
        Some(Arc::new(Block { start, bytes: layout.size(), held: Lock::new(Vec::new()) }))
    }

    pub fn bytes(&self) -> u32 {
        self.bytes as u32
    }

    /// Locks `bytes` bytes from `at` on: the two parts, the second empty
    /// unless the first reaches the end. Refused where another part is held.
    pub fn lock(&self, owner: u32, at: u32, bytes: u32) -> Result<[(*mut u8, u32); 2], i32> {
        let size = self.bytes();
        if bytes == 0 || bytes > size || at >= size {
            return Err(E_INVALIDARG);
        }
        let first = bytes.min(size - at);
        let parts = [(at, first), (0, bytes - first)];
        let mut held = self.held.hold();
        let wanted = |p: &Part| parts.iter().any(|&(from, n)| p.from < from + n && from < p.to);
        if held.iter().any(wanted) {
            return Err(E_INVALIDARG);
        }
        held.extend(parts.iter().filter(|p| p.1 > 0).map(|&(from, n)| Part { owner, from, to: from + n }));
        // SAFETY: `at` lies in the block.
        Ok([(unsafe { self.start.add(at as usize) }, first), (if bytes > first { self.start } else { core::ptr::null_mut() }, bytes - first)])
    }

    /// Gives back the part that begins at `p`; how much of it was written
    /// does not matter, as it was written in place.
    pub fn unlock(&self, owner: u32, p: *mut u8) -> Result<(), i32> {
        let from = (p as usize).wrapping_sub(self.start as usize);
        let mut held = self.held.hold();
        let part = held.iter().position(|h| h.owner == owner && h.from as usize == from).ok_or(E_INVALIDARG)?;
        held.swap_remove(part);
        Ok(())
    }

    /// Gives back all that `owner` holds.
    pub fn abandon(&self, owner: u32) {
        self.held.hold().retain(|p| p.owner != owner);
    }
}

impl Drop for Block {
    fn drop(&mut self) {
        // SAFETY: allocated in `new` with this layout.
        unsafe { dealloc(self.start, Layout::from_size_align_unchecked(self.bytes, 16)) };
    }
}

impl Memory for Block {
    fn read(&self, at: usize, out: &mut [u8]) {
        assert!(at <= self.bytes && out.len() <= self.bytes - at);
        // SAFETY: checked above. The program may be writing the same bytes:
        // then this copy is part old and part new, as on every sound card.
        unsafe { core::ptr::copy_nonoverlapping(self.start.add(at), out.as_mut_ptr(), out.len()) };
    }
}
