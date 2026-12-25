//! What advapi32 uses from ntdll and kernel32.

use core::arch::asm;
use opos_winabi::teb as T;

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
    pub fn NtNotifyChangeKey(key: usize, event: usize, apc: usize, context: usize, block: usize, filter: u32, subtree: u8, buffer: usize, length: u32, asynchronous: u8) -> i32;
    pub fn NtCreateSection(out: *mut usize, access: u32, attributes: *const ObjectAttributes, size: *const i64, protect: u32, allocation: u32, file: usize) -> i32;
    pub fn NtMapViewOfSection(section: usize, process: usize, base: *mut usize, zero_bits: usize, commit: usize, offset: *const i64, size: *mut usize, inherit: u32, allocation: u32, protect: u32) -> i32;
    pub fn NtUnmapViewOfSection(process: usize, base: usize) -> i32;
    pub fn NtDuplicateObject(source_process: usize, source: usize, target_process: usize, target: *mut usize, access: u32, attributes: u32, options: u32) -> i32;
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn MultiByteToWideChar(cp: u32, flags: u32, src: *const u8, len: i32, dst: *mut u16, size: i32) -> i32;
    pub fn WideCharToMultiByte(cp: u32, flags: u32, src: *const u16, len: i32, dst: *mut u8, size: i32, default: *const u8, used: *mut i32) -> i32;
    pub fn SetLastError(error: u32);
    pub fn GetLastError() -> u32;
    pub fn LocalAlloc(flags: u32, bytes: usize) -> *mut u8;
    pub fn LocalFree(block: *mut u8) -> *mut u8;
    pub fn GetProcessId(process: usize) -> u32;
    pub fn GetThreadId(thread: usize) -> u32;
    pub fn GetCurrentThreadId() -> u32;
    pub fn TlsAlloc() -> u32;
    pub fn TlsGetValue(slot: u32) -> usize;
    pub fn TlsSetValue(slot: u32, value: usize) -> i32;
    pub fn GetHandleInformation(handle: usize, flags: *mut u32) -> i32;
    pub fn GetFileAttributesW(name: *const u16) -> u32;
    pub fn GetNamedPipeInfo(pipe: usize, flags: *mut u32, out_size: *mut u32, in_size: *mut u32, instances: *mut u32) -> i32;
    pub fn CreateProcessA(app: *const u8, line: *mut u8, process: *const u8, thread: *const u8, inherit: i32, flags: u32, environment: *const u8, directory: *const u8, startup: *const u8, information: *mut u8) -> i32;
    pub fn CreateProcessW(app: *const u16, line: *mut u16, process: *const u8, thread: *const u8, inherit: i32, flags: u32, environment: *const u8, directory: *const u16, startup: *const u8, information: *mut u8) -> i32;
    pub fn GetComputerNameW(out: *mut u16, size: *mut u32) -> i32;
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

/// This thread's TEB.
pub fn teb() -> *const u8 {
    let teb;
    // SAFETY: GS points at the TEB in user mode, which knows its address.
    unsafe { asm!("mov {}, gs:[{}]", out(reg) teb, const T::SELF, options(nostack, readonly, preserves_flags)) };
    teb
}
