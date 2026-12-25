//! Catalogues: lists of files and their hashes, signed as a whole. OpOS has
//! none and gives no way to them, so no file is found in one.

use crate::{Any, ERROR_INVALID_PARAMETER, ERROR_NOT_SUPPORTED, fail};

const ERROR_ACCESS_DENIED: u32 = 5;
const INVALID_HANDLE_VALUE: usize = usize::MAX;

/// No context.
///
/// # Safety
/// `out` is null or takes a handle.
unsafe fn no_context(out: *mut usize) -> i32 {
    if out.is_null() {
        return fail(ERROR_INVALID_PARAMETER);
    }
    // SAFETY: the caller's place.
    unsafe { out.write(0) };
    fail(ERROR_NOT_SUPPORTED)
}

/// # Safety
/// `out` is null or takes a handle.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptCATAdminAcquireContext(out: *mut usize, _subsystem: Any, _flags: u32) -> i32 {
    // SAFETY: the caller's word.
    unsafe { no_context(out) }
}

/// # Safety
/// `out` is null or takes a handle.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptCATAdminAcquireContext2(out: *mut usize, _subsystem: Any, _hash: *const u16, _policy: Any, _flags: u32) -> i32 {
    // SAFETY: the caller's word.
    unsafe { no_context(out) }
}

/// The hash by which a catalogue would know a file is not made: there is
/// nothing to look for it in.
fn no_hash(file: usize, size: Any) -> i32 {
    fail(if file == 0 || file == INVALID_HANDLE_VALUE || size.is_null() { ERROR_INVALID_PARAMETER } else { ERROR_NOT_SUPPORTED })
}

#[unsafe(no_mangle)]
pub extern "system" fn CryptCATAdminCalcHashFromFileHandle(file: usize, size: Any, _hash: Any, _flags: u32) -> i32 {
    no_hash(file, size)
}

#[unsafe(no_mangle)]
pub extern "system" fn CryptCATAdminCalcHashFromFileHandle2(_context: usize, file: usize, size: Any, _hash: Any, _flags: u32) -> i32 {
    no_hash(file, size)
}

/// No catalogue is opened.
#[unsafe(no_mangle)]
pub extern "system" fn CryptCATOpen(name: *const u16, _flags: u32, _provider: usize, _version: u32, _encoding: u32) -> usize {
    fail(if name.is_null() { ERROR_INVALID_PARAMETER } else { ERROR_NOT_SUPPORTED });
    INVALID_HANDLE_VALUE
}

// Nobody has a context or a catalogue.
opos_shelltext::refused! {
    fail(ERROR_INVALID_PARAMETER) => i32;
    CryptCATAdminReleaseContext(usize, u32);
    CryptCATAdminReleaseCatalogContext(usize, usize, u32);
    CryptCATCatalogInfoFromContext(usize, Any, u32);
    CryptCATClose(usize);
}

/// No handle, and no pointer.
fn nothing() -> usize {
    fail(ERROR_INVALID_PARAMETER);
    0
}

opos_shelltext::refused! {
    nothing() => usize;
    CryptCATAdminEnumCatalogFromHash(usize, Any, u32, u32, Any);
    CryptCATAdminAddCatalog(usize, *const u16, *const u16, u32);
    CryptCATEnumerateCatAttr(usize, Any);
}

// The policy is not the programs' to change.
opos_shelltext::refused! {
    fail(ERROR_ACCESS_DENIED) => i32;
    WintrustSetRegPolicyFlags(u32);
}
