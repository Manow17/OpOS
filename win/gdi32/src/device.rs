//! What a DC says of its device beyond drawing: pixel formats for OpenGL,
//! gamma ramps, the colour profile.
//!
//! OpOS has no OpenGL, so no pixel format either: programs are told so and
//! take their Direct3D path. The screen's gamma ramp is the neutral one and
//! stays it: SetDeviceGammaRamp takes that and refuses every other. There
//! are no colour profiles. The errors were measured on Windows 11
//! (win/tests/c/gdipixel.c); gdigamma.c tests what only OpOS answers.

use crate::state::{OBJ_MEMDC, with};
use crate::sys::{ERROR_INVALID_HANDLE, ERROR_INVALID_PARAMETER, set_error};

const ERROR_FILE_NOT_FOUND: u32 = 2;
const ERROR_NOT_SUPPORTED: u32 = 50;
const ERROR_MOD_NOT_FOUND: u32 = 126;
const ERROR_INVALID_PIXEL_FORMAT: u32 = 2000;

/// The object type of a DC; None if `hdc` is none.
fn kind(hdc: usize) -> Option<u32> {
    with(|g| g.dc(hdc).map(|dc| dc.kind))
}

fn refuse(error: u32) -> i32 {
    set_error(error);
    0
}

// --------------------------------------------------- pixel formats ----

/// No format: the error says whether that is the DC's fault.
fn no_format(hdc: usize) -> i32 {
    refuse(if kind(hdc).is_some() { ERROR_INVALID_PIXEL_FORMAT } else { ERROR_INVALID_HANDLE })
}

#[unsafe(no_mangle)]
pub extern "system" fn ChoosePixelFormat(hdc: usize, _wanted: usize) -> i32 {
    no_format(hdc)
}

#[unsafe(no_mangle)]
pub extern "system" fn DescribePixelFormat(hdc: usize, _format: i32, _size: u32, _out: usize) -> i32 {
    no_format(hdc)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetPixelFormat(hdc: usize) -> i32 {
    if hdc == 0 { 0 } else { no_format(hdc) }
}

#[unsafe(no_mangle)]
pub extern "system" fn SetPixelFormat(hdc: usize, format: i32, _wanted: usize) -> i32 {
    if format <= 0 && kind(hdc).is_some() {
        return refuse(ERROR_INVALID_PARAMETER);
    }
    no_format(hdc)
}

/// Nothing to swap: a DC in memory takes that, others do not.
#[unsafe(no_mangle)]
pub extern "system" fn SwapBuffers(hdc: usize) -> i32 {
    if kind(hdc) == Some(OBJ_MEMDC) { 1 } else { refuse(ERROR_INVALID_HANDLE) }
}

// ----------------------------------------------------- gamma ramps ----

/// Red, green and blue, 256 values each.
type Ramp = [[u16; 256]; 3];

/// Whether `hdc` has a ramp; the error if not.
fn ramped(hdc: usize) -> Result<(), u32> {
    match (hdc, kind(hdc)) {
        (_, Some(_)) => Ok(()),
        (0, None) => Err(ERROR_FILE_NOT_FOUND),
        (_, None) => Err(ERROR_MOD_NOT_FOUND),
    }
}

/// # Safety
/// `out` is null or holds three times 256 values.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDeviceGammaRamp(hdc: usize, out: *mut Ramp) -> i32 {
    if out.is_null() {
        return refuse(ERROR_INVALID_PARAMETER);
    }
    if let Err(e) = ramped(hdc) {
        return refuse(e);
    }
    let neutral = core::array::from_fn(|i| i as u16 * 257);
    // SAFETY: the caller's room.
    unsafe { out.write_unaligned([neutral; 3]) };
    set_error(0);
    1
}

/// # Safety
/// `ramp` is null or points at three times 256 values.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetDeviceGammaRamp(hdc: usize, ramp: *const Ramp) -> i32 {
    if ramp.is_null() {
        return refuse(ERROR_INVALID_PARAMETER);
    }
    if let Err(e) = ramped(hdc) {
        return refuse(e);
    }
    // SAFETY: the caller's values.
    let ramp = unsafe { ramp.read_unaligned() };
    // The screen takes eight bits of each value.
    let neutral = ramp.iter().all(|c| c.iter().enumerate().all(|(i, v)| usize::from(v >> 8) == i));
    if neutral { 1 } else { refuse(ERROR_NOT_SUPPORTED) }
}

// -------------------------------------------------- colour profile ----

fn no_profile(hdc: usize, size: *const u32) -> i32 {
    let known = kind(hdc).is_some() && !size.is_null();
    refuse(if known { ERROR_FILE_NOT_FOUND } else { ERROR_INVALID_PARAMETER })
}

#[unsafe(no_mangle)]
pub extern "system" fn GetICMProfileW(hdc: usize, size: *mut u32, _name: *mut u16) -> i32 {
    no_profile(hdc, size)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetICMProfileA(hdc: usize, size: *mut u32, _name: *mut u8) -> i32 {
    no_profile(hdc, size)
}
