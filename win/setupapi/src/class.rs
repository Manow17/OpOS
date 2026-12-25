//! Classes of devices. OpOS has none registered, neither of devices nor of
//! interfaces.

use crate::set::Guid;
use crate::sys::{ERROR_INVALID_PARAMETER, INVALID_HANDLE_VALUE, or, status, tell};
use core::ffi::c_void;

const ERROR_INVALID_CLASS: u32 = 0xE000_0206;
const ERROR_NO_SUCH_INTERFACE_CLASS: u32 = 0xE000_021E;

/// No class has the name, and that is no mistake.
///
/// # Safety
/// `count` is null or writable.
unsafe fn no_classes(no_name: bool, count: *mut u32) -> i32 {
    if no_name || count.is_null() {
        return status(Err(ERROR_INVALID_PARAMETER));
    }
    // SAFETY: the caller's word.
    unsafe { tell(count, 0) };
    status(Ok(()))
}

/// # Safety
/// `count` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiClassGuidsFromNameA(name: *const u8, _to: *mut Guid, _room: u32, count: *mut u32) -> i32 {
    // SAFETY: the caller's word.
    unsafe { no_classes(name.is_null(), count) }
}

/// # Safety
/// `count` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiClassGuidsFromNameW(name: *const u16, _to: *mut Guid, _room: u32, count: *mut u32) -> i32 {
    // SAFETY: the caller's word.
    unsafe { no_classes(name.is_null(), count) }
}

/// All classes: none.
///
/// # Safety
/// `count` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiBuildClassInfoList(_flags: u32, _to: *mut Guid, _room: u32, count: *mut u32) -> i32 {
    // SAFETY: the caller's word.
    unsafe { no_classes(false, count) }
}

#[unsafe(no_mangle)]
pub extern "system" fn SetupDiClassNameFromGuidA(_class: *const Guid, _to: *mut u8, _room: u32, _needed: *mut u32) -> i32 {
    status(Err(ERROR_INVALID_CLASS))
}

#[unsafe(no_mangle)]
pub extern "system" fn SetupDiClassNameFromGuidW(_class: *const Guid, _to: *mut u16, _room: u32, _needed: *mut u32) -> i32 {
    status(Err(ERROR_INVALID_CLASS))
}

#[unsafe(no_mangle)]
pub extern "system" fn SetupDiGetClassDescriptionA(_class: *const Guid, _to: *mut u8, _room: u32, _needed: *mut u32) -> i32 {
    status(Err(ERROR_INVALID_CLASS))
}

#[unsafe(no_mangle)]
pub extern "system" fn SetupDiGetClassDescriptionW(_class: *const Guid, _to: *mut u16, _room: u32, _needed: *mut u32) -> i32 {
    status(Err(ERROR_INVALID_CLASS))
}

#[unsafe(no_mangle)]
pub extern "system" fn SetupDiOpenClassRegKey(_class: *const Guid, _access: u32) -> usize {
    or(Err(ERROR_INVALID_CLASS), INVALID_HANDLE_VALUE)
}

fn class_key(flags: u32) -> usize {
    /// DIOCR_INTERFACE.
    const INTERFACE: u32 = 2;
    or(Err(if flags & INTERFACE != 0 { ERROR_NO_SUCH_INTERFACE_CLASS } else { ERROR_INVALID_CLASS }), INVALID_HANDLE_VALUE)
}

#[unsafe(no_mangle)]
pub extern "system" fn SetupDiOpenClassRegKeyExA(
    _class: *const Guid,
    _access: u32,
    flags: u32,
    _machine: *const u8,
    _reserved: *mut c_void,
) -> usize {
    class_key(flags)
}

#[unsafe(no_mangle)]
pub extern "system" fn SetupDiOpenClassRegKeyExW(
    _class: *const Guid,
    _access: u32,
    flags: u32,
    _machine: *const u16,
    _reserved: *mut c_void,
) -> usize {
    class_key(flags)
}
