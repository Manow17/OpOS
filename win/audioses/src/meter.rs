//! IAudioMeterInformation: the peaks of the last period, of the device (a
//! face of `endpoint.rs`'s object) and of a session (of `session.rs`'s).
//!
//! Measured on Windows 11 (`wasmeter.c`): the peaks of all channels are
//! only given for exactly as many as there are, after the check for null; a
//! session has no channels until it has a stream.

use crate::object::of;
use crate::session::Session;
use crate::state::{self, CHANNELS};
use core::ffi::c_void;
use opos_com::{E_INVALIDARG, E_POINTER, S_OK, UNKNOWN, Unknown};

#[repr(C)]
pub struct MeterTable {
    base: Unknown,
    get_peak: unsafe extern "system" fn(*mut c_void, *mut f32) -> i32,
    get_channel_count: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32,
    get_channels: unsafe extern "system" fn(*mut c_void, u32, *mut f32) -> i32,
    query_hardware: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32,
}

pub static DEVICE_METER: MeterTable =
    MeterTable { base: UNKNOWN, get_peak: get_peak::<Device>, get_channel_count: get_channel_count::<Device>, get_channels: get_channels::<Device>, query_hardware };
pub static SESSION_METER: MeterTable =
    MeterTable { base: UNKNOWN, get_peak: get_peak::<One>, get_channel_count: get_channel_count::<One>, get_channels: get_channels::<One>, query_hardware };

type Peaks = [f32; CHANNELS as usize];

/// Whose peaks a meter shows.
trait Metered {
    /// The peaks, and how many channels there are.
    ///
    /// # Safety
    /// `this` is a face of the object the meter belongs to.
    unsafe fn peaks(this: *mut c_void) -> Result<(Peaks, u32), i32>;
}

/// The device: all that is heard.
struct Device;
/// One session.
struct One;

impl Metered for Device {
    unsafe fn peaks(_this: *mut c_void) -> Result<(Peaks, u32), i32> {
        Ok((state::all()?.0.peak, CHANNELS))
    }
}

impl Metered for One {
    unsafe fn peaks(this: *mut c_void) -> Result<(Peaks, u32), i32> {
        // SAFETY: the caller's word.
        let session = unsafe { of::<Session>(this) };
        let (s, _) = session.now()?;
        // Whether another process's session has streams that stand still is
        // not known.
        let streams = s.active != 0 || !session.key.is_own() || state::has_clients(session.key.id);
        Ok((s.peak, if streams { CHANNELS } else { 0 }))
    }
}

unsafe extern "system" fn get_peak<M: Metered>(this: *mut c_void, out: *mut f32) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: a meter's face; `out` is checked.
    unsafe {
        match M::peaks(this) {
            Ok((peaks, _)) => out.write(peaks.iter().copied().fold(0.0, f32::max)),
            Err(e) => return e,
        }
    }
    S_OK
}

unsafe extern "system" fn get_channel_count<M: Metered>(this: *mut c_void, out: *mut u32) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: a meter's face; `out` is checked.
    unsafe {
        match M::peaks(this) {
            Ok((_, count)) => out.write(count),
            Err(e) => return e,
        }
    }
    S_OK
}

unsafe extern "system" fn get_channels<M: Metered>(this: *mut c_void, count: u32, out: *mut f32) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: a meter's face; `out` has room for `count`, which is checked.
    unsafe {
        match M::peaks(this) {
            Ok((peaks, channels)) if count == channels => core::ptr::copy_nonoverlapping(peaks.as_ptr(), out, count as usize),
            Ok(_) => return E_INVALIDARG,
            Err(e) => return e,
        }
    }
    S_OK
}

/// The mixer measures, not the card.
unsafe extern "system" fn query_hardware(_this: *mut c_void, out: *mut u32) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: checked; by COM's rules it can be written.
    unsafe { out.write(0) };
    S_OK
}
