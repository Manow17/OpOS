//! IAudioSessionManager and 2, and the list of all sessions.
//!
//! Measured on Windows 11 (`wassess.c`): the manager takes any flags; a null
//! GUID and zeros are the process's default session; an enumerator is a
//! snapshot and gives one object for each session, however often asked.

use crate::events::{self, Source};
use crate::object::{destroy, face, give, new, of};
use crate::session::{E_NOTFOUND, IID_CONTROL, IID_SIMPLE_VOLUME, new_control};
use crate::state;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::mem::offset_of;
use opos_com::{E_INVALIDARG, E_NOINTERFACE, E_POINTER, Face, Guid, Head, Kind, S_OK, UNKNOWN, Unknown, add_ref, guid, release};

const IID_MANAGER: Guid = guid("BFA971F1-4D5E-40BB-935E-967039BFBEE4");
const IID_MANAGER2: Guid = guid("77AA99A0-1BD6-484F-8BC7-2C654C9A9B6F");
const IID_ENUMERATOR: Guid = guid("E2F5BB11-0570-40CA-ACDD-3AA01277DEE8");

// ----------------------------------------------- IAudioSessionManager2 ----

#[repr(C)]
struct Manager {
    head: Head,
    face: Face<ManagerTable>,
}

#[repr(C)]
struct ManagerTable {
    base: Unknown,
    get_control: unsafe extern "system" fn(*mut c_void, *const Guid, u32, *mut *mut c_void) -> i32,
    get_volume: unsafe extern "system" fn(*mut c_void, *const Guid, u32, *mut *mut c_void) -> i32,
    // IAudioSessionManager2
    get_enumerator: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> i32,
    register: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32,
    unregister: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32,
    register_duck: unsafe extern "system" fn(*mut c_void, *const u16, *mut c_void) -> i32,
    unregister_duck: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32,
}

static MANAGER: ManagerTable =
    ManagerTable { base: UNKNOWN, get_control, get_volume, get_enumerator, register, unregister, register_duck, unregister_duck };
static MANAGER_KIND: Kind =
    Kind { faces: &[(IID_MANAGER, offset_of!(Manager, face)), (IID_MANAGER2, offset_of!(Manager, face))], destroy: destroy_manager };

/// # Safety
/// `head` is a `Manager` whose count is 0.
unsafe fn destroy_manager(head: *mut Head) {
    events::forget(head as usize);
    // SAFETY: the caller's word.
    unsafe { destroy::<Manager>(head) };
}

/// IMMDevice::Activate for the session managers; `out` can be written.
pub fn activate(iid: &Guid, out: *mut *mut c_void) -> i32 {
    if *iid != IID_MANAGER && *iid != IID_MANAGER2 {
        return E_NOINTERFACE;
    }
    let m = new(|head| Manager { head: crate::object::head(&MANAGER_KIND), face: face(&MANAGER, head) });
    // SAFETY: a new object; the caller's `out`.
    unsafe { give(&raw mut (*m).face as *mut c_void, iid, out) }
}

/// Gives interface `iid` of a new object for this process's session `guid`
/// (null: the default one). Windows takes any flags.
///
/// # Safety
/// `guid` is null or a GUID; `out` is null or can be written.
unsafe fn give_session(guid: *const Guid, iid: &Guid, out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller's word; a GUID is 16 bytes without padding, read
    // from wherever the program has it.
    unsafe {
        out.write(core::ptr::null_mut());
        let id = if guid.is_null() { [0; 16] } else { (guid as *const [u8; 16]).read_unaligned() };
        match state::open(id) {
            Ok(s) => give(new_control(&s), iid, out),
            Err(e) => e,
        }
    }
}

unsafe extern "system" fn get_control(_this: *mut c_void, session: *const Guid, _flags: u32, out: *mut *mut c_void) -> i32 {
    // SAFETY: as `give_session` wants it, by COM's rules.
    unsafe { give_session(session, &IID_CONTROL, out) }
}

unsafe extern "system" fn get_volume(_this: *mut c_void, session: *const Guid, _flags: u32, out: *mut *mut c_void) -> i32 {
    // SAFETY: as `give_session` wants it, by COM's rules.
    unsafe { give_session(session, &IID_SIMPLE_VOLUME, out) }
}

unsafe extern "system" fn get_enumerator(_this: *mut c_void, out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: `out` is checked; a new object.
    unsafe {
        out.write(core::ptr::null_mut());
        let sessions = match state::all() {
            Ok((_, sessions)) => sessions.iter().map(new_control).collect(),
            Err(e) => return e,
        };
        let e = new(|head| Enumerator { head: crate::object::head(&ENUMERATOR_KIND), face: face(&ENUMERATOR, head), sessions });
        give(&raw mut (*e).face as *mut c_void, &IID_ENUMERATOR, out)
    }
}

unsafe extern "system" fn register(this: *mut c_void, callback: *mut c_void) -> i32 {
    if callback.is_null() {
        return E_POINTER;
    }
    // SAFETY: a manager's face, and the program's
    // IAudioSessionNotification.
    unsafe { events::listen(&raw const of::<Manager>(this).head as usize, Source::Sessions, callback) }
}

unsafe extern "system" fn unregister(this: *mut c_void, callback: *mut c_void) -> i32 {
    if callback.is_null() {
        return E_POINTER;
    }
    // SAFETY: a manager's face.
    let owner = unsafe { &raw const of::<Manager>(this).head } as usize;
    if !events::unlisten(owner, callback) {
        return E_NOTFOUND;
    }
    // The program may let go of what its callback uses once this returns.
    events::finish_call();
    S_OK
}

/// Nobody is ever turned down, so there is nothing to be told.
unsafe extern "system" fn register_duck(_this: *mut c_void, _session: *const u16, callback: *mut c_void) -> i32 {
    if callback.is_null() { E_POINTER } else { S_OK }
}

unsafe extern "system" fn unregister_duck(_this: *mut c_void, callback: *mut c_void) -> i32 {
    if callback.is_null() { E_POINTER } else { S_OK }
}

// --------------------------------------------- IAudioSessionEnumerator ----

#[repr(C)]
struct Enumerator {
    head: Head,
    face: Face<EnumeratorTable>,
    /// Controls, of which this holds a reference each.
    sessions: Vec<*mut c_void>,
}

#[repr(C)]
struct EnumeratorTable {
    base: Unknown,
    get_count: unsafe extern "system" fn(*mut c_void, *mut i32) -> i32,
    get_session: unsafe extern "system" fn(*mut c_void, i32, *mut *mut c_void) -> i32,
}

static ENUMERATOR: EnumeratorTable = EnumeratorTable { base: UNKNOWN, get_count, get_session };
static ENUMERATOR_KIND: Kind = Kind { faces: &[(IID_ENUMERATOR, offset_of!(Enumerator, face))], destroy: destroy::<Enumerator> };

impl Drop for Enumerator {
    fn drop(&mut self) {
        for &s in &self.sessions {
            // SAFETY: the reference this held.
            unsafe { release(s) };
        }
    }
}

unsafe extern "system" fn get_count(this: *mut c_void, out: *mut i32) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: an enumerator's face; `out` is checked.
    unsafe { out.write(of::<Enumerator>(this).sessions.len() as i32) };
    S_OK
}

/// Windows answers S_OK and null for the number behind the last, and faults
/// for one below 0; no program can want either.
unsafe extern "system" fn get_session(this: *mut c_void, number: i32, out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: an enumerator's face; `out` is checked; the control is held.
    unsafe {
        out.write(core::ptr::null_mut());
        let sessions = &of::<Enumerator>(this).sessions;
        let Some(&s) = usize::try_from(number).ok().and_then(|n| sessions.get(n)) else { return E_INVALIDARG };
        add_ref(s);
        out.write(s);
    }
    S_OK
}
