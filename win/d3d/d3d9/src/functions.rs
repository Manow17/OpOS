//! What d3d9.dll exports.

use core::ffi::c_void;

const D3DERR_NOTAVAILABLE: i32 = 0x8876_086A_u32 as i32;

/// Direct3DCreate9Ex. Nothing supports it before piece 16.
///
/// # Safety
/// The pointers are what Direct3D's documentation asks for.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Direct3DCreate9Ex(_sdk: u32, out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    unsafe { out.as_mut() }.into_iter().for_each(|o| *o = core::ptr::null_mut());
    D3DERR_NOTAVAILABLE
}

opos_d3d_abi::refuses! {
    Direct3DCreate9 -> *mut c_void = core::ptr::null_mut();
    Direct3DShaderValidatorCreate9 -> *mut c_void = core::ptr::null_mut();
    D3DPERF_BeginEvent -> i32 = -1; // nobody records
    D3DPERF_EndEvent -> i32 = -1;
    D3DPERF_GetStatus -> u32 = 0;
    D3DPERF_QueryRepeatFrame -> i32 = 0;
    D3DPERF_SetMarker;
    D3DPERF_SetOptions;
    D3DPERF_SetRegion;
    DebugSetLevel -> i32 = 0;
    DebugSetMute;
}
