//! What the head of an answer says, or of the request
//! (HTTP_QUERY_FLAG_REQUEST_HEADERS), as text, a number or a time. Fields
//! are shown in the order the server sent them (measured).

use crate::object::*;
use crate::sys::answer;
use crate::text::{self, give, give_text, show, wire};
use alloc::format;
use alloc::string::{String, ToString};
use opos_shelltext::both;
use opos_webclient::date::Date;
use opos_webclient::errors::*;
use opos_webclient::fields::{self as F, Fields};

/// HTTP_QUERY_FLAG_*.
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
fn find(first: &str, fields: &Fields, of_answer: bool, query: u32, name: &str, index: usize) -> Result<String, u32> {
    let mut words = first.splitn(3, ' ').map(String::from);
    let mut word = |n: usize| Ok(words.nth(n).unwrap_or_default());
    match query {
        F::CUSTOM => fields.nth(name, index).map(String::from).ok_or(HEADER_NOT_FOUND),
        // Its last NUL is the string's.
        F::RAW => Ok(fields.lines(first, "\0").strip_suffix('\0').unwrap_or_default().to_string()),
        F::RAW_LINES => Ok(fields.lines(first, "\r\n")),
        F::VERSION => word(if of_answer { 0 } else { 2 }),
        // Before there is an answer it is 0 (measured).
        F::STATUS_CODE if first.is_empty() => Ok("0".to_string()),
        F::STATUS_CODE if of_answer => word(1),
        F::STATUS_TEXT if of_answer => word(2),
        F::STATUS_CODE | F::STATUS_TEXT => Err(HEADER_NOT_FOUND),
        _ => fields.nth(F::known(query).ok_or(INVALID_PARAMETER)?, index).map(String::from).ok_or(HEADER_NOT_FOUND),
    }
}

/// # Safety
/// `buffer` is as large as `size` says, and holds a string for
/// HTTP_QUERY_CUSTOM; `index` is null or a DWORD.
unsafe fn query_info<C: text::Kind>(handle: usize, level: u32, buffer: *mut u8, size: *mut u32, index: *mut u32) -> i32 {
    answer((|| {
        let object = request(handle)?;
        let request = object.as_request()?;
        let query = level & 0xFFFF;
        if size.is_null() || query == F::CUSTOM && buffer.is_null() {
            return Err(INVALID_PARAMETER);
        }
        // SAFETY: the caller's word.
        let name = if query == F::CUSTOM { unsafe { wire(buffer.cast::<C>(), u32::MAX) } } else { String::new() };
        // SAFETY: the same.
        let from = if index.is_null() { 0 } else { unsafe { index.read() } };
        let text = if query == F::REQUEST_METHOD {
            request.ask.lock().verb.clone()
        } else if level & OF_REQUEST != 0 {
            let ask = request.ask.lock();
            find(&format!("{} {} {}", ask.verb, ask.target, ask.version), &ask.fields, false, query, &name, from as usize)?
        } else {
            if *request.stage.lock() == Stage::Failed {
                return Err(INCORRECT_HANDLE_STATE);
            }
            let head = request.head.lock().clone();
            match head {
                Some(head) => find(&head.first, &head.fields, true, query, &name, from as usize)?,
                None => find("", &Fields::new(), true, query, &name, from as usize)?,
            }
        };
        // SAFETY: the caller's word, for each of them.
        unsafe {
            if level & NUMBER != 0 {
                give(&text.trim().parse::<u32>().map_err(|_| INVALID_QUERY_REQUEST)?.to_le_bytes(), buffer, size)?;
            } else if level & NUMBER64 != 0 {
                give(&text.trim().parse::<u64>().map_err(|_| INVALID_QUERY_REQUEST)?.to_le_bytes(), buffer, size)?;
            } else if level & SYSTEMTIME != 0 {
                give(&system_time(&Date::parse(&text).ok_or(INVALID_QUERY_REQUEST)?), buffer, size)?;
            } else {
                give_text(&show::<C>(&text), buffer, size)?;
            }
            if !index.is_null() {
                index.write(from + 1);
            }
        }
        Ok(())
    })())
}

both! {
    HttpQueryInfoA HttpQueryInfoW = query_info(handle: usize, level: u32, buffer: *mut u8, size: *mut u32, index: *mut u32) -> i32;
}
