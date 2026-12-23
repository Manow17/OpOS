//! A session's object: IAudioSessionControl and 2, and the volumes and the
//! meter (`volume.rs`, `meter.rs`), which are other faces of it.
//!
//! Measured on Windows 11 (`wassess.c`): every call of the manager makes
//! another object, a client has one, and every face of one leads to the
//! others. A session is inactive from the start, active while a stream of
//! it runs, and stays, listed and with its name, until its process ends;
//! only then it is expired, for others who hold a control of it.

use crate::client::Shared;
use crate::events::{self, ACTIVE, EXPIRED, INACTIVE, NO_CONTEXT, Source};
use crate::meter::{MeterTable, SESSION_METER};
use crate::object::{destroy, face, new, of};
use crate::os::Lock;
use crate::state::{self, Key, guid_of};
use crate::volume::{CHANNEL_VOLUME, ChannelTable, SIMPLE_VOLUME, SimpleTable};
use alloc::vec::Vec;
use core::ffi::c_void;
use core::mem::offset_of;
use opos_com::{E_OUTOFMEMORY, E_POINTER, Face, Guid, Head, Kind, S_FALSE, S_OK, UNKNOWN, Unknown, guid};
use opos_winabi::audio;

pub const IID_CONTROL: Guid = guid("F4B1A599-7266-4319-A8CA-E70ACB11E8CD");
pub const IID_CONTROL2: Guid = guid("BFB7FF88-7239-4FC9-8FA2-07C950BE9C6D");
pub const IID_SIMPLE_VOLUME: Guid = guid("87CE5498-68D6-44E5-9215-6DA47EF883D8");
pub const IID_CHANNEL_VOLUME: Guid = guid("1C158861-B533-4B30-B1CF-E853E51C59B8");
pub const IID_METER: Guid = guid("C02216F6-8C67-4B5B-9D00-D008E73E0064");

/// ERROR_NOT_FOUND: a callback that was not registered with the object.
pub const E_NOTFOUND: i32 = 0x8007_0490_u32 as i32;

// ------------------------------------------------------- a session ----

#[repr(C)]
pub struct Session {
    head: Head,
    control: Face<ControlTable>,
    simple: Face<SimpleTable>,
    channels: Face<ChannelTable>,
    meter: Face<MeterTable>,
    pub key: Key,
    /// As it was last seen: what is told of it once it has expired.
    last: Lock<audio::Session>,
    /// A client's own object keeps what the client's services share.
    _client: Option<Shared>,
}

static SESSION: Kind = Kind {
    faces: &[
        (IID_CONTROL, offset_of!(Session, control)),
        (IID_CONTROL2, offset_of!(Session, control)),
        (IID_SIMPLE_VOLUME, offset_of!(Session, simple)),
        (IID_CHANNEL_VOLUME, offset_of!(Session, channels)),
        (IID_METER, offset_of!(Session, meter)),
    ],
    destroy: destroy_session,
};

fn make(s: &audio::Session, client: Option<Shared>) -> *mut Session {
    new(|head| Session {
        head: crate::object::head(&SESSION),
        control: face(&CONTROL, head),
        simple: face(&SIMPLE_VOLUME, head),
        channels: face(&CHANNEL_VOLUME, head),
        meter: face(&SESSION_METER, head),
        key: Key::of(s),
        last: Lock::new(*s),
        _client: client,
    })
}

/// # Safety
/// `head` is a `Session` whose count is 0.
unsafe fn destroy_session(head: *mut Head) {
    events::forget(head as usize);
    // SAFETY: the caller's word.
    unsafe { destroy::<Session>(head) };
}

impl Session {
    /// The session now, and whether it still is (else as last seen).
    pub fn now(&self) -> Result<(audio::Session, bool), i32> {
        // Asked before the lock is taken, so that no two locks nest.
        let found = state::find(self.key)?;
        let mut last = self.last.lock();
        if let Some(s) = &found {
            *last = *s;
        }
        Ok((*last, found.is_some()))
    }

    fn owner(&self) -> usize {
        &raw const self.head as usize
    }
}

/// The interface pointer of a new control of session `s`, with a reference.
pub fn new_control(s: &audio::Session) -> *mut c_void {
    // SAFETY: a new object; the pointer is of its face.
    unsafe { &raw mut (*make(s, None)).control as *mut c_void }
}

// ------------------------------------------------- for the clients ----

/// The one session object of a client, made when the client has been
/// initialized: the client has its only reference, and queries it for what
/// GetService is asked for. Makes the session if there is none, and lets the
/// session's channel volumes reach the client.
pub fn object(client: &Shared) -> Result<*mut Head, i32> {
    let id = client.session();
    let s = state::open(id)?;
    state::joined(id, client);
    Ok(make(&s, Some(client.clone())) as *mut Head)
}

/// To be called whenever a stream has started, stopped or been closed, once
/// the kernel knows: the state's events are told from what it says.
pub fn changed() {
    // Without the kernel there is nothing to tell.
    let _ = state::STATE.lock().look();
}

// --------------------------------------------- strings and GUIDs ----

/// The text at `p`, without its zero.
///
/// # Safety
/// `p` is a zero-terminated text.
unsafe fn read(p: *const u16) -> Vec<u16> {
    // SAFETY: the caller's word: nothing behind the zero is read.
    unsafe {
        let len = (0..).take_while(|&k| *p.add(k) != 0).count();
        core::slice::from_raw_parts(p, len).to_vec()
    }
}

/// Gives a program a text, to be freed with CoTaskMemFree.
///
/// # Safety
/// `out` can be written.
unsafe fn give_text(text: &[u16], out: *mut *mut u16) -> i32 {
    let p = opos_com::alloc((text.len() + 1) * 2) as *mut u16;
    // SAFETY: the caller's `out`, and new memory with room for the zero.
    unsafe {
        out.write(p);
        if p.is_null() {
            return E_OUTOFMEMORY;
        }
        core::ptr::copy_nonoverlapping(text.as_ptr(), p, text.len());
        p.add(text.len()).write(0);
    }
    S_OK
}

/// The GUID a program gives with a change; zeros for null.
///
/// # Safety
/// `p` is null or a GUID.
pub unsafe fn context(p: *const Guid) -> Guid {
    // SAFETY: the caller's word.
    unsafe { p.as_ref() }.copied().unwrap_or(NO_CONTEXT)
}

/// S_OK or the failure.
pub fn result(r: Result<(), i32>) -> i32 {
    r.err().unwrap_or(S_OK)
}

// ----------------------------------------------------- identifiers ----

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn OpenProcess(access: u32, inherit: i32, id: u32) -> usize;
    fn QueryFullProcessImageNameW(process: usize, flags: u32, out: *mut u16, size: *mut u32) -> i32;
    fn CloseHandle(h: usize) -> i32;
}

const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
const PROCESS_NAME_NATIVE: u32 = 1;

/// The program's path as the kernel names it (`\Device\...`), or only its
/// file name if the process does not say.
fn program(s: &audio::Session) -> Vec<u16> {
    let mut path = alloc::vec![0u16; 1024];
    let mut size = path.len() as u32;
    // SAFETY: plain calls; `path` has `size` units, and the handle is ours.
    let ok = unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, s.process);
        let ok = process != 0 && QueryFullProcessImageNameW(process, PROCESS_NAME_NATIVE, path.as_mut_ptr(), &mut size) != 0;
        if process != 0 {
            CloseHandle(process);
        }
        ok
    };
    if ok {
        path.truncate(size as usize);
        path
    } else {
        s.program.iter().copied().take_while(|&c| c != 0).collect()
    }
}

/// `device|program%b{GUID}`.
fn identifier(s: &audio::Session) -> Vec<u16> {
    let g = guid_of(&s.id);
    let [d0, d1, d2, d3, d4, d5, d6, d7] = g.d;
    let tail = alloc::format!("%b{{{:08X}-{:04X}-{:04X}-{d0:02X}{d1:02X}-{d2:02X}{d3:02X}{d4:02X}{d5:02X}{d6:02X}{d7:02X}}}", g.a, g.b, g.c);
    let mut text = crate::device_id();
    text.push(u16::from(b'|'));
    text.extend(program(s));
    text.extend(tail.encode_utf16());
    text
}

// ----------------------------------------------- IAudioSessionControl2 ----

#[repr(C)]
pub struct ControlTable {
    base: Unknown,
    get_state: unsafe extern "system" fn(*mut c_void, *mut i32) -> i32,
    get_display_name: unsafe extern "system" fn(*mut c_void, *mut *mut u16) -> i32,
    set_display_name: unsafe extern "system" fn(*mut c_void, *const u16, *const Guid) -> i32,
    get_icon_path: unsafe extern "system" fn(*mut c_void, *mut *mut u16) -> i32,
    set_icon_path: unsafe extern "system" fn(*mut c_void, *const u16, *const Guid) -> i32,
    get_grouping: unsafe extern "system" fn(*mut c_void, *mut Guid) -> i32,
    set_grouping: unsafe extern "system" fn(*mut c_void, *const Guid, *const Guid) -> i32,
    register: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32,
    unregister: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32,
    // IAudioSessionControl2
    get_identifier: unsafe extern "system" fn(*mut c_void, *mut *mut u16) -> i32,
    get_instance_identifier: unsafe extern "system" fn(*mut c_void, *mut *mut u16) -> i32,
    get_process_id: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32,
    is_system_sounds: unsafe extern "system" fn(*mut c_void) -> i32,
    set_ducking: unsafe extern "system" fn(*mut c_void, i32) -> i32,
}

static CONTROL: ControlTable = ControlTable {
    base: UNKNOWN,
    get_state,
    get_display_name,
    set_display_name,
    get_icon_path,
    set_icon_path,
    get_grouping,
    set_grouping,
    register,
    unregister,
    get_identifier,
    get_instance_identifier,
    get_process_id,
    is_system_sounds,
    set_ducking,
};

unsafe extern "system" fn get_state(this: *mut c_void, out: *mut i32) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: a session's face, by COM's rules; `out` is checked.
    unsafe {
        match of::<Session>(this).now() {
            Ok((_, false)) => out.write(EXPIRED),
            Ok((s, true)) => out.write(if s.active != 0 { ACTIVE } else { INACTIVE }),
            Err(e) => return e,
        }
    }
    S_OK
}

/// Gives the text `make` finds for the session.
///
/// # Safety
/// `this` is a session's face; `out` is null or can be written.
unsafe fn text_of(this: *mut c_void, out: *mut *mut u16, make: impl FnOnce(&audio::Session) -> Vec<u16>) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller's word; `out` is checked.
    unsafe {
        out.write(core::ptr::null_mut());
        match of::<Session>(this).now() {
            Ok((s, _)) => give_text(&make(&s), out),
            Err(e) => e,
        }
    }
}

unsafe extern "system" fn get_display_name(this: *mut c_void, out: *mut *mut u16) -> i32 {
    // SAFETY: as `text_of` wants it, by COM's rules.
    unsafe { text_of(this, out, state::name) }
}

unsafe extern "system" fn set_display_name(this: *mut c_void, name: *const u16, by: *const Guid) -> i32 {
    if name.is_null() {
        return E_POINTER;
    }
    // SAFETY: a session's face; a text; null or a GUID.
    unsafe { result(state::set_name(of::<Session>(this).key, read(name), context(by))) }
}

unsafe extern "system" fn get_icon_path(this: *mut c_void, out: *mut *mut u16) -> i32 {
    // SAFETY: as `text_of` wants it, by COM's rules.
    unsafe { text_of(this, out, |s| state::icon(Key::of(s))) }
}

unsafe extern "system" fn set_icon_path(this: *mut c_void, path: *const u16, by: *const Guid) -> i32 {
    if path.is_null() {
        return E_POINTER;
    }
    // SAFETY: a session's face; a text; null or a GUID.
    unsafe { result(state::set_icon(of::<Session>(this).key, read(path), context(by))) }
}

unsafe extern "system" fn get_grouping(this: *mut c_void, out: *mut Guid) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: a session's face; `out` is checked.
    unsafe { out.write(state::grouping(of::<Session>(this).key)) };
    S_OK
}

unsafe extern "system" fn set_grouping(this: *mut c_void, grouping: *const Guid, by: *const Guid) -> i32 {
    if grouping.is_null() {
        return E_POINTER;
    }
    // SAFETY: a session's face; a GUID; null or a GUID.
    unsafe { result(state::set_grouping(of::<Session>(this).key, *grouping, context(by))) }
}

unsafe extern "system" fn register(this: *mut c_void, callback: *mut c_void) -> i32 {
    if callback.is_null() {
        return E_POINTER;
    }
    // SAFETY: a session's face, and the program's IAudioSessionEvents.
    unsafe {
        let s = of::<Session>(this);
        events::listen(s.owner(), Source::Session(s.key), callback)
    }
}

unsafe extern "system" fn unregister(this: *mut c_void, callback: *mut c_void) -> i32 {
    if callback.is_null() {
        return E_POINTER;
    }
    // SAFETY: a session's face.
    let owner = unsafe { of::<Session>(this) }.owner();
    if events::unlisten(owner, callback) { S_OK } else { E_NOTFOUND }
}

unsafe extern "system" fn get_identifier(this: *mut c_void, out: *mut *mut u16) -> i32 {
    // SAFETY: as `text_of` wants it, by COM's rules.
    unsafe { text_of(this, out, identifier) }
}

/// The identifier and `|1%b` with the process's id.
unsafe extern "system" fn get_instance_identifier(this: *mut c_void, out: *mut *mut u16) -> i32 {
    let make = |s: &audio::Session| {
        let mut text = identifier(s);
        text.extend(alloc::format!("|1%b{}", s.process).encode_utf16());
        text
    };
    // SAFETY: as `text_of` wants it, by COM's rules.
    unsafe { text_of(this, out, make) }
}

unsafe extern "system" fn get_process_id(this: *mut c_void, out: *mut u32) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: a session's face; `out` is checked.
    unsafe { out.write(of::<Session>(this).key.process) };
    S_OK
}

/// OpOS's system sounds are played by the programs that ask for them, in
/// their own sessions.
unsafe extern "system" fn is_system_sounds(_this: *mut c_void) -> i32 {
    S_FALSE
}

/// OpOS turns no program down for another, so there is nothing to refuse.
unsafe extern "system" fn set_ducking(_this: *mut c_void, _opt_out: i32) -> i32 {
    S_OK
}
