//! Kernel heap (`alloc` support).
//!
//! Requests up to 2 KiB come from eight power-of-two size classes carved out
//! of whole frames; larger requests get contiguous frames. Everything is
//! addressed through the direct map, so allocation never touches page tables.
//! Small-object pages are not returned to the frame allocator yet.

use super::{HHDM, PAGE_SIZE, phys_to_virt, pmm};
use crate::sync::SpinLock;
use core::alloc::{GlobalAlloc, Layout};
use core::ptr::null_mut;

const CLASS_SIZES: [usize; 8] = [16, 32, 64, 128, 256, 512, 1024, 2048];

struct FreeNode {
    next: *mut FreeNode,
}

struct Heap {
    free: [*mut FreeNode; 8],
    small_pages: usize,
    small_in_use: usize,
    large_bytes: usize,
}

// SAFETY: the free lists are only touched with the lock held.
unsafe impl Send for Heap {}

static HEAP: SpinLock<Heap> =
    SpinLock::new(Heap { free: [null_mut(); 8], small_pages: 0, small_in_use: 0, large_bytes: 0 });

fn class_of(layout: &Layout) -> Option<usize> {
    let size = layout.size().max(layout.align()).max(16);
    (size <= 2048).then(|| size.next_power_of_two().trailing_zeros() as usize - 4)
}

pub struct KernelAllocator;

#[global_allocator]
static ALLOCATOR: KernelAllocator = KernelAllocator;

unsafe impl GlobalAlloc for KernelAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        match class_of(&layout) {
            Some(c) => {
                let mut h = HEAP.lock();
                if h.free[c].is_null() {
                    let Some(frame) = pmm::alloc_frame() else { return null_mut() };
                    h.small_pages += 1;
                    let base = phys_to_virt(frame) as *mut u8;
                    let size = CLASS_SIZES[c];
                    let mut head: *mut FreeNode = null_mut();
                    for i in (0..PAGE_SIZE as usize / size).rev() {
                        // SAFETY: inside the frame we just took.
                        let node = unsafe { base.add(i * size) } as *mut FreeNode;
                        unsafe { node.write(FreeNode { next: head }) };
                        head = node;
                    }
                    h.free[c] = head;
                }
                let node = h.free[c];
                // SAFETY: `node` heads this class's free list.
                h.free[c] = unsafe { (*node).next };
                h.small_in_use += CLASS_SIZES[c];
                node as *mut u8
            }
            None => {
                let pages = layout.size().div_ceil(PAGE_SIZE as usize);
                let align = (layout.align() / PAGE_SIZE as usize).max(1);
                match pmm::alloc_contiguous(pages, align) {
                    Some(phys) => {
                        HEAP.lock().large_bytes += pages * PAGE_SIZE as usize;
                        phys_to_virt(phys) as *mut u8
                    }
                    None => null_mut(),
                }
            }
        }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        match class_of(&layout) {
            Some(c) => {
                let mut h = HEAP.lock();
                let node = ptr as *mut FreeNode;
                // SAFETY: `ptr` came from this class and is no longer used.
                unsafe { node.write(FreeNode { next: h.free[c] }) };
                h.free[c] = node;
                h.small_in_use -= CLASS_SIZES[c];
            }
            None => {
                let pages = layout.size().div_ceil(PAGE_SIZE as usize);
                pmm::free_contiguous(ptr as u64 - HHDM, pages);
                HEAP.lock().large_bytes -= pages * PAGE_SIZE as usize;
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Stats {
    /// Bytes of frames carved into small objects.
    pub small_reserved: usize,
    /// Bytes of small objects currently allocated.
    pub small_in_use: usize,
    /// Bytes in large allocations.
    pub large: usize,
}

pub fn stats() -> Stats {
    let h = HEAP.lock();
    Stats {
        small_reserved: h.small_pages * PAGE_SIZE as usize,
        small_in_use: h.small_in_use,
        large: h.large_bytes,
    }
}
