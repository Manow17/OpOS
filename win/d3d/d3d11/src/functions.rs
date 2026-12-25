//! What d3d11.dll exports.

use core::ffi::c_void;
use opos_com::E_NOTIMPL;

const DXGI_ERROR_UNSUPPORTED: i32 = 0x887A_0004_u32 as i32;

/// Empties the places a program gave for what it will not get.
///
/// # Safety
/// Each is null or takes a pointer.
pub(crate) unsafe fn none(places: &[*mut *mut c_void]) {
    // SAFETY: the caller's word.
    places.iter().for_each(|p| unsafe { p.as_mut() }.into_iter().for_each(|p| *p = core::ptr::null_mut()));
}

/// D3D11CreateDevice. No adapter supports it before piece 14.
///
/// # Safety
/// The pointers are what Direct3D's documentation asks for.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn D3D11CreateDevice(_adapter: *mut c_void, _driver: u32, _software: usize, _flags: u32, _levels: *const u32, _count: u32, _sdk: u32, device: *mut *mut c_void, level: *mut u32, context: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    unsafe {
        none(&[device, context]);
        level.as_mut().into_iter().for_each(|l| *l = 0);
    }
    DXGI_ERROR_UNSUPPORTED
}

/// D3D11CreateDeviceAndSwapChain, as the other.
///
/// # Safety
/// The pointers are what Direct3D's documentation asks for.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn D3D11CreateDeviceAndSwapChain(_adapter: *mut c_void, _driver: u32, _software: usize, _flags: u32, _levels: *const u32, _count: u32, _sdk: u32, _desc: *const c_void, chain: *mut *mut c_void, device: *mut *mut c_void, level: *mut u32, context: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    unsafe {
        none(&[chain, device, context]);
        level.as_mut().into_iter().for_each(|l| *l = 0);
    }
    DXGI_ERROR_UNSUPPORTED
}

opos_d3d_abi::refuses! {
    D3D11On12CreateDevice -> i32 = E_NOTIMPL;
    CreateDirect3D11DeviceFromDXGIDevice -> i32 = E_NOTIMPL;
    CreateDirect3D11SurfaceFromDXGISurface -> i32 = E_NOTIMPL;
}
