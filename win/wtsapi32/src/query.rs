//! WTSQuerySessionInformation: what is known of the session.
//!
//! Measured at a machine's own screen: what a remote client would tell of
//! itself is empty or 0, for any session; the id of a session is given back
//! unlooked at, and what else is asked of one that is not there is an
//! invalid parameter.
//!
//! The large structures about the client and the configuration, the times
//! and the counters are not supported; of the two about the session's state
//! the one is that tells whether the screen is locked.

use crate::sys::{block, computer, fail, user};
use alloc::vec;
use alloc::vec::Vec;
use opos_shelltext::{Unit, ended, utf16};

const ERROR_NOT_SUPPORTED: u32 = 50;
const ERROR_NOT_ENOUGH_MEMORY: u32 = 8;
const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_INVALID_USER_BUFFER: u32 = 1784;

/// WTS_CURRENT_SESSION.
const CURRENT: u32 = u32::MAX;
/// OpOS's only session.
pub const SESSION: u32 = 1;
pub const STATION: &str = "Console";

/// WTS_INFO_CLASS, as far as there is an answer.
const SESSION_ID: i32 = 4;
const USER_NAME: i32 = 5;
const STATION_NAME: i32 = 6;
const DOMAIN_NAME: i32 = 7;
const STATE: i32 = 8;
const SESSION_INFO_EX: i32 = 25;
/// WTSIsRemoteSession, the last class.
const IS_REMOTE: i32 = 29;

/// WTSINFOEX_LEVEL1's first field after the numbers, and how many units its
/// three names have.
const NAMES: usize = 20;
const STATION_ROOM: usize = 33;
const USER_ROOM: usize = 21;
const DOMAIN_ROOM: usize = 18;
/// What follows the names: five times and six counters.
const TIMES: usize = 5 * 8 + 6 * 4;

/// The bytes of a text and its NUL.
fn text<C: Unit>(s: &[u16]) -> Vec<u8> {
    bytes(&ended::<C>(s))
}

fn bytes<C: Unit>(units: &[C]) -> Vec<u8> {
    // SAFETY: units are plain numbers.
    unsafe { core::slice::from_raw_parts(units.as_ptr().cast::<u8>(), size_of_val(units)) }.to_vec()
}

/// WTSINFOEX of level 1: the session is active and unlocked. The times and
/// counters stay 0.
fn state<C: Unit>() -> Vec<u8> {
    const LEVEL: u32 = 1;
    const ACTIVE: u32 = 0;
    const UNLOCKED: u32 = 1;
    // The level stands alone in front of a union that is aligned to 8.
    let mut all: Vec<u8> = [LEVEL, 0, SESSION, ACTIVE, UNLOCKED].into_iter().flat_map(u32::to_le_bytes).collect();
    debug_assert!(all.len() == NAMES);
    for (name, room) in [(utf16(STATION), STATION_ROOM), (user(), USER_ROOM), (computer(), DOMAIN_ROOM)] {
        let mut units = C::of(&name);
        units.truncate(room - 1);
        units.resize(room, C::default());
        all.extend(bytes(&units));
    }
    all.resize(all.len().next_multiple_of(8) + TIMES, 0);
    all
}

/// The answer to `class`, or an error.
fn answer<C: Unit>(session: u32, class: i32) -> Result<Vec<u8>, u32> {
    let id = if session == CURRENT { SESSION } else { session };
    if id != SESSION && matches!(class, USER_NAME..=STATE | 17..=IS_REMOTE) {
        return Err(ERROR_INVALID_PARAMETER);
    }
    Ok(match class {
        SESSION_ID => id.to_le_bytes().to_vec(),
        USER_NAME => text::<C>(&user()),
        STATION_NAME => text::<C>(&utf16(STATION)),
        DOMAIN_NAME => text::<C>(&computer()),
        SESSION_INFO_EX => state::<C>(),
        // The program to start, its folder, the client's name and folder...
        0..=3 | 10 | 11 => text::<C>(&[]),
        // Active; the client's build and hardware.
        STATE | 9 | 13 => vec![0; 4],
        // The client's product, and the protocol: the machine's own screen.
        12 | 16 => vec![0; 2],
        // The client's address and display.
        14 => vec![0; 24],
        15 => vec![0; 12],
        IS_REMOTE => vec![0],
        17..IS_REMOTE => return Err(ERROR_NOT_SUPPORTED),
        _ => return Err(ERROR_INVALID_PARAMETER),
    })
}

opos_shelltext::both! {
    WTSQuerySessionInformationA WTSQuerySessionInformationW =
        query(server: usize, session: u32, class: i32, out: *mut *mut C, size: *mut u32) -> i32;
}

/// # Safety
/// `out` and `size` are null or take a pointer and a number.
unsafe fn query<C: Unit>(_server: usize, session: u32, class: i32, out: *mut *mut C, size: *mut u32) -> i32 {
    if out.is_null() || size.is_null() {
        return fail(ERROR_INVALID_USER_BUFFER);
    }
    let answer = match answer::<C>(session, class) {
        Ok(answer) => answer,
        Err(e) => return fail(e),
    };
    let to = block(answer.len());
    if to.is_null() {
        return fail(ERROR_NOT_ENOUGH_MEMORY);
    }
    // SAFETY: a new block of that size; the caller's places.
    unsafe {
        core::ptr::copy_nonoverlapping(answer.as_ptr(), to, answer.len());
        out.write(to.cast());
        size.write(answer.len() as u32);
    }
    1
}
