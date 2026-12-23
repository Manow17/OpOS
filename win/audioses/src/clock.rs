//! IAudioClock and IAudioClock2, two faces of one object, and
//! IAudioClockAdjustment.
//!
//! Measured on Windows 11 (`wasclock.c`): a position counts the bytes of the
//! stream that have been heard, and is taken at the time given with it; it
//! never goes back, stands exactly at the end of what was written, and is
//! what the mixer has taken while the stream is stopped (`Inner::position`).
//! The device's position is 0 until the first Start and goes on from there,
//! with or without samples, whatever the stream's rate. Here it is that
//! time in the mix's frames. On loopback Windows faults where it is asked
//! for; here it is as for any other stream.

use crate::client::Shared;
use crate::object::{destroy, face, new, of};
use core::ffi::c_void;
use core::mem::offset_of;
use opos_com::{E_INVALIDARG, E_POINTER, Face, Guid, Head, Kind, S_OK, UNKNOWN, Unknown, guid};

pub const IID_CLOCK: Guid = guid("CD63314F-3FBA-4A1B-812C-EF96358728E7");
const IID_CLOCK2: Guid = guid("6F49FF73-6727-49AC-A008-D98CF5E70048");
pub const IID_ADJUSTMENT: Guid = guid("F6E4C0A0-46D9-4FB8-BE21-57A3EF2B626C");

const FIXED_FREQUENCY: u32 = 1; // AUDIOCLOCK_CHARACTERISTIC_FIXED_FREQ

#[repr(C)]
struct Clock {
    head: Head,
    clock: Face<ClockTable>,
    device: Face<DeviceTable>,
    client: Shared,
}

#[repr(C)]
struct ClockTable {
    base: Unknown,
    get_frequency: unsafe extern "system" fn(*mut c_void, *mut u64) -> i32,
    get_position: unsafe extern "system" fn(*mut c_void, *mut u64, *mut u64) -> i32,
    get_characteristics: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32,
}

#[repr(C)]
struct DeviceTable {
    base: Unknown,
    get_device_position: unsafe extern "system" fn(*mut c_void, *mut u64, *mut u64) -> i32,
}

static CLOCK_TABLE: ClockTable = ClockTable { base: UNKNOWN, get_frequency, get_position, get_characteristics };
static DEVICE_TABLE: DeviceTable = DeviceTable { base: UNKNOWN, get_device_position };
static CLOCK: Kind = Kind {
    faces: &[(IID_CLOCK, offset_of!(Clock, clock)), (IID_CLOCK2, offset_of!(Clock, device)), (crate::client::IID_AGILE, offset_of!(Clock, clock))],
    destroy: destroy::<Clock>,
};

/// A client's IAudioClock, with one reference.
pub fn service(client: Shared) -> *mut Head {
    new(|head| Clock { head: crate::object::head(&CLOCK), clock: face(&CLOCK_TABLE, head), device: face(&DEVICE_TABLE, head), client }) as *mut Head
}

unsafe extern "system" fn get_frequency(this: *mut c_void, out: *mut u64) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: a clock's face, by COM's rules; `out` is checked.
    unsafe {
        let format = of::<Clock>(this).client.format();
        out.write(u64::from(format.rate) * u64::from(format.block));
    }
    S_OK
}

unsafe extern "system" fn get_position(this: *mut c_void, position: *mut u64, time: *mut u64) -> i32 {
    if position.is_null() {
        return E_POINTER;
    }
    // SAFETY: a clock's face, by COM's rules; the pointers are checked.
    unsafe {
        let client = &of::<Clock>(this).client;
        let p = match client.position() {
            Ok(p) => p,
            Err(e) => return e,
        };
        position.write(p.frames * u64::from(client.format().block));
        if !time.is_null() {
            time.write(p.time);
        }
    }
    S_OK
}

unsafe extern "system" fn get_characteristics(_this: *mut c_void, out: *mut u32) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: checked; by COM's rules it can be written.
    unsafe { out.write(FIXED_FREQUENCY) };
    S_OK
}

unsafe extern "system" fn get_device_position(this: *mut c_void, position: *mut u64, time: *mut u64) -> i32 {
    if position.is_null() {
        return E_POINTER;
    }
    // SAFETY: a clock's face, by COM's rules; the pointers are checked.
    unsafe {
        let p = of::<Clock>(this).client.device_position();
        position.write(p.frames);
        if !time.is_null() {
            time.write(p.time);
        }
    }
    S_OK
}

// --------------------------------------------- IAudioClockAdjustment ----

#[repr(C)]
struct Adjustment {
    head: Head,
    face: Face<AdjustmentTable>,
    client: Shared,
}

#[repr(C)]
struct AdjustmentTable {
    base: Unknown,
    set_sample_rate: unsafe extern "system" fn(*mut c_void, f32) -> i32,
}

static ADJUSTMENT_TABLE: AdjustmentTable = AdjustmentTable { base: UNKNOWN, set_sample_rate };
static ADJUSTMENT: Kind = Kind {
    faces: &[(IID_ADJUSTMENT, offset_of!(Adjustment, face)), (crate::client::IID_AGILE, offset_of!(Adjustment, face))],
    destroy: destroy::<Adjustment>,
};

/// An adjustable client's IAudioClockAdjustment, with one reference.
pub fn adjustment(client: Shared) -> *mut Head {
    new(|head| Adjustment { head: crate::object::head(&ADJUSTMENT), face: face(&ADJUSTMENT_TABLE, head), client }) as *mut Head
}

/// From half the stream's own rate to twice that, whatever it is now.
unsafe extern "system" fn set_sample_rate(this: *mut c_void, rate: f32) -> i32 {
    // SAFETY: an adjustment's face, by COM's rules.
    let client = unsafe { &of::<Adjustment>(this).client };
    let own = client.format().rate as f32;
    if !(own / 2.0..=own * 2.0).contains(&rate) {
        return E_INVALIDARG;
    }
    match client.filling() {
        Ok(f) => {
            f.set_rate(rate);
            S_OK
        }
        Err(e) => e,
    }
}
