//! `BCryptVerifySignature` with RSA (PKCS #1 v1.5).
//!
//! Success means that the signature was checked and is right. PSS, and
//! signatures of digests without the name of their hash, are not checked:
//! STATUS_NOT_SUPPORTED.

use crate::key::{KeyObject, Material};
use crate::provider::{Kind, exactly, is_name};
use crate::status::*;
use crate::{code, input, require};
use opos_crypto::hash::Algorithm;

/// `BCRYPT_PAD_PKCS1`, `BCRYPT_PAD_PSS`
const PAD_PKCS1: u32 = 2;
const PAD_PSS: u32 = 8;

/// BCRYPT_PKCS1_PADDING_INFO: the hash's name.
#[repr(C)]
pub struct Pkcs1Info {
    algorithm: *const u16,
}

/// The hash of a name.
///
/// # Safety
/// `name` is null or a NUL-terminated string.
unsafe fn hash_of(name: *const u16) -> Result<Algorithm, i32> {
    if name.is_null() {
        return Err(NOT_SUPPORTED);
    }
    // SAFETY: the caller's string.
    let is = |a: &Algorithm| unsafe { is_name(name, Kind::Hash(*a).name(), exactly) };
    Algorithm::ALL.into_iter().find(is).ok_or(NOT_SUPPORTED)
}

/// # Safety
/// `padding` is null or what `flags` say, the buffers are null or have their
/// sizes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BCryptVerifySignature(h: usize, padding: *const Pkcs1Info, digest: *const u8, digest_len: u32, signature: *const u8, signature_len: u32, flags: u32) -> i32 {
    let verify = || {
        let Material::Rsa(rsa) = &KeyObject::get(h)?.material else { return Err(NOT_SUPPORTED) };
        require(!padding.is_null() && !digest.is_null() && !signature.is_null())?;
        if flags == PAD_PSS {
            return Err(NOT_SUPPORTED);
        }
        require(flags == PAD_PKCS1)?;
        // SAFETY: the caller's structure and its string.
        let algorithm = unsafe { hash_of((*padding).algorithm) }?;
        // SAFETY: the caller's buffers.
        let (digest, signature) = unsafe { (input(digest, digest_len)?, input(signature, signature_len)?) };
        require(digest.len() == algorithm.digest_len() && signature.len() == rsa.key.len())?;
        if rsa.key.verifies(algorithm, digest, signature) { Ok(()) } else { Err(INVALID_SIGNATURE) }
    };
    code(verify())
}
