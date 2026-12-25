//! From a certificate to its root: CertGetCertificateChain.
//!
//! Nothing is called good that was not checked. A chain is without error
//! only if every signature in it was found right (`sign`), every issuer may
//! sign certificates, and its root is one that the program itself trusts by
//! an engine with an exclusive root store: OpOS has no trusted roots of its
//! own. What cannot be checked is an error: signatures of a kind that `sign`
//! does not know, revocation if it was asked for, extensions that are
//! critical and unknown, constraints on names, policies of issuance.
//!
//! Measured on Windows 11 (crchain.c): which status stands at which element.

use crate::context::{self, Node, Store};
use crate::find;
use crate::layout::{self, List, joined};
use crate::oid;
use crate::out::owned;
use crate::sign;
use crate::sys::*;
use crate::x509::Cert;
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::ptr::{null, null_mut};

// CERT_TRUST_*, what is wrong.
pub const NOT_TIME_VALID: u32 = 1;
pub const NOT_SIGNATURE_VALID: u32 = 8;
pub const NOT_FOR_USAGE: u32 = 0x10;
pub const UNTRUSTED_ROOT: u32 = 0x20;
pub const REVOCATION_UNKNOWN: u32 = 0x40;
pub const INVALID_CONSTRAINTS: u32 = 0x400;
pub const UNKNOWN_NAME_CONSTRAINT: u32 = 0x1000;
pub const PARTIAL: u32 = 0x1_0000;
const WEAK_SIGNATURE: u32 = 0x10_0000;
pub const REVOCATION_OFFLINE: u32 = 0x0100_0000;
pub const NO_ISSUANCE_POLICY: u32 = 0x0200_0000;
pub const UNKNOWN_CRITICAL: u32 = 0x0800_0000;
// How an issuer was found, and that it is the right one.
const EXACT_MATCH: u32 = 1;
const KEY_MATCH: u32 = 2;
const NAME_MATCH: u32 = 4;
pub const SELF_SIGNED: u32 = 8;
const PREFERRED: u32 = 0x100;
const FROM_EXCLUSIVE_ROOTS: u32 = 0x2000;

/// CERT_CHAIN_REVOCATION_CHECK_*: the last certificate, all, all but the root.
/// (A root never is: nobody could revoke it.)
const CHECK_END: u32 = 0x1000_0000;
const CHECK_ALL: u32 = 0x2000_0000;
const CHECK_NOT_ROOT: u32 = 0x4000_0000;

/// More than any chain has.
const LONGEST: usize = 16;

/// CERT_TRUST_STATUS.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Trust {
    pub error: u32,
    pub info: u32,
}

/// CERT_CHAIN_ELEMENT.
#[repr(C)]
pub struct ChainElement {
    size: u32,
    pub cert: *mut Node,
    pub trust: Trust,
    revocation: *const c_void,
    issuance: *const c_void,
    pub uses: *const List<*const u8>,
    more: *const u16,
}

/// CERT_SIMPLE_CHAIN.
#[repr(C)]
pub struct SimpleChain {
    size: u32,
    pub trust: Trust,
    pub count: u32,
    pub elements: *const *const ChainElement,
    list: *const c_void,
    freshness: [u32; 2],
}

/// CERT_CHAIN_CONTEXT, and behind it what it points to.
#[repr(C)]
pub struct Chain {
    size: u32,
    trust: Trust,
    count: u32,
    pub chains: *const *const SimpleChain,
    lower_count: u32,
    lower: *const c_void,
    freshness: [u32; 2],
    flags: u32,
    id: [u32; 4],
    // Ours from here.
    users: u32,
    simple: SimpleChain,
    simple_at: *const SimpleChain,
    elements: Vec<ChainElement>,
    element_at: Vec<*const ChainElement>,
    uses: Vec<Vec<u64>>,
}

const _: () = assert!(size_of::<ChainElement>() == 56 && size_of::<SimpleChain>() == 40 && core::mem::offset_of!(Chain, users) == 72 - 4);

// --------------------------------------------------------- engines ----

/// What a program trusts besides the system, which trusts nothing.
pub struct Engine {
    /// The only roots there are for it, if it says so.
    roots: *mut Store,
    others: Vec<*mut Store>,
}

/// CERT_CHAIN_ENGINE_CONFIG; its last three were added later.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct EngineConfig {
    size: u32,
    restricted: [*mut Store; 3],
    other_count: u32,
    others: *const *mut Store,
    flags: u32,
    timeout: u32,
    cached: u32,
    modulus: u32,
    exclusive_roots: *mut Store,
    exclusive_people: *mut Store,
    exclusive_flags: u32,
}

const _: () = assert!(size_of::<EngineConfig>() == 88);

/// The engines that have a number instead of an address: the user's, the
/// computer's and the enterprise's.
const LAST_KNOWN_ENGINE: usize = 2;

/// # Safety
/// `config` is a program's with as many bytes as it says, its stores are
/// open; `out` is the caller's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertCreateCertificateChainEngine(config: *const EngineConfig, out: *mut *mut Engine) -> i32 {
    // SAFETY: the caller's word. The parts that a shorter one lacks stay zero.
    unsafe {
        let size = if config.is_null() { 0 } else { (&raw const (*config).size).read_unaligned() };
        if ![64, 80, 88].contains(&size) || out.is_null() {
            return done(Err(E_INVALIDARG));
        }
        let mut c: EngineConfig = core::mem::zeroed();
        (&raw mut c).cast::<u8>().copy_from_nonoverlapping(config.cast(), size as usize);
        let mut others: Vec<_> = (0..c.other_count as usize).map(|i| c.others.add(i).read_unaligned()).collect();
        others.extend(c.restricted);
        others.retain(|s| !s.is_null());
        locked(|| others.iter().chain(&[c.exclusive_roots]).filter(|s| !s.is_null()).for_each(|&s| context::reopen(s)));
        out.write(Box::into_raw(Box::new(Engine { roots: c.exclusive_roots, others })));
    }
    1
}

/// # Safety
/// `engine` is null, a number or an engine that the caller gives up.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertFreeCertificateChainEngine(engine: *mut Engine) {
    if engine as usize > LAST_KNOWN_ENGINE {
        // SAFETY: the caller's word.
        unsafe {
            let e = Box::from_raw(engine);
            locked(|| e.others.iter().chain(&[e.roots]).filter(|s| !s.is_null()).for_each(|&s| {
                context::close(s);
            }));
        }
    }
}

// -------------------------------------------------------- building ----

/// What a chain is asked for.
struct Request {
    time: u64,
    /// The uses, and whether one of them is enough.
    uses: Vec<Vec<u8>>,
    any_use: bool,
    issuance: bool,
    flags: u32,
}

/// CERT_USAGE_MATCH: all of the uses (0) or one of them (1).
#[repr(C)]
#[derive(Clone, Copy)]
struct UsageMatch {
    kind: u32,
    uses: List<*const u8>,
}

/// CERT_CHAIN_PARA.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Para {
    size: u32,
    usage: UsageMatch,
    issuance: UsageMatch,
    timeout: u32,
    check_freshness: i32,
    freshness: u32,
    resync: *const c_void,
    /// CERT_STRONG_SIGN_PARA: which keys and hashes are strong enough.
    strong: *const c_void,
    strong_flags: u32,
}

const _: () = assert!(size_of::<Para>() == 96);

/// The size of a CERT_CHAIN_PARA with nothing but the uses.
const SHORT_PARA: u32 = core::mem::offset_of!(Para, issuance) as u32;
const _: () = assert!(SHORT_PARA == 32);

/// All certificates of the stores, taken.
///
/// # Safety
/// The stores are open; under the lock.
unsafe fn all(stores: &[*mut Store]) -> Vec<*mut Node> {
    let mut found = Vec::new();
    for &store in stores {
        let mut last = null_mut();
        loop {
            // SAFETY: the caller's word. `next` gives its previous back, so
            // that is taken once more.
            unsafe {
                last = context::next(store, last, |_| true);
                if last.is_null() {
                    break;
                }
                found.push(context::take(last));
            }
        }
    }
    found
}

/// The certificate of a node.
///
/// # Safety
/// `node` is a certificate context in use for as long as this is.
unsafe fn cert<'a>(node: *mut Node) -> Option<Cert<'a>> {
    // SAFETY: the caller's word.
    unsafe { (*node).shared.cert() }
}

/// The issuer to go on with: one that signed `subject` before one that only
/// has the name, one that is valid now before another.
///
/// # Safety
/// The nodes are in use.
unsafe fn issuer(subject: *mut Node, from: &[*mut Node], chain: &[*mut Node], time: u64) -> Option<*mut Node> {
    // SAFETY: the caller's word.
    unsafe {
        let c = cert(subject)?;
        let encoded = (*subject).shared.encoded();
        let rank = |n: *mut Node| {
            let i = cert(n).filter(|i| find::issued(i, &c))?;
            let known = chain.iter().any(|&k| (*k).shared.encoded() == (*n).shared.encoded());
            (!known).then(|| (sign::check_certificate(encoded, &i.key).is_ok(), (i.not_before..=i.not_after).contains(&time)))
        };
        from.iter().filter_map(|&n| Some((rank(n)?, n))).reduce(|a, b| if b.0 > a.0 { b } else { a }).map(|x| x.1)
    }
}

/// How the certificate names its issuer.
fn match_kind(c: &Cert) -> u32 {
    let authority = c.extension(oid::AUTHORITY_KEY).and_then(|v| crate::x509::AuthorityKey::parse(v).ok());
    match authority {
        Some(a) if !a.serial.is_empty() => EXACT_MATCH,
        Some(a) if a.key.is_some() => KEY_MATCH,
        _ => NAME_MATCH,
    }
}

/// The extensions that are looked at here, or say nothing that matters.
fn is_known(oid: &[u8]) -> bool {
    [oid::BASIC_CONSTRAINTS, oid::KEY_USAGE, oid::EXTENDED_USAGE, oid::ALT_NAME, oid::ISSUER_ALT_NAME, oid::SUBJECT_KEY, oid::AUTHORITY_KEY].contains(&oid)
}

/// Judges every certificate of a chain, the first one first. Returns the
/// status of each and what it may be used for.
fn judge(chain: &[(Cert, &[u8])], complete: bool, trusted: bool, wanted: &Request) -> Vec<(Trust, Option<Vec<Vec<u8>>>)> {
    let mut uses: Option<Vec<Vec<u8>>> = None;
    let mut judged = Vec::new();
    for (i, (c, encoded)) in chain.iter().enumerate().rev() {
        let is_root = complete && i + 1 == chain.len();
        let mut t = Trust { error: 0, info: if is_root { NAME_MATCH | SELF_SIGNED } else { match_kind(c) } };
        if !(c.not_before..=c.not_after).contains(&wanted.time) {
            t.error |= NOT_TIME_VALID;
        }
        let issuer = if is_root { Some(c) } else { chain.get(i + 1).map(|x| &x.0) };
        if let Some(issuer) = issuer {
            match sign::check_certificate(encoded, &issuer.key) {
                Ok(()) if sign::is_weak(&issuer.key) => t.error |= WEAK_SIGNATURE | NOT_SIGNATURE_VALID,
                Ok(()) => t.info |= PREFERRED,
                Err(_) => t.error |= NOT_SIGNATURE_VALID,
            }
        }
        if sign::is_weak(&c.key) {
            t.error |= WEAK_SIGNATURE | NOT_SIGNATURE_VALID;
        }
        if is_root && trusted {
            t.info |= FROM_EXCLUSIVE_ROOTS;
        }
        if is_root && !trusted {
            t.error |= UNTRUSTED_ROOT;
        }
        // Those between this one and the last; the ones that a certificate
        // issued to its own name do not count (RFC 5280, 4.2.1.9).
        if i > 0 {
            let between = chain[1..i].iter().filter(|x| x.0.issuer != x.0.subject).count();
            match c.authority() {
                Some(path) if path.is_none_or(|p| between <= p as usize) => {}
                _ => t.error |= INVALID_CONSTRAINTS,
            }
            if c.extension(oid::NAME_CONSTRAINTS).is_some() {
                t.error |= UNKNOWN_NAME_CONSTRAINT;
            }
        }
        if c.extensions.iter().any(|e| e.critical && !is_known(&e.oid)) {
            t.error |= UNKNOWN_CRITICAL;
        }
        match c.uses() {
            Ok(Some(own)) if own.iter().any(|u| u == oid::ANY_USAGE) => {}
            Ok(Some(own)) => uses = Some(own.into_iter().filter(|u| uses.as_ref().is_none_or(|all| all.contains(u))).collect()),
            Ok(None) => {}
            Err(_) => uses = Some(Vec::new()),
        }
        if let Some(uses) = &uses {
            let mut each = wanted.uses.iter().map(|u| uses.contains(u));
            if !wanted.uses.is_empty() && !(if wanted.any_use { each.any(|u| u) } else { each.all(|u| u) }) {
                t.error |= NOT_FOR_USAGE;
            }
        }
        if wanted.issuance {
            t.error |= NO_ISSUANCE_POLICY;
        }
        let check = wanted.flags & (CHECK_ALL | CHECK_NOT_ROOT) != 0 || wanted.flags & CHECK_END != 0 && i == 0;
        if check && !is_root {
            t.error |= REVOCATION_UNKNOWN;
            // It says whom to ask, but nobody does.
            if [oid::REVOCATION_LISTS, oid::AUTHORITY_ACCESS].iter().any(|o| c.extension(o).is_some()) {
                t.error |= REVOCATION_OFFLINE;
            }
        }
        judged.push((t, uses.clone()));
    }
    judged.reverse();
    judged
}

/// # Safety
/// `node` is a certificate context, the stores are open; under the lock.
unsafe fn build(engine: Option<&Engine>, node: *mut Node, more: *mut Store, wanted: &Request) -> Result<*mut Chain, u32> {
    // SAFETY: the caller's word; every node here is in use until the end.
    unsafe {
        let mut stores = Vec::from([more, (*node).context.store]);
        if let Some(e) = engine {
            stores.push(e.roots);
            stores.extend_from_slice(&e.others);
        }
        stores.retain(|s| !s.is_null());
        let candidates = all(&stores);
        let mut nodes = Vec::from([context::take(node)]);
        let is_root = |n: *mut Node| cert(n).is_some_and(|c| c.issuer == c.subject);
        while let Some(&last) = nodes.last()
            && !is_root(last)
            && nodes.len() < LONGEST
            && let Some(next) = issuer(last, &candidates, &nodes, wanted.time)
        {
            nodes.push(context::take(next));
        }
        let last = nodes[nodes.len() - 1];
        let complete = is_root(last);
        let trusted = complete
            && engine.is_some_and(|e| {
                let roots = if e.roots.is_null() { Vec::new() } else { all(&[e.roots]) };
                let known = roots.iter().any(|&r| (*r).shared.encoded() == (*last).shared.encoded());
                roots.into_iter().for_each(|r| context::release(r));
                known
            });
        candidates.into_iter().for_each(|n| context::release(n));

        let judged = {
            let certs: Option<Vec<_>> = nodes.iter().map(|&n| Some((cert(n)?, (*n).shared.encoded()))).collect();
            certs.map(|c| judge(&c, complete, trusted, wanted))
        };
        let Some(judged) = judged else {
            nodes.into_iter().for_each(|n| context::release(n));
            return Err(E_INVALIDARG);
        };
        Ok(put_together(nodes, judged, complete, wanted.flags))
    }
}

/// Makes the program's structures of a judged chain.
fn put_together(nodes: Vec<*mut Node>, judged: Vec<(Trust, Option<Vec<Vec<u8>>>)>, complete: bool, flags: u32) -> *mut Chain {
    let mut trust = Trust { error: if complete { 0 } else { PARTIAL }, info: if complete { PREFERRED } else { 0 } };
    let (mut elements, mut uses) = (Vec::new(), Vec::new());
    for (node, (t, may)) in nodes.into_iter().zip(judged) {
        trust.error |= t.error;
        trust.info &= t.info;
        let list = may.and_then(|m| {
            owned(|out| {
                layout::usage(out, &m);
                Ok(())
            })
            .ok()
        });
        let at = list.as_ref().map_or(null(), |l| l.as_ptr().cast());
        uses.extend(list);
        elements.push(ChainElement { size: size_of::<ChainElement>() as u32, cert: node, trust: t, revocation: null(), issuance: null(), uses: at, more: null() });
    }
    let element_at: Vec<*const ChainElement> = elements.iter().map(|e| &raw const *e).collect();
    let simple =
        SimpleChain { size: size_of::<SimpleChain>() as u32, trust, count: elements.len() as u32, elements: element_at.as_ptr(), list: null(), freshness: [0; 2] };
    let mut chain = Box::new(Chain {
        size: core::mem::offset_of!(Chain, users).next_multiple_of(8) as u32,
        trust,
        count: 1,
        chains: null(),
        lower_count: 0,
        lower: null(),
        freshness: [0; 2],
        flags,
        id: [0; 4],
        users: 1,
        simple,
        simple_at: null(),
        elements,
        element_at,
        uses,
    });
    chain.simple_at = &raw const chain.simple;
    chain.chains = &raw const chain.simple_at;
    Box::into_raw(chain)
}

/// # Safety
/// `list` is a program's list.
unsafe fn list(list: List<*const u8>) -> Vec<Vec<u8>> {
    // SAFETY: the caller's word.
    unsafe { (0..list.count as usize).map(|i| bytes_z(*list.first.add(i)).to_vec()).collect() }
}

/// # Safety
/// `engine` is null, a number or an engine, `node` a certificate context,
/// `time` null for now or a FILETIME, `more` null or an open store, `para` a
/// program's with as many bytes as it says, `out` the caller's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertGetCertificateChain(
    engine: *const Engine,
    node: *mut Node,
    time: *const [u32; 2],
    more: *mut Store,
    para: *const Para,
    flags: u32,
    _reserved: *mut c_void,
    out: *mut *mut Chain,
) -> i32 {
    if node.is_null() || para.is_null() || out.is_null() {
        return done(Err(E_INVALIDARG));
    }
    // SAFETY: the caller's word, for all of it.
    unsafe {
        out.write(null_mut());
        let size = (&raw const (*para).size).read_unaligned();
        if size < SHORT_PARA {
            return done(Err(E_INVALIDARG));
        }
        let mut p: Para = core::mem::zeroed();
        (&raw mut p).cast::<u8>().copy_from_nonoverlapping(para.cast(), size_of::<Para>().min(size as usize));
        // Not looked at here, and leaving that out would say more of the
        // chain than is known.
        if !p.strong.is_null() {
            return done(Err(E_INVALIDARG));
        }
        let wanted = Request {
            time: if time.is_null() { now() } else { joined(time.read_unaligned()) },
            uses: list(p.usage.uses),
            any_use: p.usage.kind == 1,
            issuance: p.issuance.uses.count != 0,
            flags,
        };
        let engine = if engine as usize > LAST_KNOWN_ENGINE { Some(&*engine) } else { None };
        done(locked(|| build(engine, node, more, &wanted)).map(|c| out.write(c)))
    }
}

/// # Safety
/// `chain` is null or a chain context.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertDuplicateCertificateChain(chain: *mut Chain) -> *mut Chain {
    if !chain.is_null() {
        // SAFETY: the caller's word.
        locked(|| unsafe { (*chain).users += 1 });
    }
    chain
}

/// # Safety
/// `chain` is null or a chain context that the caller gives up.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertFreeCertificateChain(chain: *mut Chain) {
    if chain.is_null() {
        return;
    }
    // SAFETY: the caller's word; the last user frees it.
    locked(|| unsafe {
        (*chain).users -= 1;
        if (*chain).users == 0 {
            let chain = Box::from_raw(chain);
            chain.elements.iter().for_each(|e| context::release(e.cert));
        }
    });
}

/// CertFindChainInStore looks for certificates whose private key the user
/// has; OpOS keeps no such keys, so there are none.
///
/// # Safety
/// `previous` is null or a chain context that the caller gives up.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertFindChainInStore(_store: *mut Store, _encoding: u32, _flags: u32, _kind: u32, _para: *const c_void, previous: *mut Chain) -> *mut Chain {
    // SAFETY: the caller's word.
    unsafe { CertFreeCertificateChain(previous) };
    set_error(CRYPT_E_NOT_FOUND);
    null_mut()
}
