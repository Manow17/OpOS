//! IDirectSound3DBuffer and IDirectSound3DListener on [`crate::space`]'s
//! parameters. A sound's belong to its buffer, the listener's to the
//! device, so they outlive the primary buffer that gave the interface.
//!
//! Set with DS3D_DEFERRED, a value waits for CommitDeferredSettings, which
//! brings in what waits on the listener and on every buffer of the device
//! together; until then the getters give the old ones.

use crate::buffer::find;
use crate::object::{IUNKNOWN, given, put, result};
use crate::space::{Buffer, Listener, Vector};
use crate::*;
use core::ffi::c_void;

pub static BUFFER3D: tables::Buffer3d = tables::Buffer3d {
    unknown: IUNKNOWN,
    get_all_parameters: buffer_all,
    get_cone_angles,
    get_cone_orientation,
    get_cone_outside_volume,
    get_max_distance,
    get_min_distance,
    get_mode,
    get_position: buffer_position,
    get_velocity: buffer_velocity,
    set_all_parameters: set_buffer_all,
    set_cone_angles,
    set_cone_orientation,
    set_cone_outside_volume,
    set_max_distance,
    set_min_distance,
    set_mode,
    set_position: set_buffer_position,
    set_velocity: set_buffer_velocity,
};

pub static LISTENER: tables::Listener3d = tables::Listener3d {
    unknown: IUNKNOWN,
    get_all_parameters: listener_all,
    get_distance_factor,
    get_doppler_factor,
    get_orientation,
    get_position: listener_position,
    get_rolloff_factor,
    get_velocity: listener_velocity,
    set_all_parameters: set_listener_all,
    set_distance_factor,
    set_doppler_factor,
    set_orientation,
    set_position: set_listener_position,
    set_rolloff_factor,
    set_velocity: set_listener_velocity,
    commit_deferred_settings,
};

/// Reads a buffer's parameters in force.
///
/// # Safety
/// `this` is an interface its caller holds.
unsafe fn buffer(this: *mut c_void, read: impl FnOnce(&Buffer) -> Result<(), i32>) -> i32 {
    // SAFETY: the caller's word.
    let (mut state, key) = unsafe { find(this) };
    result(state.sound(key).and_then(|s| read(s.place.as_ref().ok_or(DSERR_CONTROLUNAVAIL)?.now())))
}

/// Changes a buffer's parameters now or at the next commit.
///
/// # Safety
/// `this` is an interface its caller holds.
unsafe fn set_buffer(this: *mut c_void, apply: u32, marks: u32, change: impl FnOnce(&mut Buffer) -> i32) -> i32 {
    // SAFETY: the caller's word.
    let (mut state, key) = unsafe { find(this) };
    let code = match state.sound(key).map(|s| s.place.as_mut()) {
        Ok(Some(place)) => place.set(apply, marks, change),
        Ok(None) => DSERR_CONTROLUNAVAIL,
        Err(code) => code,
    };
    state.settle(key);
    code
}

/// Reads the listener's parameters in force.
///
/// # Safety
/// `this` is an interface its caller holds.
unsafe fn listener(this: *mut c_void, read: impl FnOnce(&Listener) -> Result<(), i32>) -> i32 {
    // SAFETY: the caller's word.
    let (mut state, key) = unsafe { find(this) };
    result(state.device(key).and_then(|d| read(d.listener.now())))
}

/// Changes the listener's parameters now or at the next commit.
///
/// # Safety
/// `this` is an interface its caller holds.
unsafe fn set_listener(this: *mut c_void, apply: u32, marks: u32, change: impl FnOnce(&mut Listener) -> i32) -> i32 {
    // SAFETY: the caller's word.
    let (mut state, key) = unsafe { find(this) };
    let code = state.device(key).map_or_else(|code| code, |d| d.listener.set(apply, marks, change));
    state.settle_all(key);
    code
}

/// GetAllParameters: `all` holds its own size.
unsafe fn put_all<T: Copy>(all: *mut T, value: &T) -> Result<(), i32> {
    given(all)?;
    // SAFETY: the caller's word: both structures begin with their size.
    if unsafe { (all as *const u32).read_unaligned() } as usize != size_of::<T>() {
        return Err(E_INVALIDARG);
    }
    // SAFETY: as above.
    unsafe { put(all, *value) }
}

/// SetAllParameters: like Windows it writes the vectors, made unit length,
/// back into the program's structure.
unsafe fn take_all<T: Copy>(all: *const T, set: impl FnOnce(&mut T) -> i32) -> i32 {
    if all.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's word; the structure is a program's variable, for
    // all that the interface calls it constant.
    unsafe {
        if (all as *const u32).read_unaligned() as usize != size_of::<T>() {
            return E_INVALIDARG;
        }
        let mut value = all.read_unaligned();
        let code = set(&mut value);
        if code == S_OK {
            all.cast_mut().write_unaligned(value);
        }
        code
    }
}

// ------------------------------------------------------------ buffers ----

unsafe extern "system" fn buffer_all(this: *mut c_void, all: *mut Buffer) -> i32 {
    // SAFETY: COM's rules for the caller, here and in every method below.
    unsafe { buffer(this, |b| put_all(all, b)) }
}

unsafe extern "system" fn get_cone_angles(this: *mut c_void, inside: *mut u32, outside: *mut u32) -> i32 {
    if inside.is_null() && outside.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: as above; one of the two may be null.
    unsafe {
        buffer(this, |b| {
            let _ = (put(inside, b.inside_angle), put(outside, b.outside_angle));
            Ok(())
        })
    }
}

unsafe extern "system" fn get_cone_orientation(this: *mut c_void, v: *mut Vector) -> i32 {
    // SAFETY: as above.
    unsafe { buffer(this, |b| put(v, b.cone)) }
}

unsafe extern "system" fn get_cone_outside_volume(this: *mut c_void, volume: *mut i32) -> i32 {
    // SAFETY: as above.
    unsafe { buffer(this, |b| put(volume, b.outside_volume)) }
}

unsafe extern "system" fn get_max_distance(this: *mut c_void, distance: *mut f32) -> i32 {
    // SAFETY: as above.
    unsafe { buffer(this, |b| put(distance, b.max)) }
}

unsafe extern "system" fn get_min_distance(this: *mut c_void, distance: *mut f32) -> i32 {
    // SAFETY: as above.
    unsafe { buffer(this, |b| put(distance, b.min)) }
}

unsafe extern "system" fn get_mode(this: *mut c_void, mode: *mut u32) -> i32 {
    // SAFETY: as above.
    unsafe { buffer(this, |b| put(mode, b.mode)) }
}

unsafe extern "system" fn buffer_position(this: *mut c_void, v: *mut Vector) -> i32 {
    // SAFETY: as above.
    unsafe { buffer(this, |b| put(v, b.position)) }
}

unsafe extern "system" fn buffer_velocity(this: *mut c_void, v: *mut Vector) -> i32 {
    // SAFETY: as above.
    unsafe { buffer(this, |b| put(v, b.velocity)) }
}

unsafe extern "system" fn set_buffer_all(this: *mut c_void, all: *const Buffer, apply: u32) -> i32 {
    // SAFETY: as above.
    unsafe { take_all(all, |all| set_buffer(this, apply, Buffer::ALL, |b| b.set_all(all))) }
}

unsafe extern "system" fn set_cone_angles(this: *mut c_void, inside: u32, outside: u32, apply: u32) -> i32 {
    // SAFETY: as above.
    unsafe { set_buffer(this, apply, Buffer::ANGLES, |b| b.set_angles(inside, outside)) }
}

unsafe extern "system" fn set_cone_orientation(this: *mut c_void, x: f32, y: f32, z: f32, apply: u32) -> i32 {
    // SAFETY: as above.
    unsafe { set_buffer(this, apply, Buffer::CONE, |b| b.set_cone(Vector::new(x, y, z))) }
}

unsafe extern "system" fn set_cone_outside_volume(this: *mut c_void, volume: i32, apply: u32) -> i32 {
    // SAFETY: as above.
    unsafe { set_buffer(this, apply, Buffer::OUTSIDE_VOLUME, |b| b.set_outside_volume(volume)) }
}

unsafe extern "system" fn set_max_distance(this: *mut c_void, distance: f32, apply: u32) -> i32 {
    // SAFETY: as above.
    unsafe { set_buffer(this, apply, Buffer::MAX, |b| b.set_max(distance)) }
}

unsafe extern "system" fn set_min_distance(this: *mut c_void, distance: f32, apply: u32) -> i32 {
    // SAFETY: as above.
    unsafe { set_buffer(this, apply, Buffer::MIN, |b| b.set_min(distance)) }
}

unsafe extern "system" fn set_mode(this: *mut c_void, mode: u32, apply: u32) -> i32 {
    // SAFETY: as above.
    unsafe { set_buffer(this, apply, Buffer::MODE, |b| b.set_mode(mode)) }
}

unsafe extern "system" fn set_buffer_position(this: *mut c_void, x: f32, y: f32, z: f32, apply: u32) -> i32 {
    // SAFETY: as above.
    unsafe { set_buffer(this, apply, Buffer::POSITION, |b| b.set_position(Vector::new(x, y, z))) }
}

unsafe extern "system" fn set_buffer_velocity(this: *mut c_void, x: f32, y: f32, z: f32, apply: u32) -> i32 {
    // SAFETY: as above.
    unsafe { set_buffer(this, apply, Buffer::VELOCITY, |b| b.set_velocity(Vector::new(x, y, z))) }
}

// ----------------------------------------------------------- listener ----

unsafe extern "system" fn listener_all(this: *mut c_void, all: *mut Listener) -> i32 {
    // SAFETY: as above.
    unsafe { listener(this, |l| put_all(all, l)) }
}

unsafe extern "system" fn get_distance_factor(this: *mut c_void, factor: *mut f32) -> i32 {
    // SAFETY: as above.
    unsafe { listener(this, |l| put(factor, l.distance)) }
}

unsafe extern "system" fn get_doppler_factor(this: *mut c_void, factor: *mut f32) -> i32 {
    // SAFETY: as above.
    unsafe { listener(this, |l| put(factor, l.doppler)) }
}

unsafe extern "system" fn get_orientation(this: *mut c_void, front: *mut Vector, top: *mut Vector) -> i32 {
    // SAFETY: as above.
    unsafe {
        listener(this, |l| {
            (given(front)?, given(top)?);
            put(front, l.front).and_then(|()| put(top, l.top))
        })
    }
}

unsafe extern "system" fn listener_position(this: *mut c_void, v: *mut Vector) -> i32 {
    // SAFETY: as above.
    unsafe { listener(this, |l| put(v, l.position)) }
}

unsafe extern "system" fn get_rolloff_factor(this: *mut c_void, factor: *mut f32) -> i32 {
    // SAFETY: as above.
    unsafe { listener(this, |l| put(factor, l.rolloff)) }
}

unsafe extern "system" fn listener_velocity(this: *mut c_void, v: *mut Vector) -> i32 {
    // SAFETY: as above.
    unsafe { listener(this, |l| put(v, l.velocity)) }
}

unsafe extern "system" fn set_listener_all(this: *mut c_void, all: *const Listener, apply: u32) -> i32 {
    // SAFETY: as above.
    unsafe { take_all(all, |all| set_listener(this, apply, Listener::ALL, |l| l.set_all(all))) }
}

unsafe extern "system" fn set_distance_factor(this: *mut c_void, factor: f32, apply: u32) -> i32 {
    // SAFETY: as above.
    unsafe { set_listener(this, apply, Listener::DISTANCE, |l| l.set_distance(factor)) }
}

unsafe extern "system" fn set_doppler_factor(this: *mut c_void, factor: f32, apply: u32) -> i32 {
    // SAFETY: as above.
    unsafe { set_listener(this, apply, Listener::DOPPLER, |l| l.set_doppler(factor)) }
}

unsafe extern "system" fn set_orientation(this: *mut c_void, x: f32, y: f32, z: f32, tx: f32, ty: f32, tz: f32, apply: u32) -> i32 {
    // SAFETY: as above.
    unsafe { set_listener(this, apply, Listener::ORIENTATION, |l| l.set_orientation(Vector::new(x, y, z), Vector::new(tx, ty, tz))) }
}

unsafe extern "system" fn set_listener_position(this: *mut c_void, x: f32, y: f32, z: f32, apply: u32) -> i32 {
    // SAFETY: as above.
    unsafe { set_listener(this, apply, Listener::POSITION, |l| l.set_position(Vector::new(x, y, z))) }
}

unsafe extern "system" fn set_rolloff_factor(this: *mut c_void, factor: f32, apply: u32) -> i32 {
    // SAFETY: as above.
    unsafe { set_listener(this, apply, Listener::ROLLOFF, |l| l.set_rolloff(factor)) }
}

unsafe extern "system" fn set_listener_velocity(this: *mut c_void, x: f32, y: f32, z: f32, apply: u32) -> i32 {
    // SAFETY: as above.
    unsafe { set_listener(this, apply, Listener::VELOCITY, |l| l.set_velocity(Vector::new(x, y, z))) }
}

unsafe extern "system" fn commit_deferred_settings(this: *mut c_void) -> i32 {
    // SAFETY: as above.
    let (mut state, key) = unsafe { find(this) };
    if let Err(code) = state.device(key).map(|d| d.listener.commit()) {
        return code;
    }
    state.sounds.values_mut().filter(|s| s.device == key).filter_map(|s| s.place.as_mut()).for_each(|p| p.commit());
    state.settle_all(key);
    S_OK
}
