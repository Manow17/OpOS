//! What shlwapi calls of kernel32, and the errors both sides know.

use core::ffi::c_void;
use opos_winabi::find::FindDataW;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn CompareStringW(lcid: u32, flags: u32, a: *const u16, a_len: i32, b: *const u16, b_len: i32) -> i32;
    pub fn GetLocaleInfoW(lcid: u32, which: u32, to: *mut u16, units: i32) -> i32;
    pub fn LocalAlloc(flags: u32, bytes: usize) -> *mut c_void;
    pub fn GetFileAttributesW(path: *const u16) -> u32;
    pub fn GetFullPathNameW(path: *const u16, units: u32, to: *mut u16, name: *mut *mut u16) -> u32;
    pub fn SearchPathW(folders: *const u16, name: *const u16, extension: *const u16, units: u32, to: *mut u16, part: *mut *mut u16) -> u32;
    pub fn FindFirstFileW(pattern: *const u16, data: *mut FindDataW) -> usize;
    pub fn FindNextFileW(find: usize, data: *mut FindDataW) -> i32;
    pub fn FindClose(find: usize) -> i32;
    pub fn GetSystemDirectoryW(to: *mut u16, units: u32) -> u32;
    pub fn GetWindowsDirectoryW(to: *mut u16, units: u32) -> u32;
    pub fn GetEnvironmentVariableW(name: *const u16, to: *mut u16, units: u32) -> u32;
}

pub const INVALID_HANDLE_VALUE: usize = usize::MAX;
pub const INVALID_FILE_ATTRIBUTES: u32 = u32::MAX;
pub const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;

/// HRESULT_FROM_WIN32.
pub const fn hresult(e: u32) -> i32 {
    (0x8007_0000 | e) as i32
}
