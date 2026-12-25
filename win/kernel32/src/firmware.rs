//! The machine's firmware. OpOS starts by UEFI only, and gives programs none
//! of the firmware's tables or variables.

use crate::error::{ERROR_INVALID_PARAMETER, refuse};

/// What Windows says about a provider or a table that is not there.
const ERROR_INVALID_FUNCTION: u32 = 1;
/// What Windows says to a program without SeSystemEnvironmentPrivilege.
const ERROR_PRIVILEGE_NOT_HELD: u32 = 1314;

/// # Safety
/// `kind` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFirmwareType(kind: *mut u32) -> i32 {
    const FIRMWARE_TYPE_UEFI: u32 = 2;
    if kind.is_null() {
        return refuse(ERROR_INVALID_PARAMETER);
    }
    // SAFETY: the caller's contract.
    unsafe { kind.write(FIRMWARE_TYPE_UEFI) };
    1
}

/// Returns the table's size.
#[unsafe(no_mangle)]
pub extern "system" fn GetSystemFirmwareTable(_provider: u32, _table: u32, _buffer: *mut u8, _size: u32) -> u32 {
    refuse(ERROR_INVALID_FUNCTION) as u32
}

/// Returns the size of the list of tables.
#[unsafe(no_mangle)]
pub extern "system" fn EnumSystemFirmwareTables(_provider: u32, _buffer: *mut u8, _size: u32) -> u32 {
    refuse(ERROR_INVALID_FUNCTION) as u32
}

/// Returns the value's size.
#[unsafe(no_mangle)]
pub extern "system" fn GetFirmwareEnvironmentVariableW(_name: *const u16, _guid: *const u16, _buffer: *mut u8, _size: u32) -> u32 {
    refuse(ERROR_PRIVILEGE_NOT_HELD) as u32
}

/// Returns the value's size.
#[unsafe(no_mangle)]
pub extern "system" fn GetFirmwareEnvironmentVariableA(_name: *const u8, _guid: *const u8, _buffer: *mut u8, _size: u32) -> u32 {
    refuse(ERROR_PRIVILEGE_NOT_HELD) as u32
}
