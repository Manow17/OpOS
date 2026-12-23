//! Controllers in raw input: the HID devices GetRawInputDeviceList names
//! beside the keyboard and the mouse, what GetRawInputDeviceInfo says of
//! them, who asked for their WM_INPUT and what GetRawInputData gives.
//!
//! The seam between two pieces of Phase 7: piece 12 fills it (over
//! `opos-pads` and `opos-hid`), piece 13's raw input (`rawinput.rs`) calls
//! it. Until then there are no controllers here.

use alloc::vec::Vec;

const ERROR_INVALID_HANDLE: u32 = 6;

/// The controllers' hDevice values.
pub fn devices() -> Vec<usize> {
    Vec::new()
}

/// GetRawInputDeviceInfoW's part (`command` RIDI_*) for `device`: writes
/// what fits into `data` and returns the bytes needed, or the error for
/// SetLastError.
pub fn info(_device: usize, _command: u32, _data: &mut [u8]) -> Result<u32, u32> {
    Err(ERROR_INVALID_HANDLE)
}

/// RegisterRawInputDevices's part: `window` wants (or, by `flags`, no
/// longer wants) the input of the devices of this usage. False: the usage
/// is not a controller's.
pub fn register(_page: u16, _usage: u16, _flags: u32, _window: usize) -> bool {
    false
}

/// GetRawInputData's part (`command` RID_*) for the WM_INPUT handle `raw`:
/// writes what fits into `data` and returns the bytes needed; None: the
/// handle is not a controller's input.
pub fn input(_raw: usize, _command: u32, _data: &mut [u8]) -> Option<u32> {
    None
}
