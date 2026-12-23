//! The process heap for a system DLL's Rust code.

use core::alloc::{GlobalAlloc, Layout};
use core::arch::asm;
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

/// The process heap, as the `#[global_allocator]` of a DLL.
pub struct ProcessHeap;

// SAFETY: blocks come from the process heap, which is thread-safe and
// aligned to 16 bytes; a larger alignment is refused (a null pointer).
unsafe impl GlobalAlloc for ProcessHeap {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if l.align() > 16 {
            return core::ptr::null_mut();
        }
        // SAFETY: a plain heap call.
        unsafe { RtlAllocateHeap(process_heap(), 0, l.size()) }
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        if l.align() > 16 {
            return core::ptr::null_mut();
        }
        // SAFETY: a plain heap call.
        unsafe { RtlAllocateHeap(process_heap(), HEAP_ZERO_MEMORY, l.size()) }
    }
    unsafe fn realloc(&self, p: *mut u8, _l: Layout, size: usize) -> *mut u8 {
        // SAFETY: a block from `alloc`.
        unsafe { RtlReAllocateHeap(process_heap(), 0, p, size) }
    }
    unsafe fn dealloc(&self, p: *mut u8, _l: Layout) {
        // SAFETY: a block from `alloc`.
        unsafe { RtlFreeHeap(process_heap(), 0, p) };
    }
}
