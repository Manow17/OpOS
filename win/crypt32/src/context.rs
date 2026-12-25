//! Certificate contexts: what a CERT_CONTEXT pointer points to, how long it
//! lives, and the stores that hold it.
//!
//! A [`Node`] is a context. One made by itself has users only; one in a
//! store stays while the store has it or somebody uses it, and gives the
//! same pointer each time it is asked for. A collection holds no nodes:
//! what it gives out is a link to a member's node, sharing its bytes and
//! properties but naming the collection as its store.
//!
//! A store lives while a handle is open or one of its contexts is in use.
//! Everything in here runs under the lock (`sys::locked`).

use crate::layout::{self, CertInfo};
use crate::out;
use crate::sys::*;
use crate::x509::{Cert, wrong};
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::cell::UnsafeCell;
use core::ptr::null_mut;
use opos_crypto::der::{Reader, SEQUENCE};

/// CERT_CONTEXT.
#[repr(C)]
pub struct Context {
    pub encoding: u32,
    pub encoded: *const u8,
    pub len: u32,
    pub info: *const CertInfo,
    pub store: *mut Store,
}

/// What a context and the links to it share.
pub struct Shared {
    encoded: Vec<u8>,
    info: Vec<u64>,
    /// Numbers and values, the last one set first.
    properties: UnsafeCell<Vec<(u32, Vec<u8>)>>,
}

#[repr(C)]
pub struct Node {
    pub context: Context,
    pub shared: Arc<Shared>,
    users: u32,
    /// Its store still has it.
    held: bool,
    /// What a collection's link links to.
    origin: *mut Node,
}

pub struct Member {
    pub store: *mut Store,
    /// New certificates may go there.
    pub add: bool,
    pub priority: u32,
}

pub enum Kind {
    Memory,
    /// One of Windows' own by name. OpOS keeps no certificates of its own,
    /// so it is empty and stays so.
    System,
    Collection(Vec<Member>),
}

pub struct Store {
    pub kind: Kind,
    /// The last one added first; what was deleted while in use as well.
    nodes: Vec<*mut Node>,
    handles: u32,
    users: u32,
}

impl Shared {
    /// What stands behind the certificate is no part of it (crtrust.c).
    fn new(encoded: &[u8]) -> Result<Arc<Shared>, u32> {
        let encoded = Reader::new(encoded).read(SEQUENCE).map_err(wrong)?.raw;
        let info = out::owned(|out| layout::cert(out, encoded))?;
        Ok(Arc::new(Shared { encoded: encoded.into(), info, properties: UnsafeCell::new(Vec::new()) }))
    }

    pub fn encoded(&self) -> &[u8] {
        &self.encoded
    }

    /// The certificate; it was read once already, so this does not fail.
    pub fn cert(&self) -> Option<Cert<'_>> {
        Cert::parse(&self.encoded).ok()
    }

    #[expect(clippy::mut_from_ref, reason = "guarded by the lock")]
    pub fn properties(&self) -> &mut Vec<(u32, Vec<u8>)> {
        // SAFETY: only under the lock, and no caller keeps it while another
        // asks for it.
        unsafe { &mut *self.properties.get() }
    }

    fn copy(&self) -> Result<Arc<Shared>, u32> {
        let new = Shared::new(&self.encoded)?;
        *new.properties() = self.properties().clone();
        Ok(new)
    }
}

/// Whether both are the same certificate: issuer and number say so.
fn same(a: &Shared, b: &Shared) -> bool {
    a.encoded == b.encoded || matches!((a.cert(), b.cert()), (Some(a), Some(b)) if a.issuer == b.issuer && a.serial == b.serial)
}

fn node(shared: Arc<Shared>, encoding: u32, store: *mut Store) -> *mut Node {
    let context = Context { encoding, encoded: shared.encoded.as_ptr(), len: shared.encoded.len() as u32, info: shared.info.as_ptr().cast(), store };
    Box::into_raw(Box::new(Node { context, shared, users: 0, held: false, origin: null_mut() }))
}

/// A context of its own, in use once.
pub fn create(encoded: &[u8], encoding: u32) -> Result<*mut Node, u32> {
    let n = node(Shared::new(encoded)?, encoding, null_mut());
    // SAFETY: just made.
    unsafe { take(n) };
    Ok(n)
}

/// One more user of a context.
///
/// # Safety
/// `n` is a node; under the lock.
pub unsafe fn take(n: *mut Node) -> *mut Node {
    // SAFETY: the caller's word; its store lives as long as it does.
    unsafe {
        (*n).users += 1;
        if (*n).users == 1 && !(*n).context.store.is_null() {
            (*(*n).context.store).users += 1;
        }
    }
    n
}

/// One user less.
///
/// # Safety
/// `n` is null or a node that the caller uses; under the lock.
pub unsafe fn release(n: *mut Node) {
    if n.is_null() {
        return;
    }
    // SAFETY: the caller's word. Nobody has the node once it is freed: it
    // is out of its store's list, and it has no users.
    unsafe {
        (*n).users -= 1;
        if (*n).users > 0 {
            return;
        }
        let (store, origin) = ((*n).context.store, (*n).origin);
        if !(*n).held {
            if !store.is_null() {
                (*store).nodes.retain(|&other| other != n);
            }
            drop(Box::from_raw(n));
        }
        release(origin);
        if !store.is_null() {
            (*store).users -= 1;
            end(store);
        }
    }
}

// ---------------------------------------------------------- stores ----

pub fn open(kind: Kind) -> *mut Store {
    Box::into_raw(Box::new(Store { kind, nodes: Vec::new(), handles: 1, users: 0 }))
}

/// One more handle of a store.
///
/// # Safety
/// `s` is an open store; under the lock.
pub unsafe fn reopen(s: *mut Store) {
    // SAFETY: the caller's word.
    unsafe { (*s).handles += 1 }
}

/// Closes a handle; whether nothing of the store is in use any more.
///
/// # Safety
/// `s` is an open store; under the lock.
pub unsafe fn close(s: *mut Store) -> bool {
    // SAFETY: the caller's word.
    unsafe {
        (*s).handles -= 1;
        let quiet = (*s).users == 0 || (*s).handles > 0;
        end(s);
        quiet
    }
}

/// Frees the store if nobody has it any more.
///
/// # Safety
/// `s` is a store; under the lock.
unsafe fn end(s: *mut Store) {
    // SAFETY: the caller's word. Without users no node of it is in use.
    unsafe {
        if (*s).handles > 0 || (*s).users > 0 {
            return;
        }
        let store = Box::from_raw(s);
        store.nodes.iter().for_each(|&n| drop(Box::from_raw(n)));
        if let Kind::Collection(members) = &store.kind {
            members.iter().for_each(|m| {
                close(m.store);
            });
        }
    }
}

/// The nodes of a store and its members, deleted ones included.
///
/// # Safety
/// `s` is a store; under the lock.
unsafe fn all(s: *mut Store, out: &mut Vec<*mut Node>) {
    // SAFETY: the caller's word; a collection keeps its members open.
    unsafe {
        out.extend_from_slice(&(*s).nodes);
        if let Kind::Collection(members) = &(*s).kind {
            members.iter().for_each(|m| all(m.store, out));
        }
    }
}

/// The first certificate behind `previous` that `wanted` wants, taken;
/// `previous` is given back. Null if there is none.
///
/// # Safety
/// `s` is a store, `previous` null or a context of it that the caller
/// uses; under the lock.
pub unsafe fn next(s: *mut Store, previous: *mut Node, mut wanted: impl FnMut(&Shared) -> bool) -> *mut Node {
    let mut nodes = Vec::new();
    // SAFETY: the caller's word; the list is not changed meanwhile.
    unsafe {
        all(s, &mut nodes);
        let from = match previous.as_ref() {
            Some(p) => {
                let origin = if p.origin.is_null() { previous } else { p.origin };
                nodes.iter().position(|&n| n == origin).map_or(nodes.len(), |i| i + 1)
            }
            None => 0,
        };
        let found = nodes[from..].iter().copied().find(|&n| (*n).held && wanted(&(*n).shared));
        let found = found.map_or(null_mut(), |n| give(s, n));
        release(previous);
        found
    }
}

/// `n` for a user of the store `s`, which has it or a member that has it.
///
/// # Safety
/// As [`next`].
unsafe fn give(s: *mut Store, n: *mut Node) -> *mut Node {
    // SAFETY: the caller's word.
    unsafe {
        take(n);
        if (*n).context.store == s {
            return n;
        }
        let link = node((*n).shared.clone(), (*n).context.encoding, s);
        (*link).origin = n;
        take(link)
    }
}

/// CERT_STORE_ADD_*.
const ADD_NEW: u32 = 1;
const ADD_USE_EXISTING: u32 = 2;
const ADD_REPLACE: u32 = 3;
const ADD_ALWAYS: u32 = 4;
const ADD_REPLACE_INHERITING: u32 = 5;
const ADD_NEWER: u32 = 6;
const ADD_NEWER_INHERITING: u32 = 7;

/// Adds a copy of `shared`; the certificate that the store then has, taken.
///
/// # Safety
/// `s` is a store; under the lock.
pub unsafe fn add(s: *mut Store, shared: &Shared, encoding: u32, how: u32) -> Result<*mut Node, u32> {
    // SAFETY: the caller's word.
    unsafe {
        let target = match &(*s).kind {
            Kind::Memory => s,
            Kind::System => return Err(E_ACCESSDENIED),
            Kind::Collection(members) => members.iter().find(|m| m.add).ok_or(E_ACCESSDENIED)?.store,
        };
        if target != s {
            let added = add(target, shared, encoding, how)?;
            let given = give(s, added);
            release(added);
            return Ok(given);
        }
        let old = (*s).nodes.iter().copied().find(|&n| (*n).held && same(&(*n).shared, shared));
        let new = shared.copy()?;
        if let Some(old) = old {
            let newer = || matches!(((*old).shared.cert(), shared.cert()), (Some(a), Some(b)) if a.not_before < b.not_before);
            match how {
                ADD_ALWAYS => {}
                ADD_NEW => return Err(CRYPT_E_EXISTS),
                ADD_NEWER | ADD_NEWER_INHERITING if !newer() => return Err(CRYPT_E_EXISTS),
                ADD_USE_EXISTING => {
                    let has = (*old).shared.properties();
                    let more = new.properties().iter().filter(|p| !has.iter().any(|h| h.0 == p.0)).cloned().collect::<Vec<_>>();
                    has.extend(more);
                    return Ok(take(old));
                }
                ADD_REPLACE | ADD_NEWER => delete(old)?,
                ADD_REPLACE_INHERITING | ADD_NEWER_INHERITING => {
                    let has = new.properties();
                    let more = (*old).shared.properties().iter().filter(|p| !has.iter().any(|h| h.0 == p.0)).cloned().collect::<Vec<_>>();
                    has.extend(more);
                    delete(old)?;
                }
                _ => return Err(E_INVALIDARG),
            }
        } else if !(ADD_NEW..=ADD_NEWER_INHERITING).contains(&how) {
            return Err(E_INVALIDARG);
        }
        let n = node(new, encoding, s);
        (*n).held = true;
        (*s).nodes.insert(0, n);
        Ok(take(n))
    }
}

/// Takes a certificate out of its store; who uses it keeps it.
///
/// # Safety
/// `n` is a node; under the lock.
pub unsafe fn delete(n: *mut Node) -> Result<(), u32> {
    // SAFETY: the caller's word.
    unsafe {
        let n = if (*n).origin.is_null() { n } else { (*n).origin };
        if (*n).held {
            (*n).held = false;
            if (*n).users == 0 {
                (*(*n).context.store).nodes.retain(|&other| other != n);
                drop(Box::from_raw(n));
            }
        }
        Ok(())
    }
}
