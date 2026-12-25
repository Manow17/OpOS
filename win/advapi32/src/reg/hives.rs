//! Hive files, the registries of other computers, transactions and the
//! predefined keys' cache.
//!
//! OpOS loads and saves no hive files: these functions fail as they do on
//! Windows without the right to back up and restore files
//! (ERROR_PRIVILEGE_NOT_HELD). It has no transactions either: a handle that
//! is given for one is ERROR_INVALID_HANDLE, none at all
//! ERROR_INVALID_TRANSACTION, as on Windows.

use super::*;

const ERROR_BAD_NETPATH: u32 = 53;
const ERROR_PRIVILEGE_NOT_HELD: u32 = 1314;
const ERROR_INVALID_TRANSACTION: u32 = 6700;

#[unsafe(no_mangle)]
pub extern "system" fn RegLoadKeyW(_h: Hkey, _sub: *const u16, _file: *const u16) -> u32 {
    ERROR_PRIVILEGE_NOT_HELD
}

#[unsafe(no_mangle)]
pub extern "system" fn RegLoadKeyA(_h: Hkey, _sub: *const u8, _file: *const u8) -> u32 {
    ERROR_PRIVILEGE_NOT_HELD
}

#[unsafe(no_mangle)]
pub extern "system" fn RegUnLoadKeyW(_h: Hkey, _sub: *const u16) -> u32 {
    ERROR_PRIVILEGE_NOT_HELD
}

#[unsafe(no_mangle)]
pub extern "system" fn RegUnLoadKeyA(_h: Hkey, _sub: *const u8) -> u32 {
    ERROR_PRIVILEGE_NOT_HELD
}

#[unsafe(no_mangle)]
pub extern "system" fn RegSaveKeyW(_h: Hkey, _file: *const u16, _sa: *const u8) -> u32 {
    ERROR_PRIVILEGE_NOT_HELD
}

#[unsafe(no_mangle)]
pub extern "system" fn RegSaveKeyA(_h: Hkey, _file: *const u8, _sa: *const u8) -> u32 {
    ERROR_PRIVILEGE_NOT_HELD
}

#[unsafe(no_mangle)]
pub extern "system" fn RegSaveKeyExW(_h: Hkey, _file: *const u16, _sa: *const u8, _flags: u32) -> u32 {
    ERROR_PRIVILEGE_NOT_HELD
}

#[unsafe(no_mangle)]
pub extern "system" fn RegRestoreKeyW(_h: Hkey, _file: *const u16, _flags: u32) -> u32 {
    ERROR_PRIVILEGE_NOT_HELD
}

// ----------------------------------------------------- other computers ----

/// The registry of this computer (no name, or an empty one) through a
/// handle of its own; no other computer is reached.
fn connect(machine: &[u16], h: Hkey, out: *mut Hkey) -> u32 {
    if out.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    if !machine.is_empty() {
        return ERROR_BAD_NETPATH;
    }
    if predefined(h).is_none() {
        return ERROR_INVALID_HANDLE;
    }
    open_key(h, &[], MAXIMUM_ALLOWED, out)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegConnectRegistryW(machine: *const u16, h: Hkey, out: *mut Hkey) -> u32 {
    // SAFETY: the caller passes a string or null.
    connect(unsafe { wstr(machine) }, h, out)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegConnectRegistryA(machine: *const u8, h: Hkey, out: *mut Hkey) -> u32 {
    // SAFETY: the caller passes a string or null.
    connect(&unsafe { astr(machine) }, h, out)
}

// -------------------------------------------------------- transactions ----

/// The error for a transaction handle.
fn no_transaction(transaction: usize) -> u32 {
    if transaction == 0 || transaction == usize::MAX { ERROR_INVALID_TRANSACTION } else { ERROR_INVALID_HANDLE }
}

#[unsafe(no_mangle)]
pub extern "system" fn RegCreateKeyTransactedW(
    _h: Hkey,
    _sub: *const u16,
    _reserved: u32,
    _class: *const u16,
    _options: u32,
    _access: u32,
    _sa: *const u8,
    _out: *mut Hkey,
    _disposition: *mut u32,
    transaction: usize,
    _extended: *const u8,
) -> u32 {
    no_transaction(transaction)
}

#[unsafe(no_mangle)]
pub extern "system" fn RegOpenKeyTransactedW(_h: Hkey, _sub: *const u16, _options: u32, _access: u32, _out: *mut Hkey, transaction: usize, _extended: *const u8) -> u32 {
    no_transaction(transaction)
}

// ------------------------------------------------- the predefined keys ----

/// Asks for HKEY_CURRENT_USER to be opened anew each time, for threads that
/// take on another user. There is one user, whose key is always the same.
#[unsafe(no_mangle)]
pub extern "system" fn RegDisablePredefinedCache() -> u32 {
    ERROR_SUCCESS
}

/// The same for every predefined key.
#[unsafe(no_mangle)]
pub extern "system" fn RegDisablePredefinedCacheEx() -> u32 {
    ERROR_SUCCESS
}
