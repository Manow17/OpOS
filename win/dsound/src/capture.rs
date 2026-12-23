//! IDirectSoundCapture and IDirectSoundFullDuplex: OpOS records nothing yet,
//! so every way to them ends with DSERR_NODRIVER, as on a PC without a
//! microphone. Wrong arguments are told first, as on Windows.

use crate::device::Description;
use crate::object::{IUNKNOWN, given, result};
use crate::*;
use core::ffi::c_void;

pub static CAPTURE: tables::Capture = tables::Capture { unknown: IUNKNOWN, create_capture_buffer, get_caps, initialize };
pub static DUPLEX: tables::FullDuplex = tables::FullDuplex { unknown: IUNKNOWN, initialize: initialize_duplex };

unsafe extern "system" fn create_capture_buffer(_this: *mut c_void, _description: *const u32, _out: *mut *mut c_void, _outer: *mut c_void) -> i32 {
    DSERR_UNINITIALIZED
}

unsafe extern "system" fn get_caps(_this: *mut c_void, _caps: *mut u32) -> i32 {
    DSERR_UNINITIALIZED
}

unsafe extern "system" fn initialize(_this: *mut c_void, _id: *const Guid) -> i32 {
    DSERR_NODRIVER
}

unsafe extern "system" fn initialize_duplex(_this: *mut c_void, _in: *const Guid, _out: *const Guid, input: *const u32, output: *const u32, window: usize, level: u32, b1: *mut *mut c_void, b2: *mut *mut c_void) -> i32 {
    // SAFETY: COM's rules for the caller.
    result(unsafe { duplex(input, output, window, level, b1, b2) }.and(Err(DSERR_NODRIVER)))
}

/// Whether the arguments of a full-duplex object make sense.
unsafe fn duplex(input: *const u32, output: *const u32, window: usize, level: u32, b1: *mut *mut c_void, b2: *mut *mut c_void) -> Result<(), i32> {
    (given(input)?, given(output)?, given(b1)?, given(b2)?);
    // SAFETY: a DSCBUFFERDESC has its size in bytes at 8 and its format at
    // 16; the other is a DSBUFFERDESC.
    let bytes = unsafe {
        Description::read(output)?.secondary(true)?;
        Wave::read((input.add(4) as *const *const u8).read_unaligned())?;
        input.add(2).read_unaligned()
    };
    if bytes == 0 || window == 0 || !(DSSCL_NORMAL..=DSSCL_WRITEPRIMARY).contains(&level) { Err(E_INVALIDARG) } else { Ok(()) }
}

/// DirectSoundCaptureCreate.
///
/// # Safety
/// The arguments are a program's: null or valid.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DirectSoundCaptureCreate(_id: *const Guid, out: *mut *mut c_void, outer: *mut c_void) -> i32 {
    match () {
        () if out.is_null() => E_INVALIDARG,
        () if !outer.is_null() => CLASS_E_NOAGGREGATION,
        () => DSERR_NODRIVER,
    }
}

/// DirectSoundCaptureCreate8.
///
/// # Safety
/// As for `DirectSoundCaptureCreate`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DirectSoundCaptureCreate8(id: *const Guid, out: *mut *mut c_void, outer: *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    unsafe { DirectSoundCaptureCreate(id, out, outer) }
}

/// DirectSoundFullDuplexCreate.
///
/// # Safety
/// As for `DirectSoundCaptureCreate`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DirectSoundFullDuplexCreate(
    _in: *const Guid,
    _out: *const Guid,
    input: *const u32,
    output: *const u32,
    window: usize,
    level: u32,
    object: *mut *mut c_void,
    b1: *mut *mut c_void,
    b2: *mut *mut c_void,
    outer: *mut c_void,
) -> i32 {
    // SAFETY: the caller's word.
    let wrong = given(object).and_then(|()| unsafe { duplex(input, output, window, level, b1, b2) });
    result(wrong.and(Err(if outer.is_null() { DSERR_NODRIVER } else { CLASS_E_NOAGGREGATION })))
}

/// DirectSoundCaptureEnumerateA: there is nothing to call back for.
#[unsafe(no_mangle)]
pub extern "system" fn DirectSoundCaptureEnumerateA(callback: *const c_void, _context: *mut c_void) -> i32 {
    result(given(callback))
}

/// DirectSoundCaptureEnumerateW: as A.
#[unsafe(no_mangle)]
pub extern "system" fn DirectSoundCaptureEnumerateW(callback: *const c_void, _context: *mut c_void) -> i32 {
    result(given(callback))
}
