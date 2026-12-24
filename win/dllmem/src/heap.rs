//! The process heap for a system DLL's Rust code.

use core::alloc::{GlobalAlloc, Layout};
use core::arch::asm;
use core::ptr;
use opos_winabi::{peb as P, teb as T};

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn RtlAllocateHeap(heap: usize, flags: u32, size: usize) -> *mut u8;
    fn RtlReAllocateHeap(heap: usize, flags: u32, p: *mut u8, size: usize) -> *mut u8;
    fn RtlFreeHeap(heap: usize, flags: u32, p: *mut u8) -> u8;
}

const HEAP_ZERO_MEMORY: u32 = 8;

fn process_heap() -> usize {
    let teb: *const u8;
    // SAFETY: GS points at the TEB in user mode; the PEB pointer and the
    // process heap are fields there.
    unsafe {
        asm!("mov {}, gs:[0x30]", out(reg) teb, options(nostack, readonly, preserves_flags));
        let peb = (teb.add(T::PEB) as *const *const u8).read();
        (peb.add(P::PROCESS_HEAP) as *const usize).read()
    }
}

/// The alignment every block of the process heap has.
const GIVEN: usize = 16;

/// A block for `l` from the process heap.
///
/// One that needs more alignment than the heap gives lies inside a block
/// `align` bytes longer: at least 16 of these are in front of it, and the
/// last eight hold where that block starts.
fn allocate(l: Layout, flags: u32) -> *mut u8 {
    if l.align() <= GIVEN {
        // SAFETY: a plain heap call.
        return unsafe { RtlAllocateHeap(process_heap(), flags, l.size()) };
    }
    let Some(size) = l.size().checked_add(l.align()) else { return ptr::null_mut() };
    // SAFETY: a plain heap call; the start is a multiple of 16, so the next
    // multiple of `align` above it is 16 to `align` bytes further on, and
    // `l.size()` bytes from there are still inside.
    unsafe {
        let start = RtlAllocateHeap(process_heap(), flags, size);
        if start.is_null() {
            return start;
        }
        let block = start.add(l.align() - start.addr() % l.align());
        block.cast::<*mut u8>().sub(1).write(start);
        block
    }
}

/// The process heap, as the `#[global_allocator]` of a DLL. Blocks may have
/// any alignment.
pub struct ProcessHeap;

// SAFETY: blocks come from the process heap, which is thread-safe, and are
// aligned as asked (see `allocate`).
unsafe impl GlobalAlloc for ProcessHeap {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        allocate(l, 0)
    }

    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        allocate(l, HEAP_ZERO_MEMORY)
    }

    unsafe fn realloc(&self, p: *mut u8, l: Layout, size: usize) -> *mut u8 {
        if l.align() <= GIVEN {
            // SAFETY: a block from `alloc`.
            return unsafe { RtlReAllocateHeap(process_heap(), 0, p, size) };
        }
        // The heap could move the block to a place aligned otherwise.
        // SAFETY: the caller's size does not overflow with this alignment;
        // both blocks hold what is copied, and the old one is `alloc`'s.
        unsafe {
            let new = allocate(Layout::from_size_align_unchecked(size, l.align()), 0);
            if !new.is_null() {
                ptr::copy_nonoverlapping(p, new, size.min(l.size()));
                self.dealloc(p, l);
            }
            new
        }
    }

    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        // SAFETY: a block from `alloc`, which wrote where an aligned one
        // starts.
        unsafe {
            let start = if l.align() <= GIVEN { p } else { p.cast::<*mut u8>().sub(1).read() };
            RtlFreeHeap(process_heap(), 0, start);
        }
    }
}
