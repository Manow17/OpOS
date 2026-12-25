//! Certificate stores: in memory, collections of others, and Windows' own by
//! name, which are here but hold nothing: OpOS brings no root certificates
//! along. A program with a list of its own is served by that.
//!
//! Adding to one of the system's stores is refused (E_ACCESSDENIED), for
//! nothing would be kept.

use crate::context::{self, Context, Kind, Member, Node, Store};
use crate::sys::*;
use core::ffi::c_void;
use core::ptr::null_mut;

const PROV_MEMORY: usize = 2;
const PROV_SYSTEM_A: usize = 9;
const PROV_SYSTEM_W: usize = 10;
const PROV_COLLECTION: usize = 11;
const PROV_SYSTEM_REGISTRY_A: usize = 12;
const PROV_SYSTEM_REGISTRY_W: usize = 13;
/// The last of the providers that have a number.
const PROV_LAST: usize = 17;

const OPEN_EXISTING: u32 = 0x4000;
/// Where a system store is: CERT_SYSTEM_STORE_LOCATION_MASK.
const LOCATION: u32 = 0x00FF_0000;
const CLOSE_CHECK: u32 = 2;
const PHYSICAL_ADD_ENABLE: u32 = 1;

/// The system stores that are always there.
const SYSTEM: [&str; 9] = ["MY", "ROOT", "CA", "TRUST", "DISALLOWED", "AUTHROOT", "TRUSTEDPUBLISHER", "TRUSTEDPEOPLE", "ADDRESSBOOK"];

fn is(name: &[u16], known: &str) -> bool {
    name.len() == known.len() && name.iter().zip(known.bytes()).all(|(&a, b)| a < 128 && (a as u8).eq_ignore_ascii_case(&b))
}

/// # Safety
/// `provider` is a number or a string, `para` what it takes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertOpenStore(provider: *const u8, _encoding: u32, _key: usize, flags: u32, para: *const c_void) -> *mut Store {
    let provider = match provider as usize {
        n @ 0..0x1_0000 => n,
        // SAFETY: the caller's word.
        _ => match unsafe { bytes_z(provider) } {
            b"Memory" => PROV_MEMORY,
            b"Collection" => PROV_COLLECTION,
            b"System" => PROV_SYSTEM_W,
            _ => 0,
        },
    };
    let opened = match provider {
        PROV_MEMORY => Ok(Kind::Memory),
        PROV_COLLECTION => Ok(Kind::Collection(alloc::vec::Vec::new())),
        PROV_SYSTEM_W | PROV_SYSTEM_REGISTRY_W | PROV_SYSTEM_A | PROV_SYSTEM_REGISTRY_A => {
            // SAFETY: the caller's word.
            let name = unsafe {
                if matches!(provider, PROV_SYSTEM_A | PROV_SYSTEM_REGISTRY_A) { to_wide(bytes_z(para.cast())) } else { wide_z(para.cast()).to_vec() }
            };
            if name.is_empty() {
                Err(E_INVALIDARG)
            } else if flags & LOCATION == 0 || flags & OPEN_EXISTING != 0 && !SYSTEM.iter().any(|s| is(&name, s)) {
                Err(ERROR_FILE_NOT_FOUND)
            } else {
                Ok(Kind::System)
            }
        }
        1..=PROV_LAST => Err(ERROR_NOT_SUPPORTED),
        _ => Err(ERROR_FILE_NOT_FOUND),
    };
    opened.map(context::open).unwrap_or_else(|e| {
        set_error(e);
        null_mut()
    })
}

/// # Safety
/// `name` is null or a string.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertOpenSystemStoreW(provider: usize, name: *const u16) -> *mut Store {
    const CURRENT_USER: u32 = 1 << 16;
    // SAFETY: passed on.
    unsafe { CertOpenStore(PROV_SYSTEM_W as *const u8, 0, provider, CURRENT_USER, name.cast()) }
}

/// # Safety
/// `name` is null or a string.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertOpenSystemStoreA(provider: usize, name: *const u8) -> *mut Store {
    // SAFETY: passed on; the caller's string.
    unsafe {
        let mut name = to_wide(bytes_z(name));
        name.push(0);
        CertOpenSystemStoreW(provider, name.as_ptr())
    }
}

/// # Safety
/// `store` is null or an open store.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertDuplicateStore(store: *mut Store) -> *mut Store {
    if !store.is_null() {
        // SAFETY: the caller's word.
        locked(|| unsafe { context::reopen(store) });
    }
    store
}

/// Certificates in use stay (CERT_CLOSE_STORE_FORCE_FLAG would free them
/// under their users' hands); with CERT_CLOSE_STORE_CHECK_FLAG that is told.
///
/// # Safety
/// `store` is null or an open store that the caller gives up.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertCloseStore(store: *mut Store, flags: u32) -> i32 {
    // SAFETY: the caller's word.
    let quiet = store.is_null() || locked(|| unsafe { context::close(store) });
    done(if quiet || flags & CLOSE_CHECK == 0 { Ok(()) } else { Err(CRYPT_E_PENDING_CLOSE) })
}

/// CertControlStore: nothing outside changes these stores, so there is
/// nothing to notice (2), to bring up to date (1) or to write back (3).
#[unsafe(no_mangle)]
pub extern "system" fn CertControlStore(_store: *mut Store, _flags: u32, control: u32, _para: *const c_void) -> i32 {
    done(match control {
        1 | 3 => Ok(()),
        _ => Err(ERROR_NOT_SUPPORTED),
    })
}

/// # Safety
/// `store` is an open store, `previous` null or its certificate, which the
/// caller gives up.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertEnumCertificatesInStore(store: *mut Store, previous: *mut Node) -> *mut Node {
    // SAFETY: the caller's word.
    unsafe { crate::find::first(store, previous, |_| true) }
}

/// Puts what was added out, or gives it back.
///
/// # Safety
/// `out` is null or the caller's; under the lock.
unsafe fn added(node: Result<*mut Node, u32>, out: *mut *mut Node) -> Result<(), u32> {
    let node = node?;
    // SAFETY: the caller's word; the node is ours.
    unsafe { if out.is_null() { context::release(node) } else { out.write_unaligned(node) } }
    Ok(())
}

/// Without a store it is only copied.
///
/// # Safety
/// `store` is null or an open store, `node` a certificate context, `out`
/// null or the caller's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertAddCertificateContextToStore(store: *mut Store, node: *const Node, how: u32, out: *mut *mut Node) -> i32 {
    if node.is_null() {
        return done(Err(E_INVALIDARG));
    }
    // SAFETY: the caller's word.
    done(locked(|| unsafe {
        let (shared, encoding) = (&(*node).shared, (*node).context.encoding);
        let node = if store.is_null() { context::create(shared.encoded(), encoding) } else { context::add(store, shared, encoding, how) };
        added(node, out)
    }))
}

/// # Safety
/// `encoded` has `len` bytes; the rest as
/// [`CertAddCertificateContextToStore`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertAddEncodedCertificateToStore(store: *mut Store, _encoding: u32, encoded: *const u8, len: u32, how: u32, out: *mut *mut Node) -> i32 {
    // SAFETY: the caller's word.
    done(locked(|| unsafe {
        let node = context::create(bytes(encoded, len), X509)?;
        if store.is_null() {
            return added(Ok(node), out);
        }
        let result = added(context::add(store, &(*node).shared, X509, how), out);
        context::release(node);
        result
    }))
}

/// # Safety
/// `node` is a certificate context that the caller gives up.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertDeleteCertificateFromStore(node: *mut Node) -> i32 {
    // SAFETY: the caller's word.
    done(locked(|| unsafe {
        let deleted = context::delete(node);
        context::release(node);
        deleted
    }))
}

// ----------------------------------------------------- collections ----

/// # Safety
/// Both are open stores.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertAddStoreToCollection(collection: *mut Store, store: *mut Store, flags: u32, priority: u32) -> i32 {
    if collection.is_null() || store.is_null() || collection == store {
        return done(Err(E_INVALIDARG));
    }
    // SAFETY: the caller's word; the collection has a handle of its own.
    done(locked(|| unsafe {
        let Kind::Collection(members) = &mut (*collection).kind else { return Err(E_INVALIDARG) };
        context::reopen(store);
        let at = members.iter().position(|m| m.priority < priority).unwrap_or(members.len());
        members.insert(at, Member { store, add: flags & PHYSICAL_ADD_ENABLE != 0, priority });
        Ok(())
    }))
}

/// # Safety
/// Both are open stores.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertRemoveStoreFromCollection(collection: *mut Store, store: *mut Store) {
    // SAFETY: the caller's word.
    locked(|| unsafe {
        if let Kind::Collection(members) = &mut (*collection).kind
            && let Some(i) = members.iter().position(|m| m.store == store)
        {
            members.remove(i);
            context::close(store);
        }
    });
}

const _: () = assert!(size_of::<Context>() == 40);
