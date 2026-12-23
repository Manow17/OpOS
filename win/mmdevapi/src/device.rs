//! IMMDevice and IMMEndpoint, two faces of one object.
//!
//! Measured on Windows 11 (`wasenum.c`): each call that finds a device
//! makes a new object, equal by its id; every Activate makes a new object
//! too, which does not hold the device; the class context means nothing.
//! A missing place for the answer comes before every other mistake.

use crate::endpoint::{DEVICE_STATE_ACTIVE, DEVICE_STATE_NOTPRESENT, Endpoint, Endpoints};
use crate::object::{destroy, face, head, new, of};
use crate::{os, props};
use core::ffi::c_void;
use core::mem::offset_of;
use core::ptr::null_mut;
use opos_com::{E_INVALIDARG, E_OUTOFMEMORY, E_POINTER, Face, Guid, Head, Kind, S_OK, UNKNOWN, Unknown, guid};

const IID_IMM_DEVICE: Guid = guid("D666063F-1587-4E43-81F1-B948E807363F");
const IID_IMM_ENDPOINT: Guid = guid("1BE09788-6894-4089-8586-9A2A6C265AC5");

const IID_IAUDIO_CLIENT3: Guid = guid("7ED4EE07-8E67-4CD4-8C1A-2B7A5987AD42");
/// IAudioClient, IAudioClient2, IAudioClient3.
const CLIENTS: [Guid; 3] = [guid("1CB9AD4C-DBFA-4C32-B178-C2F568A703B2"), guid("726778CD-F60A-4EDA-82DE-E47610CD78AA"), IID_IAUDIO_CLIENT3];

const AUDCLNT_E_DEVICE_INVALIDATED: i32 = 0x8889_0004_u32 as i32;
const E_RENDER: i32 = 0;

#[repr(C)]
struct DeviceTable {
    base: Unknown,
    activate: unsafe extern "system" fn(*mut c_void, *const Guid, u32, *const c_void, *mut *mut c_void) -> i32,
    open_property_store: unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32,
    get_id: unsafe extern "system" fn(*mut c_void, *mut *mut u16) -> i32,
    get_state: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32,
}

#[repr(C)]
struct EndpointTable {
    base: Unknown,
    get_data_flow: unsafe extern "system" fn(*mut c_void, *mut i32) -> i32,
}

#[repr(C)]
struct Device {
    head: Head,
    device: Face<DeviceTable>,
    endpoint: Face<EndpointTable>,
    what: Endpoint,
}

static DEVICE: DeviceTable = DeviceTable { base: UNKNOWN, activate, open_property_store, get_id, get_state };
static ENDPOINT: EndpointTable = EndpointTable { base: UNKNOWN, get_data_flow };
static KIND: Kind = Kind { faces: &[(IID_IMM_DEVICE, offset_of!(Device, device)), (IID_IMM_ENDPOINT, offset_of!(Device, endpoint))], destroy: destroy::<Device> };

/// A new object's IMMDevice, with one reference.
pub fn create(what: &Endpoint) -> *mut c_void {
    let device = new(|at| Device { head: head(&KIND), device: face(&DEVICE, at), endpoint: face(&ENDPOINT, at), what: *what });
    // SAFETY: the object just made.
    unsafe { &raw mut (*device).device as *mut c_void }
}

/// Whether `iid` is one of the audio client's interfaces.
pub fn is_client(iid: &Guid) -> bool {
    CLIENTS.contains(iid)
}

/// What the endpoint's state is now: a jack may have been pulled, or the
/// card gone, since the object was made.
fn state(what: &Endpoint) -> u32 {
    Endpoints::now().find(what.id_text()).map_or(DEVICE_STATE_NOTPRESENT, |e| e.state)
}

/// Makes the interface `iid` of an endpoint. An unplugged one has volumes
/// and sessions but plays nothing.
///
/// # Safety
/// `params` is null or a PROPVARIANT; `out` can be written and holds null.
pub unsafe fn make(what: &Endpoint, iid: &Guid, params: *const c_void, out: *mut *mut c_void) -> i32 {
    if is_client(iid) && state(what) != DEVICE_STATE_ACTIVE {
        return AUDCLNT_E_DEVICE_INVALIDATED;
    }
    // SAFETY: the caller's word.
    unsafe { os::audio_activate(iid, what.output.id, &what.id, params, out) }
}

unsafe extern "system" fn activate(this: *mut c_void, iid: *const Guid, _context: u32, params: *const c_void, out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: a living device and the caller's pointers, checked for null.
    unsafe {
        out.write(null_mut());
        if iid.is_null() || (*iid == IID_IAUDIO_CLIENT3 && !fit_for_client3(params)) {
            return E_INVALIDARG;
        }
        make(&of::<Device>(this).what, &*iid, params, out)
    }
}

/// IAudioClient3 alone looks at the parameters: nothing, or a blob that is
/// not empty (measured).
///
/// # Safety
/// `params` is null or a PROPVARIANT.
unsafe fn fit_for_client3(params: *const c_void) -> bool {
    const VT_EMPTY: u16 = 0;
    const VT_BLOB: u16 = 65;
    // SAFETY: a PROPVARIANT begins with its type; a blob's length is at 8.
    params.is_null() || unsafe {
        match (params as *const u16).read() {
            VT_EMPTY => true,
            VT_BLOB => (params as *const u32).add(2).read() != 0,
            _ => false,
        }
    }
}

/// STGM_READ, STGM_WRITE and STGM_READWRITE open; other modes are
/// E_INVALIDARG and clear the pointer.
unsafe extern "system" fn open_property_store(this: *mut c_void, mode: u32, out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: a living device, and the caller's pointer.
    unsafe {
        out.write(null_mut());
        if mode > props::STGM_READWRITE {
            return E_INVALIDARG;
        }
        out.write(props::create(&of::<Device>(this).what, mode));
    }
    S_OK
}

/// A copy that the caller frees with CoTaskMemFree.
unsafe extern "system" fn get_id(this: *mut c_void, out: *mut *mut u16) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: a living device, the caller's pointer, and new memory as long
    // as the id.
    unsafe {
        let id = &of::<Device>(this).what.id;
        let copy = opos_com::alloc(size_of_val(id)) as *mut u16;
        out.write(copy);
        if copy.is_null() {
            return E_OUTOFMEMORY;
        }
        copy.copy_from_nonoverlapping(id.as_ptr(), id.len());
    }
    S_OK
}

unsafe extern "system" fn get_state(this: *mut c_void, out: *mut u32) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: a living device, and the caller's pointer.
    unsafe { out.write(state(&of::<Device>(this).what)) };
    S_OK
}

unsafe extern "system" fn get_data_flow(_this: *mut c_void, out: *mut i32) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller's pointer.
    unsafe { out.write(E_RENDER) };
    S_OK
}
