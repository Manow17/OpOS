//! What d3d12.dll exports.

use core::ffi::c_void;
use opos_com::{E_NOTIMPL, Guid};

const DXGI_ERROR_UNSUPPORTED: i32 = 0x887A_0004_u32 as i32;

/// D3D12CreateDevice. No adapter supports it before piece 18.
///
/// # Safety
/// The pointers are what Direct3D's documentation asks for.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn D3D12CreateDevice(_adapter: *mut c_void, _level: u32, _iid: *const Guid, device: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    unsafe { device.as_mut() }.into_iter().for_each(|d| *d = core::ptr::null_mut());
    DXGI_ERROR_UNSUPPORTED
}

opos_d3d_abi::refuses! {
    D3D12GetDebugInterface -> i32 = E_NOTIMPL;
    D3D12CreateRootSignatureDeserializer -> i32 = E_NOTIMPL;
    D3D12CreateVersionedRootSignatureDeserializer -> i32 = E_NOTIMPL;
    D3D12EnableExperimentalFeatures -> i32 = E_NOTIMPL;
    D3D12GetInterface -> i32 = E_NOTIMPL;
    D3D12SerializeRootSignature -> i32 = E_NOTIMPL;
    D3D12SerializeVersionedRootSignature -> i32 = E_NOTIMPL;
}
