//! Certificates' parts as the C structures of wincrypt.h.

use crate::out::{Bits, Blob, Out};
use crate::x509::{self, Algorithm, Cert, Extension, KeyInfo};

/// CRYPT_ALGORITHM_IDENTIFIER.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct AlgorithmId {
    pub oid: *const u8,
    pub parameters: Blob,
}

/// CERT_PUBLIC_KEY_INFO.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct PublicKeyInfo {
    pub algorithm: AlgorithmId,
    pub key: Bits,
}

/// CERT_EXTENSION.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct CertExtension {
    pub oid: *const u8,
    pub critical: i32,
    pub value: Blob,
}

/// CERT_INFO. The times are FILETIMEs, which are aligned to 4 only.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct CertInfo {
    pub version: u32,
    pub serial: Blob,
    pub algorithm: AlgorithmId,
    pub issuer: Blob,
    pub not_before: [u32; 2],
    pub not_after: [u32; 2],
    pub subject: Blob,
    pub key: PublicKeyInfo,
    pub issuer_id: Bits,
    pub subject_id: Bits,
    pub extension_count: u32,
    pub extensions: *const CertExtension,
}

/// CTL_USAGE (CERT_ENHKEY_USAGE), and CERT_EXTENSIONS alike: a count and
/// an array.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct List<T> {
    pub count: u32,
    pub first: *const T,
}

const _: () = assert!(size_of::<CertInfo>() == 208);

/// A FILETIME's two halves.
fn halves(t: u64) -> [u32; 2] {
    [t as u32, (t >> 32) as u32]
}

pub fn joined(t: [u32; 2]) -> u64 {
    u64::from(t[1]) << 32 | u64::from(t[0])
}

pub fn algorithm(out: &mut Out, a: &Algorithm) -> AlgorithmId {
    AlgorithmId { oid: out.text(&a.oid), parameters: out.blob(a.parameters) }
}

pub fn key(out: &mut Out, k: &KeyInfo) -> PublicKeyInfo {
    PublicKeyInfo { algorithm: algorithm(out, &k.algorithm), key: out.bits(k.key) }
}

pub fn extensions(out: &mut Out, all: &[Extension]) -> List<CertExtension> {
    let first = out.place::<CertExtension>(all.len());
    for (i, e) in all.iter().enumerate() {
        let value = CertExtension { oid: out.text(&e.oid), critical: i32::from(e.critical), value: out.blob(e.value) };
        out.put(first.wrapping_add(i), value);
    }
    List { count: all.len() as u32, first }
}

/// A list of identifiers, itself included.
pub fn usage(out: &mut Out, oids: &[impl AsRef<[u8]>]) -> *mut List<*const u8> {
    let list = out.place(1);
    let first = out.place::<*const u8>(oids.len());
    for (i, oid) in oids.iter().enumerate() {
        let text = out.text(oid.as_ref());
        out.put(first.wrapping_add(i), text);
    }
    out.put(list, List { count: oids.len() as u32, first });
    list
}

/// A certificate's CERT_INFO, itself included.
pub fn cert(out: &mut Out, encoded: &[u8]) -> Result<(), u32> {
    let c = Cert::parse(encoded)?;
    let info = out.place(1);
    let list = extensions(out, &c.extensions);
    let value = CertInfo {
        version: c.version,
        serial: out.number(c.serial),
        algorithm: algorithm(out, &c.algorithm),
        issuer: out.blob(c.issuer),
        not_before: halves(c.not_before),
        not_after: halves(c.not_after),
        subject: out.blob(c.subject),
        key: key(out, &c.key),
        issuer_id: out.bits(c.issuer_id),
        subject_id: out.bits(c.subject_id),
        extension_count: list.count,
        extensions: list.first,
    };
    out.put(info, value);
    Ok(())
}

/// The key that a program's structure describes, as DER.
///
/// # Safety
/// `info` is null or the program's CERT_PUBLIC_KEY_INFO.
pub unsafe fn encoded_key(info: *const PublicKeyInfo) -> Option<alloc::vec::Vec<u8>> {
    if info.is_null() {
        return None;
    }
    // SAFETY: the caller's word.
    let (oid, parameters, key, unused) = unsafe {
        let i = info.read_unaligned();
        (crate::sys::bytes_z(i.algorithm.oid), i.algorithm.parameters.bytes(), crate::sys::bytes(i.key.data, i.key.len), i.key.unused as u8 & 7)
    };
    crate::der::key_info(oid, parameters, key, unused)
}

/// The key of a program's structure, read back from its DER.
pub fn parse_key(encoded: &[u8]) -> Result<KeyInfo<'_>, u32> {
    x509::KeyInfo::read(&mut opos_crypto::der::Reader::new(encoded))
}
