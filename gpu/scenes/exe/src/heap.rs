//! The process heap, for blocks of any alignment. `opos_dllmem`'s refuses
//! more than 16 bytes, and the rasterizer's lanes need 32: this goes once
//! that one gives them.

use core::alloc::{GlobalAlloc, Layout};
use opos_dllmem::ProcessHeap;

/// What the heap itself gives.
const GIVEN: usize = 16;

pub struct Heap;

/// The block around an aligned one, with room for the place it starts.
fn around(l: Layout) -> Option<Layout> {
    Layout::from_size_align(l.size().checked_add(l.align())?, GIVEN).ok()
}

// SAFETY: small alignments are the process heap's own. For a larger one the
// block has `align` bytes more, of which 16 or more end up in front, and the
// last eight of these hold where it starts.
unsafe impl GlobalAlloc for Heap {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if l.align() <= GIVEN {
            // SAFETY: the caller's layout.
            return unsafe { ProcessHeap.alloc(l) };
        }
        let Some(all) = around(l) else { return core::ptr::null_mut() };
        // SAFETY: see above.
        unsafe {
            let start = ProcessHeap.alloc(all);
            if start.is_null() {
                return start;
            }
            let block = start.add(l.align() - start as usize % l.align());
            block.cast::<*mut u8>().sub(1).write(start);
            block
        }
    }

    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        if l.align() <= GIVEN {
            // SAFETY: a block from `alloc`.
            return unsafe { ProcessHeap.dealloc(p, l) };
        }
        // SAFETY: a block from `alloc`, which wrote where it starts.
        unsafe { ProcessHeap.dealloc(p.cast::<*mut u8>().sub(1).read(), l) }
    }
}
