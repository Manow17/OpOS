//! What dxgi.dll exports.

use core::ffi::c_void;
use opos_com::{E_NOINTERFACE, E_POINTER, Guid};

const DXGI_ERROR_UNSUPPORTED: i32 = 0x887A_0004_u32 as i32;

/// What every factory function answers before piece 13.
///
/// # Safety
/// `out` is null or takes a pointer.
unsafe fn refuse(out: *mut *mut c_void, why: i32) -> i32 {
    // SAFETY: the caller's word.
    let Some(out) = (unsafe { out.as_mut() }) else { return E_POINTER };
    *out = core::ptr::null_mut();
    why
}

/// CreateDXGIFactory.
///
/// # Safety
/// The pointers are what Direct3D's documentation asks for.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateDXGIFactory(_iid: *const Guid, out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    unsafe { refuse(out, DXGI_ERROR_UNSUPPORTED) }
}

/// CreateDXGIFactory1.
///
/// # Safety
/// The pointers are what Direct3D's documentation asks for.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateDXGIFactory1(_iid: *const Guid, out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    unsafe { refuse(out, DXGI_ERROR_UNSUPPORTED) }
}

/// CreateDXGIFactory2.
///
/// # Safety
/// The pointers are what Direct3D's documentation asks for.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateDXGIFactory2(_flags: u32, _iid: *const Guid, out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    unsafe { refuse(out, DXGI_ERROR_UNSUPPORTED) }
}

/// DXGIGetDebugInterface1: the debug layer is a part Windows installs apart.
///
/// # Safety
/// The pointers are what Direct3D's documentation asks for.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DXGIGetDebugInterface1(_flags: u32, _iid: *const Guid, out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    unsafe { refuse(out, E_NOINTERFACE) }
}

/// DXGIDeclareAdapterRemovalSupport: noted, and nothing is ever removed.
#[unsafe(no_mangle)]
pub extern "system" fn DXGIDeclareAdapterRemovalSupport() -> i32 {
    opos_com::S_OK
}
