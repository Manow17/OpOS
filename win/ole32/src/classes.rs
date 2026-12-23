//! Classes: from a CLSID to the DLL that has it, its class factory and an
//! object. Only servers inside the process exist.

use crate::{apartment, nt};
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicPtr, Ordering};
use opos_com::{CLASSES, CO_E_ERRORINDLL, CO_E_NOTINITIALIZED, E_INVALIDARG, FactoryTable, Guid, IID_ICLASSFACTORY, REGDB_E_CLASSNOTREG};

const CLSCTX_INPROC_SERVER: u32 = 1;

/// A DLL's DllGetClassObject.
type GetClassObject = unsafe extern "system" fn(clsid: *const Guid, iid: *const Guid, out: *mut *mut c_void) -> i32;

/// A class that was used before. The list only grows: its DLLs stay loaded
/// (piece 8: CoFreeUnusedLibraries).
struct Server {
    clsid: Guid,
    get: GetClassObject,
    next: *const Server,
}

static SERVERS: AtomicPtr<Server> = AtomicPtr::new(null_mut());

/// The DLL (NUL-terminated) that has class `clsid`: the registry's, else
/// OpOS's own.
fn find(clsid: &Guid) -> Option<Vec<u16>> {
    let Guid { a, b, c, d } = clsid;
    let key = alloc::format!("CLSID\\{{{a:08X}-{b:04X}-{c:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}\\InprocServer32", d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7]);
    nt::class_value(&key).or_else(|| CLASSES.iter().find(|c| c.0 == *clsid).map(|c| nt::wide(c.1)))
}

/// The DllGetClassObject for class `clsid`, its DLL loaded.
fn server(clsid: &Guid) -> Result<GetClassObject, i32> {
    let first = SERVERS.load(Ordering::Acquire);
    let mut at = first.cast_const();
    // SAFETY: the list's entries are whole before they are in it, never
    // change and are never freed.
    while let Some(server) = unsafe { at.as_ref() } {
        if server.clsid == *clsid {
            return Ok(server.get);
        }
        at = server.next;
    }
    let dll = find(clsid).ok_or(REGDB_E_CLASSNOTREG)?;
    let get = nt::export(nt::load(&dll)?, c"DllGetClassObject");
    if get == 0 {
        return Err(CO_E_ERRORINDLL);
    }
    // SAFETY: COM gives the export of this name this type.
    let get: GetClassObject = unsafe { core::mem::transmute(get) };
    let new = Box::into_raw(Box::new(Server { clsid: *clsid, get, next: first }));
    // When another thread was faster, this entry is not needed: the next
    // call finds the other's or tries again.
    if SERVERS.compare_exchange(first, new, Ordering::AcqRel, Ordering::Relaxed).is_err() {
        // SAFETY: the entry never got into the list.
        drop(unsafe { Box::from_raw(new) });
    }
    Ok(get)
}

/// Interface `iid` of class `clsid`'s factory.
///
/// # Safety
/// `clsid` and `iid` are null or GUIDs; `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoGetClassObject(clsid: *const Guid, context: u32, _server: *mut c_void, iid: *const Guid, out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's pointers, checked for null.
    unsafe {
        out.write(null_mut());
        if clsid.is_null() || iid.is_null() {
            return E_INVALIDARG;
        }
        if !apartment::initialized() {
            return CO_E_NOTINITIALIZED;
        }
        if context & CLSCTX_INPROC_SERVER == 0 {
            return REGDB_E_CLASSNOTREG;
        }
        match server(&*clsid) {
            Ok(get) => get(clsid, iid, out),
            Err(result) => result,
        }
    }
}

/// A new object of class `clsid`, as its interface `iid`.
///
/// # Safety
/// `clsid` and `iid` are null or GUIDs; `outer` is null or an object;
/// `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoCreateInstance(clsid: *const Guid, outer: *mut c_void, context: u32, iid: *const Guid, out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's pointers, checked for null; the factory is used
    // while its reference is held.
    unsafe {
        out.write(null_mut());
        if iid.is_null() {
            return E_INVALIDARG;
        }
        let mut factory = null_mut();
        let result = CoGetClassObject(clsid, context, null_mut(), &IID_ICLASSFACTORY, &mut factory);
        if result < 0 {
            return result;
        }
        let table = *(factory as *const *const FactoryTable);
        let result = ((*table).create_instance)(factory, outer, iid, out);
        ((*table).base.release)(factory);
        result
    }
}
