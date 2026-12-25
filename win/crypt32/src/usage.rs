//! What a certificate may be used for and when, and comparing parts of them.

use crate::context::Node;
use crate::layout::{self, CertExtension, CertInfo, joined};
use crate::oid;
use crate::out::{Blob, owned};
use crate::sys::*;
use crate::x509::{read_oids};
use core::ptr::null;
use opos_crypto::der::Reader;

/// # Safety
/// `oid` is a string, `all` an array of `count`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertFindExtension(oid: *const u8, count: u32, all: *const CertExtension) -> *const CertExtension {
    if all.is_null() {
        return null();
    }
    // SAFETY: the caller's word.
    unsafe { (0..count as usize).map(|i| all.add(i)).find(|&e| bytes_z((*e).oid) == bytes_z(oid)).unwrap_or(null()) }
}

/// # Safety
/// `info` is a program's CERT_INFO.
unsafe fn extension<'a>(info: *const CertInfo, oid: &[u8]) -> Option<&'a [u8]> {
    // SAFETY: the caller's word.
    unsafe {
        let info = info.read_unaligned();
        (0..info.extension_count as usize).map(|i| *info.extensions.add(i)).find(|e| bytes_z(e.oid) == oid).map(|e| e.value.bytes())
    }
}

/// The bytes of the key usage; what the certificate does not say is no
/// error: 0 with the last error 0.
///
/// # Safety
/// `info` is a program's CERT_INFO, `out` has room for `room` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertGetIntendedKeyUsage(_encoding: u32, info: *const CertInfo, out: *mut u8, room: u32) -> i32 {
    // SAFETY: the caller's word.
    unsafe {
        out.write_bytes(0, room as usize);
        let Some(value) = extension(info, oid::KEY_USAGE) else { return done(Err(0)) };
        match Reader::new(value).bits() {
            Ok((bits, _)) => {
                let n = bits.len().min(room as usize);
                out.copy_from_nonoverlapping(bits.as_ptr(), n);
                1
            }
            Err(e) => done(Err(crate::x509::wrong(e))),
        }
    }
}

/// CERT_FIND_PROP_ONLY_ENHKEY_USAGE_FLAG: only what a program added.
const ONLY_PROPERTY: u32 = 4;
/// CERT_FIND_EXT_ONLY_ENHKEY_USAGE_FLAG.
const ONLY_EXTENSION: u32 = 2;
/// CERT_ENHKEY_USAGE_PROP_ID.
const USAGE_PROPERTY: u32 = 9;

/// The uses that a certificate names. If it names none, the list is empty
/// and the last error tells whether it may be used for anything
/// (CRYPT_E_NOT_FOUND) or for nothing (0).
///
/// # Safety
/// `node` is a certificate context, `size` the room at `out`, which may be
/// null.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertGetEnhancedKeyUsage(node: *const Node, flags: u32, out: *mut u8, size: *mut u32) -> i32 {
    // SAFETY: the caller's word.
    let uses = locked(|| unsafe {
        let shared = &(*node).shared;
        let property = shared.properties().iter().find(|p| p.0 == USAGE_PROPERTY && flags & ONLY_EXTENSION == 0).map(|p| read_oids(&p.1));
        let extension = shared.cert().filter(|_| flags & ONLY_PROPERTY == 0).and_then(|c| c.uses().transpose());
        match (property.transpose()?, extension.transpose()?) {
            // Both have to allow it.
            (Some(p), Some(mut e)) => {
                e.retain(|u| p.contains(u));
                Ok(Some(e))
            }
            (p, e) => Ok(p.or(e)),
        }
    });
    let uses = match uses {
        Ok(u) => u,
        Err(e) => return done(Err(e)),
    };
    set_error(if uses.is_some() { 0 } else { CRYPT_E_NOT_FOUND });
    let uses = uses.unwrap_or_default();
    // SAFETY: the caller's word, for all of it.
    unsafe {
        let Some(size) = size.as_mut() else { return done(Err(E_INVALIDARG)) };
        let make = |o: &mut crate::out::Out| {
            layout::usage(o, &uses);
            Ok(())
        };
        let Ok(block) = owned(make) else { return 0 };
        let need = size_of_val(&block[..]) as u32;
        if out.is_null() {
            *size = need;
            return 1;
        }
        if *size < need {
            *size = need;
            return done(Err(ERROR_MORE_DATA));
        }
        let _ = make(&mut crate::out::Out::new(out, need as usize));
    }
    1
}

/// -1 before a certificate is valid, 1 behind, 0 while it is.
///
/// # Safety
/// `time` is null for now or a FILETIME, `info` a program's CERT_INFO.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertVerifyTimeValidity(time: *const [u32; 2], info: *const CertInfo) -> i32 {
    // SAFETY: the caller's word.
    unsafe {
        let time = if time.is_null() { now() } else { joined(time.read_unaligned()) };
        let info = info.read_unaligned();
        i32::from(time > joined(info.not_after)) - i32::from(time < joined(info.not_before))
    }
}

/// # Safety
/// Both are a program's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertCompareCertificateName(_encoding: u32, a: *const Blob, b: *const Blob) -> i32 {
    // SAFETY: the caller's word.
    unsafe { i32::from((*a).bytes() == (*b).bytes()) }
}

/// A number (the lowest byte first) without the bytes that only repeat its
/// sign.
fn number(mut b: &[u8]) -> &[u8] {
    while let [rest @ .., before, last] = b
        && (*last == 0 && before & 0x80 == 0 || *last == 0xFF && before & 0x80 != 0)
    {
        b = &b[..rest.len() + 1];
    }
    b
}

/// # Safety
/// Both are a program's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertCompareIntegerBlob(a: *const Blob, b: *const Blob) -> i32 {
    // SAFETY: the caller's word.
    unsafe { i32::from(number((*a).bytes()) == number((*b).bytes())) }
}

/// Whether issuer and number are the same.
///
/// # Safety
/// Both are a program's CERT_INFO.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertCompareCertificate(_encoding: u32, a: *const CertInfo, b: *const CertInfo) -> i32 {
    // SAFETY: the caller's word.
    unsafe {
        let (a, b) = (a.read_unaligned(), b.read_unaligned());
        i32::from(a.issuer.bytes() == b.issuer.bytes() && number(a.serial.bytes()) == number(b.serial.bytes()))
    }
}
