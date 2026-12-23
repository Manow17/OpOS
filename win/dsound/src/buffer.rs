//! IDirectSoundBuffer8 and IDirectSoundNotify of secondary buffers. The
//! order of their checks was measured on Windows 11 (`win/tests/c/dslock.c`,
//! `dsplay.c`, `dsparams.c`, `dsnotify.c`): arguments come before the
//! control flags, and both before what the buffer is doing.

use crate::device::Description;
use crate::engine::{STATE, Sound, State};
use crate::object::{self, IUNKNOWN, given, put, result};
use crate::sys::Held;
use crate::tables::Notification;
use crate::*;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::sync::atomic::Ordering::Relaxed;

pub static SOUND: tables::SoundBuffer = tables::SoundBuffer {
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

pub static NOTIFY: tables::Notify = tables::Notify { unknown: IUNKNOWN, set_notification_positions };

/// The state and a key into it.
type Found = (Held<'static, State>, u32);

/// The state, and the key of the sound `this` is an interface of.
///
/// # Safety
/// `this` is an interface its caller holds.
pub unsafe fn find(this: *mut c_void) -> Found {
    // SAFETY: the caller's word.
    (STATE.hold(), unsafe { object::of(this) }.key.load(Relaxed))
}

/// Runs a method's body on its sound.
///
/// # Safety
/// `this` is an interface its caller holds.
unsafe fn with(this: *mut c_void, body: impl FnOnce(&mut Sound) -> Result<(), i32>) -> i32 {
    // SAFETY: the caller's word.
    let (mut state, key) = unsafe { find(this) };
    result(state.sound(key).and_then(body))
}

/// GetVolume, GetPan and GetFrequency: a value that needs the flag.
unsafe fn get<T>(this: *mut c_void, flag: u32, out: *mut T, value: impl FnOnce(&Sound) -> T) -> i32 {
    // SAFETY: the caller's word.
    unsafe {
        with(this, |s| {
            given(out)?;
            if s.has(flag) { put(out, value(s)) } else { Err(DSERR_CONTROLUNAVAIL) }
        })
    }
}

/// SetVolume, SetPan and SetFrequency: the range comes before the flag.
unsafe fn set(this: *mut c_void, flag: u32, in_range: bool, change: impl FnOnce(&mut Sound)) -> i32 {
    // SAFETY: the caller's word.
    let (mut state, key) = unsafe { find(this) };
    let changed = state.sound(key).and_then(|s| match () {
        () if !in_range => Err(E_INVALIDARG),
        () if !s.has(flag) => Err(DSERR_CONTROLUNAVAIL),
        () => Ok(change(s)),
    });
    if changed.is_ok() {
        state.settle(key);
    }
    result(changed)
}

/// GetCaps of any buffer.
///
/// # Safety
/// `caps` is null or a DSBCAPS as long as its first field says.
pub unsafe fn put_caps(caps: *mut u32, flags: u32, bytes: u32) -> Result<(), i32> {
    const SIZE: u32 = 20;
    given(caps)?;
    // SAFETY: the caller's word.
    unsafe {
        if caps.read_unaligned() != SIZE {
            return Err(E_INVALIDARG);
        }
        (caps as *mut [u32; 5]).write_unaligned([SIZE, flags, bytes, 0, 0]);
    }
    Ok(())
}

/// GetFormat of any buffer.
///
/// # Safety
/// `out` is null or has room for `size` bytes; `written` is null or writable.
pub unsafe fn put_format(wave: &Wave, out: *mut u8, size: u32, written: *mut u32) -> Result<(), i32> {
    let bytes = wave.bytes();
    // SAFETY: the caller's word; nothing is written that does not fit.
    unsafe {
        if out.is_null() {
            return put(written, bytes.len() as u32);
        }
        if (size as usize) < bytes.len() {
            return Err(E_INVALIDARG);
        }
        out.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
        if !written.is_null() {
            written.write_unaligned(bytes.len() as u32);
        }
    }
    Ok(())
}

unsafe extern "system" fn get_caps(this: *mut c_void, caps: *mut u32) -> i32 {
    // SAFETY: COM's rules for the caller, here and in every method below.
    unsafe { with(this, |s| put_caps(caps, s.flags, s.memory.bytes())) }
}

unsafe extern "system" fn get_current_position(this: *mut c_void, play: *mut u32, write: *mut u32) -> i32 {
    if play.is_null() && write.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: as above.
    let (mut state, key) = unsafe { find(this) };
    result(state.cursors(key).map(|cursors| {
        // SAFETY: as above; one of the two may be null.
        unsafe {
            let _ = (put(play, cursors.0), put(write, cursors.1));
        }
    }))
}

unsafe extern "system" fn get_format(this: *mut c_void, out: *mut u8, size: u32, written: *mut u32) -> i32 {
    // SAFETY: as above.
    unsafe { with(this, |s| put_format(&s.wave, out, size, written)) }
}

unsafe extern "system" fn get_volume(this: *mut c_void, volume: *mut i32) -> i32 {
    // SAFETY: as above.
    unsafe { get(this, DSBCAPS_CTRLVOLUME, volume, |s| s.volume) }
}

unsafe extern "system" fn get_pan(this: *mut c_void, pan: *mut i32) -> i32 {
    // SAFETY: as above.
    unsafe { get(this, DSBCAPS_CTRLPAN, pan, |s| s.pan) }
}

unsafe extern "system" fn get_frequency(this: *mut c_void, frequency: *mut u32) -> i32 {
    // SAFETY: as above.
    unsafe { get(this, DSBCAPS_CTRLFREQUENCY, frequency, |s| s.frequency) }
}

unsafe extern "system" fn set_volume(this: *mut c_void, volume: i32) -> i32 {
    // SAFETY: as above.
    unsafe { set(this, DSBCAPS_CTRLVOLUME, VOLUMES.contains(&volume), |s| s.volume = volume) }
}

unsafe extern "system" fn set_pan(this: *mut c_void, pan: i32) -> i32 {
    // SAFETY: as above.
    unsafe { set(this, DSBCAPS_CTRLPAN, PANS.contains(&pan), |s| s.pan = pan) }
}

unsafe extern "system" fn set_frequency(this: *mut c_void, frequency: u32) -> i32 {
    /// DSBFREQUENCY_ORIGINAL: the format's.
    const ORIGINAL: u32 = 0;
    let in_range = frequency == ORIGINAL || (100..=200_000).contains(&frequency);
    // SAFETY: as above.
    unsafe {
        set(this, DSBCAPS_CTRLFREQUENCY, in_range, |s| {
            s.frequency = if frequency == ORIGINAL { s.wave.rate() } else { frequency };
            s.voice.set_rate(s.frequency);
        })
    }
}

unsafe extern "system" fn get_status(this: *mut c_void, status: *mut u32) -> i32 {
    const PLAYING: u32 = 1;
    const LOOPING: u32 = 4;
    const LOCSOFTWARE: u32 = 0x10;
    // SAFETY: as above.
    unsafe {
        with(this, |s| {
            let playing = if s.plays { PLAYING } else { 0 };
            let looping = if s.plays && s.looping { LOOPING } else { 0 };
            // Only a buffer whose place is decided at Play tells it.
            let place = if s.has(DSBCAPS_LOCDEFER) && (s.plays || s.acquired) { LOCSOFTWARE } else { 0 };
            put(status, playing | looping | place)
        })
    }
}

/// A buffer is whole when CreateSoundBuffer gives it.
unsafe extern "system" fn initialize(_this: *mut c_void, device: *mut c_void, description: *const u32) -> i32 {
    // SAFETY: as above.
    result(unsafe { given(device).and_then(|()| Description::read(description)).and_then(|d| d.secondary(true)) }.and(Err(DSERR_ALREADYINITIALIZED)))
}

unsafe extern "system" fn lock(this: *mut c_void, at: u32, bytes: u32, p1: *mut *mut u8, n1: *mut u32, p2: *mut *mut u8, n2: *mut u32, flags: u32) -> i32 {
    // SAFETY: as above; the second part's two may be null.
    unsafe {
        let nothing = put(p1, core::ptr::null_mut()).and_then(|()| put(n1, 0));
        if let Err(code) = nothing {
            return code;
        }
        let _ = (put(p2, core::ptr::null_mut()), put(n2, 0));
        let (mut state, key) = find(this);
        result((|| {
            let write = state.cursors(key)?.1;
            let memory = &state.sound(key)?.memory;
            if flags & !(DSBLOCK_FROMWRITECURSOR | DSBLOCK_ENTIREBUFFER) != 0 {
                return Err(E_INVALIDARG);
            }
            let at = if flags & DSBLOCK_FROMWRITECURSOR != 0 { write } else { at };
            let bytes = if flags & DSBLOCK_ENTIREBUFFER != 0 { memory.bytes() } else { bytes };
            // A caller that names neither pointer nor size of the second
            // part does not want it; one that names only one is wrong.
            if p2.is_null() != n2.is_null() && at < memory.bytes() && bytes > memory.bytes() - at {
                return Err(E_INVALIDARG);
            }
            let [first, second] = memory.lock(key, at, bytes)?;
            (put(p1, first.0)?, put(n1, first.1)?);
            let _ = (put(p2, second.0), put(n2, second.1));
            Ok(())
        })())
    }
}

unsafe extern "system" fn unlock(this: *mut c_void, p1: *mut u8, n1: u32, p2: *mut u8, n2: u32) -> i32 {
    if p1.is_null() && n1 != 0 || p2.is_null() && n2 != 0 {
        return E_INVALIDARG;
    }
    // SAFETY: as above.
    let (mut state, key) = unsafe { find(this) };
    result(state.sound(key).and_then(|s| [p1, p2].into_iter().filter(|p| !p.is_null()).try_for_each(|p| s.memory.unlock(key, p))))
}

unsafe extern "system" fn play(this: *mut c_void, reserved: u32, priority: u32, flags: u32) -> i32 {
    // Where the buffer goes and which other may end for it: all are mixed
    // here, so the choices are checked and mean nothing.
    const PLACES: u32 = DSBPLAY_LOCHARDWARE | DSBPLAY_LOCSOFTWARE | DSBPLAY_TERMINATEBY_TIME | DSBPLAY_TERMINATEBY_DISTANCE | DSBPLAY_TERMINATEBY_PRIORITY;
    const BOTH: u32 = DSBPLAY_TERMINATEBY_TIME | DSBPLAY_TERMINATEBY_DISTANCE;
    // SAFETY: as above.
    let (mut state, key) = unsafe { find(this) };
    result((|| {
        let (device, deferred) = state.sound(key).map(|s| (s.device, s.has(DSBCAPS_LOCDEFER)))?;
        if reserved != 0 || flags & !(DSBPLAY_LOOPING | PLACES) != 0 {
            return Err(E_INVALIDARG);
        }
        if state.device(device)?.level == 0 {
            return Err(DSERR_PRIOLEVELNEEDED);
        }
        if !deferred && (priority != 0 || flags & PLACES != 0) || flags & BOTH == BOTH {
            return Err(E_INVALIDARG);
        }
        state.play(key, flags & DSBPLAY_LOOPING != 0)
    })())
}

unsafe extern "system" fn stop(this: *mut c_void) -> i32 {
    // SAFETY: as above.
    unsafe { with(this, |s| Ok(s.halt())) }
}

unsafe extern "system" fn set_current_position(this: *mut c_void, at: u32) -> i32 {
    // SAFETY: as above.
    unsafe { with(this, |s| if at < s.memory.bytes() { Ok(s.voice.seek(at)) } else { Err(E_INVALIDARG) }) }
}

/// Only the primary buffer's format can change.
unsafe extern "system" fn set_format(_this: *mut c_void, format: *const u8) -> i32 {
    result(given(format).and(Err(DSERR_INVALIDCALL)))
}

/// Buffers are never lost here.
unsafe extern "system" fn restore(this: *mut c_void) -> i32 {
    // SAFETY: as above.
    unsafe { with(this, |_| Ok(())) }
}

/// OpOS has no effects: a buffer may ask for none, and any other is a class
/// that is not there.
unsafe extern "system" fn set_fx(this: *mut c_void, count: u32, effects: *const c_void, results: *mut u32) -> i32 {
    const DSFXR_UNKNOWN: u32 = 5;
    // SAFETY: as above; `results` is null or has room for `count`.
    unsafe {
        with(this, |s| {
            if !s.has(DSBCAPS_CTRLFX) {
                return Err(DSERR_CONTROLUNAVAIL);
            }
            if count == 0 {
                return Ok(());
            }
            given(effects)?;
            if !results.is_null() {
                (0..count as usize).for_each(|k| results.add(k).write_unaligned(DSFXR_UNKNOWN));
            }
            Err(REGDB_E_CLASSNOTREG)
        })
    }
}

unsafe extern "system" fn acquire_resources(this: *mut c_void, flags: u32, _count: u32, _results: *mut u32) -> i32 {
    // SAFETY: as above.
    unsafe {
        with(this, |s| match () {
            () if flags != 0 => Err(E_INVALIDARG),
            () if !s.has(DSBCAPS_LOCDEFER) => Err(DSERR_INVALIDCALL),
            () => Ok(s.acquired = true),
        })
    }
}

unsafe extern "system" fn get_object_in_path(this: *mut c_void, _object: *const Guid, _index: u32, _iid: *const Guid, _out: *mut *mut c_void) -> i32 {
    // SAFETY: as above.
    unsafe { with(this, |s| Err(if s.has(DSBCAPS_CTRLFX) { DSERR_OBJECTNOTFOUND } else { DSERR_CONTROLUNAVAIL })) }
}

/// IDirectSoundNotify::SetNotificationPositions. The new set replaces the
/// old one, or a refused one leaves it.
unsafe extern "system" fn set_notification_positions(this: *mut c_void, count: u32, all: *const Notification) -> i32 {
    const DSBNOTIFICATIONS_MAX: u32 = 100_000;
    // SAFETY: as above.
    unsafe {
        with(this, |s| {
            if count > DSBNOTIFICATIONS_MAX || count > 0 && all.is_null() {
                return Err(E_INVALIDARG);
            }
            let frame = s.wave.frame();
            // The offset counts for its whole frame; the end sorts last.
            let start = |n: &Notification| if n.offset == DSBPN_OFFSETSTOP { n.offset } else { n.offset - n.offset % frame };
            let mut new: Vec<Notification> = (0..count as usize).map(|k| all.add(k).read_unaligned()).collect();
            new.sort_unstable_by_key(start);
            let wrong = |n: &Notification| n.event == 0 || n.offset >= s.memory.bytes() && n.offset != DSBPN_OFFSETSTOP;
            if new.iter().any(wrong) || new.windows(2).any(|n| start(&n[0]) == start(&n[1])) {
                return Err(E_INVALIDARG);
            }
            if s.plays {
                return Err(DSERR_INVALIDCALL);
            }
            Ok(s.set_notifications(&new))
        })
    }
}
