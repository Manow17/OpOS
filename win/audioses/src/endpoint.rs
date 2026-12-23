//! IAudioEndpointVolume and Ex: the master volume, with the device's meter
//! (`meter.rs`) as the other face of the object.
//!
//! The kernel has a factor of the samples; programs see a scalar, the place
//! of a slider (`opos_audioclient::slider`), and decibels. There is one
//! volume for all channels, so setting one channel sets both.
//!
//! Measured on Windows 11 (`wasvol.c`): null pointers are E_POINTER before
//! the channel is looked at; registering null is E_INVALIDARG; taking back a
//! callback always succeeds, and takes back all its registrations with the
//! object. The current step is the one nearest to the scalar, of 51. What a
//! program sets, and what it is told of that, follows the documentation.

use crate::events::{self, Source};
use crate::meter::{DEVICE_METER, MeterTable};
use crate::object::{destroy, face, give, new, of};
use crate::session::{IID_METER, context, result};
use crate::state::{self, CHANNELS};
use crate::volume::is_volume;
use core::ffi::c_void;
use core::mem::offset_of;
use opos_audioclient::{factor, slider};
use opos_com::{E_INVALIDARG, E_NOINTERFACE, E_POINTER, Face, Guid, Head, Kind, S_FALSE, S_OK, UNKNOWN, Unknown, guid};
use opos_rtl::math::{ceil, floor, log10, pow, round};
use opos_winabi::audio::Level;

const IID_VOLUME: Guid = guid("5CDF2C82-841E-4546-9722-0CF74078229A");
const IID_VOLUME_EX: Guid = guid("66E11784-F695-4F28-A505-A7080081A78F");

/// The range in decibels. Its bottom is silence: the lowest step above it
/// is at -68 dB.
const BOTTOM: f32 = -96.0;
const TOP: f32 = 0.0;
const INCREMENT: f32 = 0.5;
/// The steps' numbers are 0 to this.
const LAST_STEP: u32 = 50;

#[repr(C)]
struct Endpoint {
    head: Head,
    volume: Face<VolumeTable>,
    meter: Face<MeterTable>,
}

#[repr(C)]
struct VolumeTable {
    base: Unknown,
    register: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32,
    unregister: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32,
    get_channel_count: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32,
    set_level: unsafe extern "system" fn(*mut c_void, f32, *const Guid) -> i32,
    set_scalar: unsafe extern "system" fn(*mut c_void, f32, *const Guid) -> i32,
    get_level: unsafe extern "system" fn(*mut c_void, *mut f32) -> i32,
    get_scalar: unsafe extern "system" fn(*mut c_void, *mut f32) -> i32,
    set_channel_level: unsafe extern "system" fn(*mut c_void, u32, f32, *const Guid) -> i32,
    set_channel_scalar: unsafe extern "system" fn(*mut c_void, u32, f32, *const Guid) -> i32,
    get_channel_level: unsafe extern "system" fn(*mut c_void, u32, *mut f32) -> i32,
    get_channel_scalar: unsafe extern "system" fn(*mut c_void, u32, *mut f32) -> i32,
    set_mute: unsafe extern "system" fn(*mut c_void, i32, *const Guid) -> i32,
    get_mute: unsafe extern "system" fn(*mut c_void, *mut i32) -> i32,
    get_step_info: unsafe extern "system" fn(*mut c_void, *mut u32, *mut u32) -> i32,
    step_up: unsafe extern "system" fn(*mut c_void, *const Guid) -> i32,
    step_down: unsafe extern "system" fn(*mut c_void, *const Guid) -> i32,
    query_hardware: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32,
    get_range: unsafe extern "system" fn(*mut c_void, *mut f32, *mut f32, *mut f32) -> i32,
    // IAudioEndpointVolumeEx
    get_channel_range: unsafe extern "system" fn(*mut c_void, u32, *mut f32, *mut f32, *mut f32) -> i32,
}

static VOLUME: VolumeTable = VolumeTable {
    base: UNKNOWN,
    register,
    unregister,
    get_channel_count,
    set_level,
    set_scalar,
    get_level,
    get_scalar,
    set_channel_level,
    set_channel_scalar,
    get_channel_level,
    get_channel_scalar,
    set_mute,
    get_mute,
    get_step_info,
    step_up,
    step_down,
    query_hardware,
    get_range,
    get_channel_range,
};

static ENDPOINT: Kind = Kind {
    faces: &[(IID_VOLUME, offset_of!(Endpoint, volume)), (IID_VOLUME_EX, offset_of!(Endpoint, volume)), (IID_METER, offset_of!(Endpoint, meter))],
    destroy: destroy_endpoint,
};

/// # Safety
/// `head` is an `Endpoint` whose count is 0.
unsafe fn destroy_endpoint(head: *mut Head) {
    events::forget(head as usize);
    // SAFETY: the caller's word.
    unsafe { destroy::<Endpoint>(head) };
}

/// IMMDevice::Activate for the device's volume and meter; `out` can be
/// written.
pub fn activate(iid: &Guid, out: *mut *mut c_void) -> i32 {
    if ![IID_VOLUME, IID_VOLUME_EX, IID_METER].contains(iid) {
        return E_NOINTERFACE;
    }
    let e = new(|head| Endpoint { head: crate::object::head(&ENDPOINT), volume: face(&VOLUME, head), meter: face(&DEVICE_METER, head) });
    // SAFETY: a new object; the caller's `out`.
    unsafe { give(&raw mut (*e).volume as *mut c_void, iid, out) }
}

// ------------------------------------------------------- the curve ----

/// The scalar programs see for the kernel's factor.
pub fn scalar(volume: f32) -> f32 {
    slider(volume)
}

fn decibels(volume: f32) -> f32 {
    if volume <= 0.0 { BOTTOM } else { (20.0 * log10(f64::from(volume)).0).max(f64::from(BOTTOM)) as f32 }
}

fn from_decibels(level: f32) -> f32 {
    if level <= BOTTOM { 0.0 } else { pow(10.0, f64::from(level) / 20.0).0 as f32 }
}

/// Where the volume stands among the steps, as a number between them.
fn place(volume: f32) -> f64 {
    f64::from(scalar(volume)) * f64::from(LAST_STEP)
}

/// The volume of the step next to where `volume` stands, `up` or down.
fn stepped(volume: f32, up: bool) -> f32 {
    // A scalar that is a step's but for its rounding counts as that step.
    const ROUNDING: f64 = 1e-3;
    let to = if up { floor(place(volume) + ROUNDING) + 1.0 } else { ceil(place(volume) - ROUNDING) - 1.0 };
    factor((to.clamp(0.0, f64::from(LAST_STEP)) / f64::from(LAST_STEP)) as f32)
}

// ------------------------------------------------------ the methods ----

fn change(set: impl FnOnce(&mut Level), by: Guid) -> i32 {
    result(state::set_master(set, by).map(|_| ()))
}

/// Gives a program what `read` finds in the master level.
///
/// # Safety
/// `out` is null or can be written.
unsafe fn give_level<T>(out: *mut T, read: impl FnOnce(Level) -> T) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    match state::all() {
        // SAFETY: the caller's word; checked for null.
        Ok((levels, _)) => unsafe { out.write(read(levels.master)) },
        Err(e) => return e,
    }
    S_OK
}

/// The same for a channel, 0 and E_INVALIDARG for one there is not.
///
/// # Safety
/// `out` is null or can be written.
unsafe fn give_channel(channel: u32, out: *mut f32, read: impl FnOnce(Level) -> f32) -> i32 {
    if !out.is_null() && channel >= CHANNELS {
        // SAFETY: the caller's word; checked for null.
        unsafe { out.write(0.0) };
        return E_INVALIDARG;
    }
    // SAFETY: the caller's word.
    unsafe { give_level(out, read) }
}

fn owner(this: *mut c_void) -> usize {
    // SAFETY: the methods below pass their `this`: an endpoint's face.
    unsafe { &raw const of::<Endpoint>(this).head as usize }
}

unsafe extern "system" fn register(this: *mut c_void, callback: *mut c_void) -> i32 {
    if callback.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the program's IAudioEndpointVolumeCallback.
    unsafe { events::listen(owner(this), Source::Master, callback) }
}

unsafe extern "system" fn unregister(this: *mut c_void, callback: *mut c_void) -> i32 {
    if callback.is_null() {
        return E_INVALIDARG;
    }
    events::unlisten_all(owner(this), callback);
    S_OK
}

unsafe extern "system" fn get_channel_count(_this: *mut c_void, out: *mut u32) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: checked; by COM's rules it can be written.
    unsafe { out.write(CHANNELS) };
    S_OK
}

unsafe extern "system" fn set_level(_this: *mut c_void, level: f32, by: *const Guid) -> i32 {
    if !(BOTTOM..=TOP).contains(&level) {
        return E_INVALIDARG;
    }
    // SAFETY: null or a GUID.
    change(|l| l.volume = from_decibels(level), unsafe { context(by) })
}

unsafe extern "system" fn set_scalar(_this: *mut c_void, scalar: f32, by: *const Guid) -> i32 {
    if !is_volume(scalar) {
        return E_INVALIDARG;
    }
    // SAFETY: null or a GUID.
    change(|l| l.volume = factor(scalar), unsafe { context(by) })
}

unsafe extern "system" fn get_level(_this: *mut c_void, out: *mut f32) -> i32 {
    // SAFETY: as `give_level` wants it, by COM's rules.
    unsafe { give_level(out, |l| decibels(l.volume)) }
}

unsafe extern "system" fn get_scalar(_this: *mut c_void, out: *mut f32) -> i32 {
    // SAFETY: as `give_level` wants it, by COM's rules.
    unsafe { give_level(out, |l| scalar(l.volume)) }
}

unsafe extern "system" fn set_channel_level(this: *mut c_void, channel: u32, level: f32, by: *const Guid) -> i32 {
    // SAFETY: passed on.
    if channel < CHANNELS { unsafe { set_level(this, level, by) } } else { E_INVALIDARG }
}

unsafe extern "system" fn set_channel_scalar(this: *mut c_void, channel: u32, scalar: f32, by: *const Guid) -> i32 {
    // SAFETY: passed on.
    if channel < CHANNELS { unsafe { set_scalar(this, scalar, by) } } else { E_INVALIDARG }
}

unsafe extern "system" fn get_channel_level(_this: *mut c_void, channel: u32, out: *mut f32) -> i32 {
    // SAFETY: as `give_channel` wants it, by COM's rules.
    unsafe { give_channel(channel, out, |l| decibels(l.volume)) }
}

unsafe extern "system" fn get_channel_scalar(_this: *mut c_void, channel: u32, out: *mut f32) -> i32 {
    // SAFETY: as `give_channel` wants it, by COM's rules.
    unsafe { give_channel(channel, out, |l| scalar(l.volume)) }
}

/// S_FALSE if it already was so.
unsafe extern "system" fn set_mute(_this: *mut c_void, mute: i32, by: *const Guid) -> i32 {
    // SAFETY: null or a GUID.
    match state::set_master(|l| l.muted = u32::from(mute != 0), unsafe { context(by) }) {
        Ok(changed) => if changed { S_OK } else { S_FALSE },
        Err(e) => e,
    }
}

unsafe extern "system" fn get_mute(_this: *mut c_void, out: *mut i32) -> i32 {
    // SAFETY: as `give_level` wants it, by COM's rules.
    unsafe { give_level(out, |l| i32::from(l.muted != 0)) }
}

unsafe extern "system" fn get_step_info(_this: *mut c_void, step: *mut u32, count: *mut u32) -> i32 {
    if count.is_null() {
        return E_POINTER;
    }
    // SAFETY: `step` as `give_level` wants it; `count` is checked.
    unsafe {
        let r = give_level(step, |l| round(place(l.volume)) as u32);
        if r == S_OK {
            count.write(LAST_STEP + 1);
        }
        r
    }
}

unsafe extern "system" fn step_up(_this: *mut c_void, by: *const Guid) -> i32 {
    // SAFETY: null or a GUID.
    change(|l| l.volume = stepped(l.volume, true), unsafe { context(by) })
}

unsafe extern "system" fn step_down(_this: *mut c_void, by: *const Guid) -> i32 {
    // SAFETY: null or a GUID.
    change(|l| l.volume = stepped(l.volume, false), unsafe { context(by) })
}

/// The mixer does it all, not the card.
unsafe extern "system" fn query_hardware(_this: *mut c_void, out: *mut u32) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: checked; by COM's rules it can be written.
    unsafe { out.write(0) };
    S_OK
}

unsafe extern "system" fn get_range(_this: *mut c_void, low: *mut f32, high: *mut f32, by: *mut f32) -> i32 {
    if low.is_null() || high.is_null() || by.is_null() {
        return E_POINTER;
    }
    // SAFETY: checked; by COM's rules they can be written.
    unsafe {
        low.write(BOTTOM);
        high.write(TOP);
        by.write(INCREMENT);
    }
    S_OK
}

unsafe extern "system" fn get_channel_range(this: *mut c_void, channel: u32, low: *mut f32, high: *mut f32, by: *mut f32) -> i32 {
    // SAFETY: passed on.
    let r = unsafe { get_range(this, low, high, by) };
    if r != S_OK || channel < CHANNELS {
        return r;
    }
    // SAFETY: `get_range` has written them.
    unsafe {
        low.write(0.0);
        high.write(0.0);
        by.write(0.0);
    }
    E_INVALIDARG
}
