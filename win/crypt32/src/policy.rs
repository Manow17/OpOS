//! What a chain is good for: CertVerifyCertificateChainPolicy.
//!
//! Measured on Windows 11 (crchain.c, crtrust.c): the first of the errors in
//! the order of [`ERRORS`] is told with its place; for SSL the name of a server
//! and then unknown revocation come last, and it is the uses of the server's own
//! certificate that count: what those above it allow is told by the chain, to a
//! program that asks it for a use.

use crate::chain::*;
use crate::name;
use crate::oid;
use crate::sys::*;
use crate::x509::Cert;
use alloc::vec::Vec;
use core::ffi::c_void;

const BASE: usize = 1;
const AUTHENTICODE: usize = 2;
const AUTHENTICODE_TIME: usize = 3;
const SSL: usize = 4;
const CONSTRAINTS: usize = 5;
const MICROSOFT_ROOT: usize = 7;

const CERT_E_UNTRUSTED_ROOT: u32 = 0x800B_0109;
const CERT_E_CHAINING: u32 = 0x800B_010A;
const CERT_E_CN_NO_MATCH: u32 = 0x800B_010F;
const CERT_E_WRONG_USAGE: u32 = 0x800B_0110;
const TRUST_E_BASIC_CONSTRAINTS: u32 = 0x8009_6019;
const CRYPT_E_NO_REVOCATION_CHECK: u32 = 0x8009_2012;
const CRYPT_E_REVOCATION_OFFLINE: u32 = 0x8009_2013;

// CERT_CHAIN_POLICY_*: what may be wrong.
const ANY_TIME: u32 = 1;
const ANY_CONSTRAINTS: u32 = 8;
const ANY_ROOT: u32 = 0x10;
const ANY_USAGE: u32 = 0x20;
const ANY_POLICY: u32 = 0x80;
/// Revocation that is not known: of the first certificate, of those between,
/// of the root.
const ANY_END_REVOCATION: u32 = 0x100;
const ANY_CA_REVOCATION: u32 = 0x400;
const ANY_ROOT_REVOCATION: u32 = 0x800;
const ANY_CRITICAL: u32 = 0x2000;

/// A status of a chain, the error it is, and the flag that forgives it.
const ERRORS: [(u32, u32, u32); 10] = [
    (NOT_SIGNATURE_VALID, 0x8009_6004, 0),
    (UNTRUSTED_ROOT, CERT_E_UNTRUSTED_ROOT, ANY_ROOT),
    (PARTIAL, CERT_E_CHAINING, ANY_ROOT),
    (INVALID_CONSTRAINTS, TRUST_E_BASIC_CONSTRAINTS, ANY_CONSTRAINTS),
    (UNKNOWN_CRITICAL, 0x800B_0105, ANY_CRITICAL),
    (UNKNOWN_NAME_CONSTRAINT, 0x800B_0114, 0),
    (NOT_TIME_VALID, 0x800B_0101, ANY_TIME),
    (NOT_FOR_USAGE, CERT_E_WRONG_USAGE, ANY_USAGE),
    (NO_ISSUANCE_POLICY, 0x800B_0113, ANY_POLICY),
    (REVOCATION_UNKNOWN, CRYPT_E_REVOCATION_OFFLINE, 0),
];

/// CERT_CHAIN_POLICY_PARA.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct PolicyPara {
    size: u32,
    flags: u32,
    extra: *const c_void,
}

/// CERT_CHAIN_POLICY_STATUS.
#[repr(C)]
pub struct PolicyStatus {
    size: u32,
    error: u32,
    chain: i32,
    element: i32,
    extra: *mut c_void,
}

/// SSL_EXTRA_CERT_CHAIN_POLICY_PARA.
#[repr(C)]
#[derive(Clone, Copy)]
struct SslPara {
    size: u32,
    /// 1 for a client's certificate, 2 for a server's.
    kind: u32,
    /// SECURITY_FLAG_IGNORE_*.
    checks: u32,
    server: *const u16,
}

/// Whether a certificate's name is that of the server: the same, or with a
/// star for all of the first part.
fn is_host(pattern: &[u16], host: &[u16]) -> bool {
    const DOT: u16 = b'.' as u16;
    let plain = |s: &[u16]| s.strip_suffix(&[DOT]).unwrap_or(s).iter().map(|&c| opos_rtl::nls::lower(c)).collect::<Vec<u16>>();
    let (pattern, host) = (plain(pattern), plain(host));
    match pattern.strip_prefix(&[u16::from(b'*'), DOT]) {
        // A star may stand for no whole domain (`*.test`).
        Some(rest) => rest.contains(&DOT) && host.iter().position(|&c| c == DOT).is_some_and(|i| i > 0 && host[i + 1..] == *rest),
        None => !pattern.is_empty() && pattern == host,
    }
}

fn names_host(cert: &Cert, host: &[u16]) -> bool {
    let names = name::others(cert, false, name::DNS_NAME);
    match names.is_empty() {
        true => name::attribute(cert.subject, Some(oid::COMMON_NAME)).is_some_and(|n| is_host(&n, host)),
        false => names.iter().any(|n| is_host(n, host)),
    }
}

/// Whether a certificate that names its uses names this one.
fn is_for(cert: &Cert, usage: &[u8]) -> bool {
    match cert.uses() {
        Ok(Some(uses)) => uses.iter().any(|u| u == usage || u == oid::ANY_USAGE),
        Ok(None) => true,
        Err(_) => false,
    }
}

/// An error and the element it is at: -1 for the chain as a whole.
type Verdict = Result<(), (u32, i32)>;

/// The first certificate whose revocation is not known and need be.
fn unknown_revocation(chain: &[&ChainElement], flags: u32) -> Verdict {
    for (i, trust) in chain.iter().map(|e| e.trust).enumerate() {
        let flag = match i {
            0 => ANY_END_REVOCATION,
            _ if trust.info & SELF_SIGNED != 0 => ANY_ROOT_REVOCATION,
            _ => ANY_CA_REVOCATION,
        };
        if trust.error & REVOCATION_UNKNOWN != 0 && flags & flag == 0 {
            let offline = trust.error & REVOCATION_OFFLINE != 0;
            return Err((if offline { CRYPT_E_REVOCATION_OFFLINE } else { CRYPT_E_NO_REVOCATION_CHECK }, i as i32));
        }
    }
    Ok(())
}

fn base(chain: &[&ChainElement], whole: u32, flags: u32) -> Verdict {
    for (status, error, forgiven) in ERRORS {
        if whole & status == 0 || flags & forgiven != 0 {
            continue;
        }
        if status == REVOCATION_UNKNOWN {
            unknown_revocation(chain, flags)?;
            continue;
        }
        let at = chain.iter().position(|e| e.trust.error & status != 0);
        return Err((error, at.map_or(-1, |i| i as i32)));
    }
    Ok(())
}

fn ssl(chain: &[&ChainElement], cert: &Cert, whole: u32, mut flags: u32, para: Option<SslPara>) -> Verdict {
    let checks = para.map_or(0, |p| p.checks);
    for (check, flag) in [(0x100, ANY_ROOT), (0x200, ANY_USAGE), (0x2000, ANY_TIME)] {
        if checks & check != 0 {
            flags |= flag;
        }
    }
    base(chain, whole & !REVOCATION_UNKNOWN, flags).map_err(|(e, at)| (if e == CERT_E_CHAINING { CERT_E_UNTRUSTED_ROOT } else { e }, at))?;
    let usage = match para {
        Some(SslPara { kind: 1, .. }) => oid::CLIENT,
        _ => oid::SERVER,
    };
    if flags & ANY_USAGE == 0 && !is_for(cert, usage) {
        return Err((CERT_E_WRONG_USAGE, 0));
    }
    // SAFETY: null or the program's string.
    let host = para.map_or(&[][..], |p| unsafe { wide_z(p.server) });
    if !host.is_empty() && checks & 0x1000 == 0 && !names_host(cert, host) {
        return Err((CERT_E_CN_NO_MATCH, 0));
    }
    // Here the first one's flag stands for all; SECURITY_FLAG_IGNORE_REVOCATION
    // does nothing (crtrust.c).
    if flags & ANY_END_REVOCATION != 0 { Ok(()) } else { unknown_revocation(chain, flags) }
}

/// # Safety
/// `policy` is a number, `chain` a chain context, `para` null or a
/// program's, `status` the caller's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertVerifyCertificateChainPolicy(policy: *const u8, chain: *const Chain, para: *const PolicyPara, status: *mut PolicyStatus) -> i32 {
    if chain.is_null() || status.is_null() {
        return done(Err(E_INVALIDARG));
    }
    // SAFETY: the caller's word, for all of it.
    unsafe {
        let simple = &**(*chain).chains;
        let elements: Vec<&ChainElement> = (0..simple.count as usize).map(|i| &**simple.elements.add(i)).collect();
        let Some(cert) = (*elements[0].cert).shared.cert() else { return done(Err(E_INVALIDARG)) };
        let para = if para.is_null() { None } else { Some(para.read_unaligned()) };
        let flags = para.map_or(0, |p| p.flags);
        let extra = para.map(|p| p.extra as *const SslPara).filter(|p| !p.is_null()).map(|p| p.read_unaligned());
        let whole = simple.trust.error;
        let verdict = match policy as usize {
            BASE => base(&elements, whole, flags),
            AUTHENTICODE | AUTHENTICODE_TIME => base(&elements, whole, flags).and_then(|()| {
                let usage = if policy as usize == AUTHENTICODE { oid::CODE_SIGNING } else { oid::TIME_STAMPING };
                if flags & ANY_USAGE != 0 || is_for(&cert, usage) { Ok(()) } else { Err((CERT_E_WRONG_USAGE, 0)) }
            }),
            SSL => ssl(&elements, &cert, whole, flags, extra),
            CONSTRAINTS => match elements.iter().position(|e| e.trust.error & INVALID_CONSTRAINTS != 0) {
                Some(i) => Err((TRUST_E_BASIC_CONSTRAINTS, i as i32)),
                None => Ok(()),
            },
            // OpOS knows none of Microsoft's roots.
            MICROSOFT_ROOT => Err((CERT_E_UNTRUSTED_ROOT, elements.len() as i32 - 1)),
            _ => return done(Err(ERROR_FILE_NOT_FOUND)),
        };
        let (error, element) = verdict.err().unwrap_or((0, -1));
        (*status).error = error;
        (*status).chain = if error == 0 { -1 } else { 0 };
        (*status).element = element;
    }
    1
}
