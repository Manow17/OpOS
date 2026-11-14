//! What advapi32 uses from ntdll and kernel32.

use core::arch::asm;
use opos_winabi::{peb as P, teb as T};

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn NtClose(handle: usize) -> i32;
    pub fn NtCreateKey(out: *mut usize, access: u32, attributes: *const ObjectAttributes, title_index: u32, class: *const UnicodeString, options: u32, disposition: *mut u32) -> i32;
    pub fn NtOpenKey(out: *mut usize, access: u32, attributes: *const ObjectAttributes) -> i32;
    pub fn NtDeleteKey(key: usize) -> i32;
    pub fn NtSetValueKey(key: usize, name: *const UnicodeString, title_index: u32, kind: u32, data: *const u8, size: u32) -> i32;
    pub fn NtQueryValueKey(key: usize, name: *const UnicodeString, class: u32, out: *mut u8, length: u32, result: *mut u32) -> i32;
    pub fn NtDeleteValueKey(key: usize, name: *const UnicodeString) -> i32;
    pub fn NtEnumerateKey(key: usize, index: u32, class: u32, out: *mut u8, length: u32, result: *mut u32) -> i32;
    pub fn NtEnumerateValueKey(key: usize, index: u32, class: u32, out: *mut u8, length: u32, result: *mut u32) -> i32;
    pub fn NtQueryKey(key: usize, class: u32, out: *mut u8, length: u32, result: *mut u32) -> i32;
    pub fn NtFlushKey(key: usize) -> i32;
    pub fn RtlAllocateHeap(heap: usize, flags: u32, size: usize) -> *mut u8;
    pub fn RtlFreeHeap(heap: usize, flags: u32, p: *mut u8) -> u8;
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn MultiByteToWideChar(cp: u32, flags: u32, src: *const u8, len: i32, dst: *mut u16, size: i32) -> i32;
    pub fn WideCharToMultiByte(cp: u32, flags: u32, src: *const u16, len: i32, dst: *mut u8, size: i32, default: *const u8, used: *mut i32) -> i32;
    pub fn ExpandEnvironmentStringsW(src: *const u16, dst: *mut u16, size: u32) -> u32;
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
#[derive(Clone, Copy)]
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
