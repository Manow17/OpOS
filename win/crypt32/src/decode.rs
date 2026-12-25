//! ASN.1 to the C structures of wincrypt.h.
//!
//! Measured on Windows 11 (crcode.c): text is handed out as UTF-16 where it
//! was UTF-8; X509_UNICODE_NAME makes all of a name that. A structure that
//! OpOS does not know is refused like one that Windows does not
//! (ERROR_FILE_NOT_FOUND).

use crate::layout::{self, List};
use crate::name::{self, Attribute, OTHER_NAME};
use crate::oid;
use crate::out::{Blob, Out, owned};
use crate::sys::*;
use crate::x509::{self, AuthorityKey, Extension, KeyInfo, Signed, wrong};
use alloc::vec::Vec;
use core::ffi::c_void;
use opos_crypto::der::{self, Element, Reader, context};

/// What ASN.1 is of: the numbers and identifiers for `lpszStructType`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Cert,
    CertToBeSigned,
    Extensions,
    Name { unicode: bool },
    KeyInfo,
    AuthorityKey,
    AltName,
    Constraints,
    KeyUsage,
    RsaKey,
    Bits,
    Integer,
    BigInteger { unsigned: bool },
    Octets,
    Usage,
    EccSignature,
    Identifier,
    AnyString { unicode: bool },
}

impl Kind {
    /// # Safety
    /// `structure` is a number or a string.
    pub unsafe fn new(structure: *const u8) -> Option<Kind> {
        Some(match structure as usize {
            1 => Kind::Cert,
            2 => Kind::CertToBeSigned,
            5 => Kind::Extensions,
            6 => Kind::AnyString { unicode: false },
            7 => Kind::Name { unicode: false },
            8 => Kind::KeyInfo,
            12 => Kind::AltName,
            14 => Kind::KeyUsage,
            15 => Kind::Constraints,
            19 => Kind::RsaKey,
            20 => Kind::Name { unicode: true },
            24 => Kind::AnyString { unicode: true },
            25 => Kind::Octets,
            26 => Kind::Bits,
            27 => Kind::Integer,
            28 => Kind::BigInteger { unsigned: false },
            31 => Kind::AuthorityKey,
            36 => Kind::Usage,
            38 => Kind::BigInteger { unsigned: true },
            47 => Kind::EccSignature,
            73 => Kind::Identifier,
            0..0x1_0000 => return None,
            // SAFETY: the caller's word.
            _ => match unsafe { bytes_z(structure) } {
                oid::ALT_NAME | oid::ISSUER_ALT_NAME => Kind::AltName,
                oid::BASIC_CONSTRAINTS => Kind::Constraints,
                oid::KEY_USAGE => Kind::KeyUsage,
                oid::EXTENDED_USAGE => Kind::Usage,
                oid::SUBJECT_KEY => Kind::Octets,
                oid::AUTHORITY_KEY => Kind::AuthorityKey,
                _ => return None,
            },
        })
    }
}

/// CERT_SIGNED_CONTENT_INFO.
#[repr(C)]
pub struct SignedContent {
    pub content: Blob,
    pub algorithm: layout::AlgorithmId,
    pub signature: crate::out::Bits,
}

/// CERT_RDN_ATTR.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct RdnAttribute {
    pub oid: *const u8,
    pub kind: u32,
    pub value: Blob,
}

/// CERT_ALT_NAME_ENTRY: what its value is depends on its kind.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct AltName {
    pub kind: u32,
    pub value: AltValue,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub union AltValue {
    pub text: *const u16,
    pub oid: *const u8,
    pub other: *const OtherName,
    pub blob: Blob,
}

/// CERT_OTHER_NAME.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct OtherName {
    pub oid: *const u8,
    pub value: Blob,
}

/// CERT_BASIC_CONSTRAINTS2_INFO.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Constraints {
    pub authority: i32,
    pub limited: i32,
    pub path: u32,
}

/// CERT_AUTHORITY_KEY_ID2_INFO.
#[repr(C)]
struct AuthorityKeyInfo {
    key: Blob,
    issuer: List<AltName>,
    serial: Blob,
}

/// CERT_NAME_VALUE.
#[repr(C)]
struct NameValue {
    kind: u32,
    value: Blob,
}

/// PUBLICKEYSTRUC and RSAPUBKEY, before the modulus.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct RsaBlob {
    pub kind: u8,
    pub version: u8,
    pub reserved: u16,
    /// CALG_RSA_KEYX.
    pub algorithm: u32,
    pub magic: u32,
    pub bits: u32,
    pub exponent: u32,
}

impl RsaBlob {
    pub const PUBLIC: RsaBlob = RsaBlob { kind: 6, version: 2, reserved: 0, algorithm: 0xA400, magic: 0x3141_5352, bits: 0, exponent: 0 };
}

fn utf16_bytes(text: &[u16]) -> Vec<u8> {
    text.iter().flat_map(|c| c.to_le_bytes()).collect()
}

/// A string's kind and its bytes as the structures have them: UTF-8 and the
/// wide kinds in UTF-16, the others as they are, or `unicode` all of them.
fn value(out: &mut Out, e: &Element, unicode: bool) -> (u32, Blob) {
    let kind = name::kind_of(e.tag);
    let wide = unicode || matches!(kind, name::KIND_UTF8 | name::KIND_BMP | name::KIND_UNIVERSAL);
    let blob = match kind {
        name::KIND_ENCODED => out.blob(e.raw),
        _ if wide => out.blob(&utf16_bytes(&name::text(e.tag, e.content))),
        _ => out.blob(e.content),
    };
    (kind, blob)
}

/// CERT_NAME_INFO.
fn names(out: &mut Out, parts: &[Vec<Attribute>], unicode: bool) {
    let info = out.place(1);
    let first = out.place::<List<RdnAttribute>>(parts.len());
    for (i, part) in parts.iter().enumerate() {
        let attributes = out.place::<RdnAttribute>(part.len());
        for (k, a) in part.iter().enumerate() {
            let oid = out.text(&a.oid);
            let (kind, value) = value(out, &a.value, unicode);
            out.put(attributes.wrapping_add(k), RdnAttribute { oid, kind, value });
        }
        out.put(first.wrapping_add(i), List { count: part.len() as u32, first: attributes });
    }
    out.put(info, List { count: parts.len() as u32, first });
}

/// The other names in the content of their sequence.
fn alt_names(out: &mut Out, sequence: &[u8]) -> Result<List<AltName>, u32> {
    let names = name::other_names(sequence)?;
    let first = out.place::<AltName>(names.len());
    for (i, (kind, e)) in names.iter().enumerate() {
        let value = match *kind {
            OTHER_NAME => {
                let mut r = e.inside();
                let oid = x509::read_oid(&mut r)?;
                let inner = r.read(context(0, true)).map_err(wrong)?;
                let other = out.place(1);
                let value = OtherName { oid: out.text(&oid), value: out.blob(inner.content) };
                out.put(other, value);
                AltValue { other }
            }
            name::MAIL_NAME | name::DNS_NAME | name::URL_NAME => AltValue { text: out.wide(&name::text(0, e.content)) },
            name::REGISTERED_ID => AltValue { oid: out.text(&oid::text(e.content).ok_or(CRYPT_E_ASN1_BADTAG)?) },
            _ => AltValue { blob: out.blob(e.content) },
        };
        // Windows counts from 1.
        out.put(first.wrapping_add(i), AltName { kind: u32::from(*kind) + 1, value });
    }
    Ok(List { count: names.len() as u32, first })
}

fn blob_of(out: &mut Out, make: impl FnOnce(&mut Out) -> Blob) {
    let at = out.place(1);
    let blob = make(out);
    out.put(at, blob);
}

/// CRYPT_DECODE_NO_SIGNATURE_BYTE_REVERSAL_FLAG.
const SIGNATURE_AS_IT_IS: u32 = 8;

/// Writes the structure for `bytes`.
fn decode(kind: Kind, bytes: &[u8], flags: u32, out: &mut Out) -> Result<(), u32> {
    let mut r = Reader::new(bytes);
    match kind {
        Kind::Cert => {
            let s = Signed::parse(bytes)?;
            // The lowest byte first, as CryptoAPI has signatures.
            let mut signature = s.signature.0.to_vec();
            if flags & SIGNATURE_AS_IT_IS == 0 {
                signature.reverse();
            }
            let at = out.place(1);
            let info = SignedContent { content: out.blob(s.content.raw), algorithm: layout::algorithm(out, &s.algorithm), signature: out.bits((&signature, s.signature.1)) };
            out.put(at, info);
        }
        Kind::CertToBeSigned => layout::cert(out, bytes)?,
        Kind::Extensions => {
            let all: Vec<Extension> = x509::read_extensions(bytes)?;
            let at = out.place(1);
            let list = layout::extensions(out, &all);
            out.put(at, list);
        }
        Kind::Name { unicode } => names(out, &name::parts(bytes)?, unicode),
        Kind::KeyInfo => {
            let key = KeyInfo::read(&mut r)?;
            let at = out.place(1);
            let info = layout::key(out, &key);
            out.put(at, info);
        }
        Kind::AuthorityKey => {
            let key = AuthorityKey::parse(bytes)?;
            let at = out.place(1);
            let issuer = if key.issuer.is_empty() { List { count: 0, first: core::ptr::null() } } else { alt_names(out, &crate::der::element(der::SEQUENCE, &[key.issuer]))? };
            let info = AuthorityKeyInfo { key: out.blob(key.key.unwrap_or_default()), issuer, serial: out.number(key.serial) };
            out.put(at, info);
        }
        Kind::AltName => {
            let at = out.place(1);
            let list = alt_names(out, bytes)?;
            out.put(at, list);
        }
        Kind::Constraints => {
            let (authority, path) = x509::read_constraints(bytes)?;
            let at = out.place(1);
            out.put(at, Constraints { authority: authority.into(), limited: path.is_some().into(), path: path.unwrap_or(0) });
        }
        Kind::KeyUsage | Kind::Bits => {
            let bits = r.bits().map_err(wrong)?;
            let at = out.place(1);
            let info = out.bits(bits);
            out.put(at, info);
        }
        Kind::RsaKey => {
            let mut r = r.within(der::SEQUENCE).map_err(wrong)?;
            let (modulus, exponent) = (r.unsigned().map_err(wrong)?, r.unsigned().map_err(wrong)?);
            if exponent.len() > 4 {
                return Err(CRYPT_E_ASN1_LARGE);
            }
            let at = out.place(1);
            let exponent = exponent.iter().fold(0, |n, &b| n << 8 | u32::from(b));
            out.put(at, RsaBlob { bits: modulus.len() as u32 * 8, exponent, ..RsaBlob::PUBLIC });
            out.slice(&modulus.iter().rev().copied().collect::<Vec<u8>>());
        }
        Kind::Integer => {
            let n = x509::read_int(&mut r)?;
            let at = out.place(1);
            out.put(at, n);
        }
        Kind::BigInteger { unsigned } => {
            let n = r.read(der::INTEGER).map_err(wrong)?.content;
            blob_of(out, |out| out.number(if unsigned && n.len() > 1 && n[0] == 0 { &n[1..] } else { n }));
        }
        Kind::Octets => {
            let e = r.read(der::OCTET_STRING).map_err(wrong)?;
            blob_of(out, |out| out.blob(e.content));
        }
        Kind::Usage => {
            layout::usage(out, &x509::read_oids(bytes)?);
        }
        Kind::EccSignature => {
            let mut r = r.within(der::SEQUENCE).map_err(wrong)?;
            let both = [r.unsigned().map_err(wrong)?, r.unsigned().map_err(wrong)?];
            let at = out.place::<Blob>(2);
            for (i, n) in both.into_iter().enumerate() {
                let blob = out.number(n);
                out.put(at.wrapping_add(i), blob);
            }
        }
        Kind::Identifier => {
            let oid = x509::read_oid(&mut r)?;
            let at = out.place(1);
            let text = out.text(&oid);
            out.put(at, text);
        }
        Kind::AnyString { unicode } => {
            let e = r.any().map_err(wrong)?;
            let at = out.place(1);
            let (kind, value) = value(out, &e, unicode);
            out.put(at, NameValue { kind, value });
        }
    }
    Ok(())
}

/// The key of a certificate as CryptoAPI takes it.
pub fn rsa_blob(key: &KeyInfo) -> Result<Vec<u8>, u32> {
    if key.algorithm.oid != oid::RSA {
        return Err(NTE_BAD_ALGID);
    }
    let make = |out: &mut Out| decode(Kind::RsaKey, key.key.0, 0, out);
    // SAFETY: only measured.
    let mut measure = unsafe { Out::new(core::ptr::null_mut(), 0) };
    make(&mut measure)?;
    Ok(owned(make)?.iter().flat_map(|w| w.to_le_bytes()).take(measure.used()).collect())
}

const ALLOC: u32 = 0x8000;

/// CRYPT_DECODE_PARA, and CRYPT_ENCODE_PARA alike.
#[repr(C)]
pub struct Memory {
    size: u32,
    alloc: Option<unsafe extern "system" fn(usize) -> *mut c_void>,
    _free: usize,
}

/// Memory for the caller, by its own function or LocalAlloc.
///
/// # Safety
/// `para` is null or the caller's.
pub unsafe fn memory(para: *const Memory, bytes: usize) -> Result<*mut u8, u32> {
    // SAFETY: the caller's word.
    let p = unsafe {
        match para.as_ref().and_then(|p| p.alloc) {
            Some(alloc) => alloc(bytes),
            None => LocalAlloc(0, bytes),
        }
    };
    if p.is_null() { Err(E_OUTOFMEMORY) } else { Ok(p.cast()) }
}

/// # Safety
/// As [`CryptDecodeObjectEx`].
unsafe fn give(structure: *const u8, encoded: &[u8], flags: u32, para: *const Memory, out: *mut u8, size: *mut u32) -> Result<(), u32> {
    // SAFETY: the caller's word, for all of it.
    unsafe {
        let kind = Kind::new(structure).ok_or(ERROR_FILE_NOT_FOUND)?;
        let size = size.as_mut().ok_or(E_INVALIDARG)?;
        let mut measure = Out::new(core::ptr::null_mut(), 0);
        decode(kind, encoded, flags, &mut measure)?;
        let need = measure.used();
        if flags & ALLOC != 0 {
            let place = memory(para, need)?;
            decode(kind, encoded, flags, &mut Out::new(place, need))?;
            (out as *mut *mut u8).write_unaligned(place);
        } else if !out.is_null() {
            if (*size as usize) < need {
                *size = need as u32;
                return Err(ERROR_MORE_DATA);
            }
            decode(kind, encoded, flags, &mut Out::new(out, need))?;
        }
        *size = need as u32;
        Ok(())
    }
}

/// # Safety
/// `structure` is a number or a string, `encoded` has `len` bytes, `para` is
/// null or the caller's, `size` the room at `out`, or `out` gets the place
/// of new memory (CRYPT_DECODE_ALLOC_FLAG).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptDecodeObjectEx(
    _encoding: u32,
    structure: *const u8,
    encoded: *const u8,
    len: u32,
    flags: u32,
    para: *const Memory,
    out: *mut u8,
    size: *mut u32,
) -> i32 {
    // SAFETY: the caller's word.
    done(unsafe { give(structure, bytes(encoded, len), flags, para, out, size) })
}

/// # Safety
/// As [`CryptDecodeObjectEx`], without new memory.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptDecodeObject(_encoding: u32, structure: *const u8, encoded: *const u8, len: u32, flags: u32, out: *mut u8, size: *mut u32) -> i32 {
    // SAFETY: the caller's word.
    done(unsafe { give(structure, bytes(encoded, len), flags & !ALLOC, core::ptr::null(), out, size) })
}
