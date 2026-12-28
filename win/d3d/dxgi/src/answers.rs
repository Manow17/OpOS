//! How calls answer: errors by their numbers, objects through pointers.

use core::ffi::c_void;
use opos_com::{E_FAIL, E_INVALIDARG, E_NOINTERFACE, E_OUTOFMEMORY, E_POINTER, Guid, S_OK};
use opos_d3d_abi::dxgi::{DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_UNSUPPORTED};
use opos_d3d_abi::{Held, Object};
use opos_gputypes::Error;

/// The layer's error as programs know it.
pub fn code(error: Error) -> i32 {
    match error {
        Error::Unsupported => DXGI_ERROR_UNSUPPORTED,
        Error::Invalid(_) => E_INVALIDARG,
        Error::NoMemory => E_OUTOFMEMORY,
        Error::Lost => DXGI_ERROR_DEVICE_REMOVED,
        Error::Shader(_) | Error::Os(_) => E_FAIL,
    }
}

/// Writes a structure or number; `null` is the answer where it cannot.
///
/// # Safety
/// `out` is null or can be written.
pub unsafe fn write<T>(out: *mut T, value: T, null: i32) -> i32 {
    if out.is_null() {
        return null;
    }
    // SAFETY: the caller's word.
    unsafe { out.write(value) };
    S_OK
}

/// Gives the program an object by the interface it names, or null: `missing`
/// is the answer where there is no object.
///
/// # Safety
/// `iid` is null or a GUID, `out` null or can be written.
pub unsafe fn hand<T: Object>(object: Option<&Held<T>>, iid: *const Guid, out: *mut *mut c_void, missing: i32) -> i32 {
    // SAFETY: the caller's word.
    let (Some(out), iid) = (unsafe { out.as_mut() }, unsafe { iid.as_ref() }) else { return E_POINTER };
    *out = core::ptr::null_mut();
    let (Some(object), Some(iid)) = (object, iid) else { return if iid.is_none() { E_INVALIDARG } else { missing } };
    let Some(face) = object.give(iid) else { return E_NOINTERFACE };
    *out = face;
    S_OK
}

/// IDXGIObject of a class with a field `private`, and its parent if any.
macro_rules! dxgi_object {
    ($class:ident, $this:ident => $parent:expr) => {
        impl opos_d3d_abi::dxgi::IDXGIObject::Methods for $class {
            unsafe fn SetPrivateData(&self, name: *const Guid, size: u32, data: *const c_void) -> i32 {
                // SAFETY: the program's pointers.
                unsafe { self.private.set(name, size, data) }
            }

            unsafe fn SetPrivateDataInterface(&self, name: *const Guid, object: *const c_void) -> i32 {
                // SAFETY: as above.
                unsafe { self.private.set_interface(name, object.cast_mut()) }
            }

            unsafe fn GetPrivateData(&self, name: *const Guid, size: *mut u32, data: *mut c_void) -> i32 {
                // SAFETY: as above.
                unsafe { self.private.get(name, size, data) }
            }

            unsafe fn GetParent(&self, iid: *const Guid, out: *mut *mut c_void) -> i32 {
                let $this = self;
                let parent = $parent;
                // SAFETY: as above.
                unsafe { crate::answers::hand(parent, iid, out, opos_com::E_NOINTERFACE) }
            }
        }
    };
}
