//! Finding certificates in stores.

use crate::context::{self, Node, Shared, Store};
use crate::layout::{self, CertInfo, List, PublicKeyInfo};
use crate::name;
use crate::out::Blob;
use crate::property;
use crate::sign;
use crate::sys::*;
use crate::x509::Cert;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::ptr::null_mut;

/// The next certificate that `wanted` wants, or null and CRYPT_E_NOT_FOUND.
/// `previous` is given back.
///
/// # Safety
/// `store` is null or an open store, `previous` null or its certificate.
pub unsafe fn first(store: *mut Store, previous: *mut Node, wanted: impl FnMut(&Shared) -> bool) -> *mut Node {
    if store.is_null() {
        set_error(E_INVALIDARG);
        return null_mut();
    }
    // SAFETY: the caller's word.
    let found = locked(|| unsafe { context::next(store, previous, wanted) });
    if found.is_null() {
        set_error(CRYPT_E_NOT_FOUND);
    }
    found
}

/// A number of a program's structure (the lowest byte first) as in DER.
fn number(b: &[u8]) -> Vec<u8> {
    b.iter().rev().copied().collect()
}

/// What a certificate is compared with. The names are CERT_FIND_*'s.
enum Wanted {
    Any,
    Property(u32, Vec<u8>),
    HasProperty(u32),
    HasKey,
    Issuer(Vec<u8>),
    Subject(Vec<u8>),
    /// A part of the name as text, in lower case.
    IssuerText(Vec<u16>),
    SubjectText(Vec<u16>),
    PublicKey(Vec<u8>),
    Uses(Vec<Vec<u8>>),
    Exactly(Vec<u8>),
    IssuerAndSerial(Vec<u8>, Vec<u8>),
    IssuerOf(Vec<u8>),
}

fn lower(s: &[u16]) -> Vec<u16> {
    s.iter().map(|&c| opos_rtl::nls::lower(c)).collect()
}

fn contains(name: &[u8], part: &[u16]) -> bool {
    part.is_empty() || lower(&name::to_text(name, name::SIMPLE)).windows(part.len()).any(|w| w == part)
}

/// CERT_INFO_ISSUER_FLAG, which stands in the lower half of the kind.
const ISSUER: u32 = 4;

impl Wanted {
    /// # Safety
    /// `para` points to what `kind` takes.
    unsafe fn new(kind: u32, flags: u32, para: *const c_void) -> Option<Wanted> {
        // SAFETY: the caller's word, for all of it.
        unsafe {
            let blob = || (!para.is_null()).then(|| (para as *const Blob).read_unaligned().bytes().to_vec());
            let of_issuer = kind & 0xFFFF == ISSUER;
            let text = |s: Vec<u16>| if of_issuer { Wanted::IssuerText(lower(&s)) } else { Wanted::SubjectText(lower(&s)) };
            Some(match kind >> 16 {
                0 => Wanted::Any,
                1 => Wanted::Property(property::SHA1, blob()?),
                2 if of_issuer => Wanted::Issuer(blob()?),
                2 => Wanted::Subject(blob()?),
                4 => Wanted::Property(property::MD5, blob()?),
                5 if !para.is_null() => Wanted::HasProperty((para as *const u32).read_unaligned()),
                6 => Wanted::PublicKey(layout::encoded_key(para as *const PublicKeyInfo)?),
                7 => text(to_wide(bytes_z(para.cast()))),
                8 => text(wide_z(para.cast()).to_vec()),
                10 if flags == 0 => {
                    let list = (para as *const List<*const u8>).as_ref()?;
                    Wanted::Uses((0..list.count as usize).map(|i| bytes_z(*list.first.add(i)).to_vec()).collect())
                }
                11 if !para.is_null() => {
                    let info = (para as *const CertInfo).read_unaligned();
                    Wanted::IssuerAndSerial(info.issuer.bytes().to_vec(), number(info.serial.bytes()))
                }
                12 if !para.is_null() => Wanted::IssuerOf((*(para as *const Node)).shared.encoded().to_vec()),
                13 if !para.is_null() => Wanted::Exactly((*(para as *const Node)).shared.encoded().to_vec()),
                14 => Wanted::Property(property::SIGNATURE_HASH, blob()?),
                15 => Wanted::Property(property::KEY_IDENTIFIER, blob()?),
                16 if !para.is_null() => {
                    // CERT_ID: a kind, then the issuer and the number or a blob.
                    let blobs = (para as *const u8).add(8) as *const Blob;
                    let first = blobs.read_unaligned().bytes();
                    match (para as *const u32).read_unaligned() {
                        1 => Wanted::IssuerAndSerial(first.to_vec(), number(blobs.add(1).read_unaligned().bytes())),
                        2 => Wanted::Property(property::KEY_IDENTIFIER, first.to_vec()),
                        3 => Wanted::Property(property::SHA1, first.to_vec()),
                        _ => return None,
                    }
                }
                18 => Wanted::Property(property::PUBLIC_KEY_MD5, blob()?),
                21 => Wanted::HasKey,
                22 => Wanted::Property(property::SHA256, blob()?),
                _ => return None,
            })
        }
    }

    fn fits(&self, shared: &Shared) -> bool {
        let Some(cert) = shared.cert() else { return false };
        match self {
            Wanted::Any => true,
            Wanted::Property(id, value) => property::get(shared, *id).as_ref() == Some(value),
            Wanted::HasProperty(id) => shared.properties().iter().any(|p| p.0 == *id),
            Wanted::HasKey => shared.properties().iter().any(|p| p.0 == property::KEY_PROVIDER),
            Wanted::Issuer(name) => cert.issuer == name,
            Wanted::Subject(name) => cert.subject == name,
            Wanted::IssuerText(part) => contains(cert.issuer, part),
            Wanted::SubjectText(part) => contains(cert.subject, part),
            Wanted::PublicKey(key) => cert.key.raw == key,
            Wanted::Uses(wanted) => match cert.uses() {
                Ok(Some(uses)) => wanted.iter().all(|w| uses.contains(w)),
                Ok(None) => true,
                Err(_) => false,
            },
            Wanted::Exactly(encoded) => shared.encoded() == encoded,
            Wanted::IssuerAndSerial(issuer, serial) => cert.issuer == issuer && cert.serial == serial,
            Wanted::IssuerOf(encoded) => Cert::parse(encoded).is_ok_and(|c| issued(&cert, &c)),
        }
    }
}

/// Whether `issuer` can have issued `cert`, by their names.
pub fn issued(issuer: &Cert, cert: &Cert) -> bool {
    issuer.subject == cert.issuer && !matches!((cert.authority_key(), issuer.subject_key()), (Some(a), Some(b)) if a != b)
}

/// # Safety
/// `store` is an open store, `previous` null or its certificate, `para`
/// what the kind takes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertFindCertificateInStore(store: *mut Store, _encoding: u32, flags: u32, kind: u32, para: *const c_void, previous: *mut Node) -> *mut Node {
    // SAFETY: the caller's word.
    unsafe {
        let wanted = Wanted::new(kind, flags, para);
        first(store, previous, |s| wanted.as_ref().is_some_and(|w| w.fits(s)))
    }
}

const CHECK_SIGNATURE: u32 = 1;
const CHECK_TIME: u32 = 2;
const CHECK_REVOCATION: u32 = 4;
/// CERT_STORE_NO_CRL_FLAG: there was no list to look in.
const NO_CRL: u32 = 0x1_0000;

/// The issuer of a certificate. `checks` says what of the certificate to
/// check and keeps what failed.
///
/// # Safety
/// `store` is an open store, `subject` a certificate context, `previous`
/// null or the store's certificate, `checks` null or the caller's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertGetIssuerCertificateFromStore(store: *mut Store, subject: *const Node, previous: *mut Node, checks: *mut u32) -> *mut Node {
    // SAFETY: the caller's word.
    unsafe {
        let shared = &(*subject).shared;
        let Some(cert) = shared.cert() else {
            set_error(E_INVALIDARG);
            return null_mut();
        };
        if cert.issuer == cert.subject {
            // It is its own issuer: the checks are made, there is none else.
            if let Some(c) = checks.as_mut() {
                *c = failed(shared, &cert, *c);
            }
            context_gone(previous);
            set_error(CRYPT_E_SELF_SIGNED);
            return null_mut();
        }
        let found = first(store, previous, |s| s.cert().is_some_and(|c| issued(&c, &cert)));
        if let (Some(issuer), Some(c)) = (found.as_ref(), checks.as_mut()) {
            *c = issuer.shared.cert().map_or(*c, |i| failed(shared, &i, *c));
        }
        found
    }
}

/// # Safety
/// `node` is null or a context that the caller gives up.
unsafe fn context_gone(node: *mut Node) {
    // SAFETY: the caller's word.
    locked(|| unsafe { context::release(node) });
}

fn failed(subject: &Shared, issuer: &Cert, checks: u32) -> u32 {
    let mut left = 0;
    if checks & CHECK_SIGNATURE != 0 && sign::check_certificate(subject.encoded(), &issuer.key).is_err() {
        left |= CHECK_SIGNATURE;
    }
    if checks & CHECK_TIME != 0 && !subject.cert().is_some_and(|c| (c.not_before..=c.not_after).contains(&now())) {
        left |= CHECK_TIME;
    }
    if checks & CHECK_REVOCATION != 0 {
        left |= CHECK_REVOCATION | NO_CRL;
    }
    left
}

/// CertVerifySubjectCertificateContext: the same checks with an issuer that
/// the program has.
///
/// # Safety
/// `subject` is a certificate context, `issuer` null or another, `checks`
/// the caller's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertVerifySubjectCertificateContext(subject: *const Node, issuer: *const Node, checks: *mut u32) -> i32 {
    // SAFETY: the caller's word.
    unsafe {
        let shared = &(*subject).shared;
        let issuer = issuer.as_ref().map_or(shared, |i| &i.shared);
        let Some(cert) = issuer.cert() else { return done(Err(E_INVALIDARG)) };
        *checks = failed(shared, &cert, *checks);
    }
    1
}
