//! COM's task memory: what one side allocates and the other frees. It is
//! the process heap, so no DLL needs ole32 for it.

use core::arch::asm;
use core::ffi::c_void;
use opos_winabi::{peb as P, teb as T};

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn RtlAllocateHeap(heap: usize, flags: u32, size: usize) -> *mut c_void;
    fn RtlFreeHeap(heap: usize, flags: u32, p: *mut c_void) -> u8;
}

/// The process heap, where all of it is.
pub fn process_heap() -> usize {
    let teb: *const u8;
    // SAFETY: GS points at the TEB in user mode; the PEB pointer and the
    // process heap are fields there.
    unsafe {
        asm!("mov {}, gs:[0x30]", out(reg) teb, options(nostack, readonly, preserves_flags));
        let peb = (teb.add(T::PEB) as *const *const u8).read();
        (peb.add(P::PROCESS_HEAP) as *const usize).read()
    }
}

/// `bytes` bytes, aligned to 16, as CoTaskMemAlloc gives them (null when
/// there is no memory).
pub fn alloc(bytes: usize) -> *mut c_void {
    // SAFETY: a plain heap call.
    unsafe { RtlAllocateHeap(process_heap(), 0, bytes) }
}

/// Frees memory of [`alloc`] or CoTaskMemAlloc; null is allowed.
///
/// # Safety
/// `p` is null or such a block, and nothing uses it any more.
pub unsafe fn free(p: *mut c_void) {
    if !p.is_null() {
        // SAFETY: the caller's word.
        unsafe { RtlFreeHeap(process_heap(), 0, p) };
    }
}
