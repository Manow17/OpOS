//! The devices as DirectSound names them: GUIDs, their enumeration, and
//! DirectSoundCreate. All play on the output the user chose, as a program's
//! streams do that follow the default device.

use crate::object::{self, Kind, Object};
use crate::*;
use alloc::string::String;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::fmt::Write;
use opos_audioclient::Control;
use opos_winabi::audio::Output;

/// The defaults for playing: for sounds and music, and for voices.
const DEFAULTS: [Guid; 2] = [guid("DEF00000-9C6D-47ED-AAF1-4DDA8F2B5C03"), guid("DEF00002-9C6D-47ED-AAF1-4DDA8F2B5C03")];

/// An output's GUID: this one with the output's id in its first field.
const OUTPUT: Guid = guid("00000000-4F70-4F53-8000-6F7574707574");

fn id(output: &Output) -> Guid {
    Guid { a: output.id, ..OUTPUT }
}

/// The outputs, the one in use first.
fn outputs() -> Vec<Output> {
    let Ok(control) = Control::open() else { return Vec::new() };
    let Ok(all) = control.outputs() else { return Vec::new() };
    let mut found: Vec<Output> = all.outputs.iter().take(all.count as usize).copied().collect();
    if let Ok(levels) = control.levels(&mut []) {
        found.sort_by_key(|o| o.id != levels.output);
    }
    found
}

/// Whether a program may open device `wanted`.
pub fn find(wanted: Option<&Guid>) -> Result<(), i32> {
    let known = |id: &Guid| *id == GUID_NULL || DEFAULTS.contains(id) || outputs().iter().any(|o| self::id(o) == *id);
    if wanted.is_none_or(known) { Ok(()) } else { Err(DSERR_NODRIVER) }
}

unsafe fn create(id: *const Guid, out: *mut *mut c_void, outer: *mut c_void, eight: bool) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    if !outer.is_null() {
        return CLASS_E_NOAGGREGATION;
    }
    let object = Object::new(Kind::Device { eight }, 0, 0);
    // SAFETY: the object is new, and freed only if nobody got it.
    unsafe {
        if let Err(code) = device::open(&*object, id) {
            object::free(object);
            return code;
        }
        out.write((*object).take());
    }
    S_OK
}

/// DirectSoundCreate.
///
/// # Safety
/// `id` is null or a GUID, `out` null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DirectSoundCreate(id: *const Guid, out: *mut *mut c_void, outer: *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    unsafe { create(id, out, outer, false) }
}

/// DirectSoundCreate8.
///
/// # Safety
/// As for `DirectSoundCreate`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DirectSoundCreate8(id: *const Guid, out: *mut *mut c_void, outer: *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    unsafe { create(id, out, outer, true) }
}

/// GetDeviceID: the output a default device's GUID stands for.
///
/// # Safety
/// `from` is null or a GUID, `to` null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDeviceID(from: *const Guid, to: *mut Guid) -> i32 {
    if from.is_null() || to.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's word, and the check above.
    unsafe {
        let from = *from;
        let all = outputs();
        let found = if DEFAULTS.contains(&from) { all.first() } else { all.iter().find(|o| id(o) == from) };
        found.map_or(DSERR_NODRIVER, |o| {
            to.write(id(o));
            S_OK
        })
    }
}

/// A device's GUID, name and module, for the callback; 0 ends.
type Callback<C> = unsafe extern "system" fn(*const Guid, *const C, *const C, *mut c_void) -> i32;

/// Calls `tell` for the primary driver and each output until it gives
/// false.
fn each(mut tell: impl FnMut(Option<&Guid>, &[u16], &[u16]) -> bool) {
    let text = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    if !tell(None, &text("Primary Sound Driver"), &[0]) {
        return;
    }
    for output in outputs() {
        let id = id(&output);
        let mut module = String::new();
        let _ = write!(module, "{{0.0.0.00000000}}.{{{:08x}-{:04x}-{:04x}-{:02x}{:02x}-", id.a, id.b, id.c, id.d[0], id.d[1]);
        let _ = id.d[2..].iter().try_for_each(|b| write!(module, "{b:02x}"));
        module.push('}');
        let name: Vec<u16> = output.name.iter().copied().take_while(|&c| c != 0).chain([0]).collect();
        if !tell(Some(&id), &name, &text(&module)) {
            return;
        }
    }
}

/// DirectSoundEnumerateW.
///
/// # Safety
/// `callback` is null or a function as DirectSound describes it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DirectSoundEnumerateW(callback: Option<Callback<u16>>, context: *mut c_void) -> i32 {
    let Some(callback) = callback else { return E_INVALIDARG };
    // SAFETY: the caller's word; the texts live as long as the call.
    each(|id, name, module| unsafe { callback(id.map_or(core::ptr::null(), |id| id), name.as_ptr(), module.as_ptr(), context) != 0 });
    S_OK
}

/// DirectSoundEnumerateA.
///
/// # Safety
/// As for `DirectSoundEnumerateW`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DirectSoundEnumerateA(callback: Option<Callback<u8>>, context: *mut c_void) -> i32 {
    let Some(callback) = callback else { return E_INVALIDARG };
    // SAFETY: as above.
    each(|id, name, module| unsafe { callback(id.map_or(core::ptr::null(), |id| id), ansi(name).as_ptr(), ansi(module).as_ptr(), context) != 0 });
    S_OK
}

/// A zero-terminated text in the system's code page.
fn ansi(text: &[u16]) -> Vec<u8> {
    const CP_ACP: u32 = 0;
    let mut out = alloc::vec![0; 2 * text.len() + 1];
    // SAFETY: both buffers with their lengths; what does not fit leaves an
    // empty text.
    let written = unsafe { sys::WideCharToMultiByte(CP_ACP, 0, text.as_ptr(), text.len() as i32, out.as_mut_ptr(), out.len() as i32, core::ptr::null(), core::ptr::null_mut()) };
    if written <= 0 {
        out[0] = 0;
    }
    out
}
