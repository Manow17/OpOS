//! Interfaces kept for other apartments: the global interface table
//! (CLSID_StdGlobalInterfaceTable) and agile references.
//!
//! Both are cookies in one table, which keeps an object by what it is: one
//! that goes anywhere is handed out as it is, one with an IMarshal of its own
//! is marshaled at once and unmarshaled for each apartment that asks, and any
//! other is good in its own apartment only. Measured on Windows 11
//! (win/tests/c/comgit.c):
//!
//! * registering takes one reference and does not ask for the interface, and
//!   an object that cannot travel is found out only when another apartment
//!   asks: E_UNEXPECTED if the interface has no proxy at all. If it has one,
//!   Windows would give a proxy, and OpOS says E_NOINTERFACE as in
//!   `marshal.rs`;
//! * a cookie ends with the apartment that registered it (E_INVALIDARG from
//!   then on), but an agile reference to an object that goes anywhere stays;
//! * revoking works from every apartment. On Windows the object's own STA does
//!   it, when it next answers calls, and the cookie is good until then; here
//!   it is done at once, and only the references and the packet wait for that
//!   STA;
//! * an object's own IMarshal gets its packet back (ReleaseMarshalData) when
//!   the cookie or the agile reference goes, but not when the apartment ends;
//! * RoGetAgileReference marshals at once, so says at once what is wrong,
//!   unless it is told AGILEREFERENCE_DELAYEDMARSHAL. An object with an
//!   IMarshal of its own is asked once less than on Windows.

use crate::apartment::{self, Home};
use crate::marshal::{IID_IAGILEOBJECT, IID_IMARSHAL, Kept, MARSHAL, MarshalTable, Way, give, has_proxy, pack, release_data, unmarshal, unpack, way};
use crate::sys::*;
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::mem::offset_of;
use core::ptr::null_mut;
use core::sync::atomic::AtomicU32;
use opos_com::{Create, Face, Guid, Head, IID_IUNKNOWN, Kind, UNKNOWN, Unknown, get_class_object, guid};

const CLSID_GLOBAL_TABLE: Guid = guid("00000323-0000-0000-C000-000000000046");
const IID_IGLOBALINTERFACETABLE: Guid = guid("00000146-0000-0000-C000-000000000046");
const IID_IAGILEREFERENCE: Guid = guid("C03F6A43-65A4-9818-987E-E0B810D2A6F2");

#[derive(Clone)]
struct Entry {
    cookie: u32,
    /// The apartment it ends with, or 0.
    owner: Home,
    /// Where `kept` may be used, or 0 for anywhere.
    home: Home,
    iid: Guid,
    /// The object, unless the packet keeps it.
    kept: Option<Arc<Kept>>,
    /// A table packet of the object.
    packet: Option<Arc<[u8]>>,
}

struct Table {
    entries: Vec<Entry>,
    last: u32,
}

static TABLE: Lock<Table> = Lock::new(Table { entries: Vec::new(), last: 0 });

/// Packets of cookies revoked elsewhere, for the thread of their STA.
static LEFT: Lock<Vec<(Home, Arc<[u8]>)>> = Lock::new(Vec::new());

/// Keeps `object`; `at_once` marshals even what needs a proxy.
fn keep(object: Com, iid: &Guid, owner: Option<Home>, at_once: bool) -> Result<u32, i32> {
    let here = apartment::home().ok_or(CO_E_NOTINITIALIZED)?;
    let (home, packet, by_packet) = match way(&object, iid)? {
        Way::Agile => (0, None, false),
        Way::Custom => (here, Some(pack(iid, &object)?), false),
        Way::Standard if at_once => (here, Some(pack(iid, &object)?), true),
        Way::Standard => (here, None, false),
    };
    let kept = (!by_packet).then(|| Arc::new(Kept::new(home, [Some(object), None])));
    // Another thread of the MTA could end it before this one is done.
    let owner = owner.unwrap_or(if home == 0 { 0 } else { here });
    let mut t = TABLE.lock();
    t.last = t.last.wrapping_add(1).max(1);
    let cookie = t.last;
    t.entries.push(Entry { cookie, owner, home, iid: *iid, kept, packet: packet.map(Arc::from) });
    Ok(cookie)
}

/// Whether there was such a cookie.
fn remove(cookie: u32) -> bool {
    let mut t = TABLE.lock();
    let gone = t.entries.iter().position(|e| e.cookie == cookie).map(|i| t.entries.swap_remove(i));
    drop(t);
    let Some(entry) = gone else { return false };
    if let Some(packet) = &entry.packet {
        // What the standard marshaler wrote any thread may give back.
        if entry.kept.is_some() && apartment::home() != Some(entry.home) && apartment::alive(entry.home) == Some(false) {
            LEFT.lock().push((entry.home, packet.clone()));
        } else {
            give_back(packet);
        }
    }
    true
}

/// ReleaseMarshalData. It may fail: the packet's class can be gone, and an
/// apartment that is gone gave back what it had.
fn give_back(packet: &[u8]) {
    let _ = unpack(packet).and_then(|stream| release_data(&stream));
}

/// Gives back the packets that other apartments left to this one.
pub fn sweep(home: Home) {
    let mine: Vec<_> = LEFT.lock().extract_if(.., |(h, _)| *h == home).collect();
    for (_, packet) in &mine {
        give_back(packet);
    }
}

/// What is kept, for the caller's apartment. One that goes anywhere needs none.
fn get(cookie: u32, iid: &Guid) -> Result<Com, i32> {
    let entry = TABLE.lock().entries.iter().find(|e| e.cookie == cookie).cloned();
    let entry = entry.ok_or(E_INVALIDARG)?;
    let here = if entry.home == 0 { 0 } else { apartment::home().ok_or(CO_E_NOTINITIALIZED)? };
    match (&entry.kept, &entry.packet) {
        (Some(kept), _) if entry.home == here => kept.query(iid),
        (_, Some(packet)) => unmarshal(&unpack(packet)?, iid),
        _ => Err(if has_proxy(&entry.iid).is_ok() { E_NOINTERFACE } else { E_UNEXPECTED }),
    }
}

/// An apartment has no thread left.
pub fn apartment_ends(home: Home) {
    let gone: Vec<Entry> = TABLE.lock().entries.extract_if(.., |e| e.owner == home).collect();
    drop(gone);
    LEFT.lock().retain(|(h, _)| *h != home);
}

// ------------------------------------------ the global interface table ----

/// IGlobalInterfaceTable's table.
#[repr(C)]
struct GlobalTable {
    unknown: Unknown,
    register: unsafe extern "system" fn(*mut c_void, *mut c_void, *const Guid, *mut u32) -> i32,
    revoke: unsafe extern "system" fn(*mut c_void, u32) -> i32,
    get: unsafe extern "system" fn(*mut c_void, u32, *const Guid, *mut *mut c_void) -> i32,
}

/// The one object of its class: it is always there, and its count is 1.
struct Global(Face<GlobalTable>);

// SAFETY: nothing in it changes.
unsafe impl Sync for Global {}

static GLOBAL: Global = Global(Face {
    table: &GlobalTable { unknown: Unknown { query: global_query, add_ref: global_count, release: global_count }, register, revoke, get: get_from_global },
    object: null_mut(),
});

unsafe extern "system" fn global_query(this: *mut c_void, iid: *const Guid, out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller's pointers.
    unsafe {
        let known = [IID_IUNKNOWN, IID_IGLOBALINTERFACETABLE].contains(&*iid);
        out.write(if known { this } else { null_mut() });
        if known { S_OK } else { E_NOINTERFACE }
    }
}

unsafe extern "system" fn global_count(_this: *mut c_void) -> u32 {
    1
}

unsafe extern "system" fn register(_this: *mut c_void, object: *mut c_void, iid: *const Guid, cookie: *mut u32) -> i32 {
    if iid.is_null() || cookie.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's pointers.
    unsafe {
        let Some(object) = Com::share(object) else { return E_INVALIDARG };
        match keep(object, &*iid, apartment::home(), false) {
            Ok(new) => {
                cookie.write(new);
                S_OK
            }
            Err(status) => status,
        }
    }
}

unsafe extern "system" fn revoke(_this: *mut c_void, cookie: u32) -> i32 {
    if apartment::home().is_none() {
        return CO_E_NOTINITIALIZED;
    }
    if remove(cookie) { S_OK } else { E_INVALIDARG }
}

unsafe extern "system" fn get_from_global(_this: *mut c_void, cookie: u32, iid: *const Guid, out: *mut *mut c_void) -> i32 {
    if iid.is_null() || out.is_null() {
        return E_INVALIDARG;
    }
    let found = apartment::home().ok_or(CO_E_NOTINITIALIZED);
    // SAFETY: the caller's pointers.
    unsafe { give(out, found.and_then(|_| get(cookie, &*iid))) }
}

/// The class object of a class that ole32 itself serves; None if it is not
/// one of them.
///
/// # Safety
/// `out` takes a pointer.
pub unsafe fn own_class(clsid: &Guid, iid: &Guid, out: *mut *mut c_void) -> Option<i32> {
    static CLASSES: &[(Guid, Create)] = &[(CLSID_GLOBAL_TABLE, |iid, out| {
        // SAFETY: the one object, and the class factory's pointers.
        unsafe { global_query((&raw const GLOBAL.0).cast_mut().cast(), iid, out) }
    })];
    // SAFETY: the caller's contract.
    (*clsid == CLSID_GLOBAL_TABLE).then(|| unsafe { get_class_object(CLASSES, clsid, iid, out) })
}

// ------------------------------------------------- agile references ----

/// IAgileReference's table.
#[repr(C)]
struct ReferenceTable {
    unknown: Unknown,
    resolve: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32,
}

#[repr(C)]
struct Reference {
    head: Head,
    face: Face<ReferenceTable>,
    marshal: Face<MarshalTable>,
    cookie: u32,
}

static REFERENCE: ReferenceTable = ReferenceTable { unknown: UNKNOWN, resolve };
static REFERENCE_MARSHAL: MarshalTable = MARSHAL;
static REFERENCE_KIND: Kind = Kind {
    faces: &[
        (IID_IAGILEREFERENCE, offset_of!(Reference, face)),
        (IID_IMARSHAL, offset_of!(Reference, marshal)),
        (IID_IAGILEOBJECT, offset_of!(Reference, marshal)),
    ],
    destroy: destroy_reference,
};

unsafe fn destroy_reference(object: *mut Head) {
    // SAFETY: a Reference's box, and its last reference is gone.
    let reference = unsafe { Box::from_raw(object.cast::<Reference>()) };
    remove(reference.cookie);
}

/// IAgileReference::Resolve.
unsafe extern "system" fn resolve(this: *mut c_void, iid: *const Guid, out: *mut *mut c_void) -> i32 {
    if iid.is_null() || out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's pointers; `this` is a Reference's face.
    unsafe {
        let cookie = (*(*this.cast::<Face<ReferenceTable>>()).object.cast::<Reference>()).cookie;
        give(out, get(cookie, &*iid))
    }
}

/// RoGetAgileReference.
///
/// # Safety
/// `iid` points to a GUID; `object` is null or an interface pointer; `out`
/// is null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RoGetAgileReference(options: i32, iid: *const Guid, object: *mut c_void, out: *mut *mut c_void) -> i32 {
    const AGILEREFERENCE_DEFAULT: i32 = 0;
    const AGILEREFERENCE_DELAYEDMARSHAL: i32 = 1;
    if iid.is_null() || object.is_null() || out.is_null() || !matches!(options, AGILEREFERENCE_DEFAULT | AGILEREFERENCE_DELAYEDMARSHAL) {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's contract.
    unsafe {
        out.write(null_mut());
        if apartment::home().is_none() {
            return CO_E_NOTINITIALIZED;
        }
        let kept = Com::ask(object, &*iid).and_then(|object| keep(object, &*iid, None, options == AGILEREFERENCE_DEFAULT));
        give(out, kept.map(new_reference))
    }
}

fn new_reference(cookie: u32) -> Com {
    let r = Box::into_raw(Box::new(Reference {
        head: Head { refs: AtomicU32::new(1), kind: &REFERENCE_KIND },
        face: Face { table: &REFERENCE, object: null_mut() },
        marshal: Face { table: &REFERENCE_MARSHAL, object: null_mut() },
        cookie,
    }));
    // SAFETY: just made, with one reference.
    unsafe {
        (*r).face.object = r.cast();
        (*r).marshal.object = r.cast();
        Com::own((&raw mut (*r).face).cast()).unwrap_unchecked()
    }
}
