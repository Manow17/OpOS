//! The system's folders: GetSystemDirectory, GetWindowsDirectory and
//! GetSystemWindowsDirectory (which differs only for several users of one
//! computer at a time).

use crate::dllpath::{SYSTEM_DIR, WINDOWS_DIR};
use alloc::vec::Vec;

/// # Safety
/// `buf` is null or has `size` units.
unsafe fn give_w(dir: &str, buf: *mut u16, size: u32) -> u32 {
    let dir: Vec<u16> = dir.encode_utf16().collect();
    // SAFETY: the caller's contract.
    unsafe { crate::out::length(&dir, buf, size) }
}

/// # Safety
/// `buf` is null or has `size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSystemDirectoryA(buf: *mut u8, size: u32) -> u32 {
    // SAFETY: the caller's contract.
    unsafe { crate::out::length(SYSTEM_DIR.as_bytes(), buf, size) }
}

/// # Safety
/// `buf` is null or has `size` units.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSystemDirectoryW(buf: *mut u16, size: u32) -> u32 {
    // SAFETY: the caller's contract.
    unsafe { give_w(SYSTEM_DIR, buf, size) }
}

/// # Safety
/// `buf` is null or has `size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetWindowsDirectoryA(buf: *mut u8, size: u32) -> u32 {
    // SAFETY: the caller's contract.
    unsafe { crate::out::length(WINDOWS_DIR.as_bytes(), buf, size) }
}

/// # Safety
/// `buf` is null or has `size` units.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetWindowsDirectoryW(buf: *mut u16, size: u32) -> u32 {
    // SAFETY: the caller's contract.
    unsafe { give_w(WINDOWS_DIR, buf, size) }
}

/// # Safety
/// `buf` is null or has `size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSystemWindowsDirectoryA(buf: *mut u8, size: u32) -> u32 {
    // SAFETY: the caller's contract.
    unsafe { GetWindowsDirectoryA(buf, size) }
}

/// # Safety
/// `buf` is null or has `size` units.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSystemWindowsDirectoryW(buf: *mut u16, size: u32) -> u32 {
    // SAFETY: the caller's contract.
    unsafe { GetWindowsDirectoryW(buf, size) }
}
