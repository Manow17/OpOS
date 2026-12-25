//! OpOS's powrprof.dll: what the machine runs on, and its power schemes.
//!
//! OpOS reads neither batteries nor thermometers, has no power schemes and
//! never sleeps by itself. It says what it knows (`info.rs`): the clock of
//! the processors, that there is no battery it could tell of, that the
//! machine can be turned off. What would change something refuses.
//!
//! Measured on Windows 11 (`win/tests/c/powerinfo.c`).

#![no_std]

extern crate alloc;

mod info;

use opos_dllmem as _;
use opos_dllrt as _;

#[global_allocator]
static ALLOC: opos_dllmem::ProcessHeap = opos_dllmem::ProcessHeap;

opos_dllmem::no_unwinding!();

const ERROR_FILE_NOT_FOUND: u32 = 2;
const ERROR_NOT_SUPPORTED: u32 = 50;
const ERROR_INVALID_PARAMETER: u32 = 87;
const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;
/// HRESULT of ERROR_NOT_SUPPORTED.
const E_NOT_SUPPORTED: i32 = 0x8007_0032_u32 as i32;

/// PlatformRoleDesktop.
const DESKTOP: i32 = 1;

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

#[unsafe(no_mangle)]
pub extern "system" fn PowerDeterminePlatformRole() -> i32 {
    DESKTOP
}

#[unsafe(no_mangle)]
pub extern "system" fn PowerDeterminePlatformRoleEx(_version: u32) -> i32 {
    DESKTOP
}

/// OpOS cannot sleep, and says so instead of going on as if it had.
#[unsafe(no_mangle)]
pub extern "system" fn SetSuspendState(_hibernate: u8, _force: u8, _no_wake: u8) -> u8 {
    // SAFETY: a plain call.
    unsafe { SetLastError(ERROR_NOT_SUPPORTED) };
    0
}

/// There is no active scheme.
///
/// # Safety
/// `scheme` is null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PowerGetActiveScheme(_root: usize, scheme: *mut Any) -> u32 {
    if scheme.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    // SAFETY: the caller's place.
    unsafe { scheme.write(core::ptr::null()) };
    ERROR_FILE_NOT_FOUND
}

/// No scheme has a value.
fn no_value(scheme: Any) -> u32 {
    if scheme.is_null() { ERROR_INVALID_PARAMETER } else { ERROR_FILE_NOT_FOUND }
}

#[unsafe(no_mangle)]
pub extern "system" fn PowerReadACValue(_root: usize, scheme: Any, _group: Any, _setting: Any, _kind: Any, _to: Any, _size: Any) -> u32 {
    no_value(scheme)
}

#[unsafe(no_mangle)]
pub extern "system" fn PowerReadDCValue(_root: usize, scheme: Any, _group: Any, _setting: Any, _kind: Any, _to: Any, _size: Any) -> u32 {
    no_value(scheme)
}

/// Nothing tells of power, so nobody can wait for it here.
#[unsafe(no_mangle)]
pub extern "system" fn PowerSettingRegisterNotification(setting: Any, _flags: u32, recipient: usize, _handle: Any) -> u32 {
    if setting.is_null() || recipient == 0 { ERROR_INVALID_PARAMETER } else { ERROR_NOT_SUPPORTED }
}

opos_shelltext::refused! {
    ERROR_NOT_SUPPORTED => u32;
    PowerRegisterSuspendResumeNotification(u32, usize, Any);
}

// Nobody has got a handle.
opos_shelltext::refused! {
    ERROR_INVALID_PARAMETER => u32;
    PowerSettingUnregisterNotification(usize);
    PowerUnregisterSuspendResumeNotification(usize);
}

/// There are no power modes to tell of.
#[unsafe(no_mangle)]
pub extern "system" fn PowerRegisterForEffectivePowerModeNotifications(_version: u32, callback: usize, _context: usize, _handle: Any) -> i32 {
    if callback == 0 { E_INVALIDARG } else { E_NOT_SUPPORTED }
}

opos_shelltext::refused! {
    E_INVALIDARG => i32;
    PowerUnregisterFromEffectivePowerModeNotifications(usize);
}
