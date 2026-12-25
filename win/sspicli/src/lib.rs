//! OpOS's sspicli.dll, which programs know as secur32.dll: SSPI, the logon
//! functions, and the user's name in its other forms.
//!
//! OpOS has no security packages: no TLS, no NTLM, no Kerberos. Every way
//! to a package says so (SEC_E_SECPKG_NOT_FOUND), so no program can take a
//! connection for a protected one; and as nobody ever gets credentials or a
//! context, whatever wants one of these finds its handle invalid.
//!
//! * `packages.rs`: finding packages, credentials;
//! * `context.rs`: what is done with credentials and contexts;
//! * `table.rs`: the same as a table, InitSecurityInterface;
//! * `logon.rs`: the local security authority, which is not there;
//! * `user.rs`: GetUserNameEx.
//!
//! Measured on Windows 11 (`win/tests/c/sspi.c`).

#![no_std]

extern crate alloc;

mod context;
mod logon;
mod packages;
mod table;
mod user;

use opos_dllmem as _;
use opos_dllrt as _;

#[global_allocator]
static ALLOC: opos_dllmem::ProcessHeap = opos_dllmem::ProcessHeap;

opos_dllmem::no_unwinding!();

const SEC_E_OK: i32 = 0;
const SEC_E_INVALID_HANDLE: i32 = 0x8009_0301_u32 as i32;
const SEC_E_UNSUPPORTED_FUNCTION: i32 = 0x8009_0302_u32 as i32;
const SEC_E_SECPKG_NOT_FOUND: i32 = 0x8009_0305_u32 as i32;

/// An argument that is only passed: a pointer to anything.
type Any = *const core::ffi::c_void;

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, _reason: u32, _reserved: usize) -> i32 {
    1
}
