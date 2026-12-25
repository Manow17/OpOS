//! Making a request and taking its steps, in the only order that makes
//! sense: send, write the rest, receive, read. Another order is
//! ERROR_WINHTTP_INCORRECT_HANDLE_STATE.

use crate::object::*;
use crate::queue;
use crate::session::hand_out;
use crate::steps::{Buffer, Done, Run, Step, set_context};
use crate::sys::answer;
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use opos_shelltext::wide;
use opos_webclient::ask::Ask;
use opos_webclient::errors::*;
use opos_webclient::fields::{ADD, Fields, one_line};
use opos_webclient::lock::Lock;
use opos_webclient::queue::Queue;
use opos_webclient::talk::Server;
use opos_webclient::url::{Style, escape};
use opos_webclient::wire::Cancel;

/// WINHTTP_FLAG_*.
const SECURE: u32 = 0x80_0000;
const ESCAPE_PERCENT: u32 = 4;
const ESCAPE_DISABLE: u32 = 0x40;
const ESCAPE_DISABLE_QUERY: u32 = 0x80;
const REFRESH: u32 = 0x100;

/// A word of the request's first line, or nothing if it is not one.
///
/// # Safety
/// `p` is null or a string.
unsafe fn word(p: *const u16, otherwise: &str) -> Result<String, u32> {
    // SAFETY: the caller's word.
    match unsafe { wide(p) } {
        [] => Ok(otherwise.into()),
        text => String::from_utf16(text).ok().filter(|t| t.bytes().all(|b| b.is_ascii_graphic())).ok_or(INVALID_PARAMETER),
    }
}

/// The path and the query, as they are sent.
fn target(object: &[u16], flags: u32) -> String {
    let percent = u16::from(b'%');
    let mut text: Vec<u16> = if object.first() == Some(&u16::from(b'/')) { Vec::new() } else { [u16::from(b'/')].into() };
    for &c in object {
        text.push(c);
        if c == percent && flags & ESCAPE_PERCENT != 0 {
            text.extend([b'2', b'5'].map(u16::from));
        }
    }
    let query = text.iter().position(|&c| c == u16::from(b'?')).unwrap_or(text.len());
    let style = |least: u32| if flags & least != 0 { Style::Least } else { Style::Target };
    escape(&text[..query], style(ESCAPE_DISABLE)) + &escape(&text[query..], style(ESCAPE_DISABLE | ESCAPE_DISABLE_QUERY))
}

/// Only the flag makes a request one for HTTPS: port 443 without it is asked
/// in plain text, as Windows does (measured with a listener there).
///
/// # Safety
/// The strings are null or NUL-terminated; `types` is null or a list of
/// strings that ends with a null.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinHttpOpenRequest(connection: usize, verb: *const u16, object: *const u16, version: *const u16, referer: *const u16, types: *const *const u16, flags: u32) -> usize {
    hand_out((|| {
        let connection = get(connection)?;
        let Kind::Connection(server) = &connection.kind else { return Err(INCORRECT_HANDLE_TYPE) };
        let secure = flags & SECURE != 0;
        let port = match server.port {
            0 if secure => 443,
            0 => 80,
            port => port,
        };
        let mut fields = Fields::new();
        // SAFETY: the caller's word, for all of these.
        let (verb, version, object, referer) = unsafe { (word(verb, "GET")?, word(version, "HTTP/1.1")?, wide(object), wide(referer)) };
        let referer = one_line(&String::from_utf16_lossy(referer));
        if !referer.is_empty() {
            fields.push("Referer", &referer);
        }
        let mut accept = String::new();
        for i in 0.. {
            // SAFETY: the list goes on until its null.
            let kind = if types.is_null() { types.cast() } else { unsafe { types.add(i).read() } };
            if kind.is_null() {
                break;
            }
            if i > 0 {
                accept.push_str(", ");
            }
            // SAFETY: a string of the list.
            accept.push_str(&one_line(&String::from_utf16_lossy(unsafe { wide(kind) })));
        }
        if !accept.is_empty() {
            fields.push("Accept", &accept);
        }
        let ask = Ask { secure, to: Server { host: server.host.clone(), port }, verb: verb.to_ascii_uppercase(), version, target: target(object, flags), fields, body: Vec::new(), length: 0, login: None };
        let request = Request { ask: Lock::new(ask), refresh: flags & REFRESH != 0, stage: Lock::new(Stage::New), head: Lock::new(None), run: Lock::new(Run::new()), cancel: Cancel::new()?, queue: Queue::new() };
        let settings = connection.settings.lock().clone();
        Object::make(Some(connection), Kind::Request(Box::new(request)), settings)
    })())
}

/// Header lines and their length, -1 for all of a string.
///
/// # Safety
/// `text` is null or as long as `len` says.
unsafe fn lines(text: *const u16, len: u32) -> String {
    let text = match len {
        _ if text.is_null() => &[],
        // SAFETY: the caller's word.
        u32::MAX => unsafe { wide(text) },
        // SAFETY: the same.
        n => unsafe { core::slice::from_raw_parts(text, n as usize) },
    };
    String::from_utf16_lossy(text)
}

/// # Safety
/// `text` is null or as long as `len` says.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinHttpAddRequestHeaders(handle: usize, text: *const u16, len: u32, how: u32) -> i32 {
    answer((|| {
        let object = request(handle)?;
        if text.is_null() {
            return Err(INVALID_PARAMETER);
        }
        // SAFETY: the caller's word.
        object.as_request()?.ask.lock().fields.change(&unsafe { lines(text, len) }, how)
    })())
}

/// Moves a request from one stage to Busy; an error if it is elsewhere.
fn begin(request: &Request, from: impl Fn(Stage) -> bool) -> Result<(), u32> {
    let mut stage = request.stage.lock();
    if !from(*stage) {
        return Err(INCORRECT_HANDLE_STATE);
    }
    *stage = Stage::Busy;
    Ok(())
}

/// # Safety
/// The strings and buffers are null or as long as their lengths say.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinHttpSendRequest(handle: usize, headers: *const u16, headers_len: u32, optional: *const u8, optional_len: u32, total: u32, context: usize) -> i32 {
    answer((|| {
        let object = request(handle)?;
        let request = object.as_request()?;
        // SAFETY: the caller's word.
        let more = unsafe { lines(headers, headers_len) };
        let more = Fields::parse(&more).map(|_| more)?;
        begin(request, |s| s == Stage::New || s == Stage::Answered)?;
        {
            let agent = object.session().map(|s| one_line(&String::from_utf16_lossy(&s.agent.lock()))).unwrap_or_default();
            let keep_alive = object.settings.lock().disabled & NO_KEEP_ALIVE == 0;
            let mut ask = request.ask.lock();
            // Cannot fail: it was parsed before, and adding is always possible.
            let _ = ask.fields.change(&more, ADD);
            if ask.fields.get("User-Agent").is_none() && !agent.is_empty() {
                ask.fields.push("User-Agent", &agent);
            }
            if request.refresh && ask.fields.get("Cache-Control").is_none() {
                ask.fields.push("Cache-Control", "no-cache");
            }
            if ask.fields.get("Connection").is_none() {
                ask.fields.push("Connection", if keep_alive { "Keep-Alive" } else { "Close" });
            }
            // SAFETY: the caller's word.
            ask.body = if optional.is_null() { Vec::new() } else { unsafe { core::slice::from_raw_parts(optional, optional_len as usize) }.to_vec() };
            ask.length = u64::from(total).max(ask.body.len() as u64);
        }
        set_context(&object, context);
        queue::take(&object, Step::Send).map(|_| ())
    })())
}

/// # Safety
/// `data` is `len` long, and stays so until the callback has been told in an
/// asynchronous session; `written` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinHttpWriteData(handle: usize, data: *const u8, len: u32, written: *mut u32) -> i32 {
    answer((|| {
        let object = request(handle)?;
        {
            let mut stage = object.as_request()?.stage.lock();
            let Stage::Sent { left } = &mut *stage else { return Err(INCORRECT_HANDLE_STATE) };
            if data.is_null() && len > 0 || u64::from(len) > *left {
                return Err(INVALID_PARAMETER);
            }
            if *left != u64::MAX {
                *left -= u64::from(len);
            }
        }
        if let Done::Written(n) = queue::take(&object, Step::Write(Buffer(data as usize, len as usize)))?
            && !written.is_null()
        {
            // SAFETY: the caller's word.
            unsafe { written.write(n) };
        }
        Ok(())
    })())
}

#[unsafe(no_mangle)]
pub extern "system" fn WinHttpReceiveResponse(handle: usize, _reserved: usize) -> i32 {
    answer((|| {
        let object = request(handle)?;
        begin(object.as_request()?, |s| matches!(s, Stage::Sent { .. }))?;
        queue::take(&object, Step::Receive).map(|_| ())
    })())
}

/// A request whose answer can be read.
fn answered(handle: usize) -> Result<alloc::sync::Arc<Object>, u32> {
    let object = request(handle)?;
    if *object.as_request()?.stage.lock() != Stage::Answered {
        return Err(INCORRECT_HANDLE_STATE);
    }
    Ok(object)
}

/// # Safety
/// `available` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinHttpQueryDataAvailable(handle: usize, available: *mut u32) -> i32 {
    answer((|| {
        if let Done::Available(n) = queue::take(&answered(handle)?, Step::Available)?
            && !available.is_null()
        {
            // SAFETY: the caller's word.
            unsafe { available.write(n) };
        }
        Ok(())
    })())
}

/// Reads until the buffer is full or the body at its end.
///
/// # Safety
/// `buffer` has room for `len` bytes, and stays until the callback has been
/// told in an asynchronous session; `got` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinHttpReadData(handle: usize, buffer: *mut u8, len: u32, got: *mut u32) -> i32 {
    answer((|| {
        let object = answered(handle)?;
        if buffer.is_null() && len > 0 {
            return Err(INVALID_PARAMETER);
        }
        if let Done::Read(_, n) = queue::take(&object, Step::Read(Buffer(buffer as usize, len as usize)))?
            && !got.is_null()
        {
            // SAFETY: the caller's word.
            unsafe { got.write(n as u32) };
        }
        Ok(())
    })())
}
