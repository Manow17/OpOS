//! ActivateAudioInterfaceAsync, the way to an audio client without an
//! enumerator.
//!
//! Measured on Windows 11 (`wasasync.c`): the call itself refuses only
//! missing arguments, a thread without COM and a completion handler that is
//! not agile. All else, a path that leads nowhere too, is the result of the
//! operation, which another thread, in the multithreaded apartment, brings
//! to the handler. The class of all outputs as the path gives audio clients
//! alone; a device's own path gives everything a device has.

use crate::device;
use crate::endpoint::{E_NOTFOUND, Endpoint, Endpoints, RENDER_CLASS, braces, same_text, units};
use crate::object::{Theirs, destroy, face, head, new, of};
use crate::os::{Lock, com_initialized, in_apartment, spawn};
use alloc::vec::Vec;
use core::ffi::c_void;
use core::mem::offset_of;
use core::ptr::{null, null_mut};
use opos_com::{CO_E_NOTINITIALIZED, E_INVALIDARG, E_NOINTERFACE, E_OUTOFMEMORY, E_POINTER, Face, Guid, Head, Kind, S_OK, UNKNOWN, Unknown, add_ref, guid, release};

const IID_OPERATION: Guid = guid("72A22D78-CDE4-431D-B8CC-843A71199B6D");
const IID_IAGILE_OBJECT: Guid = guid("94EA2B94-E9CC-49E0-C0FF-EE64CA8F5B90");
/// DEVINTERFACE_AUDIO_CAPTURE, the class of all microphones.
const CAPTURE_CLASS: Guid = guid("2EEF81BE-33FA-4800-9670-1CD474972C3F");
/// IAudioEndpointVolume, IAudioEndpointVolumeEx, IAudioMeterInformation,
/// IAudioSessionManager, IAudioSessionManager2: a device has them, a class
/// of devices has not.
const DEVICE_ONLY: [Guid; 5] = [
    guid("5CDF2C82-841E-4546-9722-0CF74078229A"),
    guid("66E11784-F695-4F28-A505-A7080081A78F"),
    guid("C02216F6-8C67-4B5B-9D00-D008E73E0064"),
    guid("BFA971F1-4D5E-40BB-935E-967039BFBEE4"),
    guid("77AA99A0-1BD6-484F-8BC7-2C654C9A9B6F"),
];

const E_ILLEGAL_METHOD_CALL: i32 = 0x8000_000E_u32 as i32;
/// HRESULT_FROM_WIN32(ERROR_FILE_NOT_FOUND).
const FILE_NOT_FOUND: i32 = 0x8007_0002_u32 as i32;

/// IActivateAudioInterfaceAsyncOperation's table.
#[repr(C)]
struct OperationTable {
    base: Unknown,
    get_activate_result: unsafe extern "system" fn(*mut c_void, *mut i32, *mut *mut c_void) -> i32,
}

/// IActivateAudioInterfaceCompletionHandler's table.
#[repr(C)]
struct HandlerTable {
    base: Unknown,
    activate_completed: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32,
}

#[repr(C)]
struct Operation {
    head: Head,
    face: Face<OperationTable>,
    path: Vec<u16>,
    iid: Guid,
    handler: Theirs,
    /// None until it is done; then what came of it, and the interface.
    result: Lock<Option<(i32, Option<Theirs>)>>,
}

static TABLE: OperationTable = OperationTable { base: UNKNOWN, get_activate_result };
static KIND: Kind = Kind { faces: &[(IID_OPERATION, offset_of!(Operation, face))], destroy: destroy::<Operation> };

/// # Safety
/// `path` is null or NUL-terminated, `iid` null or a GUID, `handler` null
/// or an IActivateAudioInterfaceCompletionHandler, `out` null or writable.
/// `_params` says nothing that the interfaces here want to know.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ActivateAudioInterfaceAsync(
    path: *const u16,
    iid: *const Guid,
    _params: *const c_void,
    handler: *mut c_void,
    out: *mut *mut c_void,
) -> i32 {
    if path.is_null() || iid.is_null() || handler.is_null() {
        return E_INVALIDARG;
    }
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller's pointers, checked for null; the new operation is
    // used while a reference is held.
    unsafe {
        out.write(null_mut());
        if !com_initialized() {
            return CO_E_NOTINITIALIZED;
        }
        let Some(handler) = agile(handler) else { return E_ILLEGAL_METHOD_CALL };
        let (path, iid) = (units(path).to_vec(), *iid);
        let operation = new(|at| Operation { head: head(&KIND), face: face(&TABLE, at), path, iid, handler, result: Lock::new(None) });
        let this = &raw mut (*operation).face as *mut c_void;
        add_ref(this); // the thread's
        if !spawn(run, this) {
            release(this);
            release(this);
            return E_OUTOFMEMORY;
        }
        out.write(this);
    }
    S_OK
}

/// A reference to `handler`, if it says that any thread may call it.
///
/// # Safety
/// `handler` is a living object's interface pointer.
unsafe fn agile(handler: *mut c_void) -> Option<Theirs> {
    // SAFETY: every interface begins with IUnknown; the object is told of
    // the reference that is kept, and has the one it gave back.
    unsafe {
        let table = *(handler as *const *const Unknown);
        let mut mark = null_mut();
        if ((*table).query)(handler, &IID_IAGILE_OBJECT, &mut mark) < 0 || mark.is_null() {
            return None;
        }
        ((*table).add_ref)(handler);
        drop(Theirs::adopt(mark));
        Some(Theirs::adopt(handler))
    }
}

/// The thread of one operation.
unsafe extern "system" fn run(this: *mut c_void) -> u32 {
    // SAFETY: the thread has a reference of its own, given back at the end;
    // the handler is called with an operation that lives.
    in_apartment(|| unsafe {
        let operation = of::<Operation>(this);
        let mut made = null_mut();
        let result = make(&operation.path, &operation.iid, &mut made);
        let made = (!made.is_null()).then(|| Theirs::adopt(made));
        *operation.result.lock() = Some((result, made));
        (operation.handler.table::<HandlerTable>().activate_completed)(operation.handler.raw(), this);
        release(this);
    });
    0
}

/// The interface `iid` of what `path` names; `made` stays null if there is
/// none.
fn make(path: &[u16], iid: &Guid, made: &mut *mut c_void) -> i32 {
    let endpoints = Endpoints::now();
    let endpoint = match find(&endpoints, path, iid) {
        Ok(e) => e,
        Err(result) => return result,
    };
    // SAFETY: no parameters, and a place that holds null.
    unsafe { device::make(endpoint, iid, null(), made) }
}

/// The endpoint `path` names: the class of all outputs (the default), or
/// one's own path, in capital or small letters.
fn find<'a>(endpoints: &'a Endpoints, path: &[u16], iid: &Guid) -> Result<&'a Endpoint, i32> {
    if !is_guid(path) {
        return endpoints.all.iter().find(|e| same_text(&e.path(), path)).ok_or(FILE_NOT_FOUND);
    }
    let render = same_text(path, &braces(&RENDER_CLASS, false));
    if DEVICE_ONLY.contains(iid) || !(render || same_text(path, &braces(&CAPTURE_CLASS, false))) {
        return Err(E_INVALIDARG);
    }
    if !device::is_client(iid) {
        return Err(E_NOINTERFACE);
    }
    endpoints.default().filter(|_| render).ok_or(E_NOTFOUND)
}

/// Whether a text is a GUID in braces.
fn is_guid(text: &[u16]) -> bool {
    text.len() == 38
        && text.iter().enumerate().all(|(i, c)| match i {
            0 => *c == u16::from(b'{'),
            37 => *c == u16::from(b'}'),
            9 | 14 | 19 | 24 => *c == u16::from(b'-'),
            _ => u8::try_from(*c).is_ok_and(|c| c.is_ascii_hexdigit()),
        })
}

/// Before the operation is done: E_ILLEGAL_METHOD_CALL, the interface
/// cleared. Afterwards the same answer every time, with a new reference.
unsafe extern "system" fn get_activate_result(this: *mut c_void, result: *mut i32, out: *mut *mut c_void) -> i32 {
    if result.is_null() || out.is_null() {
        return E_POINTER;
    }
    // SAFETY: a living operation, and the caller's pointers.
    unsafe {
        out.write(null_mut());
        // Taken out of the lock: a reference calls the object.
        let made = match &*of::<Operation>(this).result.lock() {
            None => return E_ILLEGAL_METHOD_CALL,
            Some((r, made)) => {
                result.write(*r);
                made.as_ref().map(Theirs::raw)
            }
        };
        if let Some(p) = made {
            // The operation holds one, so the object is there.
            ((**(p as *const *const Unknown)).add_ref)(p);
            out.write(p);
        }
    }
    S_OK
}
