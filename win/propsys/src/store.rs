//! PSCreateMemoryPropertyStore: an IPropertyStore that keeps its values in
//! memory and forgets them at its end.
//!
//! Measured: a key that is not there is S_OK and VT_EMPTY; an empty value
//! stays in the store and is counted; Commit has nothing to do.

use crate::key::Key;
use crate::sys::{PropVariantClear, PropVariantCopy};
use crate::value::PropVariant;
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::mem::offset_of;
use core::ptr::null_mut;
use core::sync::atomic::AtomicU32;
use opos_com::{E_INVALIDARG, E_POINTER, Face, Guid, Head, Kind, S_OK, UNKNOWN, Unknown, guid, query, release};
use opos_shelltext::Lock;

const IID_IPROPERTY_STORE: Guid = guid("886D8EEB-8CF2-4446-8D02-CDBA1DBDCF99");

#[repr(C)]
struct Table {
    base: Unknown,
    get_count: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32,
    get_at: unsafe extern "system" fn(*mut c_void, u32, *mut Key) -> i32,
    get_value: unsafe extern "system" fn(*mut c_void, *const Key, *mut PropVariant) -> i32,
    set_value: unsafe extern "system" fn(*mut c_void, *const Key, *const PropVariant) -> i32,
    commit: unsafe extern "system" fn(*mut c_void) -> i32,
}

/// The store owns what its values point to.
#[repr(C)]
struct Store {
    head: Head,
    face: Face<Table>,
    values: Lock<Vec<(Key, PropVariant)>>,
}

static TABLE: Table = Table { base: UNKNOWN, get_count, get_at, get_value, set_value, commit };
static KIND: Kind = Kind { faces: &[(IID_IPROPERTY_STORE, offset_of!(Store, face))], destroy };

/// # Safety
/// `head` is that of a store nobody holds any more.
unsafe fn destroy(head: *mut Head) {
    // SAFETY: the caller's word; made by Box::into_raw.
    let store = unsafe { Box::from_raw(head.cast::<Store>()) };
    let values = core::mem::take(&mut *store.values.lock());
    for (_, mut v) in values {
        // SAFETY: the store's own copy.
        unsafe { PropVariantClear(&mut v) };
    }
}

/// # Safety
/// `this` is the interface of a living store, which the caller holds.
unsafe fn values<'a>(this: *mut c_void) -> &'a Lock<Vec<(Key, PropVariant)>> {
    // SAFETY: the caller's word: the face knows its object.
    unsafe { &(*(*this.cast::<Face<Table>>()).object.cast::<Store>()).values }
}

unsafe extern "system" fn get_count(this: *mut c_void, out: *mut u32) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller's store and place.
    unsafe { out.write(values(this).lock().len() as u32) };
    S_OK
}

unsafe extern "system" fn get_at(this: *mut c_void, i: u32, out: *mut Key) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller's store and place.
    unsafe {
        let key = values(this).lock().get(i as usize).map(|v| v.0);
        key.map_or(E_INVALIDARG, |key| {
            out.write_unaligned(key);
            S_OK
        })
    }
}

unsafe extern "system" fn get_value(this: *mut c_void, key: *const Key, out: *mut PropVariant) -> i32 {
    if key.is_null() || out.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller's store, key and place. The copy is made under the
    // lock, for the value may go when it is free; of a program's code only
    // an object's AddRef runs there.
    unsafe {
        let key = key.read_unaligned();
        out.write(PropVariant::EMPTY);
        let values = values(this).lock();
        values.iter().find(|v| v.0 == key).map_or(S_OK, |v| PropVariantCopy(out, &v.1))
    }
}

unsafe extern "system" fn set_value(this: *mut c_void, key: *const Key, v: *const PropVariant) -> i32 {
    if key.is_null() || v.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller's store, key and value. The old value goes when the
    // lock is free again, for an object in it may end here.
    unsafe {
        let key = key.read_unaligned();
        let mut new = PropVariant::EMPTY;
        let status = PropVariantCopy(&mut new, v);
        if status < 0 {
            return status;
        }
        let mut values = values(this).lock();
        let old = match values.iter_mut().find(|v| v.0 == key) {
            Some(place) => Some(core::mem::replace(&mut place.1, new)),
            None => {
                values.push((key, new));
                None
            }
        };
        drop(values);
        if let Some(mut old) = old {
            PropVariantClear(&mut old);
        }
    }
    S_OK
}

/// The values are where they are kept.
unsafe extern "system" fn commit(_this: *mut c_void) -> i32 {
    S_OK
}

/// # Safety
/// `iid` is null or a GUID, `out` is null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PSCreateMemoryPropertyStore(iid: *const Guid, out: *mut *mut c_void) -> i32 {
    let store = Box::into_raw(Box::new(Store {
        head: Head { refs: AtomicU32::new(1), kind: &KIND },
        face: Face { table: &TABLE, object: null_mut() },
        values: Lock::new(Vec::new()),
    }));
    // SAFETY: the new store, held by one reference until it is asked for the
    // interface; the caller's pointers, which `query` checks.
    unsafe {
        (*store).face.object = store.cast::<Head>();
        let this = (&raw mut (*store).face).cast::<c_void>();
        let status = query(this, iid, out);
        release(this);
        status
    }
}
