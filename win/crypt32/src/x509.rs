//! What is in a certificate (RFC 5280), by reference into its bytes.

use crate::oid;
use crate::sys::*;
use alloc::vec::Vec;
use opos_crypto::der::{self, Element, Reader, context};

/// The error for what is no DER.
pub fn wrong(e: der::Error) -> u32 {
    match e {
        der::Error::Short => CRYPT_E_ASN1_EOD,
        der::Error::Unexpected => CRYPT_E_ASN1_BADTAG,
    }
}

type Result<T> = core::result::Result<T, u32>;

/// An algorithm and its parameters.
#[derive(Clone)]
pub struct Algorithm<'a> {
    pub oid: Vec<u8>,
    /// The parameters' element, or nothing.
    pub parameters: &'a [u8],
}

impl<'a> Algorithm<'a> {
    pub fn read(r: &mut Reader<'a>) -> Result<Self> {
        let mut r = r.within(der::SEQUENCE).map_err(wrong)?;
        Ok(Self { oid: read_oid(&mut r)?, parameters: r.rest() })
    }
}

/// A public key and what it is for.
#[derive(Clone)]
pub struct KeyInfo<'a> {
    /// All of it.
    pub raw: &'a [u8],
    pub algorithm: Algorithm<'a>,
    pub key: (&'a [u8], u8),
}

impl<'a> KeyInfo<'a> {
    pub fn read(r: &mut Reader<'a>) -> Result<Self> {
        let whole = r.read(der::SEQUENCE).map_err(wrong)?;
        let mut r = whole.inside();
        Ok(Self { raw: whole.raw, algorithm: Algorithm::read(&mut r)?, key: r.bits().map_err(wrong)? })
    }
}

#[derive(Clone)]
pub struct Extension<'a> {
    pub oid: Vec<u8>,
    pub critical: bool,
    pub value: &'a [u8],
}

/// A signed thing: what is signed, how, and the signature.
pub struct Signed<'a> {
    pub content: Element<'a>,
    pub algorithm: Algorithm<'a>,
    pub signature: (&'a [u8], u8),
}

impl<'a> Signed<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self> {
        let mut r = Reader::new(bytes).within(der::SEQUENCE).map_err(wrong)?;
        Ok(Self { content: r.read(der::SEQUENCE).map_err(wrong)?, algorithm: Algorithm::read(&mut r)?, signature: r.bits().map_err(wrong)? })
    }
}

/// What is signed of a certificate.
pub struct Cert<'a> {
    /// 0, 1 or 2.
    pub version: u32,
    /// The number as it stands there, sign and all.
    pub serial: &'a [u8],
    pub algorithm: Algorithm<'a>,
    /// The names' elements.
    pub issuer: &'a [u8],
    pub subject: &'a [u8],
    /// FILETIMEs.
    pub not_before: u64,
    pub not_after: u64,
    pub key: KeyInfo<'a>,
    pub issuer_id: (&'a [u8], u8),
    pub subject_id: (&'a [u8], u8),
    pub extensions: Vec<Extension<'a>>,
}

impl<'a> Cert<'a> {
    /// Of the whole certificate or of only what is signed of it.
    pub fn parse(bytes: &'a [u8]) -> Result<Self> {
        let whole = Reader::new(bytes).read(der::SEQUENCE).map_err(wrong)?;
        // A certificate begins with a sequence, what is signed never does.
        let mut r = match whole.inside().read(der::SEQUENCE) {
            Ok(signed) => signed.inside(),
            Err(_) => whole.inside(),
        };
        let version = match r.optional(context(0, true)).map_err(wrong)? {
            Some(v) => read_int(&mut v.inside())? as u32,
            None => 0,
        };
        let serial = r.read(der::INTEGER).map_err(wrong)?.content;
        let algorithm = Algorithm::read(&mut r)?;
        let issuer = r.read(der::SEQUENCE).map_err(wrong)?.raw;
        let mut time = r.within(der::SEQUENCE).map_err(wrong)?;
        let (not_before, not_after) = (read_time(&mut time)?, read_time(&mut time)?);
        let subject = r.read(der::SEQUENCE).map_err(wrong)?.raw;
        let key = KeyInfo::read(&mut r)?;
        let mut unique = |n| -> Result<(&'a [u8], u8)> {
            Ok(match r.optional(context(n, false)).map_err(wrong)? {
                Some(Element { content: [unused, bytes @ ..], .. }) => (bytes, *unused & 7),
                _ => (&[][..], 0),
            })
        };
        let (issuer_id, subject_id) = (unique(1)?, unique(2)?);
        let mut extensions = Vec::new();
        if let Some(e) = r.optional(context(3, true)).map_err(wrong)? {
            extensions = read_extensions(e.content)?;
        }
        Ok(Self { version, serial, algorithm, issuer, subject, not_before, not_after, key, issuer_id, subject_id, extensions })
    }

    /// The value of the extension of that kind.
    pub fn extension(&self, oid: &[u8]) -> Option<&'a [u8]> {
        self.extensions.iter().find(|e| e.oid == oid).map(|e| e.value)
    }

    /// The key's name that the certificate gives itself.
    pub fn subject_key(&self) -> Option<&'a [u8]> {
        Reader::new(self.extension(oid::SUBJECT_KEY)?).read(der::OCTET_STRING).ok().map(|e| e.content)
    }

    /// The name of its issuer's key.
    pub fn authority_key(&self) -> Option<&'a [u8]> {
        AuthorityKey::parse(self.extension(oid::AUTHORITY_KEY)?).ok()?.key
    }

    /// What it may be used for; None for anything.
    pub fn uses(&self) -> Result<Option<Vec<Vec<u8>>>> {
        self.extension(oid::EXTENDED_USAGE).map(read_oids).transpose()
    }

    /// Whether it may sign certificates, and how many may stand between it
    /// and the last. A certificate that does not say so may not.
    pub fn authority(&self) -> Option<Option<u32>> {
        let (ca, path) = read_constraints(self.extension(oid::BASIC_CONSTRAINTS)?).ok()?;
        // keyCertSign is bit 5.
        let may = match self.extension(oid::KEY_USAGE) {
            Some(usage) => Reader::new(usage).bits().is_ok_and(|(b, _)| b.first().is_some_and(|b| b & 4 != 0)),
            None => true,
        };
        (ca && may).then_some(path)
    }
}

pub fn read_oid(r: &mut Reader) -> Result<Vec<u8>> {
    oid::text(r.read(der::OID).map_err(wrong)?.content).ok_or(CRYPT_E_ASN1_BADTAG)
}

/// A sequence of identifiers.
pub fn read_oids(bytes: &[u8]) -> Result<Vec<Vec<u8>>> {
    let mut r = Reader::new(bytes).within(der::SEQUENCE).map_err(wrong)?;
    let mut all = Vec::new();
    while !r.is_empty() {
        all.push(read_oid(&mut r)?);
    }
    Ok(all)
}

pub fn read_extensions(bytes: &[u8]) -> Result<Vec<Extension<'_>>> {
    let mut list = Reader::new(bytes).within(der::SEQUENCE).map_err(wrong)?;
    let mut all = Vec::new();
    while !list.is_empty() {
        let mut r = list.within(der::SEQUENCE).map_err(wrong)?;
        let oid = read_oid(&mut r)?;
        let critical = read_bool(&mut r)?;
        all.push(Extension { oid, critical, value: r.read(der::OCTET_STRING).map_err(wrong)?.content });
    }
    Ok(all)
}

/// A truth value that may be left out for no.
pub fn read_bool(r: &mut Reader) -> Result<bool> {
    Ok(r.optional(der::BOOLEAN).map_err(wrong)?.is_some_and(|e| e.content.iter().any(|&b| b != 0)))
}

/// A number of 32 bits.
pub fn read_int(r: &mut Reader) -> Result<i32> {
    let bytes = r.read(der::INTEGER).map_err(wrong)?.content;
    match bytes {
        [] => Err(CRYPT_E_ASN1_BADTAG),
        [first, ..] if bytes.len() <= 4 => Ok(bytes.iter().fold(if first & 0x80 != 0 { -1 } else { 0 }, |n, &b| n << 8 | i32::from(b))),
        _ => Err(CRYPT_E_ASN1_LARGE),
    }
}

/// BasicConstraints: an authority or not, and the length of its path.
pub fn read_constraints(bytes: &[u8]) -> Result<(bool, Option<u32>)> {
    let mut r = Reader::new(bytes).within(der::SEQUENCE).map_err(wrong)?;
    let ca = read_bool(&mut r)?;
    let path = if r.is_empty() { None } else { Some(read_int(&mut r)?.max(0) as u32) };
    Ok((ca, path))
}

/// AuthorityKeyIdentifier.
pub struct AuthorityKey<'a> {
    pub key: Option<&'a [u8]>,
    /// The names' element's content, and the number.
    pub issuer: &'a [u8],
    pub serial: &'a [u8],
}

impl<'a> AuthorityKey<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self> {
        let mut r = Reader::new(bytes).within(der::SEQUENCE).map_err(wrong)?;
        let key = r.optional(context(0, false)).map_err(wrong)?.map(|e| e.content);
        let issuer = r.optional(context(1, true)).map_err(wrong)?.map_or(&[][..], |e| e.content);
        let serial = r.optional(context(2, false)).map_err(wrong)?.map_or(&[][..], |e| e.content);
        Ok(Self { key, issuer, serial })
    }
}

/// UTCTime or GeneralizedTime, to the second, as a FILETIME.
fn read_time(r: &mut Reader) -> Result<u64> {
    let e = r.any().map_err(wrong)?;
    let digits = match e.tag {
        der::UTC_TIME => 12,
        der::GENERALIZED_TIME => 14,
        _ => return Err(CRYPT_E_ASN1_BADTAG),
    };
    let text = e.content.strip_suffix(b"Z").filter(|t| t.len() == digits && t.iter().all(u8::is_ascii_digit)).ok_or(CRYPT_E_ASN1_BADTAG)?;
    let (year, rest) = text.split_at(digits - 10);
    let number = |b: &[u8]| b.iter().fold(0, |n, d| n * 10 + u64::from(d - b'0'));
    let year = match number(year) {
        y if digits == 14 => y,
        y if y >= 50 => 1900 + y,
        y => 2000 + y,
    };
    let part = |i: usize| number(&rest[2 * i..2 * i + 2]);
    let (month, day, hour, minute, second) = (part(0), part(1), part(2), part(3), part(4));
    if year < 1601 || !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 || second > 59 {
        return Err(CRYPT_E_ASN1_BADTAG);
    }
    // Days since 1601-01-01: years begin in March, so February ends them.
    let (y, m) = if month > 2 { (year, month - 3) } else { (year - 1, month + 9) };
    let days = 365 * y + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + day - 1 - 584_694;
    Ok(((days * 24 + hour) * 60 + minute) * 600_000_000 + second * 10_000_000)
}
