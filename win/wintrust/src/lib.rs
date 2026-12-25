//! OpOS's wintrust.dll: whether a file is signed by whom it says. OpOS
//! cannot check a signature yet, and nothing unchecked may pass for good:
//!
//! * `verify.rs`: WinVerifyTrust, which never answers 0. It knows a file
//!   without a signature and says of every other that it is not trusted;
//! * `file.rs`: whether a file has a signature at all;
//! * `catalog.rs`: the catalogues of signed files, which there are not.
//!
//! Measured on Windows 11 (`win/tests/c/trust.c`).

#![no_std]

extern crate alloc;

mod catalog;
mod file;
mod verify;

use opos_dllmem as _;
use opos_dllrt as _;

#[global_allocator]
static ALLOC: opos_dllmem::ProcessHeap = opos_dllmem::ProcessHeap;

opos_dllmem::no_unwinding!();

const ERROR_NOT_SUPPORTED: u32 = 50;
const ERROR_INVALID_PARAMETER: u32 = 87;

/// An argument that is only passed: a pointer to anything.
type Any = *const core::ffi::c_void;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn SetLastError(e: u32);
}

/// FALSE with this last error.
fn fail(e: u32) -> i32 {
    // SAFETY: a plain call.
    unsafe { SetLastError(e) };
    0
}

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, _reason: u32, _reserved: usize) -> i32 {
    1
}
