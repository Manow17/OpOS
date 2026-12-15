//! What dnsapi uses from ntdll and kernel32.

use core::arch::asm;
use opos_winabi::{peb as P, teb as T};

pub const STATUS_TIMEOUT: i32 = 0x102;

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn NtCreateFile(out: *mut usize, access: u32, oa: *const ObjectAttributes, iosb: *mut [u64; 2], size: usize, attributes: u32, share: u32, disposition: u32, options: u32, ea: *const u8, ea_len: u32) -> i32;
    pub fn NtDeviceIoControlFile(h: usize, event: usize, apc: usize, ctx: usize, iosb: *mut [u64; 2], code: u32, inp: *const u8, in_len: u32, out: *mut u8, out_len: u32) -> i32;
    pub fn NtWaitForSingleObject(h: usize, alertable: u8, timeout: *const i64) -> i32;
    pub fn NtCancelIoFileEx(h: usize, request: *mut [u64; 2], iosb: *mut [u64; 2]) -> i32;
    pub fn NtCreateEvent(out: *mut usize, access: u32, oa: usize, kind: u32, initial: u8) -> i32;
    pub fn NtClose(h: usize) -> i32;
    pub fn RtlAllocateHeap(heap: usize, flags: u32, size: usize) -> *mut u8;
    pub fn RtlFreeHeap(heap: usize, flags: u32, p: *mut u8) -> u8;
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn GetTickCount64() -> u64;
    pub fn CreateFileW(name: *const u16, access: u32, share: u32, sa: usize, disposition: u32, flags: u32, template: usize) -> usize;
    pub fn ReadFile(h: usize, buf: *mut u8, len: u32, read: *mut u32, overlapped: usize) -> i32;
    pub fn CloseHandle(h: usize) -> i32;
    pub fn SwitchToThread() -> i32;
}

/// OBJECT_ATTRIBUTES.
#[repr(C)]
pub struct ObjectAttributes {
    pub length: u32,
    pub root: usize,
    pub name: *const UnicodeString,
    pub attributes: u32,
    pub security: usize,
    pub qos: usize,
}

#[repr(C)]
pub struct UnicodeString {
    pub length: u16,
    pub maximum: u16,
    pub buffer: *const u16,
}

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

/// The heap dnsapi's Rust code and its records come from.
pub struct ProcessHeap;

// SAFETY: blocks come from the process heap, which is thread-safe; at most
// 16-byte alignment is asked for by this crate.
unsafe impl core::alloc::GlobalAlloc for ProcessHeap {
    unsafe fn alloc(&self, l: core::alloc::Layout) -> *mut u8 {
        // SAFETY: plain heap calls.
        unsafe { RtlAllocateHeap(process_heap(), 0, l.size()) }
    }
    unsafe fn dealloc(&self, p: *mut u8, _l: core::alloc::Layout) {
        // SAFETY: a block from `alloc`.
        unsafe { RtlFreeHeap(process_heap(), 0, p) };
    }
}
