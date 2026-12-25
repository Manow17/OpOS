//! Direct3D 10 and 10.1: older tables over Direct3D 11's objects, and what
//! d3d10.dll, d3d10_1.dll and d3d10core.dll export (Phase 9 piece 20).

use crate::functions::none;
use core::ffi::c_void;
use opos_com::E_NOTIMPL;

const DXGI_ERROR_UNSUPPORTED: i32 = 0x887A_0004_u32 as i32;

/// D3D10CreateDevice.
///
/// # Safety
/// The pointers are what Direct3D's documentation asks for.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn D3D10CreateDevice(_adapter: *mut c_void, _driver: u32, _software: usize, _flags: u32, _sdk: u32, device: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    unsafe { none(&[device]) };
    DXGI_ERROR_UNSUPPORTED
}

/// D3D10CreateDevice1.
///
/// # Safety
/// The pointers are what Direct3D's documentation asks for.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn D3D10CreateDevice1(_adapter: *mut c_void, _driver: u32, _software: usize, _flags: u32, _level: u32, _sdk: u32, device: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    unsafe { none(&[device]) };
    DXGI_ERROR_UNSUPPORTED
}

/// D3D10CreateDeviceAndSwapChain.
///
/// # Safety
/// The pointers are what Direct3D's documentation asks for.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn D3D10CreateDeviceAndSwapChain(_adapter: *mut c_void, _driver: u32, _software: usize, _flags: u32, _sdk: u32, _desc: *const c_void, chain: *mut *mut c_void, device: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    unsafe { none(&[chain, device]) };
    DXGI_ERROR_UNSUPPORTED
}

/// D3D10CreateDeviceAndSwapChain1.
///
/// # Safety
/// The pointers are what Direct3D's documentation asks for.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn D3D10CreateDeviceAndSwapChain1(_adapter: *mut c_void, _driver: u32, _software: usize, _flags: u32, _level: u32, _sdk: u32, _desc: *const c_void, chain: *mut *mut c_void, device: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    unsafe { none(&[chain, device]) };
    DXGI_ERROR_UNSUPPORTED
}

opos_d3d_abi::refuses! {
    D3D10CoreCreateDevice -> i32 = E_NOTIMPL;
    D3D10CompileEffectFromMemory -> i32 = E_NOTIMPL;
    D3D10CompileShader -> i32 = E_NOTIMPL;
    D3D10CreateBlob -> i32 = E_NOTIMPL;
    D3D10CreateEffectFromMemory -> i32 = E_NOTIMPL;
    D3D10CreateEffectPoolFromMemory -> i32 = E_NOTIMPL;
    D3D10CreateStateBlock -> i32 = E_NOTIMPL;
    D3D10DisassembleEffect -> i32 = E_NOTIMPL;
    D3D10DisassembleShader -> i32 = E_NOTIMPL;
    D3D10GetInputAndOutputSignatureBlob -> i32 = E_NOTIMPL;
    D3D10GetInputSignatureBlob -> i32 = E_NOTIMPL;
    D3D10GetOutputSignatureBlob -> i32 = E_NOTIMPL;
    D3D10GetShaderDebugInfo -> i32 = E_NOTIMPL;
    D3D10PreprocessShader -> i32 = E_NOTIMPL;
    D3D10ReflectShader -> i32 = E_NOTIMPL;
    D3D10StateBlockMaskDifference -> i32 = E_NOTIMPL;
    D3D10StateBlockMaskDisableAll -> i32 = E_NOTIMPL;
    D3D10StateBlockMaskDisableCapture -> i32 = E_NOTIMPL;
    D3D10StateBlockMaskEnableAll -> i32 = E_NOTIMPL;
    D3D10StateBlockMaskEnableCapture -> i32 = E_NOTIMPL;
    D3D10StateBlockMaskIntersect -> i32 = E_NOTIMPL;
    D3D10StateBlockMaskUnion -> i32 = E_NOTIMPL;
    D3D10StateBlockMaskGetSetting -> i32 = 0; // a BOOL
    D3D10GetVertexShaderProfile -> *const u8 = core::ptr::null();
    D3D10GetGeometryShaderProfile -> *const u8 = core::ptr::null();
    D3D10GetPixelShaderProfile -> *const u8 = core::ptr::null();
}
