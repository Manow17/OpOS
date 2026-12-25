//! The C structures of wincrypt.h to ASN.1.

use crate::decode::{AltName, Constraints, Kind, Memory, OtherName, RdnAttribute, RsaBlob, SignedContent, memory};
use crate::layout::{CertExtension, List, PublicKeyInfo, encoded_key};
use crate::name;
use crate::oid;
use crate::out::{Bits, Blob, answer};
use crate::sys::*;
use crate::{der, der::element};
use alloc::vec::Vec;
use opos_crypto::der::{BOOLEAN, INTEGER, OCTET_STRING, SEQUENCE, context};

type Result<T> = core::result::Result<T, u32>;

/// A sequence of these elements.
fn sequence(all: &[Vec<u8>]) -> Vec<u8> {
    element(SEQUENCE, &all.iter().map(Vec::as_slice).collect::<Vec<_>>())
}

/// The things a list has.
///
/// # Safety
/// It is a program's list.
unsafe fn items<T: Copy>(list: List<T>) -> impl Iterator<Item = T> {
    // SAFETY: the caller's word.
    (0..list.count as usize).map(move |i| unsafe { list.first.add(i).read_unaligned() })
}

/// # Safety
/// `oid` is a program's string.
unsafe fn identifier(oid: *const u8) -> Result<Vec<u8>> {
    // SAFETY: the caller's word.
    der::identifier(unsafe { bytes_z(oid) }).ok_or(E_INVALIDARG)
}

/// A value of a name: its bytes are in the structure as the kind says, the
/// wide kinds in UTF-16; `unicode` has all of them so.
///
/// # Safety
/// `a` is a program's.
unsafe fn string(a: &RdnAttribute, unicode: bool) -> Result<Vec<u8>> {
    // SAFETY: the caller's word.
    let bytes = unsafe { a.value.bytes() };
    if a.kind == name::KIND_ENCODED {
        return Ok(bytes.to_vec());
    }
    let tag = name::tag_of(a.kind).ok_or(E_INVALIDARG)?;
    let wide = || bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]]));
    let text = || char::decode_utf16(wide()).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER));
    Ok(match a.kind {
        name::KIND_UTF8 => element(tag, &[text().collect::<alloc::string::String>().as_bytes()]),
        name::KIND_BMP => element(tag, &[&wide().flat_map(u16::to_be_bytes).collect::<Vec<_>>()]),
        name::KIND_UNIVERSAL => element(tag, &[&text().flat_map(|c| u32::from(c).to_be_bytes()).collect::<Vec<_>>()]),
        _ if unicode => element(tag, &[&wide().map(|c| u8::try_from(c).map_err(|_| E_INVALIDARG)).collect::<Result<Vec<_>>>()?]),
        _ => element(tag, &[bytes]),
    })
}

/// # Safety
/// `a` is a program's.
unsafe fn alt_name(a: &AltName) -> Result<Vec<u8>> {
    let kind = a.kind.wrapping_sub(1) as u8;
    let tag = |constructed| context(kind, constructed);
    // SAFETY: the caller's word: the value is of its kind.
    unsafe {
        Ok(match kind {
            name::OTHER_NAME => {
                let OtherName { oid, value } = a.value.other.read_unaligned();
                element(tag(true), &[&identifier(oid)?, &element(context(0, true), &[value.bytes()])])
            }
            name::MAIL_NAME | name::DNS_NAME | name::URL_NAME => {
                let text: Result<Vec<u8>> = wide_z(a.value.text).iter().map(|&c| u8::try_from(c).ok().filter(u8::is_ascii).ok_or(E_INVALIDARG)).collect();
                element(tag(false), &[&text?])
            }
            name::DIRECTORY_NAME => element(tag(true), &[a.value.blob.bytes()]),
            name::IP_ADDRESS => element(tag(false), &[a.value.blob.bytes()]),
            name::REGISTERED_ID => element(tag(false), &[&oid::content(bytes_z(a.value.oid)).ok_or(E_INVALIDARG)?]),
            _ => return Err(E_INVALIDARG),
        })
    }
}

/// # Safety
/// `b` is a program's.
unsafe fn bits_of(b: Bits) -> (&'static [u8], u8) {
    // SAFETY: the caller's word.
    (unsafe { bytes(b.data, b.len) }, b.unused as u8 & 7)
}

/// CRYPT_ENCODE_NO_SIGNATURE_BYTE_REVERSAL_FLAG.
const SIGNATURE_AS_IT_IS: u32 = 8;

/// # Safety
/// `data` is a program's structure of that kind.
unsafe fn encode(kind: Kind, flags: u32, data: *const u8) -> Result<Vec<u8>> {
    if data.is_null() {
        return Err(E_INVALIDARG);
    }
    // SAFETY: the caller's word, for all of it.
    unsafe {
        let blob = || data.cast::<Blob>().read_unaligned().bytes();
        Ok(match kind {
            Kind::Cert => {
                let s = data.cast::<SignedContent>().read_unaligned();
                let algorithm = der::algorithm(bytes_z(s.algorithm.oid), s.algorithm.parameters.bytes()).ok_or(E_INVALIDARG)?;
                let (signature, unused) = bits_of(s.signature);
                let mut signature = signature.to_vec();
                if flags & SIGNATURE_AS_IT_IS == 0 {
                    signature.reverse();
                }
                element(SEQUENCE, &[s.content.bytes(), &algorithm, &der::bits(&signature, unused)])
            }
            Kind::Extensions => {
                let one = |e: CertExtension| -> Result<Vec<u8>> {
                    let critical = if e.critical != 0 { element(BOOLEAN, &[&[0xFF]]) } else { Vec::new() };
                    Ok(element(SEQUENCE, &[&identifier(e.oid)?, &critical, &element(OCTET_STRING, &[e.value.bytes()])]))
                };
                sequence(&items(data.cast::<List<CertExtension>>().read_unaligned()).map(one).collect::<Result<Vec<_>>>()?)
            }
            Kind::Name { unicode } => {
                let one = |a: RdnAttribute| Ok(element(SEQUENCE, &[&identifier(a.oid)?, &string(&a, unicode)?]));
                let part = |p| Ok(name::set(items(p).map(one).collect::<Result<_>>()?));
                sequence(&items(data.cast::<List<List<RdnAttribute>>>().read_unaligned()).map(part).collect::<Result<Vec<_>>>()?)
            }
            Kind::KeyInfo => encoded_key(data.cast::<PublicKeyInfo>()).ok_or(E_INVALIDARG)?,
            Kind::AltName => sequence(&items(data.cast::<List<AltName>>().read_unaligned()).map(|a| alt_name(&a)).collect::<Result<Vec<_>>>()?),
            Kind::Constraints => {
                let c = data.cast::<Constraints>().read_unaligned();
                let authority = if c.authority != 0 { element(BOOLEAN, &[&[0xFF]]) } else { Vec::new() };
                let path = if c.limited != 0 { der::unsigned(&c.path.to_be_bytes()) } else { Vec::new() };
                element(SEQUENCE, &[&authority, &path])
            }
            Kind::KeyUsage => {
                let (bytes, unused) = bits_of(data.cast::<Bits>().read_unaligned());
                let mut bytes = bytes.to_vec();
                if let Some(last) = bytes.last_mut() {
                    *last &= 0xFF << unused;
                }
                der::named_bits(&bytes)
            }
            Kind::Bits => {
                let (bytes, unused) = bits_of(data.cast::<Bits>().read_unaligned());
                der::bits(bytes, unused)
            }
            Kind::RsaKey => {
                let key = data.cast::<RsaBlob>().read_unaligned();
                if (key.kind, key.magic) != (RsaBlob::PUBLIC.kind, RsaBlob::PUBLIC.magic) || key.bits % 8 != 0 {
                    return Err(E_INVALIDARG);
                }
                let modulus = bytes(data.add(size_of::<RsaBlob>()), key.bits / 8);
                let modulus: Vec<u8> = modulus.iter().rev().copied().collect();
                element(SEQUENCE, &[&der::unsigned(&modulus), &der::unsigned(&key.exponent.to_be_bytes())])
            }
            Kind::Integer => der::int(data.cast::<i32>().read_unaligned()),
            Kind::BigInteger { unsigned } => {
                let bytes: Vec<u8> = blob().iter().rev().copied().collect();
                if unsigned { der::unsigned(&bytes) } else { element(INTEGER, &[shortest(&bytes)]) }
            }
            Kind::Octets => element(OCTET_STRING, &[blob()]),
            Kind::Usage => sequence(&items(data.cast::<List<*const u8>>().read_unaligned()).map(|o| identifier(o)).collect::<Result<Vec<_>>>()?),
            Kind::EccSignature => {
                let both = data.cast::<[Blob; 2]>().read_unaligned();
                sequence(&both.map(|b| der::unsigned(&b.bytes().iter().rev().copied().collect::<Vec<_>>())))
            }
            Kind::Identifier => identifier(data.cast::<*const u8>().read_unaligned())?,
            Kind::CertToBeSigned | Kind::AuthorityKey | Kind::AnyString { .. } => return Err(ERROR_NOT_SUPPORTED),
        })
    }
}

/// A number without the first bytes that only repeat its sign; 0 for none.
fn shortest(mut b: &[u8]) -> &[u8] {
    while let [first, second, ..] = b
        && (*first == 0 && second & 0x80 == 0 || *first == 0xFF && second & 0x80 != 0)
    {
        b = &b[1..];
    }
    if b.is_empty() { &[0] } else { b }
}

const ALLOC: u32 = 0x8000;

/// # Safety
/// `structure` is a number or a string, `data` its structure, `para` null
/// or the caller's, `size` the room at `out`, or `out` gets the place of new
/// memory (CRYPT_ENCODE_ALLOC_FLAG).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptEncodeObjectEx(_encoding: u32, structure: *const u8, data: *const u8, flags: u32, para: *const Memory, out: *mut u8, size: *mut u32) -> i32 {
    // SAFETY: the caller's word.
    let give = || unsafe {
        let made = encode(Kind::new(structure).ok_or(ERROR_FILE_NOT_FOUND)?, flags, data)?;
        if flags & ALLOC == 0 {
            return answer(&made, out, size);
        }
        let place = memory(para, made.len())?;
        place.copy_from_nonoverlapping(made.as_ptr(), made.len());
        (out as *mut *mut u8).write_unaligned(place);
        *size = made.len() as u32;
        Ok(())
    };
    done(give())
}

/// # Safety
/// As [`CryptEncodeObjectEx`], without new memory.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptEncodeObject(encoding: u32, structure: *const u8, data: *const u8, out: *mut u8, size: *mut u32) -> i32 {
    // SAFETY: passed on.
    unsafe { CryptEncodeObjectEx(encoding, structure, data, 0, core::ptr::null(), out, size) }
}
