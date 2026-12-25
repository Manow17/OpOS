//! What the head of an answer says, or of the request
//! (WINHTTP_QUERY_FLAG_REQUEST_HEADERS), as text, a number or a time.

use crate::object::*;
use crate::sys::{Room, answer};
use alloc::string::String;
use alloc::sync::Arc;
use opos_shelltext::wide;
use opos_webclient::date::Date;
use opos_webclient::errors::*;
use opos_webclient::fields::{self as F, Fields};

/// WINHTTP_QUERY_FLAG_*.
const OF_REQUEST: u32 = 0x8000_0000;
const SYSTEMTIME: u32 = 0x4000_0000;
const NUMBER: u32 = 0x2000_0000;
const NUMBER64: u32 = 0x0800_0000;

/// A date as a SYSTEMTIME.
pub fn system_time(d: &Date) -> [u8; 16] {
    let mut out = [0; 16];
    for (at, v) in out.chunks_exact_mut(2).zip([d.year, d.month, d.weekday, d.day, d.hour, d.minute, d.second, 0]) {
        at.copy_from_slice(&v.to_le_bytes());
    }
    out
}

/// The answer to `query`: the `index`th field of a kind, or a part of the
/// first line.
fn find(first: &str, fields: &Fields, query: u32, name: &str, index: usize) -> Result<String, u32> {
    let field = |name: &str| fields.nth(name, index).map(String::from).ok_or(HEADER_NOT_FOUND);
    let (start, rest) = first.split_once(' ').unwrap_or((first, ""));
    let of_answer = start.starts_with("HTTP/");
    match query {
        F::CUSTOM => field(name),
        F::RAW => Ok(fields.lines(first, "\0")),
        F::RAW_LINES => Ok(fields.lines(first, "\r\n")),
        F::VERSION if of_answer => Ok(start.into()),
        F::VERSION => Ok(rest.rsplit(' ').next().unwrap_or("").into()),
        F::STATUS_CODE if of_answer => Ok(rest.split(' ').next().unwrap_or("").into()),
        F::STATUS_TEXT if of_answer => Ok(rest.split_once(' ').map_or("", |(_, text)| text).into()),
        F::REQUEST_METHOD if !of_answer => Ok(start.into()),
        F::STATUS_CODE | F::STATUS_TEXT | F::REQUEST_METHOD => Err(HEADER_NOT_FOUND),
        _ => field(F::known(query).ok_or(INVALID_QUERY_REQUEST)?),
    }
}

/// The answer's head, once there is one.
pub fn answers(request: &Request) -> Result<Arc<Head>, u32> {
    if *request.stage.lock() != Stage::Answered {
        return Err(INCORRECT_HANDLE_STATE);
    }
    request.head.lock().clone().ok_or(INCORRECT_HANDLE_STATE)
}

/// # Safety
/// `name` is null or a string, `buffer` as large as `size` says, `index`
/// null or an u32.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinHttpQueryHeaders(handle: usize, level: u32, name: *const u16, buffer: *mut u8, size: *mut u32, index: *mut u32) -> i32 {
    answer((|| {
        let object = request(handle)?;
        let request = object.as_request()?;
        let room = Room { to: buffer, size };
        // SAFETY: the caller's word.
        let (name, from) = unsafe { (String::from_utf16_lossy(wide(name)), if index.is_null() { 0 } else { index.read() }) };
        let query = level & 0xFFFF;
        let text = if level & OF_REQUEST != 0 {
            let ask = request.ask.lock();
            find(&alloc::format!("{} {} {}", ask.verb, ask.target, ask.version), &ask.fields, query, &name, from as usize)?
        } else {
            let head = answers(request)?;
            find(&head.first, &head.fields, query, &name, from as usize)?
        };
        // SAFETY: the caller's word, for each of them.
        unsafe {
            if level & NUMBER != 0 {
                room.fill(&text.trim().parse::<u32>().map_err(|_| INVALID_QUERY_REQUEST)?.to_le_bytes(), false)?;
            } else if level & NUMBER64 != 0 {
                room.fill(&text.trim().parse::<u64>().map_err(|_| INVALID_QUERY_REQUEST)?.to_le_bytes(), false)?;
            } else if level & SYSTEMTIME != 0 {
                room.fill(&system_time(&Date::parse(&text).ok_or(INVALID_QUERY_REQUEST)?), false)?;
            } else if query == F::RAW {
                // Its last NUL is the string's.
                room.text(&text[..text.len() - 1])?;
            } else {
                room.text(&text)?;
            }
            if !index.is_null() {
                index.write(from + 1);
            }
        }
        Ok(())
    })())
}

/// The ways to log in that the server offers.
///
/// # Safety
/// The pointers are null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinHttpQueryAuthSchemes(handle: usize, schemes: *mut u32, first: *mut u32, target: *mut u32) -> i32 {
    const SCHEMES: [(&str, u32); 4] = [("basic", 1), ("ntlm", 2), ("digest", 8), ("negotiate", 16)];
    answer((|| {
        let object = request(handle)?;
        if schemes.is_null() || first.is_null() || target.is_null() {
            return Err(INVALID_PARAMETER);
        }
        let head = answers(object.as_request()?)?;
        let (field, whose) = if head.status == 407 { ("Proxy-Authenticate", 1) } else { ("WWW-Authenticate", 0) };
        let mut offered = head.fields.iter().filter(|(n, _)| n.eq_ignore_ascii_case(field)).filter_map(|(_, v)| {
            let scheme = v.split(' ').next().unwrap_or("");
            SCHEMES.iter().find(|s| s.0.eq_ignore_ascii_case(scheme)).map(|s| s.1)
        });
        let one = offered.next().ok_or(INCORRECT_HANDLE_STATE)?;
        // SAFETY: the caller's word.
        unsafe {
            schemes.write(offered.fold(one, |all, s| all | s));
            first.write(one);
            target.write(whose);
        }
        Ok(())
    })())
}
