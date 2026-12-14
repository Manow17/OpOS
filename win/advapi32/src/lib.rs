//! OpOS's advapi32.dll: the registry API ([`reg`]), on ntdll's `Nt*Key`
//! services.

#![no_std]

extern crate alloc;

use opos_dllmem as _;
use opos_dllrt as _;

mod nt;
pub mod reg;

/// The heap that advapi32's own Rust code allocates from (the process heap).
struct ProcessHeap;

// SAFETY: blocks come from the process heap, which is thread-safe; at most
// 16-byte alignment is requested by this crate.
unsafe impl core::alloc::GlobalAlloc for ProcessHeap {
    unsafe fn alloc(&self, l: core::alloc::Layout) -> *mut u8 {
        // SAFETY: plain heap calls.
        unsafe { nt::RtlAllocateHeap(nt::process_heap(), 0, l.size()) }
    }
    unsafe fn dealloc(&self, p: *mut u8, _l: core::alloc::Layout) {
        // SAFETY: a block from `alloc`.
        unsafe { nt::RtlFreeHeap(nt::process_heap(), 0, p) };
    }
}

#[global_allocator]
static ALLOC: ProcessHeap = ProcessHeap;

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, _reason: u32, _reserved: usize) -> i32 {
    1
}

/// `SystemFunction036`, better known as `RtlGenRandom`: fills the buffer
/// with random bytes from the kernel's ChaCha20 generator (the C runtime's
/// `rand_s` asks for it). Returns TRUE.
///
/// # Safety
/// `buffer` has `length` writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SystemFunction036(buffer: *mut u8, length: u32) -> u8 {
    if !buffer.is_null() {
        // SAFETY: the caller's buffer.
        opos_dllrt::gen_random(unsafe { core::slice::from_raw_parts_mut(buffer, length as usize) });
    }
    1
}
