//! CryptoAPI, on `opos-crypto` and the kernel's random numbers.
//!
//! | Module | What |
//! |---|---|
//! | [`provider`] | `CryptAcquireContext`, providers, random numbers |
//! | [`hash`] | hashes, HMAC, signatures |
//! | [`key`] | keys: made, derived, imported, exported, their settings |
//! | [`cipher`] | `CryptEncrypt`, `CryptDecrypt` |
//!
//! There are MD5, SHA-1, SHA-2, HMAC, AES, RC4, and RSA for checking
//! signatures. Everything else (RSA keys of one's own, DES, RC2 but as the
//! key of an HMAC, the providers for SSL) fails as with a provider that
//! does not have it: nothing is said to be encrypted, signed or right that
//! is not.
//!
//! The errors are those measured on Windows.

mod cipher;
mod hash;
mod key;
mod provider;

use crate::fail;

const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_MORE_DATA: u32 = 234;

/// The errors of cryptographic service providers.
mod nte {
    pub const BAD_KEY: u32 = 0x8009_0003;
    pub const BAD_LEN: u32 = 0x8009_0004;
    pub const BAD_DATA: u32 = 0x8009_0005;
    pub const BAD_SIGNATURE: u32 = 0x8009_0006;
    pub const BAD_VER: u32 = 0x8009_0007;
    pub const BAD_ALGID: u32 = 0x8009_0008;
    pub const BAD_FLAGS: u32 = 0x8009_0009;
    pub const BAD_TYPE: u32 = 0x8009_000A;
    pub const BAD_KEY_STATE: u32 = 0x8009_000B;
    pub const BAD_HASH_STATE: u32 = 0x8009_000C;
    pub const NO_KEY: u32 = 0x8009_000D;
    pub const BAD_PROV_TYPE: u32 = 0x8009_0014;
    pub const FAIL: u32 = 0x8009_0020;
    pub const BAD_KEYSET: u32 = 0x8009_0016;
    pub const PROV_TYPE_NOT_DEF: u32 = 0x8009_0017;
    pub const KEYSET_NOT_DEF: u32 = 0x8009_0019;
    pub const PROV_TYPE_NO_MATCH: u32 = 0x8009_001B;
}

/// ALG_ID.
mod alg {
    pub const MD5: u32 = 0x8003;
    pub const SHA1: u32 = 0x8004;
    pub const SSL3_SHAMD5: u32 = 0x8008;
    pub const HMAC: u32 = 0x8009;
    pub const SHA_256: u32 = 0x800C;
    pub const SHA_384: u32 = 0x800D;
    pub const SHA_512: u32 = 0x800E;
    pub const RC2: u32 = 0x6602;
    pub const AES_128: u32 = 0x660E;
    pub const AES_192: u32 = 0x660F;
    pub const AES_256: u32 = 0x6610;
    pub const RC4: u32 = 0x6801;
    pub const RSA_SIGN: u32 = 0x2400;
    pub const RSA_KEYX: u32 = 0xA400;
}

/// TRUE, or FALSE with the last error.
fn done(result: Result<(), u32>) -> i32 {
    result.map_or_else(fail, |()| 1)
}

/// An error unless `valid`.
fn require(valid: bool, error: u32) -> Result<(), u32> {
    if valid { Ok(()) } else { Err(error) }
}

/// Copies values to a buffer of `*size` bytes; without one it only says how
/// many bytes there are.
///
/// # Safety
/// `size` is null or writable, `out` is null or has `*size` bytes.
unsafe fn give(bytes: &[u8], out: *mut u8, size: *mut u32) -> Result<(), u32> {
    require(!size.is_null(), ERROR_INVALID_PARAMETER)?;
    // SAFETY: the caller's contract.
    unsafe {
        let room = core::mem::replace(&mut *size, bytes.len() as u32);
        if out.is_null() {
            return Ok(());
        }
        require(room as usize >= bytes.len(), ERROR_MORE_DATA)?;
        out.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
    }
    Ok(())
}
