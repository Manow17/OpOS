//! WTSEnumerateSessions. Windows also has session 0, for its services;
//! OpOS has no such session, and lists its only one.

use crate::query::{SESSION, STATION};
use crate::sys::{block, fail};
use opos_shelltext::{Unit, ended, utf16};

const ERROR_NOT_ENOUGH_MEMORY: u32 = 8;
const ERROR_INVALID_PARAMETER: u32 = 87;

/// WTS_SESSION_INFO.
#[repr(C)]
pub struct Session<C> {
    id: u32,
    station: *mut C,
    state: i32,
}

/// WTSActive.
const ACTIVE: i32 = 0;

opos_shelltext::both! {
    WTSEnumerateSessionsA WTSEnumerateSessionsW =
        sessions(server: usize, reserved: u32, version: u32, out: *mut *mut Session<C>, count: *mut u32) -> i32;
}

/// # Safety
/// `out` and `count` are null or take a pointer and a number.
unsafe fn sessions<C: Unit>(_server: usize, reserved: u32, version: u32, out: *mut *mut Session<C>, count: *mut u32) -> i32 {
    if reserved != 0 || version != 1 || out.is_null() || count.is_null() {
        return fail(ERROR_INVALID_PARAMETER);
    }
    let station = ended::<C>(&utf16(STATION));
    let list = block(size_of::<Session<C>>() + size_of_val(station.as_slice())).cast::<Session<C>>();
    if list.is_null() {
        return fail(ERROR_NOT_ENOUGH_MEMORY);
    }
    // SAFETY: a new block for the entry and, after it, the name; the
    // caller's places.
    unsafe {
        let name = list.add(1).cast::<C>();
        core::ptr::copy_nonoverlapping(station.as_ptr(), name, station.len());
        list.write(Session { id: SESSION, station: name, state: ACTIVE });
        out.write(list);
        count.write(1);
    }
    1
}
