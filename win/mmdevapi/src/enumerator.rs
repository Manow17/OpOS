//! IMMDeviceEnumerator and IMMDeviceCollection.
//!
//! Measured on Windows 11 (`wasenum.c`): a process has one enumerator,
//! whoever makes it, so here it is a static that nothing ends. A list may
//! be empty but is never an error. Each call checks its arguments in an
//! order of its own, written beside it; "cleared" means that the caller's
//! pointer is null after the failure.

use crate::device;
use crate::endpoint::{E_NOTFOUND, Endpoint, Endpoints, units};
use crate::notify;
use crate::object::{destroy, face, head, new, of};
use alloc::vec::Vec;
use core::ffi::c_void;
use core::mem::offset_of;
use core::ptr::null_mut;
use core::sync::atomic::AtomicU32;
use opos_com::{E_INVALIDARG, E_POINTER, Face, Guid, Head, Kind, S_OK, UNKNOWN, Unknown, guid, query};

const IID_IMM_DEVICE_ENUMERATOR: Guid = guid("A95664D2-9614-4F35-A746-DE8DB63617E6");
const IID_IMM_DEVICE_COLLECTION: Guid = guid("0BD7A1BE-7A1A-44DB-8397-CC5392387B5E");

const E_RENDER: i32 = 0;
const E_CAPTURE: i32 = 1;
const E_ALL: i32 = 2;
const E_COMMUNICATIONS: i32 = 2;
const DEVICE_STATEMASK_ALL: u32 = 15;

#[repr(C)]
struct EnumeratorTable {
    base: Unknown,
    enum_audio_endpoints: unsafe extern "system" fn(*mut c_void, i32, u32, *mut *mut c_void) -> i32,
    get_default_audio_endpoint: unsafe extern "system" fn(*mut c_void, i32, i32, *mut *mut c_void) -> i32,
    get_device: unsafe extern "system" fn(*mut c_void, *const u16, *mut *mut c_void) -> i32,
    register: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32,
    unregister: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32,
}

#[repr(C)]
struct Enumerator {
    head: Head,
    face: Face<EnumeratorTable>,
}

// SAFETY: nothing in it changes but the count, which is atomic.
unsafe impl Sync for Enumerator {}

static ENUMERATOR_TABLE: EnumeratorTable = EnumeratorTable { base: UNKNOWN, enum_audio_endpoints, get_default_audio_endpoint, get_device, register, unregister };
static ENUMERATOR_KIND: Kind = Kind { faces: &[(IID_IMM_DEVICE_ENUMERATOR, offset_of!(Enumerator, face))], destroy: stays };

/// The process's enumerator. The first reference is the DLL's own.
static ENUMERATOR: Enumerator = Enumerator {
    head: Head { refs: AtomicU32::new(1), kind: &ENUMERATOR_KIND },
    face: Face { table: &ENUMERATOR_TABLE, object: &raw const ENUMERATOR as *const Head },
};

/// Only a program that releases what it does not hold gets here.
unsafe fn stays(_: *mut Head) {}

/// The class factory's part.
pub fn create(iid: &Guid, out: *mut *mut c_void) -> i32 {
    // SAFETY: a face of a static object; `out` is the factory's.
    unsafe { query(&raw const ENUMERATOR.face as *mut c_void, iid, out) }
}

/// No place for the answer, then (cleared) states or a flow there are not.
unsafe extern "system" fn enum_audio_endpoints(_this: *mut c_void, flow: i32, states: u32, out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller's pointer, checked for null.
    unsafe { out.write(null_mut()) };
    if states == 0 || states & !DEVICE_STATEMASK_ALL != 0 || !matches!(flow, E_RENDER | E_CAPTURE | E_ALL) {
        return E_INVALIDARG;
    }
    let mut endpoints = if flow == E_CAPTURE { Vec::new() } else { Endpoints::now().all };
    endpoints.retain(|e| e.state & states != 0);
    let list = new(|at| Collection { head: head(&COLLECTION_KIND), face: face(&COLLECTION_TABLE, at), endpoints });
    // SAFETY: as above; the caller gets the new object's one reference.
    unsafe { out.write(&raw mut (*list).face as *mut c_void) };
    S_OK
}

/// A role there is not (the pointer is left alone, and not even looked at),
/// no place for the answer, then (cleared) a flow that is not one direction.
unsafe extern "system" fn get_default_audio_endpoint(_this: *mut c_void, flow: i32, role: i32, out: *mut *mut c_void) -> i32 {
    if !(0..=E_COMMUNICATIONS).contains(&role) {
        return E_INVALIDARG;
    }
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller's pointer, checked for null.
    unsafe { out.write(null_mut()) };
    match flow {
        E_RENDER => {}
        E_CAPTURE => return E_NOTFOUND,
        _ => return E_INVALIDARG,
    }
    let endpoints = Endpoints::now();
    let Some(endpoint) = endpoints.default() else { return E_NOTFOUND };
    // SAFETY: as above.
    unsafe { out.write(device::create(endpoint)) };
    S_OK
}

/// No place for the answer, then (cleared) no id, one that does not begin
/// as an id does (E_INVALIDARG), or one that nothing has (E_NOTFOUND).
unsafe extern "system" fn get_device(_this: *mut c_void, id: *const u16, out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller's pointers, checked for null.
    unsafe { out.write(null_mut()) };
    if id.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller's text, for the length of the call.
    let id = unsafe { units(id) };
    if !looks_like_id(id) {
        return E_INVALIDARG;
    }
    let endpoints = Endpoints::now();
    let Some(endpoint) = endpoints.find(id) else { return E_NOTFOUND };
    // SAFETY: as above.
    unsafe { out.write(device::create(endpoint)) };
    S_OK
}

/// `{0.0.F.00000000}.`, F 0 or 1, and more after it.
fn looks_like_id(id: &[u16]) -> bool {
    let head = b"{0.0.?.00000000}.";
    id.len() > head.len() && id.iter().zip(head).all(|(c, h)| if *h == b'?' { matches!(*c, 0x30 | 0x31) } else { *c == u16::from(*h) })
}

unsafe extern "system" fn register(_this: *mut c_void, client: *mut c_void) -> i32 {
    if client.is_null() { E_POINTER } else { notify::register(client) }
}

unsafe extern "system" fn unregister(_this: *mut c_void, client: *mut c_void) -> i32 {
    if client.is_null() { E_POINTER } else { notify::unregister(client) }
}

#[repr(C)]
struct CollectionTable {
    base: Unknown,
    get_count: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32,
    item: unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32,
}

/// The endpoints as they were when the list was made.
#[repr(C)]
struct Collection {
    head: Head,
    face: Face<CollectionTable>,
    endpoints: Vec<Endpoint>,
}

static COLLECTION_TABLE: CollectionTable = CollectionTable { base: UNKNOWN, get_count, item };
static COLLECTION_KIND: Kind = Kind { faces: &[(IID_IMM_DEVICE_COLLECTION, offset_of!(Collection, face))], destroy: destroy::<Collection> };

unsafe extern "system" fn get_count(this: *mut c_void, out: *mut u32) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: a living collection, and the caller's pointer.
    unsafe { out.write(of::<Collection>(this).endpoints.len() as u32) };
    S_OK
}

/// No place for the answer, then (cleared) an index past the end.
unsafe extern "system" fn item(this: *mut c_void, index: u32, out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: a living collection, and the caller's pointer.
    unsafe {
        out.write(null_mut());
        let Some(endpoint) = of::<Collection>(this).endpoints.get(index as usize) else { return E_INVALIDARG };
        out.write(device::create(endpoint));
    }
    S_OK
}
