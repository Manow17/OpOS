//! OpOS's ncrypt.dll: keys that a provider keeps, in software, in a smart
//! card, in the TPM. OpOS has no such provider, so nobody gets a provider
//! or a key, and whatever wants one finds its handle invalid. The functions
//! that ncrypt.dll shares with bcrypt.dll are bcrypt's (build.rs).
//!
//! Measured on Windows 11 (`win/tests/c/ncryptno.c`).

#![no_std]

extern crate alloc;

use opos_dllmem as _;
use opos_dllrt as _;

#[global_allocator]
static ALLOC: opos_dllmem::ProcessHeap = opos_dllmem::ProcessHeap;

opos_dllmem::no_unwinding!();

const NTE_INVALID_HANDLE: i32 = 0x8009_0026_u32 as i32;
const NTE_INVALID_PARAMETER: i32 = 0x8009_0027_u32 as i32;
const NTE_NOT_SUPPORTED: i32 = 0x8009_0029_u32 as i32;

/// An argument that is only passed: a pointer to anything.
type Any = *const core::ffi::c_void;

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, _reason: u32, _reserved: usize) -> i32 {
    1
}

/// Opens no provider, whatever its name.
///
/// # Safety
/// `provider` is null or takes a handle.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NCryptOpenStorageProvider(provider: *mut usize, _name: *const u16, _flags: u32) -> i32 {
    if provider.is_null() {
        return NTE_INVALID_PARAMETER;
    }
    // SAFETY: the caller's place.
    unsafe { provider.write(0) };
    NTE_NOT_SUPPORTED
}

/// The list of providers is not given: there is none.
///
/// # Safety
/// `count` is null or takes a number, `list` is null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NCryptEnumStorageProviders(count: *mut u32, list: *mut Any, _flags: u32) -> i32 {
    if count.is_null() || list.is_null() {
        return NTE_INVALID_PARAMETER;
    }
    // SAFETY: the caller's places.
    unsafe {
        count.write(0);
        list.write(core::ptr::null());
    }
    NTE_NOT_SUPPORTED
}

opos_shelltext::refused! {
    NTE_INVALID_HANDLE => i32;
    NCryptFreeObject(usize);
    NCryptGetProperty(usize, *const u16, Any, u32, Any, u32);
    NCryptSetProperty(usize, *const u16, Any, u32, u32);
    NCryptIsAlgSupported(usize, *const u16, u32);
    NCryptEnumAlgorithms(usize, u32, Any, Any, u32);
    NCryptEnumKeys(usize, *const u16, Any, Any, u32);
    NCryptOpenKey(usize, Any, *const u16, u32, u32);
    NCryptCreatePersistedKey(usize, Any, *const u16, *const u16, u32, u32);
    NCryptFinalizeKey(usize, u32);
    NCryptDeleteKey(usize, u32);
    NCryptImportKey(usize, usize, *const u16, Any, Any, Any, u32, u32);
    NCryptExportKey(usize, usize, *const u16, Any, Any, u32, Any, u32);
    NCryptEncrypt(usize, Any, u32, Any, Any, u32, Any, u32);
    NCryptDecrypt(usize, Any, u32, Any, Any, u32, Any, u32);
    NCryptSignHash(usize, Any, Any, u32, Any, u32, Any, u32);
    NCryptVerifySignature(usize, Any, Any, u32, Any, u32, u32);
    NCryptTranslateHandle(Any, Any, usize, usize, u32, u32);
    NCryptCreateClaim(usize, usize, u32, Any, Any, u32, Any, u32);
}

/// Frees what these functions gave, which is only ever null.
#[unsafe(no_mangle)]
pub extern "system" fn NCryptFreeBuffer(buffer: Any) -> i32 {
    if buffer.is_null() { 0 } else { NTE_INVALID_PARAMETER }
}
