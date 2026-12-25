//! OpOS's tbs.dll: the way to the TPM. OpOS does not use the machine's, so
//! there is none for programs: TBS_E_TPM_NOT_FOUND, and no context.
//!
//! Measured on Windows 11 (`win/tests/c/absent.c`).

#![no_std]

extern crate alloc;

use opos_dllmem as _;
use opos_dllrt as _;

#[global_allocator]
static ALLOC: opos_dllmem::ProcessHeap = opos_dllmem::ProcessHeap;

opos_dllmem::no_unwinding!();

const TBS_E_BAD_PARAMETER: u32 = 0x8028_4002;
const TBS_E_INVALID_OUTPUT_POINTER: u32 = 0x8028_4003;
const TBS_E_INVALID_CONTEXT: u32 = 0x8028_4004;
const TBS_E_TPM_NOT_FOUND: u32 = 0x8028_400F;

/// An argument that is only passed: a pointer to anything.
type Any = *const core::ffi::c_void;

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, _reason: u32, _reserved: usize) -> i32 {
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn Tbsi_GetDeviceInfo(size: u32, info: Any) -> u32 {
    if size == 0 || info.is_null() { TBS_E_BAD_PARAMETER } else { TBS_E_TPM_NOT_FOUND }
}

/// # Safety
/// `context` is null or takes a handle.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Tbsi_Context_Create(parameters: Any, context: *mut usize) -> u32 {
    if parameters.is_null() {
        return TBS_E_BAD_PARAMETER;
    }
    if context.is_null() {
        return TBS_E_INVALID_OUTPUT_POINTER;
    }
    // SAFETY: the caller's place.
    unsafe { context.write(0) };
    TBS_E_TPM_NOT_FOUND
}

/// The log of the machine's start, which the TPM vouches for: without one
/// there is none.
#[unsafe(no_mangle)]
pub extern "system" fn Tbsi_Get_TCG_Log_Ex(_kind: u32, _to: Any, size: Any) -> u32 {
    if size.is_null() { TBS_E_BAD_PARAMETER } else { TBS_E_TPM_NOT_FOUND }
}

// Nobody has got a context.
opos_shelltext::refused! {
    TBS_E_INVALID_CONTEXT => u32;
    Tbsip_Submit_Command(usize, u32, u32, Any, u32, Any, Any);
    Tbsip_Context_Close(usize);
}
