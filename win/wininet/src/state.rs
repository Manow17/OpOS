//! Dates, the cache there is not, whether there is a network.

use crate::crack::split;
use crate::headers::system_time;
use crate::session::host_name;
use crate::sys::{FILE_NOT_FOUND, answer, connected, fail};
use crate::text::{self, give_text, show, units, wire};
use opos_shelltext::both;
use opos_webclient::date::Date;
use opos_webclient::errors::*;
use opos_webclient::wire::{By, Cancel, Wire, resolve};

/// INTERNET_CONNECTION_*.
const LAN: u32 = 2;
const OFFLINE: u32 = 0x20;
/// ERROR_INTERNET_DISCONNECTED.
const DISCONNECTED: u32 = 12163;
/// How long InternetCheckConnection tries.
const CHECK_MS: u32 = 10_000;

/// # Safety
/// `time` is null or a SYSTEMTIME, `out` null or `size` bytes long.
unsafe fn time_text<C: text::Kind>(time: *const [u16; 8], format: u32, out: *mut C, size: u32) -> i32 {
    const RFC1123: u32 = 0;
    answer((|| {
        if time.is_null() || out.is_null() || format != RFC1123 {
            return Err(INVALID_PARAMETER);
        }
        // SAFETY: the caller's word, here and below.
        let [year, month, weekday, day, hour, minute, second, _] = unsafe { time.read() };
        let text = Date { year, month, day, weekday, hour, minute, second }.text().ok_or(INVALID_PARAMETER)?;
        // SAFETY: the same.
        unsafe { give_text(&show::<C>(&text), out.cast(), &mut { size }) }
    })())
}

/// # Safety
/// `text` is null or a string, `time` null or a place for a SYSTEMTIME.
unsafe fn text_time<C: text::Kind>(text: *const C, time: *mut [u8; 16], _reserved: u32) -> i32 {
    answer((|| {
        if text.is_null() || time.is_null() {
            return Err(INVALID_PARAMETER);
        }
        // SAFETY: the caller's word.
        let date = Date::parse(&unsafe { wire(text, u32::MAX) }).ok_or(INVALID_PARAMETER)?;
        // SAFETY: the same.
        unsafe { time.write(system_time(&date)) };
        Ok(())
    })())
}

/// Nothing is cached: ERROR_FILE_NOT_FOUND, as for any address that is not.
///
/// # Safety
/// `address` is only compared with null.
unsafe fn cache_entry<C: text::Kind>(address: *const C, _entry: usize, _size: usize) -> i32 {
    fail(if address.is_null() { INVALID_PARAMETER } else { FILE_NOT_FOUND })
}

/// # Safety
/// As [`cache_entry`].
unsafe fn cache_entry_ex<C: text::Kind>(address: *const C, entry: usize, size: usize, _to: usize, _to_size: usize, _reserved: usize, _flags: u32) -> i32 {
    // SAFETY: the caller's word.
    unsafe { cache_entry(address, entry, size) }
}

/// # Safety
/// `flags` is null or writable, `name` null or `len` characters long.
unsafe fn connected_state<C: text::Kind>(flags: *mut u32, name: *mut C, len: u32, _reserved: u32) -> i32 {
    let there = connected();
    // SAFETY: the caller's word.
    unsafe {
        if !flags.is_null() {
            flags.write(if there { LAN } else { OFFLINE });
        }
        if !name.is_null() && len > 0 {
            let text = opos_shelltext::utf16(if there { "LAN Connection" } else { "" });
            opos_shelltext::fill(&text, core::slice::from_raw_parts_mut(name, len as usize));
        }
    }
    if there { 1 } else { fail(DISCONNECTED) }
}

/// Whether a server takes connections, or without an address whether there
/// is a network. Nothing is sent, so that it says as much of an HTTPS
/// server.
///
/// # Safety
/// `address` is null or a string.
unsafe fn check_connection<C: text::Kind>(address: *const C, _flags: u32, _reserved: u32) -> i32 {
    answer((|| {
        if address.is_null() {
            return if connected() { Ok(()) } else { Err(DISCONNECTED) };
        }
        // SAFETY: the caller's word.
        let text = C::widen(unsafe { units(address, u32::MAX) });
        let parts = split(&text)?;
        let host = host_name(parts.host.unwrap_or_default())?;
        let (cancel, mut last) = (Cancel::new()?, CANNOT_CONNECT);
        for found in resolve(&host, parts.port)? {
            match Wire::connect(&found, By::after(CHECK_MS), &cancel) {
                Ok(_) => return Ok(()),
                Err(e) => last = e,
            }
        }
        Err(last)
    })())
}

/// What an FTP or Gopher server said last: there are none.
///
/// # Safety
/// `error` and `size` are null or writable, `buffer` null or `*size`
/// characters long.
unsafe fn last_response<C: text::Kind>(error: *mut u32, buffer: *mut C, size: *mut u32) -> i32 {
    if error.is_null() || size.is_null() {
        return fail(INVALID_PARAMETER);
    }
    // SAFETY: the caller's word.
    unsafe {
        error.write(0);
        if !buffer.is_null() && size.read() > 0 {
            buffer.write(C::default());
        }
        size.write(0);
    }
    1
}

both! {
    InternetTimeFromSystemTimeA InternetTimeFromSystemTimeW = time_text(time: *const [u16; 8], format: u32, out: *mut C, size: u32) -> i32;
    InternetTimeToSystemTimeA InternetTimeToSystemTimeW = text_time(text: *const C, time: *mut [u8; 16], reserved: u32) -> i32;
    GetUrlCacheEntryInfoA GetUrlCacheEntryInfoW = cache_entry(address: *const C, entry: usize, size: usize) -> i32;
    GetUrlCacheEntryInfoExA GetUrlCacheEntryInfoExW = cache_entry_ex(
        address: *const C, entry: usize, size: usize, to: usize,
        to_size: usize, reserved: usize, flags: u32
    ) -> i32;
    InternetGetConnectedStateExA InternetGetConnectedStateExW = connected_state(flags: *mut u32, name: *mut C, len: u32, reserved: u32) -> i32;
    InternetCheckConnectionA InternetCheckConnectionW = check_connection(address: *const C, flags: u32, reserved: u32) -> i32;
    InternetGetLastResponseInfoA InternetGetLastResponseInfoW = last_response(error: *mut u32, buffer: *mut C, size: *mut u32) -> i32;
}

/// # Safety
/// `flags` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetGetConnectedState(flags: *mut u32, reserved: u32) -> i32 {
    // SAFETY: the caller's word.
    unsafe { connected_state::<u8>(flags, core::ptr::null_mut(), 0, reserved) }
}

/// The same as InternetGetConnectedStateExA.
///
/// # Safety
/// `flags` is null or writable, `name` null or `len` bytes long.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetGetConnectedStateEx(flags: *mut u32, name: *mut u8, len: u32, reserved: u32) -> i32 {
    // SAFETY: the caller's word.
    unsafe { connected_state::<u8>(flags, name, len, reserved) }
}

/// Never asks the user to dial.
#[unsafe(no_mangle)]
pub extern "system" fn InternetAttemptConnect(reserved: u32) -> u32 {
    match reserved {
        0 if connected() => 0,
        0 => DISCONNECTED,
        _ => INVALID_PARAMETER,
    }
}
