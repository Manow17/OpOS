//! The class factories. Their objects are this DLL's own kind
//! ([`crate::object`]), so `opos-com`'s factory does not serve.

use crate::object::{self, ALIVE, IUNKNOWN, Kind, Object};
use crate::*;
use core::ffi::c_void;
use core::sync::atomic::{AtomicI32, Ordering::Relaxed};
use opos_com::{CLASS_E_CLASSNOTAVAILABLE, FactoryTable, S_FALSE};

/// The classes and what their objects are.
const CLASSES: [(Guid, Kind); 4] = [
    (guid("47D4D946-62E8-11CF-93BC-444553540000"), Kind::Device { eight: false }),
    (guid("3901CC3F-84B5-4FA4-BA35-AA8172B8A09B"), Kind::Device { eight: true }),
    (guid("B0210780-89CD-11D0-AF08-00A0C925CD16"), Kind::Capture),
    (guid("FEA4300C-7959-4147-B26A-2377B9E7A91D"), Kind::Duplex),
];

pub static FACTORY: FactoryTable = FactoryTable { base: IUNKNOWN, create_instance, lock_server };

/// LockServer(TRUE) calls without their LockServer(FALSE).
static LOCKS: AtomicI32 = AtomicI32::new(0);

/// A new object's interface `iid`; without that interface no object.
unsafe fn make(kind: Kind, iid: *const Guid, out: *mut *mut c_void) -> i32 {
    let object = Object::new(kind, 0, 0);
    // SAFETY: the caller's pointers, not null; the object is new.
    unsafe {
        let code = object::give(&*object, &*iid, out);
        if code != S_OK {
            object::free(object);
        }
        code
    }
}

/// # Safety
/// COM's rules: `clsid` and `iid` are null or GUIDs; `out` is null or
/// writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllGetClassObject(clsid: *const Guid, iid: *const Guid, out: *mut *mut c_void) -> i32 {
    if clsid.is_null() || iid.is_null() || out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's word, and the check above.
    unsafe {
        out.write(core::ptr::null_mut());
        match CLASSES.iter().position(|c| c.0 == *clsid) {
            Some(class) => make(Kind::Factory { class }, iid, out),
            None => CLASS_E_CLASSNOTAVAILABLE,
        }
    }
}

/// Whether no object, factory or lock needs this DLL.
#[unsafe(no_mangle)]
pub extern "system" fn DllCanUnloadNow() -> i32 {
    if ALIVE.load(Relaxed) == 0 && LOCKS.load(Relaxed) <= 0 { S_OK } else { S_FALSE }
}

unsafe extern "system" fn create_instance(this: *mut c_void, outer: *mut c_void, iid: *const Guid, out: *mut *mut c_void) -> i32 {
    if iid.is_null() || out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: COM's rules for the caller, and the check above.
    unsafe {
        out.write(core::ptr::null_mut());
        match object::of(this).kind {
            _ if !outer.is_null() => CLASS_E_NOAGGREGATION,
            Kind::Factory { class } => make(CLASSES[class].1, iid, out),
            _ => E_INVALIDARG,
        }
    }
}

unsafe extern "system" fn lock_server(_this: *mut c_void, lock: i32) -> i32 {
    LOCKS.fetch_add(if lock != 0 { 1 } else { -1 }, Relaxed);
    S_OK
}
