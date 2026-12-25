//! Hashes and signatures. RSA signatures (PKCS #1 v1.5) with SHA-1 and
//! SHA-2 are checked; any other kind counts as wrong, never as right.

use crate::context::Node;
use crate::layout::{self, PublicKeyInfo};
use crate::oid;
use crate::out::{Blob, answer};
use crate::sys::*;
use crate::x509::{Cert, KeyInfo, Signed};
use core::ffi::c_void;
use opos_crypto::der::{Reader, SEQUENCE};
use opos_crypto::hash::{Algorithm, hash};
use opos_crypto::rsa::PublicKey;

/// The hash of a signature algorithm.
pub fn hash_of(signature: &[u8]) -> Option<Algorithm> {
    Some(match signature {
        b"1.2.840.113549.1.1.4" => Algorithm::Md5,
        b"1.2.840.113549.1.1.5" | b"1.2.840.10045.4.1" => Algorithm::Sha1,
        b"1.2.840.113549.1.1.11" | b"1.2.840.10045.4.3.2" => Algorithm::Sha256,
        b"1.2.840.113549.1.1.12" | b"1.2.840.10045.4.3.3" => Algorithm::Sha384,
        b"1.2.840.113549.1.1.13" | b"1.2.840.10045.4.3.4" => Algorithm::Sha512,
        _ => return None,
    })
}

/// Modulus and exponent of an RSAPublicKey.
pub fn rsa_numbers(key: &[u8]) -> Option<(&[u8], &[u8])> {
    let mut r = Reader::new(key).within(SEQUENCE).ok()?;
    Some((r.unsigned().ok()?, r.unsigned().ok()?))
}

/// Whether an RSA key is so short that nobody may rely on it: Windows takes
/// none below 1024 bits in a chain, though it still checks its signatures.
pub fn is_weak(key: &KeyInfo) -> bool {
    let bits = |n: &[u8]| {
        let zeros = n.iter().take_while(|&&b| b == 0).count();
        n.get(zeros).map_or(0, |first| 8 * (n.len() - zeros) - first.leading_zeros() as usize)
    };
    key.algorithm.oid == oid::RSA && rsa_numbers(key.key.0).is_none_or(|(n, _)| bits(n) < 1024)
}

/// Whether `key` made the signature.
pub fn check(signed: &Signed, key: &KeyInfo) -> Result<(), u32> {
    let algorithm = &signed.algorithm.oid;
    if !algorithm.starts_with(b"1.2.840.113549.1.1.") || key.algorithm.oid != oid::RSA {
        return Err(NTE_BAD_ALGID);
    }
    let hash = hash_of(algorithm).filter(|&h| h != Algorithm::Md5).ok_or(NTE_BAD_ALGID)?;
    let right = rsa_numbers(key.key.0)
        .and_then(|(n, e)| PublicKey::new(n, e))
        .is_some_and(|k| k.verifies_message(hash, signed.content.raw, signed.signature.0));
    if right { Ok(()) } else { Err(STATUS_INVALID_SIGNATURE) }
}

/// Whether the issuer of `key` signed the certificate `encoded`. What it
/// says of itself must name the algorithm that it is signed with.
pub fn check_certificate(encoded: &[u8], key: &KeyInfo) -> Result<(), u32> {
    let signed = Signed::parse(encoded)?;
    let inner = Cert::parse(encoded)?.algorithm;
    if inner.oid != signed.algorithm.oid || inner.parameters != signed.algorithm.parameters {
        return Err(STATUS_INVALID_SIGNATURE);
    }
    check(&signed, key)
}

/// # Safety
/// `encoded` has `len` bytes; `key` is a program's CERT_PUBLIC_KEY_INFO.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptVerifyCertificateSignature(_provider: usize, _encoding: u32, encoded: *const u8, len: u32, key: *const PublicKeyInfo) -> i32 {
    // SAFETY: the caller's word.
    done(unsafe { by_key(bytes(encoded, len), key) })
}

/// # Safety
/// `key` is null or a program's CERT_PUBLIC_KEY_INFO.
unsafe fn by_key(encoded: &[u8], key: *const PublicKeyInfo) -> Result<(), u32> {
    // SAFETY: the caller's word.
    let key = unsafe { layout::encoded_key(key) }.ok_or(E_INVALIDARG)?;
    check_certificate(encoded, &layout::parse_key(&key)?)
}

const SUBJECT_BLOB: u32 = 1;
const SUBJECT_CERT: u32 = 2;
const ISSUER_KEY: u32 = 1;
const ISSUER_CERT: u32 = 2;

/// Certificates and blobs of them, checked by a key or a certificate.
///
/// # Safety
/// The pointers point to what their kinds say.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptVerifyCertificateSignatureEx(
    _provider: usize,
    _encoding: u32,
    subject_kind: u32,
    subject: *const c_void,
    issuer_kind: u32,
    issuer: *const c_void,
    _flags: u32,
    _extra: *mut c_void,
) -> i32 {
    if subject.is_null() || issuer.is_null() {
        return done(Err(E_INVALIDARG));
    }
    // SAFETY: the caller's word.
    done(unsafe {
        let subject = match subject_kind {
            SUBJECT_BLOB => (subject as *const Blob).read_unaligned().bytes(),
            SUBJECT_CERT => (*(subject as *const Node)).shared.encoded(),
            _ => return done(Err(E_INVALIDARG)),
        };
        match issuer_kind {
            ISSUER_KEY => by_key(subject, issuer.cast()),
            ISSUER_CERT => match (*(issuer as *const Node)).shared.cert() {
                Some(c) => check_certificate(subject, &c.key),
                None => Err(E_INVALIDARG),
            },
            _ => Err(E_INVALIDARG),
        }
    })
}

// ---------------------------------------------------------- hashes ----

/// CryptHashCertificate: `id` is a CALG_*, 0 for SHA-1.
///
/// # Safety
/// `data` has `len` bytes; `size` is the caller's, `out` null or has room.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptHashCertificate(_provider: usize, id: u32, _flags: u32, data: *const u8, len: u32, out: *mut u8, size: *mut u32) -> i32 {
    let algorithm = match id {
        0 | 0x8004 => Algorithm::Sha1,
        0x8003 => Algorithm::Md5,
        0x800C => Algorithm::Sha256,
        0x800D => Algorithm::Sha384,
        0x800E => Algorithm::Sha512,
        _ => return done(Err(NTE_BAD_ALGID)),
    };
    // SAFETY: the caller's word.
    done(unsafe { answer(hash(algorithm, bytes(data, len)).as_bytes(), out, size) })
}

/// The same with the hash's name.
///
/// # Safety
/// As it, and `name` is a string.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptHashCertificate2(name: *const u16, _flags: u32, _reserved: *mut c_void, data: *const u8, len: u32, out: *mut u8, size: *mut u32) -> i32 {
    // SAFETY: the caller's word.
    unsafe {
        let name = wide_z(name);
        let is = |s: &str| name.iter().map(|&c| if c < 128 { (c as u8).to_ascii_uppercase() } else { 0 }).eq(s.bytes());
        let names = [("MD5", Algorithm::Md5), ("SHA1", Algorithm::Sha1), ("SHA256", Algorithm::Sha256), ("SHA384", Algorithm::Sha384), ("SHA512", Algorithm::Sha512)];
        done(match names.iter().find(|n| is(n.0)) {
            Some(&(_, a)) => answer(hash(a, bytes(data, len)).as_bytes(), out, size),
            None => Err(STATUS_NOT_FOUND),
        })
    }
}
