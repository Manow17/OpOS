//! Certificates' properties: what a program keeps with one, and hashes made
//! when they are asked for. A made one is kept, and counted among them, as
//! on Windows.

use crate::context::{Node, Shared, create, release, take};
use crate::der;
use crate::oid;
use crate::out::{Blob, answer};
use crate::sign::hash_of;
use crate::sys::*;
use crate::x509::Signed;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::ptr::null_mut;
use opos_crypto::hash::{Algorithm, hash};

pub const KEY_PROVIDER: u32 = 2;
pub const SHA1: u32 = 3;
pub const MD5: u32 = 4;
pub const FRIENDLY_NAME: u32 = 11;
const ACCESS_STATE: u32 = 14;
pub const SIGNATURE_HASH: u32 = 15;
pub const KEY_IDENTIFIER: u32 = 20;
pub const PUBLIC_KEY_MD5: u32 = 25;
const ISSUER_SERIAL_MD5: u32 = 28;
const SUBJECT_MD5: u32 = 29;
pub const SHA256: u32 = 107;
/// Properties whose value is a structure with pointers or handles in it: a
/// private key's place. OpOS has no key stores, so there is nothing to
/// point at.
const KEY_HANDLES: [u32; 5] = [1, KEY_PROVIDER, 5, 78, 99];

/// The value of a property.
pub fn get(shared: &Shared, id: u32) -> Option<Vec<u8>> {
    if let Some((_, value)) = shared.properties().iter().find(|p| p.0 == id) {
        return Some(value.clone());
    }
    let value = made(shared, id)?;
    if id != ACCESS_STATE {
        shared.properties().insert(0, (id, value.clone()));
    }
    Some(value)
}

fn made(shared: &Shared, id: u32) -> Option<Vec<u8>> {
    let cert = shared.cert()?;
    let digest = |a, parts: &[&[u8]]| Some(hash(a, &parts.concat()).as_bytes().to_vec());
    match id {
        SHA1 => digest(Algorithm::Sha1, &[shared.encoded()]),
        MD5 => digest(Algorithm::Md5, &[shared.encoded()]),
        SHA256 => digest(Algorithm::Sha256, &[shared.encoded()]),
        SIGNATURE_HASH => {
            let signed = Signed::parse(shared.encoded()).ok()?;
            digest(hash_of(&signed.algorithm.oid)?, &[signed.content.raw])
        }
        KEY_IDENTIFIER => match cert.subject_key() {
            Some(id) => Some(id.to_vec()),
            None => digest(Algorithm::Sha1, &[cert.key.raw]),
        },
        PUBLIC_KEY_MD5 => digest(Algorithm::Md5, &[cert.key.key.0]),
        ISSUER_SERIAL_MD5 => {
            let serial: Vec<u8> = cert.serial.iter().rev().copied().collect();
            digest(Algorithm::Md5, &[cert.issuer, &serial])
        }
        SUBJECT_MD5 => digest(Algorithm::Md5, &[cert.subject]),
        ACCESS_STATE => Some(alloc::vec![0; 4]),
        _ => None,
    }
}

/// # Safety
/// `node` is a certificate context; `size` is the caller's, `out` null or
/// has that much room.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertGetCertificateContextProperty(node: *const Node, id: u32, out: *mut c_void, size: *mut u32) -> i32 {
    // SAFETY: the caller's word.
    let value = locked(|| unsafe { get(&(*node).shared, id) });
    match value {
        // SAFETY: the caller's word.
        Some(v) => done(unsafe { answer(&v, out.cast(), size) }),
        None => {
            // SAFETY: the caller's word.
            unsafe { size.as_mut().map(|s| *s = 0) };
            done(Err(CRYPT_E_NOT_FOUND))
        }
    }
}

/// # Safety
/// `node` is a certificate context; `data` is null, to take the property
/// away, or a blob.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertSetCertificateContextProperty(node: *const Node, id: u32, _flags: u32, data: *const c_void) -> i32 {
    // SAFETY: the caller's word.
    unsafe {
        let shared = &(*node).shared;
        if data.is_null() {
            locked(|| shared.properties().retain(|p| p.0 != id));
            return 1;
        }
        if KEY_HANDLES.contains(&id) {
            return done(Err(ERROR_NOT_SUPPORTED));
        }
        let value = (data as *const Blob).read_unaligned().bytes().to_vec();
        locked(|| {
            let all = shared.properties();
            all.retain(|p| p.0 != id);
            all.insert(0, (id, value));
        });
    }
    1
}

/// The property behind `id`, 0 for the end.
///
/// # Safety
/// `node` is a certificate context.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertEnumCertificateContextProperties(node: *const Node, id: u32) -> u32 {
    locked(|| {
        // SAFETY: the caller's word.
        let all = unsafe { (*node).shared.properties() };
        let at = if id == 0 { 0 } else { all.iter().position(|p| p.0 == id).map_or(all.len(), |i| i + 1) };
        all.get(at).map_or(0, |p| p.0)
    })
}

// -------------------------------------------------------- contexts ----

/// # Safety
/// `encoded` has `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertCreateCertificateContext(encoding: u32, encoded: *const u8, len: u32) -> *mut Node {
    let made = match encoding & 0xFFFF {
        // SAFETY: the caller's word.
        X509 => locked(|| create(unsafe { bytes(encoded, len) }, X509)),
        _ => Err(E_INVALIDARG),
    };
    made.unwrap_or_else(|e| {
        set_error(e);
        null_mut()
    })
}

/// CertCreateContext: certificates (1) only; there are no revocation or
/// trust lists.
///
/// # Safety
/// As [`CertCreateCertificateContext`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertCreateContext(kind: u32, encoding: u32, encoded: *const u8, len: u32, _flags: u32, _para: *const c_void) -> *mut Node {
    if kind != 1 {
        set_error(ERROR_NOT_SUPPORTED);
        return null_mut();
    }
    // SAFETY: passed on.
    unsafe { CertCreateCertificateContext(encoding, encoded, len) }
}

/// # Safety
/// `node` is null or a certificate context.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertDuplicateCertificateContext(node: *mut Node) -> *mut Node {
    // SAFETY: the caller's word.
    if node.is_null() { node } else { locked(|| unsafe { take(node) }) }
}

/// # Safety
/// `node` is null or a certificate context that the caller gives up.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertFreeCertificateContext(node: *mut Node) -> i32 {
    // SAFETY: the caller's word.
    locked(|| unsafe { release(node) });
    1
}

/// A certificate's own key as it was made: whether two are the same.
///
/// # Safety
/// Both are null or a program's CERT_PUBLIC_KEY_INFO.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertComparePublicKeyInfo(_encoding: u32, a: *const crate::layout::PublicKeyInfo, b: *const crate::layout::PublicKeyInfo) -> i32 {
    // SAFETY: the caller's word.
    let (a, b) = unsafe { (crate::layout::encoded_key(a), crate::layout::encoded_key(b)) };
    i32::from(a.is_some() && a == b)
}

/// The length of a key in bits, 0 for one of an unknown kind.
///
/// # Safety
/// `key` is null or a program's CERT_PUBLIC_KEY_INFO.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertGetPublicKeyLength(_encoding: u32, key: *const crate::layout::PublicKeyInfo) -> u32 {
    // SAFETY: the caller's word.
    let Some(encoded) = (unsafe { crate::layout::encoded_key(key) }) else {
        set_error(E_INVALIDARG);
        return 0;
    };
    let Ok(key) = crate::layout::parse_key(&encoded) else { return 0 };
    let curve = |name| der::identifier(name).is_some_and(|c| c == key.algorithm.parameters);
    if key.algorithm.oid == oid::RSA {
        crate::sign::rsa_numbers(key.key.0).map_or(0, |(n, _)| n.len() as u32 * 8 - n.first().map_or(0, |b| b.leading_zeros()))
    } else if curve(b"1.2.840.10045.3.1.7") {
        256
    } else if curve(b"1.3.132.0.34") {
        384
    } else if curve(b"1.3.132.0.35") {
        521
    } else {
        set_error(NTE_BAD_ALGID);
        0
    }
}
