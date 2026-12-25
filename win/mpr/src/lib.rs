//! OpOS's mpr.dll: folders of other computers as drives of this one. OpOS
//! has no such network: every drive is the computer's own, there is nothing
//! to list, and connecting fails because there is no network.
//!
//! Each function returns its error and leaves it as the last one.
//!
//! Measured on Windows 11 (`win/tests/c/netdrives.c`): a drive's name is a
//! letter and a colon and nothing after them; whether there is such a drive
//! does not matter.

#![no_std]

extern crate alloc;

use opos_dllmem as _;
use opos_dllrt as _;
use opos_shelltext::Unit;

#[global_allocator]
static ALLOC: opos_dllmem::ProcessHeap = opos_dllmem::ProcessHeap;

opos_dllmem::no_unwinding!();

const ERROR_INVALID_HANDLE: u32 = 6;
const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_INVALID_LEVEL: u32 = 124;
const ERROR_INVALID_ADDRESS: u32 = 487;
const ERROR_BAD_DEVICE: u32 = 1200;
const ERROR_NO_NETWORK: u32 = 1222;
const ERROR_NOT_CONNECTED: u32 = 2250;

/// An argument that is only passed: a pointer to anything.
type Any = *const core::ffi::c_void;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn SetLastError(e: u32);
}

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, _reason: u32, _reserved: usize) -> i32 {
    1
}

/// The error, which is the last one too.
fn told(e: u32) -> u32 {
    // SAFETY: a plain call.
    unsafe { SetLastError(e) };
    e
}

/// Whether a text begins with a drive.
fn begins_with_drive(text: &[u16]) -> bool {
    matches!(text, [letter, colon, ..] if u8::try_from(*letter).is_ok_and(|l| l.is_ascii_alphabetic()) && *colon == u16::from(b':'))
}

opos_shelltext::both! {
    WNetGetConnectionA WNetGetConnectionW = connection(device: *const C, name: *mut C, size: *mut u32) -> u32;
    WNetGetUniversalNameA WNetGetUniversalNameW = universal(path: *const C, level: u32, out: *mut C, size: *mut u32) -> u32;
    WNetOpenEnumA WNetOpenEnumW = open_list(scope: u32, kind: u32, usage: u32, above: Any, handle: *mut usize) -> u32;
}

/// No drive is a folder elsewhere.
///
/// # Safety
/// `device` is null or a string with a NUL.
unsafe fn connection<C: Unit>(device: *const C, _name: *mut C, _size: *mut u32) -> u32 {
    if device.is_null() {
        return told(ERROR_INVALID_ADDRESS);
    }
    // SAFETY: the caller's string.
    let device = unsafe { C::read(device) };
    told(if device.len() == 2 && begins_with_drive(&device) { ERROR_NOT_CONNECTED } else { ERROR_BAD_DEVICE })
}

/// A file on a drive of this computer has no name in the network.
///
/// # Safety
/// `path` is null or a string with a NUL.
unsafe fn universal<C: Unit>(path: *const C, level: u32, _out: *mut C, _size: *mut u32) -> u32 {
    /// REMOTE_NAME_INFO_LEVEL, after UNIVERSAL_NAME_INFO_LEVEL.
    const REMOTE_NAME: u32 = 2;
    if path.is_null() {
        return told(ERROR_INVALID_ADDRESS);
    }
    // SAFETY: the caller's string.
    let path = unsafe { C::read(path) };
    told(match level {
        1..=REMOTE_NAME if begins_with_drive(&path) => ERROR_NOT_CONNECTED,
        1..=REMOTE_NAME => ERROR_BAD_DEVICE,
        _ => ERROR_INVALID_LEVEL,
    })
}

/// There is no network whose resources could be listed, whatever the unit of
/// the names in `above`.
///
/// # Safety
/// `handle` is null or takes a handle.
unsafe fn open_list<C: Unit>(scope: u32, kind: u32, _usage: u32, _above: Any, handle: *mut usize) -> u32 {
    /// RESOURCE_CONNECTED is the first.
    const RESOURCE_CONTEXT: u32 = 5;
    const RESOURCETYPE_DISK_AND_PRINT: u32 = 3;
    if handle.is_null() {
        return told(ERROR_INVALID_ADDRESS);
    }
    if !(1..=RESOURCE_CONTEXT).contains(&scope) || kind > RESOURCETYPE_DISK_AND_PRINT && kind != u32::MAX {
        return told(ERROR_INVALID_PARAMETER);
    }
    // SAFETY: the caller's place.
    unsafe { handle.write(0) };
    told(ERROR_NO_NETWORK)
}

// Nobody has got a list.
opos_shelltext::refused! {
    told(ERROR_INVALID_HANDLE) => u32;
    WNetCloseEnum(usize);
    WNetEnumResourceA(usize, Any, Any, Any);
    WNetEnumResourceW(usize, Any, Any, Any);
}

/// No network, or no question.
fn no_network(resource: Any) -> u32 {
    told(if resource.is_null() { ERROR_INVALID_ADDRESS } else { ERROR_NO_NETWORK })
}

#[unsafe(no_mangle)]
pub extern "system" fn WNetAddConnection2A(resource: Any, _password: *const u8, _user: *const u8, _flags: u32) -> u32 {
    no_network(resource)
}

#[unsafe(no_mangle)]
pub extern "system" fn WNetAddConnection2W(resource: Any, _password: *const u16, _user: *const u16, _flags: u32) -> u32 {
    no_network(resource)
}

#[unsafe(no_mangle)]
pub extern "system" fn WNetGetResourceParentW(resource: Any, _to: Any, _size: Any) -> u32 {
    no_network(resource)
}

#[unsafe(no_mangle)]
pub extern "system" fn WNetGetResourceInformationW(resource: Any, _to: Any, _size: Any, _rest: Any) -> u32 {
    no_network(resource)
}

/// Nothing is connected that could be cut off.
#[unsafe(no_mangle)]
pub extern "system" fn WNetCancelConnection2W(name: *const u16, _flags: u32, _force: i32) -> u32 {
    told(if name.is_null() { ERROR_INVALID_ADDRESS } else { ERROR_NOT_CONNECTED })
}
