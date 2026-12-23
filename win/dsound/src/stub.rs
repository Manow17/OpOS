//! dsound.dll's classes until Phase 7 piece 16 replaces this file:
//! DirectSound and DirectSound8, as an object that answers only IUnknown.

use core::ffi::c_void;
use core::mem::offset_of;
use core::sync::atomic::AtomicU32;
use opos_com::{Create, E_OUTOFMEMORY, Face, Guid, Head, IID_IUNKNOWN, Kind, S_FALSE, UNKNOWN, Unknown, alloc, free, get_class_object, guid, query, release};

const CLSID_DIRECT_SOUND: Guid = guid("47D4D946-62E8-11CF-93BC-444553540000");
const CLSID_DIRECT_SOUND8: Guid = guid("3901CC3F-84B5-4FA4-BA35-AA8172B8A09B");

static CLASSES: &[(Guid, Create)] = &[(CLSID_DIRECT_SOUND, create), (CLSID_DIRECT_SOUND8, create)];

/// An object with nothing to it.
#[repr(C)]
struct Stub {
    head: Head,
    face: Face<Unknown>,
}

static TABLE: Unknown = UNKNOWN;
static KIND: Kind = Kind { faces: &[(IID_IUNKNOWN, offset_of!(Stub, face))], destroy };

fn create(iid: &Guid, out: *mut *mut c_void) -> i32 {
    let stub = alloc(size_of::<Stub>()) as *mut Stub;
    if stub.is_null() {
        return E_OUTOFMEMORY;
    }
    // SAFETY: new memory, written whole before it is used; `out` is the
    // factory's. The caller's reference is the one `query` adds.
    unsafe {
        stub.write(Stub { head: Head { refs: AtomicU32::new(1), kind: &KIND }, face: Face { table: &TABLE, object: stub as *const Head } });
        let face = &raw mut (*stub).face as *mut c_void;
        let result = query(face, iid, out);
        release(face);
        result
    }
}

unsafe fn destroy(head: *mut Head) {
    // SAFETY: the count is 0; the object came from `alloc` and has nothing
    // to drop.
    unsafe { free(head as *mut c_void) };
}

/// # Safety
/// `clsid` and `iid` are null or GUIDs; `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllGetClassObject(clsid: *const Guid, iid: *const Guid, out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    unsafe { get_class_object(CLASSES, clsid, iid, out) }
}

/// Never: nothing counts this DLL's objects yet.
#[unsafe(no_mangle)]
pub extern "system" fn DllCanUnloadNow() -> i32 {
    S_FALSE
}
