//! IDirectSound and IDirectSound8: levels, capabilities and the making of
//! buffers. What each call refuses, in which order, and what it leaves in
//! the caller's pointer was measured on Windows 11
//! (`win/tests/c/dsdevice.c`, `dscreate.c`).

use crate::engine::{STATE, Sound, State};
use crate::memory::Block;
use crate::object::{self, IUNKNOWN, Kind, Object, given, put, result};
use crate::outputs;
use crate::space::Deferred;
use crate::sys::Held;
use crate::*;
use core::ffi::c_void;
use core::sync::atomic::Ordering::Relaxed;

#[cfg(test)]
mod tests;

pub static DEVICE: tables::DirectSound = tables::DirectSound {
    unknown: IUNKNOWN,
    create_sound_buffer,
    get_caps,
    duplicate_sound_buffer,
    set_cooperative_level,
    compact,
    get_speaker_config,
    set_speaker_config,
    initialize,
    verify_certification,
};

/// The key of a device that was initialized.
///
/// # Safety
/// `this` is an IDirectSound its caller holds.
unsafe fn key(this: *mut c_void) -> Result<u32, i32> {
    // SAFETY: the caller's word.
    match unsafe { object::of(this) }.key.load(Relaxed) {
        0 => Err(DSERR_UNINITIALIZED),
        key => Ok(key),
    }
}

/// The state with it.
///
/// # Safety
/// As for `key`.
unsafe fn device(this: *mut c_void) -> Result<(Held<'static, State>, u32), i32> {
    // SAFETY: the caller's word.
    unsafe { key(this) }.map(|key| (STATE.hold(), key))
}

/// Initialize, and the second half of DirectSoundCreate.
pub fn open(object: &Object, id: *const Guid) -> Result<(), i32> {
    // SAFETY: the program's GUID, or null.
    outputs::find(unsafe { id.as_ref() })?;
    let mut state = STATE.hold();
    if object.key.load(Relaxed) != 0 {
        return Err(DSERR_ALREADYINITIALIZED);
    }
    object.key.store(state.add_device().ok_or(DSERR_NODRIVER)?, Relaxed);
    Ok(())
}

unsafe extern "system" fn initialize(this: *mut c_void, id: *const Guid) -> i32 {
    // SAFETY: COM's rules for the caller.
    let object = unsafe { object::of(this) };
    if object.key.load(Relaxed) != 0 {
        return DSERR_ALREADYINITIALIZED;
    }
    result(open(object, id))
}

/// DSCAPS in 32-bit fields.
const CAPS: [u32; 24] = {
    let mut caps = [0; 24];
    caps[0] = 96; // dwSize
    caps[1] = 0xF1F; // every mono, stereo, 8 and 16-bit kind, and any rate
    caps[2] = 100; // the rates
    caps[3] = 200_000;
    caps[4] = 1; // primary buffers
    caps[5] = 1; // mixed by hardware, says Windows too
    caps[6] = 1;
    caps[7] = 1;
    caps
};

unsafe extern "system" fn get_caps(this: *mut c_void, caps: *mut u32) -> i32 {
    // SAFETY: COM's rules for the caller; the structure's first field says
    // that all of it is there.
    result(unsafe {
        device(this).and_then(|_| {
            given(caps)?;
            if caps.read_unaligned() != CAPS[0] {
                return Err(E_INVALIDARG);
            }
            (caps as *mut [u32; 24]).write_unaligned(CAPS);
            Ok(())
        })
    })
}

unsafe extern "system" fn set_cooperative_level(this: *mut c_void, window: usize, level: u32) -> i32 {
    // SAFETY: COM's rules for the caller.
    result(unsafe { device(this) }.and_then(|(mut state, key)| match level {
        _ if window == 0 => Err(E_INVALIDARG),
        // Since Windows Vista the exclusive level is the priority level.
        DSSCL_NORMAL..=DSSCL_EXCLUSIVE => state.set_level(key, window, level),
        // The mix cannot be written by a program here; it may do without.
        DSSCL_WRITEPRIMARY => Err(E_NOTIMPL),
        _ => Err(E_INVALIDARG),
    }))
}

unsafe extern "system" fn compact(this: *mut c_void) -> i32 {
    // SAFETY: COM's rules for the caller.
    result(unsafe { device(this) }.and_then(|(mut state, key)| if state.device(key)?.level < DSSCL_PRIORITY { Err(DSERR_PRIOLEVELNEEDED) } else { Ok(()) }))
}

/// DSSPEAKER_STEREO, 20 degrees apart.
const SPEAKERS: u32 = 0x0014_0004;

unsafe extern "system" fn get_speaker_config(this: *mut c_void, config: *mut u32) -> i32 {
    // SAFETY: COM's rules for the caller.
    result(unsafe { device(this).and_then(|_| put(config, SPEAKERS)) })
}

/// The speakers are the system's to set: since Windows Vista a program's
/// wish changes nothing.
unsafe extern "system" fn set_speaker_config(this: *mut c_void, _config: u32) -> i32 {
    // SAFETY: COM's rules for the caller.
    result(unsafe { device(this) }.map(|_| ()))
}

unsafe extern "system" fn verify_certification(this: *mut c_void, certified: *mut u32) -> i32 {
    const DS_UNCERTIFIED: u32 = 1;
    // SAFETY: COM's rules for the caller.
    result(unsafe { device(this).and_then(|_| put(certified, DS_UNCERTIFIED)) })
}

/// A DSBUFFERDESC that makes sense in itself.
pub struct Description {
    /// Whether it is the DSBUFFERDESC of DirectX 7 and later rather than
    /// DSBUFFERDESC1.
    whole: bool,
    flags: u32,
    bytes: u32,
    format: *const u8,
    algorithm: Guid,
}

/// What the 3D algorithms ask for that OpOS, like Windows today, does not
/// have: sound through a model of the head.
const HRTF: [Guid; 2] = [DS3DALG_HRTF_FULL, DS3DALG_HRTF_LIGHT];

impl Description {
    /// # Safety
    /// `p` is null or points to a structure as long as its first field says.
    pub unsafe fn read(p: *const u32) -> Result<Description, i32> {
        given(p)?;
        // SAFETY: the caller's word, and the size is looked at first.
        let d = unsafe {
            let size = p.read_unaligned();
            if size != 24 && size != 40 {
                return Err(E_INVALIDARG);
            }
            let [flags, bytes, reserved] = (p.add(1) as *const [u32; 3]).read_unaligned();
            if reserved != 0 {
                return Err(E_INVALIDARG);
            }
            let algorithm = if size == 40 { (p.add(6) as *const Guid).read_unaligned() } else { GUID_NULL };
            Description { whole: size == 40, flags, bytes, format: (p.add(4) as *const *const u8).read_unaligned(), algorithm }
        };
        let has = |flags| d.flags & flags == flags;
        let named = d.algorithm == DS3DALG_NO_VIRTUALIZATION || HRTF.contains(&d.algorithm);
        let wrong = d.flags & !DSBCAPS_ALL != 0
            || has(DSBCAPS_LOCHARDWARE | DSBCAPS_LOCSOFTWARE)
            || has(DSBCAPS_LOCDEFER) && (d.flags & (DSBCAPS_LOCHARDWARE | DSBCAPS_LOCSOFTWARE) != 0 || !d.whole)
            || has(DSBCAPS_MUTE3DATMAXDISTANCE) && !has(DSBCAPS_CTRL3D)
            || has(DSBCAPS_STATIC | DSBCAPS_CTRLFX)
            || named && (!has(DSBCAPS_CTRL3D) || has(DSBCAPS_PRIMARYBUFFER));
        if wrong { Err(E_INVALIDARG) } else { Ok(d) }
    }

    /// The format of a secondary buffer on IDirectSound (`eight`: 8) that
    /// this can describe.
    ///
    /// # Safety
    /// The format it points to is one as [`Wave::read`] wants it.
    pub unsafe fn secondary(&self, eight: bool) -> Result<Wave, i32> {
        /// Milliseconds a buffer with effects must hold.
        const DSBSIZE_FX_MIN: u64 = 150;
        let (new, has) = (eight && self.whole, |flag| self.flags & flag != 0);
        if has(DSBCAPS_CTRLFX) && !new {
            return Err(DSERR_DS8_REQUIRED);
        }
        if !(4..=0x0FFF_FFFF).contains(&self.bytes) {
            return Err(E_INVALIDARG);
        }
        // SAFETY: the caller's word.
        let wave = unsafe { Wave::read(self.format) }?;
        if has(DSBCAPS_CTRLFX) {
            let least = u64::from(wave.bytes_per_second()) * DSBSIZE_FX_MIN / 1000;
            if u64::from(self.bytes) < least - least % u64::from(wave.frame().max(1)) {
                return Err(DSERR_BUFFERTOOSMALL);
            }
        }
        let most = if new { 1 } else { 2 };
        let flat = has(DSBCAPS_CTRL3D) && (wave.channels() > most || new && has(DSBCAPS_CTRLPAN));
        if flat || has(DSBCAPS_CTRLFX) && !wave.takes_effects() { Err(E_INVALIDARG) } else { Ok(wave) }
    }

    /// Whether this can describe the primary buffer.
    fn primary(&self) -> Result<(), i32> {
        const NEVER: u32 = DSBCAPS_STATIC | DSBCAPS_CTRLFREQUENCY | DSBCAPS_CTRLPOSITIONNOTIFY | DSBCAPS_CTRLFX | DSBCAPS_GLOBALFOCUS;
        if self.flags & NEVER != 0 || self.bytes != 0 || !self.format.is_null() { Err(E_INVALIDARG) } else { Ok(()) }
    }

    /// The flags GetCaps gives.
    fn caps(&self) -> u32 {
        let flags = self.flags & !DSBCAPS_LOCHARDWARE;
        if flags & DSBCAPS_LOCDEFER != 0 && flags & DSBCAPS_PRIMARYBUFFER == 0 { flags } else { flags | DSBCAPS_LOCSOFTWARE }
    }
}

unsafe extern "system" fn create_sound_buffer(this: *mut c_void, description: *const u32, out: *mut *mut c_void, outer: *mut c_void) -> i32 {
    // SAFETY: COM's rules for the caller.
    match unsafe { create(this, description, out, outer) } {
        Ok(code) | Err(code) => code,
    }
}

/// CreateSoundBuffer: a success code of its own says that the sound is
/// heard, but not as the 3D algorithm asked for wants it. The state is held
/// only to take the sound in: building one computes a filter, and the thread
/// that mixes must not wait for that.
unsafe fn create(this: *mut c_void, description: *const u32, out: *mut *mut c_void, outer: *mut c_void) -> Result<i32, i32> {
    // SAFETY: the caller's word for all pointers, null ones aside.
    unsafe {
        let key = key(this)?;
        given(out)?;
        let d = Description::read(description)?;
        let eight = object::of(this).kind == Kind::Device { eight: true };
        let primary = d.flags & DSBCAPS_PRIMARYBUFFER != 0;
        let wave = if primary { d.primary().map(|()| None) } else { d.secondary(eight).map(Some) }?;
        if !outer.is_null() {
            return Err(CLASS_E_NOAGGREGATION);
        }
        let Some(wave) = wave else {
            out.write(STATE.hold().primary(key, d.caps())?.take());
            return Ok(S_OK);
        };
        out.write(core::ptr::null_mut());
        if d.flags & DSBCAPS_LOCHARDWARE != 0 {
            return Err(E_NOTIMPL);
        }
        let format = wave.playable()?;
        // On IDirectSound8 Windows fills 8-bit buffers with 0, which is not
        // silence, on IDirectSound with 0x80, which is.
        let silence = if format.sample == opos_audio::Sample::U8 && !eight { 0x80 } else { 0 };
        let memory = Block::new(d.bytes.next_multiple_of(wave.frame()), silence).ok_or(E_OUTOFMEMORY)?;
        let sound = Sound::new(key, d.caps(), wave, format, memory);
        let sound = STATE.hold().add_sound(sound);
        out.write((*Object::new(Kind::Sound { eight }, sound, d.caps())).take());
        Ok(if HRTF.contains(&d.algorithm) { DS_NO_VIRTUALIZATION } else { S_OK })
    }
}

unsafe extern "system" fn duplicate_sound_buffer(this: *mut c_void, original: *mut c_void, out: *mut *mut c_void) -> i32 {
    // SAFETY: COM's rules for the caller: `original` is null or a buffer.
    result(unsafe { duplicate(this, original, out) })
}

/// DuplicateSoundBuffer. As in `create` the sound is built without the state.
unsafe fn duplicate(this: *mut c_void, original: *mut c_void, out: *mut *mut c_void) -> Result<(), i32> {
    // SAFETY: the caller's word for all pointers, null ones aside.
    unsafe {
        let key = key(this)?;
        given(original)?;
        given(out)?;
        out.write(core::ptr::null_mut());
        let from = object::of(original);
        let Kind::Sound { .. } = from.kind else { return Err(DSERR_INVALIDCALL) };
        let (flags, wave, memory, place, settings) = {
            let mut state = STATE.hold();
            let old = state.sound(from.key.load(Relaxed))?;
            if old.device != key || old.has(DSBCAPS_CTRLFX) {
                return Err(DSERR_INVALIDCALL);
            }
            let place = old.place.as_ref().map(|p| *p.now());
            (old.flags, old.wave.clone(), old.memory.clone(), place, (old.volume, old.pan, old.frequency))
        };
        let format = wave.playable()?;
        let mut new = Sound::new(key, flags, wave, format, memory);
        (new.volume, new.pan, new.frequency) = settings;
        new.voice.set_rate(new.frequency);
        new.place = place.map(Deferred::new);
        let sound = STATE.hold().add_sound(new);
        out.write((*Object::new(from.kind, sound, from.flags.load(Relaxed))).take());
        Ok(())
    }
}
