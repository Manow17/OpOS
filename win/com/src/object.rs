//! Objects with several interfaces, and IUnknown for all of them.

use crate::{E_INVALIDARG, E_NOINTERFACE, E_POINTER, Guid, S_OK, guid};
use core::ffi::c_void;
use core::sync::atomic::{AtomicU32, Ordering};

pub const IID_IUNKNOWN: Guid = guid("00000000-0000-0000-C000-000000000046");

/// The head of every interface's table.
#[repr(C)]
pub struct Unknown {
    pub query: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32,
    pub add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    pub release: unsafe extern "system" fn(*mut c_void) -> u32,
}

/// What an interface pointer points to: its table, then the object it is
/// a face of. Tables are `#[repr(C)]` structs that begin with [`Unknown`].
#[repr(C)]
pub struct Face<V: 'static> {
    pub table: &'static V,
    pub object: *const Head,
}

/// The first field of every object: its count and what `query` answers.
/// A new object's count is 1, its creator's.
#[repr(C)]
pub struct Head {
    pub refs: AtomicU32,
    pub kind: &'static Kind,
}

/// What the objects of one type have in common.
pub struct Kind {
    /// Each IID the object answers and the offset of its [`Face`] in the
    /// object. The first answers IUnknown too, whichever face is asked, so
    /// an object has one identity.
    pub faces: &'static [(Guid, usize)],
    /// Drops and frees the object: called once, when its count reaches 0.
    pub destroy: unsafe fn(*mut Head),
}

/// The start of every interface's table.
pub const UNKNOWN: Unknown = Unknown { query, add_ref, release };

/// The object that interface pointer `this` is a face of.
///
/// # Safety
/// `this` points to a [`Face`] of a living object.
unsafe fn object(this: *mut c_void) -> *const Head {
    // SAFETY: the caller's word; the table's type does not change where the
    // object's pointer lies.
    unsafe { (*(this as *const Face<Unknown>)).object }
}

/// IUnknown::QueryInterface.
///
/// # Safety
/// `this` points to a [`Face`] of a living object; `iid` is null or a GUID;
/// `out` is null or writable.
pub unsafe extern "system" fn query(this: *mut c_void, iid: *const Guid, out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller's pointers, checked for null; the offsets in
    // `faces` are those of faces inside the object.
    unsafe {
        out.write(core::ptr::null_mut());
        if iid.is_null() {
            return E_INVALIDARG;
        }
        let (iid, head) = (*iid, object(this));
        let mut faces = (*head).kind.faces.iter();
        let Some(&(_, offset)) = faces.find(|f| f.0 == iid || iid == IID_IUNKNOWN) else { return E_NOINTERFACE };
        add_ref(this);
        out.write(head.byte_add(offset) as *mut c_void);
    }
    S_OK
}

/// IUnknown::AddRef: the new count.
///
/// # Safety
/// `this` points to a [`Face`] of a living object.
pub unsafe extern "system" fn add_ref(this: *mut c_void) -> u32 {
    // SAFETY: the caller's word.
    unsafe { (*object(this)).refs.fetch_add(1, Ordering::Relaxed) + 1 }
}

/// IUnknown::Release: the new count; at 0 the object is gone.
///
/// # Safety
/// `this` points to a [`Face`] of a living object, and the caller gives up
/// one reference it holds.
pub unsafe extern "system" fn release(this: *mut c_void) -> u32 {
    // SAFETY: the caller's word. Whoever takes the count to 0 is the last
    // to know the object, and has seen what the others did to it (AcqRel).
    unsafe {
        let head = object(this);
        let left = (*head).refs.fetch_sub(1, Ordering::AcqRel) - 1;
        if left == 0 {
            ((*head).kind.destroy)(head.cast_mut());
        }
        left
    }
}
