//! What OpOS has no devices for: recording (waveIn*), MIDI, mixers,
//! auxiliary devices, installable drivers and MCI (`mci.rs`). Every
//! function answers as Windows does on a PC without them, with the checks
//! of its arguments in Windows's order (`mmabsent.c`, `mmmci.c`).

mod mci;

use crate::errors::{self, Kind, *};
use crate::sys;
use alloc::boxed::Box;
use core::ffi::c_void;

const CALLBACK_TYPES: u32 = 0x7_0000;
const CALLBACK_WINDOW: u32 = 0x1_0000;
const CALLBACK_FUNCTION: u32 = 0x3_0000;

/// Whether an open names a window to call back that does not exist.
fn no_window(callback: usize, flags: u32) -> bool {
    flags & CALLBACK_TYPES == CALLBACK_WINDOW && callback != 0 && !sys::is_window(callback)
}

/// Every GetDevCaps function: no device has the id.
fn caps(out: *mut c_void, size: u32) -> u32 {
    if size == 0 {
        MMSYSERR_NOERROR
    } else if out.is_null() {
        MMSYSERR_INVALPARAM
    } else {
        MMSYSERR_BADDEVICEID
    }
}

/// A function that wants an open device and a place for its answer.
fn ask<T>(out: *mut T) -> u32 {
    if out.is_null() { MMSYSERR_INVALPARAM } else { MMSYSERR_INVALHANDLE }
}

/// An open that got as far as looking for the device.
///
/// # Safety
/// `out` is the caller's place for a handle.
unsafe fn no_device(out: *mut usize) -> u32 {
    // SAFETY: the caller's promise.
    unsafe { out.write_unaligned(0) };
    MMSYSERR_BADDEVICEID
}

/// What the functions for headers want of a WAVEHDR or a MIDIHDR.
struct Headers {
    /// The least size of one, and the flags there are.
    bytes: u32,
    known: u32,
    prepared: u32,
}

impl Headers {
    /// Where a WAVEHDR and a MIDIHDR have their flags.
    const FLAGS: usize = 24;

    /// The flags of a header; `None` if it is none.
    ///
    /// # Safety
    /// `header` is null or a header of `size` bytes.
    unsafe fn flags(&self, header: *const u8, size: u32) -> Option<u32> {
        if header.is_null() || size < self.bytes {
            return None;
        }
        // SAFETY: inside the header.
        let flags = unsafe { header.add(Self::FLAGS).cast::<u32>().read_unaligned() };
        (flags & !self.known == 0).then_some(flags)
    }

    /// waveInPrepareHeader and midiInPrepareHeader: when they fail for want
    /// of a device, the flags are gone.
    ///
    /// # Safety
    /// As in `flags`.
    unsafe fn prepare(&self, header: *mut u8, size: u32) -> u32 {
        // SAFETY: the caller's header.
        unsafe {
            match self.flags(header, size) {
                None => MMSYSERR_INVALPARAM,
                Some(flags) if flags & self.prepared != 0 => MMSYSERR_NOERROR,
                Some(_) => {
                    header.add(Self::FLAGS).cast::<u32>().write_unaligned(0);
                    MMSYSERR_INVALHANDLE
                }
            }
        }
    }
}

// ------------------------------------------------------ recording ----

const WHDR_PREPARED: u32 = 2;
const WHDR_INQUEUE: u32 = 0x10;
const WAVE_HEADERS: Headers = Headers { bytes: 48, known: 0x1F, prepared: WHDR_PREPARED };

#[unsafe(no_mangle)]
pub extern "system" fn waveInGetNumDevs() -> u32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn waveInGetDevCapsA(_id: usize, out: *mut c_void, size: u32) -> u32 {
    caps(out, size)
}

#[unsafe(no_mangle)]
pub extern "system" fn waveInGetDevCapsW(_id: usize, out: *mut c_void, size: u32) -> u32 {
    caps(out, size)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn waveInGetErrorTextA(code: u32, out: *mut u8, size: u32) -> u32 {
    // SAFETY: the caller's buffer.
    unsafe { errors::give_a(Kind::Wave, code, out, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn waveInGetErrorTextW(code: u32, out: *mut u16, size: u32) -> u32 {
    // SAFETY: the caller's buffer.
    unsafe { errors::give_w(Kind::Wave, code, out, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn waveInOpen(out: *mut usize, id: u32, format: *const u8, callback: usize, _instance: usize, flags: u32) -> u32 {
    const WAVE_FORMAT_QUERY: u32 = 1;
    /// The default communication device, which only the mapper can be.
    const COMMUNICATION: u32 = 0x10;
    const UNKNOWN: u32 = 0x7E00;
    if format.is_null() || no_window(callback, flags) {
        return MMSYSERR_INVALPARAM;
    }
    if flags & UNKNOWN != 0 || (flags & COMMUNICATION != 0 && id != u32::MAX) {
        return MMSYSERR_INVALFLAG;
    }
    if flags & WAVE_FORMAT_QUERY != 0 {
        return MMSYSERR_BADDEVICEID;
    }
    if out.is_null() {
        return MMSYSERR_INVALPARAM;
    }
    // SAFETY: the caller's handle.
    unsafe { no_device(out) }
}

#[unsafe(no_mangle)]
pub extern "system" fn waveInClose(_handle: usize) -> u32 {
    MMSYSERR_INVALHANDLE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn waveInPrepareHeader(_handle: usize, header: *mut u8, size: u32) -> u32 {
    // SAFETY: the caller's header.
    unsafe { WAVE_HEADERS.prepare(header, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn waveInUnprepareHeader(_handle: usize, header: *mut u8, size: u32) -> u32 {
    // SAFETY: the caller's header.
    match unsafe { WAVE_HEADERS.flags(header, size) } {
        None => MMSYSERR_INVALPARAM,
        Some(flags) if flags & WHDR_INQUEUE != 0 => WAVERR_STILLPLAYING,
        Some(flags) if flags & WHDR_PREPARED == 0 => MMSYSERR_NOERROR,
        Some(_) => MMSYSERR_INVALHANDLE,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn waveInAddBuffer(_handle: usize, header: *mut u8, size: u32) -> u32 {
    // SAFETY: the caller's header.
    match unsafe { WAVE_HEADERS.flags(header, size) } {
        None => MMSYSERR_INVALPARAM,
        Some(flags) if flags & WHDR_PREPARED == 0 => WAVERR_UNPREPARED,
        Some(flags) if flags & WHDR_INQUEUE != 0 => WAVERR_STILLPLAYING,
        Some(_) => MMSYSERR_INVALHANDLE,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn waveInStart(_handle: usize) -> u32 {
    MMSYSERR_INVALHANDLE
}

#[unsafe(no_mangle)]
pub extern "system" fn waveInStop(_handle: usize) -> u32 {
    MMSYSERR_INVALHANDLE
}

#[unsafe(no_mangle)]
pub extern "system" fn waveInReset(_handle: usize) -> u32 {
    MMSYSERR_INVALHANDLE
}

#[unsafe(no_mangle)]
pub extern "system" fn waveInGetPosition(_handle: usize, time: *mut c_void, _size: u32) -> u32 {
    ask(time)
}

#[unsafe(no_mangle)]
pub extern "system" fn waveInGetID(_handle: usize, id: *mut u32) -> u32 {
    ask(id)
}

#[unsafe(no_mangle)]
pub extern "system" fn waveInMessage(_handle: usize, _message: u32, _one: usize, _two: usize) -> u32 {
    MMSYSERR_BADDEVICEID
}

// ------------------------------------------------------ MIDI input ----

const MHDR_PREPARED: u32 = 2;
const MHDR_INQUEUE: u32 = 4;
/// (A MIDIHDR may lack the fields that came with Windows 4.0.)
const MIDI_HEADERS: Headers = Headers { bytes: 44, known: 0x2F, prepared: MHDR_PREPARED };
const MIDIERR_UNPREPARED: u32 = 64;
const MIDIERR_STILLPLAYING: u32 = 65;

#[unsafe(no_mangle)]
pub extern "system" fn midiInGetNumDevs() -> u32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn midiInGetDevCapsA(_id: usize, out: *mut c_void, size: u32) -> u32 {
    caps(out, size)
}

#[unsafe(no_mangle)]
pub extern "system" fn midiInGetDevCapsW(_id: usize, out: *mut c_void, size: u32) -> u32 {
    caps(out, size)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn midiInGetErrorTextA(code: u32, out: *mut u8, size: u32) -> u32 {
    // SAFETY: the caller's buffer.
    unsafe { errors::give_a(Kind::Midi, code, out, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn midiInGetErrorTextW(code: u32, out: *mut u16, size: u32) -> u32 {
    // SAFETY: the caller's buffer.
    unsafe { errors::give_w(Kind::Midi, code, out, size) }
}

/// midiInOpen and midiOutOpen, which differ in the flags they know.
///
/// # Safety
/// `out` is null or the caller's place for a handle.
unsafe fn midi_open(out: *mut usize, callback: usize, flags: u32, unknown: u32) -> u32 {
    if out.is_null() {
        return MMSYSERR_INVALPARAM;
    }
    if flags & unknown != 0 {
        return MMSYSERR_INVALFLAG;
    }
    if no_window(callback, flags) {
        return MMSYSERR_INVALPARAM;
    }
    // SAFETY: the caller's handle.
    unsafe { no_device(out) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn midiInOpen(out: *mut usize, _id: u32, callback: usize, _instance: usize, flags: u32) -> u32 {
    // SAFETY: the caller's handle.
    unsafe { midi_open(out, callback, flags, 0x3FDA) }
}

#[unsafe(no_mangle)]
pub extern "system" fn midiInClose(_handle: usize) -> u32 {
    MMSYSERR_INVALHANDLE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn midiInPrepareHeader(_handle: usize, header: *mut u8, size: u32) -> u32 {
    // SAFETY: the caller's header.
    unsafe { MIDI_HEADERS.prepare(header, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn midiInUnprepareHeader(_handle: usize, header: *mut u8, size: u32) -> u32 {
    // SAFETY: the caller's header.
    match unsafe { MIDI_HEADERS.flags(header, size) } {
        None => MMSYSERR_INVALPARAM,
        Some(flags) if flags & MHDR_PREPARED == 0 => MMSYSERR_NOERROR,
        Some(flags) if flags & MHDR_INQUEUE != 0 => MIDIERR_STILLPLAYING,
        Some(_) => MMSYSERR_INVALHANDLE,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn midiInAddBuffer(_handle: usize, header: *mut u8, size: u32) -> u32 {
    // SAFETY: the caller's header.
    match unsafe { MIDI_HEADERS.flags(header, size) } {
        None => MMSYSERR_INVALPARAM,
        Some(flags) if flags & MHDR_PREPARED == 0 => MIDIERR_UNPREPARED,
        Some(flags) if flags & MHDR_INQUEUE != 0 => MIDIERR_STILLPLAYING,
        Some(_) => MMSYSERR_INVALHANDLE,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn midiInStart(_handle: usize) -> u32 {
    MMSYSERR_INVALHANDLE
}

#[unsafe(no_mangle)]
pub extern "system" fn midiInStop(_handle: usize) -> u32 {
    MMSYSERR_INVALHANDLE
}

#[unsafe(no_mangle)]
pub extern "system" fn midiInReset(_handle: usize) -> u32 {
    MMSYSERR_INVALHANDLE
}

#[unsafe(no_mangle)]
pub extern "system" fn midiInGetID(_handle: usize, id: *mut u32) -> u32 {
    ask(id)
}

#[unsafe(no_mangle)]
pub extern "system" fn midiInMessage(_handle: usize, _message: u32, _one: usize, _two: usize) -> u32 {
    MMSYSERR_BADDEVICEID
}

// ----------------------------------------------------- MIDI output ----

#[unsafe(no_mangle)]
pub extern "system" fn midiOutGetNumDevs() -> u32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn midiOutGetDevCapsA(_id: usize, out: *mut c_void, size: u32) -> u32 {
    caps(out, size)
}

#[unsafe(no_mangle)]
pub extern "system" fn midiOutGetDevCapsW(_id: usize, out: *mut c_void, size: u32) -> u32 {
    caps(out, size)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn midiOutGetErrorTextA(code: u32, out: *mut u8, size: u32) -> u32 {
    // SAFETY: the caller's buffer.
    unsafe { errors::give_a(Kind::Midi, code, out, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn midiOutGetErrorTextW(code: u32, out: *mut u16, size: u32) -> u32 {
    // SAFETY: the caller's buffer.
    unsafe { errors::give_w(Kind::Midi, code, out, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn midiOutOpen(out: *mut usize, _id: u32, callback: usize, _instance: usize, flags: u32) -> u32 {
    // SAFETY: the caller's handle.
    unsafe { midi_open(out, callback, flags, 0x3FF3) }
}

#[unsafe(no_mangle)]
pub extern "system" fn midiOutClose(_handle: usize) -> u32 {
    MMSYSERR_INVALHANDLE
}

#[unsafe(no_mangle)]
pub extern "system" fn midiOutGetVolume(_handle: usize, volume: *mut u32) -> u32 {
    if volume.is_null() { MMSYSERR_INVALPARAM } else { MMSYSERR_BADDEVICEID }
}

#[unsafe(no_mangle)]
pub extern "system" fn midiOutSetVolume(_handle: usize, _volume: u32) -> u32 {
    MMSYSERR_BADDEVICEID
}

/// (Unlike the input's, these look at the handle first.)
#[unsafe(no_mangle)]
pub extern "system" fn midiOutPrepareHeader(_handle: usize, _header: *mut u8, _size: u32) -> u32 {
    MMSYSERR_INVALHANDLE
}

#[unsafe(no_mangle)]
pub extern "system" fn midiOutUnprepareHeader(_handle: usize, _header: *mut u8, _size: u32) -> u32 {
    MMSYSERR_INVALHANDLE
}

#[unsafe(no_mangle)]
pub extern "system" fn midiOutShortMsg(_handle: usize, _message: u32) -> u32 {
    MMSYSERR_INVALHANDLE
}

#[unsafe(no_mangle)]
pub extern "system" fn midiOutLongMsg(_handle: usize, _header: *mut u8, _size: u32) -> u32 {
    MMSYSERR_INVALHANDLE
}

#[unsafe(no_mangle)]
pub extern "system" fn midiOutReset(_handle: usize) -> u32 {
    MMSYSERR_INVALHANDLE
}

#[unsafe(no_mangle)]
pub extern "system" fn midiOutGetID(_handle: usize, id: *mut u32) -> u32 {
    ask(id)
}

#[unsafe(no_mangle)]
pub extern "system" fn midiOutMessage(_handle: usize, _message: u32, _one: usize, _two: usize) -> u32 {
    MMSYSERR_BADDEVICEID
}

fn cache(patches: *const u16, how: u32) -> u32 {
    const MIDI_UNCACHE: u32 = 4; // the last of the four
    if patches.is_null() {
        MMSYSERR_INVALPARAM
    } else if how > MIDI_UNCACHE {
        MMSYSERR_INVALFLAG
    } else {
        MMSYSERR_INVALHANDLE
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn midiOutCachePatches(_handle: usize, _bank: u32, patches: *const u16, how: u32) -> u32 {
    cache(patches, how)
}

#[unsafe(no_mangle)]
pub extern "system" fn midiOutCacheDrumPatches(_handle: usize, _patch: u32, keys: *const u16, how: u32) -> u32 {
    cache(keys, how)
}

// ---------------------------------------------------- MIDI streams ----

#[unsafe(no_mangle)]
pub unsafe extern "system" fn midiStreamOpen(out: *mut usize, ids: *mut u32, count: u32, callback: usize, _instance: usize, flags: u32) -> u32 {
    const MIDISTRM_ERROR: u32 = -2i32 as u32;
    if out.is_null() || ids.is_null() || count != 1 || no_window(callback, flags) {
        return MMSYSERR_INVALPARAM;
    }
    // SAFETY: the caller's id and handle. The id says which device failed.
    unsafe {
        ids.write_unaligned(MIDISTRM_ERROR);
        no_device(out)
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn midiStreamClose(_stream: usize) -> u32 {
    MMSYSERR_INVALHANDLE
}

#[unsafe(no_mangle)]
pub extern "system" fn midiStreamProperty(_stream: usize, _data: *mut u8, _property: u32) -> u32 {
    MMSYSERR_INVALHANDLE
}

#[unsafe(no_mangle)]
pub extern "system" fn midiStreamPosition(_stream: usize, _time: *mut c_void, _size: u32) -> u32 {
    MMSYSERR_INVALHANDLE
}

#[unsafe(no_mangle)]
pub extern "system" fn midiStreamOut(_stream: usize, _header: *mut u8, _size: u32) -> u32 {
    MMSYSERR_INVALHANDLE
}

#[unsafe(no_mangle)]
pub extern "system" fn midiStreamPause(_stream: usize) -> u32 {
    MMSYSERR_INVALHANDLE
}

#[unsafe(no_mangle)]
pub extern "system" fn midiStreamRestart(_stream: usize) -> u32 {
    MMSYSERR_INVALHANDLE
}

#[unsafe(no_mangle)]
pub extern "system" fn midiStreamStop(_stream: usize) -> u32 {
    MMSYSERR_INVALHANDLE
}

#[unsafe(no_mangle)]
pub extern "system" fn midiConnect(_from: usize, _to: usize, _reserved: *mut c_void) -> u32 {
    MMSYSERR_INVALHANDLE
}

#[unsafe(no_mangle)]
pub extern "system" fn midiDisconnect(_from: usize, _to: usize, _reserved: *mut c_void) -> u32 {
    MMSYSERR_INVALHANDLE
}

// ----------------------------------------------- auxiliary devices ----

#[unsafe(no_mangle)]
pub extern "system" fn auxGetNumDevs() -> u32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn auxGetDevCapsA(_id: usize, out: *mut c_void, size: u32) -> u32 {
    caps(out, size)
}

#[unsafe(no_mangle)]
pub extern "system" fn auxGetDevCapsW(_id: usize, out: *mut c_void, size: u32) -> u32 {
    caps(out, size)
}

#[unsafe(no_mangle)]
pub extern "system" fn auxGetVolume(_id: u32, volume: *mut u32) -> u32 {
    if volume.is_null() { MMSYSERR_INVALPARAM } else { MMSYSERR_BADDEVICEID }
}

#[unsafe(no_mangle)]
pub extern "system" fn auxSetVolume(_id: u32, _volume: u32) -> u32 {
    MMSYSERR_BADDEVICEID
}

#[unsafe(no_mangle)]
pub extern "system" fn auxOutMessage(_id: u32, _message: u32, _one: usize, _two: usize) -> u32 {
    MMSYSERR_BADDEVICEID
}

// ---------------------------------------------------------- mixers ----

/// The part of the mixer functions' flags that says what the object is.
const OBJECT: u32 = 0xF000_0000;
/// The part that says what is asked for.
const QUERY: u32 = 0xF;

/// What is wrong with a mixer object of the kind `flags` say.
fn mixer_object(flags: u32) -> u32 {
    match flags >> 28 {
        // A mixer, or the mixer of a waveOut, waveIn, midiOut or aux device.
        0 | 1 | 2 | 3 | 5 => MMSYSERR_BADDEVICEID,
        // An open mixer, or the mixer of an open device.
        8..=11 => MMSYSERR_INVALHANDLE,
        _ => MMSYSERR_INVALPARAM,
    }
}

/// A DWORD of a structure (mmsystem.h packs them: nothing is aligned).
///
/// # Safety
/// The structure has one at `at`.
unsafe fn dword(structure: *const u8, at: usize) -> u32 {
    // SAFETY: the caller's promise.
    unsafe { structure.add(at).cast::<u32>().read_unaligned() }
}

/// Whether a structure is there, as long as its first field must say.
///
/// # Safety
/// `structure` is null or begins with a DWORD.
unsafe fn whole(structure: *const u8, bytes: u32) -> bool {
    // SAFETY: the caller's promise.
    !structure.is_null() && unsafe { dword(structure, 0) } >= bytes
}

#[unsafe(no_mangle)]
pub extern "system" fn mixerGetNumDevs() -> u32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn mixerGetDevCapsA(_id: usize, out: *mut c_void, size: u32) -> u32 {
    caps(out, size)
}

#[unsafe(no_mangle)]
pub extern "system" fn mixerGetDevCapsW(_id: usize, out: *mut c_void, size: u32) -> u32 {
    caps(out, size)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn mixerOpen(out: *mut usize, _id: u32, callback: usize, _instance: usize, flags: u32) -> u32 {
    if out.is_null() {
        return MMSYSERR_INVALPARAM;
    }
    // SAFETY: the caller's handle. (This one is gone whatever is wrong.)
    unsafe { no_device(out) };
    if no_window(callback, flags) {
        return MMSYSERR_INVALPARAM;
    }
    if flags & !(OBJECT | CALLBACK_TYPES) != 0 || flags & CALLBACK_TYPES == CALLBACK_FUNCTION {
        return MMSYSERR_INVALFLAG;
    }
    mixer_object(flags)
}

#[unsafe(no_mangle)]
pub extern "system" fn mixerClose(_mixer: usize) -> u32 {
    MMSYSERR_INVALHANDLE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn mixerGetID(_object: usize, id: *mut u32, flags: u32) -> u32 {
    if flags & !OBJECT != 0 {
        return MMSYSERR_INVALFLAG;
    }
    if id.is_null() {
        return MMSYSERR_INVALPARAM;
    }
    // SAFETY: the caller's id.
    unsafe { id.write_unaligned(u32::MAX) };
    mixer_object(flags)
}

#[unsafe(no_mangle)]
pub extern "system" fn mixerMessage(_mixer: usize, _message: u32, _one: usize, _two: usize) -> u32 {
    MMSYSERR_BADDEVICEID
}

/// Sets the fields at `fields` to -1: those that a query does not look at.
/// Windows does so before it looks for the mixer, but only in the W
/// functions: the A ones do it to a copy.
///
/// # Safety
/// The structure has DWORDs there.
unsafe fn unset(structure: *mut u8, fields: &[usize]) {
    for &at in fields {
        // SAFETY: the caller's promise.
        unsafe { structure.add(at).cast::<u32>().write_unaligned(u32::MAX) };
    }
}

/// mixerGetLineInfo on a MIXERLINE of `bytes` bytes.
///
/// # Safety
/// `line` is null or such a structure.
unsafe fn line_info(line: *mut u8, bytes: u32, flags: u32) -> u32 {
    const DESTINATION: usize = 4;
    const SOURCE: usize = 8;
    const LINE: usize = 12;
    const COMPONENT: usize = 28;
    const BY_COMPONENT: u32 = 3;
    const BY_TARGET: u32 = 4;
    const LAST_TARGET: u32 = 5; // MIXERLINE_TARGETTYPE_AUX
    // The target's kind, after two names whose size differs.
    let target = if bytes == LINE_A_BYTES { 124 } else { 204 };
    // SAFETY: the caller's structure; the fields are inside it.
    unsafe {
        if !whole(line, bytes) {
            return MMSYSERR_INVALPARAM;
        }
        if flags & !(OBJECT | QUERY) != 0 {
            return MMSYSERR_INVALFLAG;
        }
        let unused: &[usize] = match flags & QUERY {
            0 => &[SOURCE, LINE, COMPONENT],        // by destination
            1 => &[LINE, COMPONENT],                // by source
            2 => &[DESTINATION, SOURCE, COMPONENT], // by line id
            BY_COMPONENT => &[DESTINATION, SOURCE, LINE],
            BY_TARGET => &[DESTINATION, SOURCE, LINE, COMPONENT],
            _ => return MMSYSERR_INVALFLAG,
        };
        if bytes == LINE_W_BYTES {
            unset(line, unused);
        }
        let known = match flags & QUERY {
            // Destinations count from 0, sources from 0x1000.
            BY_COMPONENT => matches!(dword(line, COMPONENT), 0..=8 | 0x1000..=0x100A),
            BY_TARGET => dword(line, target) <= LAST_TARGET,
            _ => true,
        };
        if !known {
            return MMSYSERR_INVALPARAM;
        }
    }
    mixer_object(flags)
}

const LINE_A_BYTES: u32 = 172;
const LINE_W_BYTES: u32 = 284;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn mixerGetLineInfoA(_object: usize, line: *mut u8, flags: u32) -> u32 {
    // SAFETY: the caller's structure.
    unsafe { line_info(line, LINE_A_BYTES, flags) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn mixerGetLineInfoW(_object: usize, line: *mut u8, flags: u32) -> u32 {
    // SAFETY: the caller's structure.
    unsafe { line_info(line, LINE_W_BYTES, flags) }
}

const CONTROL_A_BYTES: u32 = 148;
const CONTROL_W_BYTES: u32 = 228;

/// mixerGetLineControls with MIXERCONTROLs of `control` bytes.
///
/// # Safety
/// `controls` is null or a MIXERLINECONTROLS.
unsafe fn line_controls(controls: *mut u8, control: u32, flags: u32) -> u32 {
    const BYTES: u32 = 28;
    const LINE: usize = 4;
    const CONTROL: usize = 8;
    const COUNT: usize = 12;
    const CONTROL_BYTES: usize = 16;
    const CONTROLS: usize = 20;
    const ALL: u32 = 0;
    const ONE_BY_ID: u32 = 1;
    const LAST: u32 = 2; // MIXER_GETLINECONTROLSF_ONEBYTYPE
    // SAFETY: the caller's structure; the fields are inside it.
    unsafe {
        if !whole(controls, BYTES) {
            return MMSYSERR_INVALPARAM;
        }
        if flags & !(OBJECT | QUERY) != 0 || flags & QUERY > LAST {
            return MMSYSERR_INVALFLAG;
        }
        let none = flags & QUERY == ALL && dword(controls, COUNT) == 0;
        if none || dword(controls, CONTROL_BYTES) < control || controls.add(CONTROLS).cast::<usize>().read_unaligned() == 0 {
            return MMSYSERR_INVALPARAM;
        }
        if control == CONTROL_W_BYTES {
            match flags & QUERY {
                ALL => unset(controls, &[CONTROL]),
                ONE_BY_ID => unset(controls, &[LINE]),
                _ => {}
            }
        }
    }
    mixer_object(flags)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn mixerGetLineControlsA(_object: usize, controls: *mut u8, flags: u32) -> u32 {
    // SAFETY: the caller's structure.
    unsafe { line_controls(controls, CONTROL_A_BYTES, flags) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn mixerGetLineControlsW(_object: usize, controls: *mut u8, flags: u32) -> u32 {
    // SAFETY: the caller's structure.
    unsafe { line_controls(controls, CONTROL_W_BYTES, flags) }
}

/// The checks of mixerGetControlDetails and mixerSetControlDetails; `text`
/// says whether a list's text may have so many bytes, where lists can be
/// asked for.
///
/// # Safety
/// `details` is null or a MIXERCONTROLDETAILS.
unsafe fn control_details(details: *const u8, text: Option<fn(u32) -> bool>, flags: u32) -> u32 {
    const BYTES: u32 = 32;
    const CHANNELS: usize = 8;
    const ITEMS: usize = 12;
    const ITEM_BYTES: usize = 20;
    const VALUES: usize = 24;
    // SAFETY: the caller's structure; the fields are inside it.
    unsafe {
        if !whole(details, BYTES) {
            return MMSYSERR_INVALPARAM;
        }
        if flags & !(OBJECT | QUERY) != 0 || flags & QUERY > 1 {
            return MMSYSERR_INVALFLAG;
        }
        let (channels, items, bytes) = (dword(details, CHANNELS), dword(details, ITEMS), dword(details, ITEM_BYTES));
        let fits = match text {
            // A list has two texts at least.
            Some(fits) if flags & QUERY == 1 => channels != 0 && items > 1 && fits(bytes),
            // A control of a driver's own kind has no channels, and values
            // of any size.
            _ if channels == 0 => items == 0 && bytes != 0,
            _ => bytes >= 4,
        };
        if !fits || details.add(VALUES).cast::<usize>().read_unaligned() == 0 {
            return MMSYSERR_INVALPARAM;
        }
    }
    mixer_object(flags)
}

/// (A buffer longer than a text is refused here, one shorter below.)
#[unsafe(no_mangle)]
pub unsafe extern "system" fn mixerGetControlDetailsA(_object: usize, details: *mut u8, flags: u32) -> u32 {
    // SAFETY: the caller's structure.
    unsafe { control_details(details, Some(|bytes| bytes <= 72), flags) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn mixerGetControlDetailsW(_object: usize, details: *mut u8, flags: u32) -> u32 {
    // SAFETY: the caller's structure.
    unsafe { control_details(details, Some(|bytes| bytes >= 136), flags) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn mixerSetControlDetails(_object: usize, details: *mut u8, flags: u32) -> u32 {
    // SAFETY: the caller's structure.
    unsafe { control_details(details, None, flags) }
}

// --------------------------------------------- installable drivers ----

#[unsafe(no_mangle)]
pub extern "system" fn OpenDriver(_name: *const u16, _section: *const u16, _parameter: isize) -> usize {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn CloseDriver(_driver: usize, _one: isize, _two: isize) -> isize {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn SendDriverMessage(_driver: usize, _message: u32, _one: isize, _two: isize) -> isize {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn DrvGetModuleHandle(_driver: usize) -> usize {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn GetDriverModuleHandle(_driver: usize) -> usize {
    0
}

/// What a driver answers to the messages it does not handle itself.
#[unsafe(no_mangle)]
pub extern "system" fn DefDriverProc(_id: usize, _driver: usize, message: u32, _one: isize, _two: isize) -> isize {
    const DRV_LOAD: u32 = 1;
    const DRV_ENABLE: u32 = 2;
    const DRV_DISABLE: u32 = 5;
    const DRV_FREE: u32 = 6;
    const DRV_INSTALL: u32 = 9;
    const DRV_REMOVE: u32 = 10;
    isize::from(matches!(message, DRV_LOAD | DRV_ENABLE | DRV_DISABLE | DRV_FREE | DRV_INSTALL | DRV_REMOVE))
}

/// Tells a program something in the way it chose when it opened a device:
/// 1 if it could be told.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DriverCallback(target: usize, flags: u32, device: usize, message: u32, user: usize, one: usize, two: usize) -> i32 {
    const DCB_TYPEMASK: u32 = 7;
    const DCB_WINDOW: u32 = 1;
    const DCB_TASK: u32 = 2;
    const DCB_FUNCTION: u32 = 3;
    const DCB_EVENT: u32 = 5;
    type Callback = unsafe extern "system" fn(usize, u32, usize, usize, usize);
    if target == 0 {
        return 0;
    }
    i32::from(match flags & DCB_TYPEMASK {
        DCB_WINDOW => sys::post_message(target, message, device, one as isize),
        DCB_TASK => {
            // The second message wakes a thread in mmTaskBlock.
            let told = sys::post_thread_message(target as u32, message, device, one as isize);
            told && signal(target as u32)
        }
        DCB_FUNCTION => {
            // SAFETY: the program's callback, by its flags.
            unsafe { core::mem::transmute::<usize, Callback>(target)(device, message, user, one, two) };
            true
        }
        DCB_EVENT => {
            // SAFETY: the system checks the handle. (A bad one counts as
            // told.)
            unsafe { sys::SetEvent(target) };
            true
        }
        _ => false,
    })
}

/// Would add a driver of the program's own to a device family.
#[unsafe(no_mangle)]
pub extern "system" fn mmDrvInstall(_driver: usize, _entry: *const u16, _procedure: usize, _flags: u32) -> u32 {
    0
}

// ----------------------------------------------------------- tasks ----

/// What mmTaskSignal sends and mmTaskBlock waits for.
const WM_USER: u32 = 0x400;

fn signal(thread: u32) -> bool {
    sys::post_thread_message(thread, WM_USER, 0, 0)
}

type Routine = unsafe extern "system" fn(usize);

struct Task {
    routine: Routine,
    instance: usize,
    /// The event to set at the end; 0 if nobody wants to know.
    ended: usize,
}

unsafe extern "system" fn run(task: usize) -> u32 {
    // SAFETY: the box that mmTaskCreate gave this thread, the program's
    // routine, and our own handle.
    unsafe {
        let task = Box::from_raw(task as *mut Task);
        (task.routine)(task.instance);
        if task.ended != 0 {
            sys::SetEvent(task.ended);
            sys::CloseHandle(task.ended);
        }
    }
    0
}

/// Starts `routine(instance)` as a "task", a thread. What the caller gets is
/// no thread but an event, which is set when the task has ended.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn mmTaskCreate(routine: Option<Routine>, handle: *mut usize, instance: usize) -> u32 {
    const DUPLICATE_SAME_ACCESS: u32 = 2;
    let Some(routine) = routine else {
        return MMSYSERR_INVALPARAM;
    };
    let (mut event, mut ended) = (0, 0);
    // SAFETY: an event of ours, and a second handle of it for the task: the
    // caller may close the first at any time. Out pointers of ours, and the
    // caller's, if there is one.
    unsafe {
        if !handle.is_null() {
            event = sys::CreateEventW(0, 0, 0, core::ptr::null());
            let me = sys::GetCurrentProcess();
            if event == 0 || sys::DuplicateHandle(me, event, me, &mut ended, 0, 0, DUPLICATE_SAME_ACCESS) == 0 {
                sys::CloseHandle(event);
                return MMSYSERR_NOMEM;
            }
        }
        let task = Box::into_raw(Box::new(Task { routine, instance, ended }));
        let thread = sys::CreateThread(0, 0, run, task as usize, 0, core::ptr::null_mut());
        if thread == 0 {
            drop(Box::from_raw(task));
            sys::CloseHandle(event);
            sys::CloseHandle(ended);
            return MMSYSERR_NOMEM;
        }
        sys::CloseHandle(thread);
        if !handle.is_null() {
            handle.write_unaligned(event);
        }
    }
    MMSYSERR_NOERROR
}

/// Waits until somebody signals this thread.
#[unsafe(no_mangle)]
pub extern "system" fn mmTaskBlock(_task: u32) {
    sys::wait_message(WM_USER);
}

#[unsafe(no_mangle)]
pub extern "system" fn mmTaskSignal(task: u32) -> i32 {
    i32::from(signal(task))
}

#[unsafe(no_mangle)]
pub extern "system" fn mmTaskYield() {
    // SAFETY: only gives up the rest of the time slice.
    unsafe { sys::Sleep(0) };
}

#[unsafe(no_mangle)]
pub extern "system" fn mmGetCurrentTask() -> u32 {
    // SAFETY: only asks.
    unsafe { sys::GetCurrentThreadId() }
}

/// Windows's multimedia version: 3.10, for ever.
#[unsafe(no_mangle)]
pub extern "system" fn mmsystemGetVersion() -> u32 {
    0x30A
}

/// Called for 16-bit programs, of which there are none.
#[unsafe(no_mangle)]
pub extern "system" fn WOWAppExit(_task: usize) {}
