//! Names: X.500's as text and back, and the names in a certificate.
//!
//! Measured on Windows 11 (crcert.c, crcode.c): values with `, + = " < > # ;`,
//! line ends or outer blanks stand in quotes; a certificate's simple name is
//! its CN, else OU, O or mail, else its first one; its DNS name is that among
//! its other names, else the CN; what does not fit is cut off. A name with a
//! NUL inside is given as an empty one: a program would take what stands before
//! it for all of it (crtrust.c).

use crate::context::{Node, Shared};
use crate::der;
use crate::oid;
use crate::out::{Blob, answer};
use crate::property;
use crate::sys::*;
use crate::x509::{Cert, read_oid, wrong};
use alloc::vec::Vec;
use core::ffi::c_void;
use opos_crypto::der::{Element, OCTET_STRING, Reader, SEQUENCE, SET, context};

// How a name is written: CERT_*_NAME_STR, and its flags.
pub const SIMPLE: u32 = 1;
const BY_OID: u32 = 2;
const X500: u32 = 3;
const REVERSE: u32 = 0x0200_0000;
const CRLF: u32 = 0x0800_0000;
const NO_QUOTING: u32 = 0x1000_0000;
const NO_PLUS: u32 = 0x2000_0000;
const SEMICOLON: u32 = 0x4000_0000;
/// CERT_NAME_STR_COMMA_FLAG, for reading.
const COMMA: u32 = 0x0400_0000;
/// CERT_NAME_STR_ENABLE_UTF8_UNICODE_FLAG: what is not plain becomes UTF-8.
const ENABLE_UTF8: u32 = 0x0004_0000;
/// CERT_NAME_STR_FORCE_UTF8_DIR_STR_FLAG: everything does.
const FORCE_UTF8: u32 = 0x0008_0000;

// ASN.1's kinds of strings.
const UTF8: u8 = 12;
const PRINTABLE: u8 = 19;
const IA5: u8 = 22;
const UNIVERSAL: u8 = 28;
const BMP: u8 = 30;

// CERT_RDN_*, what CERT_RDN_ATTR calls them.
pub const KIND_ENCODED: u32 = 1;
pub const KIND_IA5: u32 = 7;
pub const KIND_UNIVERSAL: u32 = 11;
pub const KIND_BMP: u32 = 12;
pub const KIND_UTF8: u32 = 13;
/// Each kind's tag.
const KINDS: [(u32, u8); 12] =
    [(2, OCTET_STRING), (3, 18), (4, PRINTABLE), (5, 20), (6, 21), (KIND_IA5, IA5), (8, 25), (9, 26), (10, 27), (KIND_UNIVERSAL, UNIVERSAL), (KIND_BMP, BMP), (KIND_UTF8, UTF8)];

/// The kind of a value with this tag.
pub fn kind_of(tag: u8) -> u32 {
    KINDS.iter().find(|k| k.1 == tag).map_or(KIND_ENCODED, |k| k.0)
}

pub fn tag_of(kind: u32) -> Option<u8> {
    KINDS.iter().find(|k| k.0 == kind).map(|k| k.1)
}

/// The attributes' short names. The first of an attribute is written, all
/// are read.
const KEYS: [(&str, &[u8]); 24] = [
    ("CN", oid::COMMON_NAME),
    ("L", b"2.5.4.7"),
    ("O", oid::ORGANIZATION),
    ("OU", oid::UNIT),
    ("E", oid::MAIL),
    ("Email", oid::MAIL),
    ("C", b"2.5.4.6"),
    ("S", b"2.5.4.8"),
    ("ST", b"2.5.4.8"),
    ("STREET", b"2.5.4.9"),
    ("T", b"2.5.4.12"),
    ("Title", b"2.5.4.12"),
    ("G", b"2.5.4.42"),
    ("GivenName", b"2.5.4.42"),
    ("I", b"2.5.4.43"),
    ("Initials", b"2.5.4.43"),
    ("SN", b"2.5.4.4"),
    ("DC", DOMAIN),
    ("SERIALNUMBER", b"2.5.4.5"),
    ("Description", b"2.5.4.13"),
    ("PostalCode", b"2.5.4.17"),
    ("POBox", b"2.5.4.18"),
    ("Phone", b"2.5.4.20"),
    ("dnQualifier", b"2.5.4.46"),
];
const DOMAIN: &[u8] = b"0.9.2342.19200300.100.1.25";

/// One attribute of a name.
pub struct Attribute<'a> {
    pub oid: Vec<u8>,
    pub value: Element<'a>,
}

impl Attribute<'_> {
    pub fn text(&self) -> Vec<u16> {
        text(self.value.tag, self.value.content)
    }
}

/// The characters of an ASN.1 string.
pub fn text(tag: u8, bytes: &[u8]) -> Vec<u16> {
    match tag {
        UTF8 => alloc::string::String::from_utf8_lossy(bytes).encode_utf16().collect(),
        BMP => bytes.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect(),
        UNIVERSAL => {
            let characters = bytes.chunks_exact(4).map(|c| char::from_u32(u32::from_be_bytes([c[0], c[1], c[2], c[3]])).unwrap_or(char::REPLACEMENT_CHARACTER));
            let mut units = [0; 2];
            characters.flat_map(|c| c.encode_utf16(&mut units).to_vec()).collect()
        }
        _ => bytes.iter().map(|&b| u16::from(b)).collect(),
    }
}

/// A name's parts, each of one attribute or more.
pub fn parts(name: &[u8]) -> Result<Vec<Vec<Attribute<'_>>>, u32> {
    let mut all = Vec::new();
    let mut r = Reader::new(name).within(SEQUENCE).map_err(wrong)?;
    while !r.is_empty() {
        let mut set = r.within(SET).map_err(wrong)?;
        let mut part = Vec::new();
        while !set.is_empty() {
            let mut a = set.within(SEQUENCE).map_err(wrong)?;
            part.push(Attribute { oid: read_oid(&mut a)?, value: a.any().map_err(wrong)? });
        }
        all.push(part);
    }
    Ok(all)
}

const QUOTE: u16 = b'"' as u16;

fn needs_quotes(s: &[u16]) -> bool {
    let blank = |c: Option<&u16>| c.is_none_or(|&c| c == u16::from(b' '));
    blank(s.first()) || blank(s.last()) || s.iter().any(|&c| u8::try_from(c).is_ok_and(|c| b",+=\"\n<>#;".contains(&c)))
}

fn write_value(out: &mut Vec<u16>, s: &[u16], how: u32) {
    if how & NO_QUOTING != 0 || !needs_quotes(s) {
        out.extend_from_slice(s);
        return;
    }
    out.push(QUOTE);
    for &c in s {
        out.push(c);
        if c == QUOTE {
            out.push(c);
        }
    }
    out.push(QUOTE);
}

/// A name as text, without a zero. What is no name is empty.
pub fn to_text(name: &[u8], how: u32) -> Vec<u16> {
    let mut parts = parts(name).unwrap_or_default();
    if how & REVERSE != 0 {
        parts.reverse();
    }
    let between = match how {
        h if h & SEMICOLON != 0 => "; ",
        h if h & CRLF != 0 => "\r\n",
        _ => ", ",
    };
    let within = if how & NO_PLUS != 0 { " " } else { " + " };
    let mut out = Vec::new();
    for (i, part) in parts.iter().enumerate() {
        for (k, a) in part.iter().enumerate() {
            if i + k > 0 {
                out.extend(if k > 0 { within } else { between }.encode_utf16());
            }
            let key = KEYS.iter().find(|key| key.1 == a.oid);
            match (how & 0xFFFF, key) {
                (SIMPLE, _) => {}
                (X500, Some((key, _))) => out.extend(key.encode_utf16()),
                (kind, _) => {
                    if kind == X500 {
                        out.extend("OID.".encode_utf16());
                    }
                    out.extend(a.oid.iter().map(|&b| u16::from(b)));
                }
            }
            if how & 0xFFFF != SIMPLE {
                out.push(u16::from(b'='));
            }
            write_value(&mut out, &a.text(), how);
        }
    }
    out
}

/// Gives text out with its zero, cut to the room; returns how long it is
/// with it.
///
/// # Safety
/// `out` is null or has room for `room` characters.
unsafe fn give<T: Copy + Default>(text: &[T], out: *mut T, room: u32) -> u32 {
    if out.is_null() || room == 0 {
        return text.len() as u32 + 1;
    }
    let n = text.len().min(room as usize - 1);
    // SAFETY: within the caller's room.
    unsafe {
        out.copy_from_nonoverlapping(text.as_ptr(), n);
        out.add(n).write(T::default());
    }
    n as u32 + 1
}

/// The name, or an empty one if it has a NUL.
fn whole(name: Vec<u16>) -> Vec<u16> {
    if name.contains(&0) { Vec::new() } else { name }
}

/// # Safety
/// `name` is the caller's blob, `out` null or has room for `room`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertNameToStrW(_encoding: u32, name: *const Blob, how: u32, out: *mut u16, room: u32) -> u32 {
    // SAFETY: the caller's word.
    unsafe { give(&whole(to_text((*name).bytes(), how)), out, room) }
}

/// # Safety
/// As [`CertNameToStrW`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertNameToStrA(_encoding: u32, name: *const Blob, how: u32, out: *mut u8, room: u32) -> u32 {
    // SAFETY: the caller's word.
    unsafe { give(&to_narrow(&whole(to_text((*name).bytes(), how))), out, room) }
}

// ------------------------------------------ a certificate's names ----

/// The kinds of other names (GeneralName's numbers).
pub const OTHER_NAME: u8 = 0;
pub const MAIL_NAME: u8 = 1;
pub const DNS_NAME: u8 = 2;
pub const DIRECTORY_NAME: u8 = 4;
pub const URL_NAME: u8 = 6;
pub const IP_ADDRESS: u8 = 7;
pub const REGISTERED_ID: u8 = 8;

/// The other names in an extension's value: the number and the element.
pub fn other_names(value: &[u8]) -> Result<Vec<(u8, Element<'_>)>, u32> {
    let mut r = Reader::new(value).within(SEQUENCE).map_err(wrong)?;
    let mut all = Vec::new();
    while !r.is_empty() {
        let e = r.any().map_err(wrong)?;
        if e.tag & 0xC0 != 0x80 {
            return Err(CRYPT_E_ASN1_BADTAG);
        }
        all.push((e.tag & 0x1F, e));
    }
    Ok(all)
}

/// The names of a kind among the other names of a certificate.
pub fn others(cert: &Cert, of_issuer: bool, kind: u8) -> Vec<Vec<u16>> {
    let value = cert.extension(if of_issuer { oid::ISSUER_ALT_NAME } else { oid::ALT_NAME });
    let names = value.and_then(|v| other_names(v).ok()).unwrap_or_default();
    names.iter().filter(|n| n.0 == kind).filter_map(|(kind, e)| if *kind == OTHER_NAME { user_name(e) } else { Some(text(IA5, e.content)) }).collect()
}

/// The user's name (UPN) that another name is.
fn user_name(e: &Element) -> Option<Vec<u16>> {
    let mut r = e.inside();
    if read_oid(&mut r).ok()? != oid::UPN {
        return None;
    }
    let value = r.within(context(0, true)).ok()?.any().ok()?;
    Some(text(value.tag, value.content))
}

/// The last attribute of that kind; of any if there is no `oid`.
pub fn attribute(name: &[u8], oid: Option<&[u8]>) -> Option<Vec<u16>> {
    let parts = parts(name).ok()?;
    parts.iter().flatten().rfind(|a| oid.is_none_or(|o| a.oid == o)).map(Attribute::text)
}

const ISSUER_FLAG: u32 = 1;

/// # Safety
/// `para` is what `kind` takes.
unsafe fn name_string(shared: &Shared, kind: u32, flags: u32, para: *const c_void) -> Option<Vec<u16>> {
    let cert = shared.cert()?;
    let of_issuer = flags & ISSUER_FLAG != 0;
    let name = if of_issuer { cert.issuer } else { cert.subject };
    let other = |kind| others(&cert, of_issuer, kind).into_iter().next();
    let simple = || {
        [oid::COMMON_NAME, oid::UNIT, oid::ORGANIZATION, oid::MAIL]
            .iter()
            .find_map(|o| attribute(name, Some(o)))
            .or_else(|| other(MAIL_NAME))
            .or_else(|| parts(name).ok()?.first()?.first().map(Attribute::text))
    };
    match kind {
        1 => other(MAIL_NAME).or_else(|| attribute(name, Some(oid::MAIL))),
        2 => {
            // SAFETY: the caller's word.
            let how = unsafe { (para as *const u32).as_ref() }.map_or(SIMPLE, |h| *h);
            Some(to_text(name, how))
        }
        // SAFETY: the caller's word.
        3 => attribute(name, (!para.is_null()).then(|| unsafe { bytes_z(para.cast()) })),
        4 => simple(),
        5 => match property::get(shared, property::FRIENDLY_NAME) {
            Some(kept) => Some(kept.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&c| c != 0).collect()),
            None => simple(),
        },
        6 => other(DNS_NAME).or_else(|| attribute(name, Some(oid::COMMON_NAME))),
        7 => other(URL_NAME),
        8 => other(OTHER_NAME),
        _ => None,
    }
}

/// # Safety
/// `node` is a certificate context, `para` what the kind takes, `out` null
/// or has room for `room` characters.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertGetNameStringW(node: *const Node, kind: u32, flags: u32, para: *const c_void, out: *mut u16, room: u32) -> u32 {
    // SAFETY: the caller's word.
    let name = locked(|| unsafe { name_string(&(*node).shared, kind, flags, para) });
    // SAFETY: the same.
    unsafe { give(&whole(name.unwrap_or_default()), out, room) }
}

/// # Safety
/// As [`CertGetNameStringW`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertGetNameStringA(node: *const Node, kind: u32, flags: u32, para: *const c_void, out: *mut u8, room: u32) -> u32 {
    // SAFETY: the caller's word.
    let name = locked(|| unsafe { name_string(&(*node).shared, kind, flags, para) });
    // SAFETY: the same.
    unsafe { give(&to_narrow(&whole(name.unwrap_or_default())), out, room) }
}

// ---------------------------------------------- text to a name ----

/// The value of an attribute as DER.
fn encode_value(oid: &[u8], s: &[u16], flags: u32) -> Vec<u8> {
    let ascii = || s.iter().map(|&c| c as u8).collect::<Vec<_>>();
    let printable = |&c: &u16| u8::try_from(c).is_ok_and(|c| c.is_ascii_alphanumeric() || b" '()+,-./:=?".contains(&c));
    let utf8 = || der::element(UTF8, &[alloc::string::String::from_utf16_lossy(s).as_bytes()]);
    if [oid::MAIL, DOMAIN].contains(&oid) && s.iter().all(|&c| c < 0x80) {
        der::element(IA5, &[&ascii()])
    } else if flags & FORCE_UTF8 != 0 {
        utf8()
    } else if s.iter().all(printable) {
        der::element(PRINTABLE, &[&ascii()])
    } else if flags & ENABLE_UTF8 != 0 {
        utf8()
    } else {
        der::element(BMP, &[&s.iter().flat_map(|c| c.to_be_bytes()).collect::<Vec<_>>()])
    }
}

fn trimmed(mut s: &[u16]) -> &[u16] {
    let blank = |c: &u16| [0x20, 9, 10, 13].contains(c);
    while let [rest @ .., last] = s
        && blank(last)
    {
        s = rest;
    }
    while let [first, rest @ ..] = s
        && blank(first)
    {
        s = rest;
    }
    s
}

/// The identifier that a key stands for.
fn key_oid(key: &[u16]) -> Option<Vec<u8>> {
    let key = alloc::string::String::from_utf16(key).ok()?;
    if let Some(k) = KEYS.iter().find(|k| k.0.eq_ignore_ascii_case(&key)) {
        return Some(k.1.to_vec());
    }
    let numbers = match key.get(..4) {
        Some(start) if start.eq_ignore_ascii_case("OID.") => &key[4..],
        _ => &key,
    };
    oid::content(numbers.as_bytes()).map(|_| numbers.as_bytes().to_vec())
}

/// The name that a text describes, or where it is wrong.
fn from_text(s: &[u16], flags: u32) -> Result<Vec<u8>, usize> {
    let is = |c: u16, of: &[u8]| u8::try_from(c).is_ok_and(|c| of.contains(&c));
    let separators: &[u8] = match flags {
        f if f & COMMA != 0 => b",",
        f if f & SEMICOLON != 0 => b";",
        f if f & CRLF != 0 => b"\r\n",
        _ => b",;",
    };
    let (mut parts, mut part) = (Vec::new(), Vec::new());
    let mut at = 0;
    while at < s.len() {
        let start = at + s[at..].iter().take_while(|&&c| is(c, b" \t\r\n")).count();
        if start == s.len() {
            break;
        }
        let equals = start + s[start..].iter().position(|&c| c == u16::from(b'=')).ok_or(start)?;
        let oid = key_oid(trimmed(&s[start..equals])).ok_or(start)?;
        at = equals + 1 + s[equals + 1..].iter().take_while(|&&c| is(c, b" \t")).count();
        let mut value = Vec::new();
        if s.get(at) == Some(&QUOTE) {
            let open = at;
            at += 1;
            loop {
                match (s.get(at), s.get(at + 1)) {
                    (Some(&QUOTE), Some(&QUOTE)) => {
                        value.push(QUOTE);
                        at += 2;
                    }
                    (Some(&QUOTE), _) => break,
                    (Some(&c), _) => {
                        value.push(c);
                        at += 1;
                    }
                    (None, _) => return Err(open),
                }
            }
            at += 1;
            at += s[at..].iter().take_while(|&&c| is(c, b" \t")).count();
        } else {
            let end = at + s[at..].iter().take_while(|&&c| !is(c, separators) && (c != u16::from(b'+') || flags & NO_PLUS != 0)).count();
            value.extend_from_slice(trimmed(&s[at..end]));
            at = end;
        }
        let kind = der::identifier(&oid).ok_or(start)?;
        part.push(der::element(SEQUENCE, &[&kind, &encode_value(&oid, &value, flags)]));
        match s.get(at) {
            Some(&c) if c == u16::from(b'+') && flags & NO_PLUS == 0 => {}
            Some(&c) if !is(c, separators) => return Err(at),
            _ => parts.push(core::mem::take(&mut part)),
        }
        at += 1;
    }
    if !part.is_empty() {
        return Err(s.len());
    }
    if flags & REVERSE != 0 {
        parts.reverse();
    }
    let sets: Vec<Vec<u8>> = parts.into_iter().map(set).collect();
    Ok(der::element(SEQUENCE, &sets.iter().map(Vec::as_slice).collect::<Vec<_>>()))
}

/// A set, which DER wants in order.
pub fn set(mut elements: Vec<Vec<u8>>) -> Vec<u8> {
    elements.sort();
    der::element(SET, &elements.iter().map(Vec::as_slice).collect::<Vec<_>>())
}

/// Reads text for both kinds of characters; where it is wrong goes to
/// `place`.
///
/// # Safety
/// `out` and `size` are as [`answer`] wants them.
unsafe fn give_name(s: &[u16], how: u32, out: *mut u8, size: *mut u32, place: impl FnOnce(Option<usize>)) -> i32 {
    let made = if [0, BY_OID, X500].contains(&(how & 0xFFFF)) { from_text(s, how) } else { Err(0) };
    place(made.as_ref().err().copied());
    match made {
        // SAFETY: the caller's word.
        Ok(name) => done(unsafe { answer(&name, out, size) }),
        Err(_) => {
            // SAFETY: the caller's word.
            unsafe { size.as_mut().map(|s| *s = 0) };
            done(Err(CRYPT_E_INVALID_X500_STRING))
        }
    }
}

/// # Safety
/// `s` is a string with its zero, `size` the room at `out` (which may be
/// null), `place` null or the caller's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertStrToNameW(_encoding: u32, s: *const u16, how: u32, _reserved: *const c_void, out: *mut u8, size: *mut u32, place: *mut *const u16) -> i32 {
    // SAFETY: the caller's word.
    unsafe { give_name(wide_z(s), how, out, size, |at| {
        place.as_mut().map(|p| *p = at.map_or(core::ptr::null(), |i| s.add(i)));
    }) }
}

/// # Safety
/// As [`CertStrToNameW`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertStrToNameA(_encoding: u32, s: *const u8, how: u32, _reserved: *const c_void, out: *mut u8, size: *mut u32, place: *mut *const u8) -> i32 {
    // SAFETY: the caller's word.
    unsafe {
        let wide = to_wide(bytes_z(s));
        give_name(&wide, how, out, size, |at| {
            place.as_mut().map(|p| *p = at.map_or(core::ptr::null(), |i| s.add(to_narrow(&wide[..i]).len())));
        })
    }
}
