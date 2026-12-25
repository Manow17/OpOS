//! Whether an API set is there, asked by a counted name.
//!
//! Measured on Windows 11 (k32apiset.c): what is missing is no error, but the
//! `Ex` function refuses a name that no API set can have. Both take a name
//! for an API set's that is not complete; here it has to be, as for
//! IsApiSetImplemented.

use crate::ldr::UnicodeString;
use crate::strings::units;
use alloc::string::String;
use opos_rtl::apiset::implemented;

const STATUS_SUCCESS: i32 = 0;
const STATUS_INVALID_PARAMETER: i32 = 0xC000_000Du32 as i32;

/// The name, if it is an API set's.
///
/// # Safety
/// `name` is a string.
unsafe fn contract(name: *const UnicodeString) -> Option<String> {
    // SAFETY: the caller's contract.
    let name = String::from_utf16(unsafe { units(name) }).ok()?;
    let prefix = name.get(..4)?;
    (prefix.eq_ignore_ascii_case("api-") || prefix.eq_ignore_ascii_case("ext-")).then_some(name)
}

/// # Safety
/// `name` is a string; `present` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ApiSetQueryApiSetPresence(name: *const UnicodeString, present: *mut u8) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { present.write(contract(name).is_some_and(|name| implemented(&name)).into()) };
    STATUS_SUCCESS
}

/// Also tells whether the name is known at all, which is the same here.
///
/// # Safety
/// `name` is a string; the others are writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ApiSetQueryApiSetPresenceEx(name: *const UnicodeString, known: *mut u8, present: *mut u8) -> i32 {
    // SAFETY: the caller's contract.
    unsafe {
        let name = contract(name);
        let there = u8::from(name.as_deref().is_some_and(implemented));
        known.write(there);
        present.write(there);
        if name.is_some() { STATUS_SUCCESS } else { STATUS_INVALID_PARAMETER }
    }
}
