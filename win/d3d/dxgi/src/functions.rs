//! What dxgi.dll exports.

use crate::answers::hand;
use crate::factory::Factory;
use core::ffi::c_void;
use core::sync::atomic::{AtomicBool, Ordering};
use opos_com::{E_FAIL, E_NOINTERFACE, E_POINTER, Guid, S_OK};
use opos_d3d_abi::Held;
use opos_d3d_abi::dxgi::DXGI_ERROR_ALREADY_EXISTS;

/// # Safety
/// `iid` is null or a GUID, `out` null or takes a pointer.
unsafe fn make(flags: u32, first: bool, iid: *const Guid, out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller's word.
    unsafe { hand(Some(&Factory::new(flags, first)), iid, out, E_FAIL) }
}

/// CreateDXGIFactory.
///
/// # Safety
/// The pointers are what Direct3D's documentation asks for.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateDXGIFactory(iid: *const Guid, out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    unsafe { make(0, true, iid, out) }
}

/// CreateDXGIFactory1.
///
/// # Safety
/// The pointers are what Direct3D's documentation asks for.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateDXGIFactory1(iid: *const Guid, out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    unsafe { make(0, false, iid, out) }
}

/// CreateDXGIFactory2: any flags, which the factory gives back.
///
/// # Safety
/// The pointers are what Direct3D's documentation asks for.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateDXGIFactory2(flags: u32, iid: *const Guid, out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    unsafe { make(flags, false, iid, out) }
}

/// DXGIGetDebugInterface1: the debug layer is a part Windows installs apart.
///
/// # Safety
/// The pointers are what Direct3D's documentation asks for.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DXGIGetDebugInterface1(_flags: u32, iid: *const Guid, out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    unsafe { hand(None::<&Held<Factory>>, iid, out, E_NOINTERFACE) }
}

/// DXGIDeclareAdapterRemovalSupport: noted once, and nothing is ever removed.
#[unsafe(no_mangle)]
pub extern "system" fn DXGIDeclareAdapterRemovalSupport() -> i32 {
    static SAID: AtomicBool = AtomicBool::new(false);
    if SAID.swap(true, Ordering::Relaxed) { DXGI_ERROR_ALREADY_EXISTS } else { S_OK }
}
