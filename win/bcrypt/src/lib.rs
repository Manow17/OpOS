//! OpOS's bcrypt.dll (CNG's primitives): hashes, HMAC, PBKDF2, AES and the
//! check of RSA signatures from `opos-crypto`, random numbers from the
//! kernel's generator.
//!
//! | Module | What |
//! |---|---|
//! | [`provider`] | algorithm handles, pseudo-handles, lists of algorithms |
//! | [`property`] | `BCryptGetProperty`, `BCryptSetProperty` |
//! | [`hash`] | `BCryptCreateHash` ... `BCryptHash`, `BCryptDeriveKeyPBKDF2` |
//! | [`key`] | keys: AES's made, brought, copied; RSA's public ones |
//! | [`cipher`] | `BCryptEncrypt`, `BCryptDecrypt` |
//! | [`signature`] | `BCryptVerifySignature` |
//! | [`random`] | `BCryptGenRandom` |
//!
//! There are MD5, SHA1, SHA256, SHA384, SHA512 (each with HMAC),
//! AES (CBC, ECB, CFB with 8-bit segments, GCM), RSA for checking PKCS #1
//! v1.5 signatures, and RNG. Opening any other algorithm is STATUS_NOT_FOUND, as on a Windows that
//! does not have it, so that a program can turn to its own code: nothing is
//! computed wrongly or passed on unprotected.
//!
//! The errors are those measured on Windows; a null pointer that Windows
//! follows (and faults) is STATUS_INVALID_PARAMETER here.

#![no_std]

extern crate alloc;

pub mod cipher;
pub mod hash;
pub mod key;
pub mod property;
pub mod provider;
pub mod random;
pub mod signature;

use opos_dllmem as _;

#[global_allocator]
static ALLOC: opos_dllmem::ProcessHeap = opos_dllmem::ProcessHeap;

/// NTSTATUS values.
mod status {
    pub const SUCCESS: i32 = 0;
    pub const INVALID_HANDLE: i32 = 0xC000_0008u32 as i32;
    pub const INVALID_PARAMETER: i32 = 0xC000_000Du32 as i32;
    pub const DATA_ERROR: i32 = 0xC000_003Eu32 as i32;
    pub const ACCESS_DENIED: i32 = 0xC000_0022u32 as i32;
    pub const BUFFER_TOO_SMALL: i32 = 0xC000_0023u32 as i32;
    pub const NOT_SUPPORTED: i32 = 0xC000_00BBu32 as i32;
    pub const INVALID_BUFFER_SIZE: i32 = 0xC000_0206u32 as i32;
    pub const INVALID_SIGNATURE: i32 = 0xC000_A000u32 as i32;
    pub const AUTH_TAG_MISMATCH: i32 = 0xC000_A002u32 as i32;
    /// NTE_BAD_DATA, an HRESULT that BCryptImportKeyPair gives.
    pub const BAD_DATA: i32 = 0x8009_0005u32 as i32;
    pub const NOT_FOUND: i32 = 0xC000_0225u32 as i32;
}

/// The status of a call that gives nothing else.
fn code(result: Result<(), i32>) -> i32 {
    result.err().unwrap_or(status::SUCCESS)
}

/// STATUS_INVALID_PARAMETER unless `valid`.
fn require(valid: bool) -> Result<(), i32> {
    if valid { Ok(()) } else { Err(status::INVALID_PARAMETER) }
}

/// A buffer of the program; an empty one may be null.
///
/// # Safety
/// `p` is null or has `n` readable bytes.
unsafe fn input<'a>(p: *const u8, n: u32) -> Result<&'a [u8], i32> {
    if n == 0 {
        return Ok(&[]);
    }
    require(!p.is_null())?;
    // SAFETY: the caller's buffer.
    Ok(unsafe { core::slice::from_raw_parts(p, n as usize) })
}

/// Copies a value to a buffer of the program and says its size; without a
/// buffer it only says the size.
///
/// # Safety
/// `out` is null or has room for `size` bytes, `needed` is null or writable.
unsafe fn give(value: &[u8], out: *mut u8, size: u32, needed: *mut u32) -> Result<(), i32> {
    require(!needed.is_null())?;
    // SAFETY: the caller's variable.
    unsafe { *needed = value.len() as u32 };
    if out.is_null() {
        return Ok(());
    }
    if (size as usize) < value.len() {
        return Err(status::BUFFER_TOO_SMALL);
    }
    // SAFETY: the caller's buffer, which is large enough.
    unsafe { core::ptr::copy_nonoverlapping(value.as_ptr(), out, value.len()) };
    Ok(())
}

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, _reason: u32, _reserved: usize) -> i32 {
    1
}
