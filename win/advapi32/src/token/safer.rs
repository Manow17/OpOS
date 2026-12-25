//! Software restriction levels: tokens for programs that are trusted less.
//! Only the level "fully trusted" gives one, since it takes nothing away.

use super::*;
use crate::fail;
use opos_rtl::handle::{self, Object};

const ERROR_NOT_FOUND: u32 = 1168;

/// SAFER_LEVELID.
const FULLY_TRUSTED: u32 = 0x4_0000;
/// Disallowed, untrusted, constrained, normal user, fully trusted.
const LEVELS: [u32; 5] = [0, 0x1000, 0x1_0000, 0x2_0000, FULLY_TRUSTED];

struct Level(u32);

impl Object for Level {
    const MARK: u32 = u32::from_le_bytes(*b"safr");
}

/// # Safety
/// `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SaferCreateLevel(scope: u32, level: u32, _flags: u32, out: *mut usize, _reserved: usize) -> i32 {
    /// The computer, or the user.
    const SCOPES: core::ops::RangeInclusive<u32> = 1..=2;
    if out.is_null() {
        return fail(ERROR_NOACCESS);
    }
    if !SCOPES.contains(&scope) {
        return fail(ERROR_INVALID_PARAMETER);
    }
    if !LEVELS.contains(&level) {
        return fail(ERROR_NOT_FOUND);
    }
    // SAFETY: the caller's variable.
    unsafe { *out = handle::open(Level(level)) };
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn SaferCloseLevel(level: usize) -> i32 {
    if handle::close::<Level>(level) { 1 } else { fail(ERROR_INVALID_HANDLE) }
}

/// # Safety
/// `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SaferComputeTokenFromLevel(level: usize, token: usize, out: *mut usize, _flags: u32, _reserved: usize) -> i32 {
    let Some(Level(level)) = handle::get::<Level>(level) else { return fail(ERROR_INVALID_HANDLE) };
    if out.is_null() {
        return fail(ERROR_NOACCESS);
    }
    if *level != FULLY_TRUSTED {
        return fail(ERROR_NOT_SUPPORTED);
    }
    let token = if token == 0 { PROCESS_TOKEN } else { token };
    let copy = with(token, |t| (t.held.load(Ordering::Acquire), t.enabled.load(Ordering::Acquire))).and_then(|(held, enabled)| create(Kind::Primary, 0, held, enabled, false));
    match copy {
        Ok(handle) => {
            // SAFETY: the caller's variable.
            unsafe { *out = handle };
            1
        }
        Err(error) => fail(error),
    }
}
