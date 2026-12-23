//! Class factories: how ole32 (or a program, by itself) gets a DLL's
//! objects.

use crate::{CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_INVALIDARG, E_OUTOFMEMORY, E_POINTER, Face, Guid, Head, Kind, S_OK, UNKNOWN, Unknown, alloc, free, guid, query, release};
use core::ffi::c_void;
use core::mem::offset_of;
use core::sync::atomic::AtomicU32;

pub const IID_ICLASSFACTORY: Guid = guid("00000001-0000-0000-C000-000000000046");

/// Makes an object of a class and stores its interface `iid` in `out`
/// (never null, and null in it), or returns why not. The caller gets the
/// only reference.
pub type Create = fn(iid: &Guid, out: *mut *mut c_void) -> i32;

/// IClassFactory's table.
#[repr(C)]
pub struct FactoryTable {
    pub base: Unknown,
    pub create_instance: unsafe extern "system" fn(*mut c_void, *mut c_void, *const Guid, *mut *mut c_void) -> i32,
    pub lock_server: unsafe extern "system" fn(*mut c_void, i32) -> i32,
}

/// A class factory: one interface around a [`Create`].
#[repr(C)]
struct Factory {
    head: Head,
    face: Face<FactoryTable>,
    create: Create,
}

static TABLE: FactoryTable = FactoryTable { base: UNKNOWN, create_instance, lock_server };
static KIND: Kind = Kind { faces: &[(IID_ICLASSFACTORY, offset_of!(Factory, face))], destroy };

/// A DLL's DllGetClassObject: a class factory around the `create` that
/// `classes` has for `clsid`.
///
/// # Safety
/// `clsid` and `iid` are null or GUIDs; `out` is null or writable.
pub unsafe fn get_class_object(classes: &'static [(Guid, Create)], clsid: *const Guid, iid: *const Guid, out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller's pointers, checked for null; the new factory is
    // written whole before anything uses it.
    unsafe {
        out.write(core::ptr::null_mut());
        if clsid.is_null() || iid.is_null() {
            return E_INVALIDARG;
        }
        let Some(&(_, create)) = classes.iter().find(|c| c.0 == *clsid) else { return CLASS_E_CLASSNOTAVAILABLE };
        let factory = alloc(size_of::<Factory>()) as *mut Factory;
        if factory.is_null() {
            return E_OUTOFMEMORY;
        }
        factory.write(Factory { head: Head { refs: AtomicU32::new(1), kind: &KIND }, face: Face { table: &TABLE, object: factory as *const Head }, create });
        // The caller's reference is the one `query` adds; without the
        // interface the factory goes away here.
        let face = &raw mut (*factory).face as *mut c_void;
        let result = query(face, iid, out);
        release(face);
        result
    }
}

unsafe fn destroy(head: *mut Head) {
    // SAFETY: the count is 0; the factory came from `alloc` and has nothing
    // to drop.
    unsafe { free(head as *mut c_void) };
}

/// IClassFactory::CreateInstance. None of OpOS's classes can be part of
/// another object (`outer`).
unsafe extern "system" fn create_instance(this: *mut c_void, outer: *mut c_void, iid: *const Guid, out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: COM's rules for the caller: `this` is a factory's face, the
    // others are null or valid.
    unsafe {
        out.write(core::ptr::null_mut());
        if !outer.is_null() {
            return CLASS_E_NOAGGREGATION;
        }
        if iid.is_null() {
            return E_INVALIDARG;
        }
        let factory = (*(this as *const Face<FactoryTable>)).object as *const Factory;
        ((*factory).create)(&*iid, out)
    }
}

/// IClassFactory::LockServer: OpOS's class DLLs stay loaded in any case.
unsafe extern "system" fn lock_server(_this: *mut c_void, _lock: i32) -> i32 {
    S_OK
}
