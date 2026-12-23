//! IDirectSoundBuffer of the primary buffer: the settings of the whole mix.
//! As on Windows since Vista a program cannot write to it: it can set the
//! format it believes to be mixed in, and keep the device running.

use crate::buffer::{find, put_caps, put_format};
use crate::engine::{Device, Primary, STATE};
use crate::object::{self, IUNKNOWN, given, put, result};
use crate::*;
use core::ffi::c_void;
use core::sync::atomic::Ordering::Relaxed;

pub static PRIMARY: tables::SoundBuffer = tables::SoundBuffer {
    unknown: IUNKNOWN,
    get_caps,
    get_current_position,
    get_format,
    get_volume,
    get_pan,
    get_frequency,
    get_status,
    initialize,
    lock,
    play,
    set_current_position,
    set_format,
    set_volume,
    set_pan,
    set_frequency,
    stop,
    unlock,
    restore,
    set_fx,
    acquire_resources,
    get_object_in_path,
};

/// Runs a method's body on the device whose primary buffer `this` is.
///
/// # Safety
/// `this` is an interface its caller holds.
unsafe fn with(this: *mut c_void, body: impl FnOnce(&mut Device) -> Result<(), i32>) -> i32 {
    // SAFETY: the caller's word.
    let (mut state, key) = unsafe { find(this) };
    result(state.device(key).and_then(body))
}

/// Whether the buffer was asked for with a DSBCAPS_CTRL* flag.
unsafe fn has(this: *mut c_void, flag: u32) -> Result<(), i32> {
    // SAFETY: the caller's word.
    let flags = unsafe { object::of(this) }.flags.load(Relaxed);
    if flags & flag != 0 { Ok(()) } else { Err(DSERR_CONTROLUNAVAIL) }
}

unsafe extern "system" fn get_caps(this: *mut c_void, caps: *mut u32) -> i32 {
    /// What Windows says; nobody can reach the bytes.
    const BYTES: u32 = 32_768;
    // SAFETY: COM's rules for the caller, here and in every method below.
    unsafe { with(this, |_| put_caps(caps, object::of(this).flags.load(Relaxed), BYTES)) }
}

unsafe extern "system" fn get_current_position(this: *mut c_void, play: *mut u32, write: *mut u32) -> i32 {
    // SAFETY: as above.
    unsafe { with(this, |_| Err(if play.is_null() && write.is_null() { E_INVALIDARG } else { DSERR_PRIOLEVELNEEDED })) }
}

unsafe extern "system" fn get_format(this: *mut c_void, out: *mut u8, size: u32, written: *mut u32) -> i32 {
    // SAFETY: as above.
    unsafe { with(this, |d| put_format(&d.primary.format, out, size, written)) }
}

unsafe extern "system" fn set_format(this: *mut c_void, format: *const u8) -> i32 {
    // SAFETY: as above.
    unsafe {
        with(this, |d| {
            let wave = Wave::read(format)?;
            if d.level < DSSCL_PRIORITY {
                return Err(DSERR_PRIOLEVELNEEDED);
            }
            if wave.channels() > 2 && !wave.is_extensible() {
                return Err(DSERR_ALLOCATED);
            }
            d.primary.format = wave;
            Ok(())
        })
    }
}

unsafe extern "system" fn get_volume(this: *mut c_void, volume: *mut i32) -> i32 {
    // SAFETY: as above.
    unsafe { with(this, |d| given(volume).and_then(|()| has(this, DSBCAPS_CTRLVOLUME)).and_then(|()| put(volume, d.primary.volume))) }
}

unsafe extern "system" fn get_pan(this: *mut c_void, pan: *mut i32) -> i32 {
    // SAFETY: as above.
    unsafe { with(this, |d| given(pan).and_then(|()| has(this, DSBCAPS_CTRLPAN)).and_then(|()| put(pan, d.primary.pan))) }
}

/// SetVolume and SetPan, which every buffer of the device feels.
unsafe fn set(this: *mut c_void, flag: u32, in_range: bool, change: impl FnOnce(&mut Primary)) -> i32 {
    if !in_range {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's word.
    let changed = unsafe { with(this, |d| has(this, flag).map(|()| change(&mut d.primary))) };
    if changed == S_OK {
        // SAFETY: as above.
        STATE.hold().settle_all(unsafe { object::of(this) }.key.load(Relaxed));
    }
    changed
}

unsafe extern "system" fn set_volume(this: *mut c_void, volume: i32) -> i32 {
    // SAFETY: as above.
    unsafe { set(this, DSBCAPS_CTRLVOLUME, VOLUMES.contains(&volume), |p| p.volume = volume) }
}

unsafe extern "system" fn set_pan(this: *mut c_void, pan: i32) -> i32 {
    // SAFETY: as above.
    unsafe { set(this, DSBCAPS_CTRLPAN, PANS.contains(&pan), |p| p.pan = pan) }
}

unsafe extern "system" fn get_frequency(_this: *mut c_void, frequency: *mut u32) -> i32 {
    result(given(frequency).and(Err(DSERR_CONTROLUNAVAIL)))
}

unsafe extern "system" fn set_frequency(_this: *mut c_void, _frequency: u32) -> i32 {
    DSERR_CONTROLUNAVAIL
}

unsafe extern "system" fn get_status(this: *mut c_void, status: *mut u32) -> i32 {
    /// DSBSTATUS_PLAYING and LOOPING.
    const PLAYS: u32 = 5;
    // SAFETY: as above.
    unsafe { with(this, |d| put(status, if d.primary.plays { PLAYS } else { 0 })) }
}

unsafe extern "system" fn initialize(_this: *mut c_void, _device: *mut c_void, _description: *const u32) -> i32 {
    DSERR_ALREADYINITIALIZED
}

/// Lock needs DSSCL_WRITEPRIMARY, which no program gets.
unsafe extern "system" fn lock(_this: *mut c_void, _at: u32, _bytes: u32, p1: *mut *mut u8, n1: *mut u32, p2: *mut *mut u8, n2: *mut u32, _flags: u32) -> i32 {
    // SAFETY: as above; the second part's two may be null.
    unsafe {
        let nothing = put(p1, core::ptr::null_mut()).and_then(|()| put(n1, 0));
        let _ = (put(p2, core::ptr::null_mut()), put(n2, 0));
        result(nothing.and(Err(DSERR_PRIOLEVELNEEDED)))
    }
}

unsafe extern "system" fn unlock(_this: *mut c_void, _p1: *mut u8, _n1: u32, _p2: *mut u8, _n2: u32) -> i32 {
    DSERR_PRIOLEVELNEEDED
}

unsafe extern "system" fn play(this: *mut c_void, reserved: u32, priority: u32, flags: u32) -> i32 {
    if reserved != 0 || priority != 0 || flags != DSBPLAY_LOOPING {
        return E_INVALIDARG;
    }
    // SAFETY: as above.
    let (mut state, key) = unsafe { find(this) };
    result(state.play_primary(key))
}

unsafe extern "system" fn stop(this: *mut c_void) -> i32 {
    // SAFETY: as above.
    unsafe { with(this, |d| Ok(d.primary.plays = false)) }
}

unsafe extern "system" fn set_current_position(_this: *mut c_void, _at: u32) -> i32 {
    DSERR_INVALIDCALL
}

unsafe extern "system" fn restore(_this: *mut c_void) -> i32 {
    S_OK
}

// IDirectSoundBuffer8's methods: the primary buffer does not give that
// interface, but the table has their places.

unsafe extern "system" fn set_fx(_this: *mut c_void, _count: u32, _effects: *const c_void, _results: *mut u32) -> i32 {
    DSERR_CONTROLUNAVAIL
}

unsafe extern "system" fn acquire_resources(_this: *mut c_void, _flags: u32, _count: u32, _results: *mut u32) -> i32 {
    DSERR_INVALIDCALL
}

unsafe extern "system" fn get_object_in_path(_this: *mut c_void, _object: *const Guid, _index: u32, _iid: *const Guid, _out: *mut *mut c_void) -> i32 {
    DSERR_CONTROLUNAVAIL
}
