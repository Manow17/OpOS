//! What is sent, and changes to a request's fields (measured with
//! `wisync.c`).
//!
//! The program's own fields come first, as it gave them. Behind them comes
//! what is missing: User-Agent, Host, Content-Length, `Connection:
//! Keep-Alive` if the program's flags ask for it, `Cache-Control: no-cache`
//! if they do or if the request is no GET or HEAD, `Connection: Keep-Alive`
//! if the request was sent before, and the cookies. They stay in the
//! request, so that a second one starts with them.

use crate::object::*;
use crate::sys::now;
use crate::text::raw;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::sync::atomic::Ordering;
use opos_webclient::ask::Ask;
use opos_webclient::cookies::Jar;
use opos_webclient::errors::*;
use opos_webclient::fields::{ADD, ADD_IF_NEW, COALESCE_WITH_COMMA, COALESCE_WITH_SEMICOLON, Fields, REPLACE};
use opos_webclient::lock::Lock;

/// INTERNET_FLAG_*.
pub const RELOAD: u32 = 0x8000_0000;
pub const FROM_CACHE: u32 = 0x0100_0000;
pub const SECURE: u32 = 0x0080_0000;
pub const KEEP_CONNECTION: u32 = 0x0040_0000;
pub const NO_AUTO_REDIRECT: u32 = 0x0020_0000;
pub const NO_COOKIES: u32 = 0x0008_0000;
pub const NO_AUTH: u32 = 0x0004_0000;
pub const PRAGMA_NOCACHE: u32 = 0x0000_0100;

/// The cookies, which all sessions of a program share.
pub static JAR: Lock<Jar> = Lock::new(Jar::new());

/// A header's line as name and value; an error if it is none, or if it would
/// end the line.
fn line(text: &str) -> Result<(String, String), u32> {
    let (name, value) = text.split_once(':').ok_or(INVALID_PARAMETER)?;
    let (name, value) = (name.trim_end_matches([' ', '\t']), value.trim_matches([' ', '\t']));
    let bad = |c: char| c != '\t' && c < ' ' || c == '\x7F';
    if name.is_empty() || !name.bytes().all(|b| b.is_ascii_graphic()) || value.contains(bad) {
        return Err(INVALID_PARAMETER);
    }
    Ok((name.to_string(), value.to_string()))
}

/// HttpAddRequestHeaders: the lines one after another, up to the first that
/// cannot be taken. A replaced field moves to the end.
pub fn change(fields: &mut Fields, text: &str, how: u32) -> Result<(), u32> {
    let mut all: Vec<(String, String)> = fields.iter().map(|(n, v)| (n.into(), v.into())).collect();
    let mut lines = text.split(['\r', '\n']).filter(|l| !l.is_empty()).peekable();
    let mut done = if lines.peek().is_some() { Ok(()) } else { Err(INVALID_PARAMETER) };
    while let Some(text) = lines.next().filter(|_| done.is_ok()) {
        done = line(text).and_then(|field| change_one(&mut all, field, how));
    }
    *fields = Fields::new();
    for (name, value) in &all {
        fields.push(name, value);
    }
    done
}

fn change_one(all: &mut Vec<(String, String)>, field: (String, String), how: u32) -> Result<(), u32> {
    let at = all.iter().position(|(n, _)| n.eq_ignore_ascii_case(&field.0));
    if how & REPLACE != 0 {
        if let Some(at) = at {
            all.remove(at);
        } else if field.1.is_empty() {
            return Err(HEADER_NOT_FOUND);
        }
        if !field.1.is_empty() {
            all.push(field);
        }
        return Ok(());
    }
    if field.1.is_empty() {
        return Err(INVALID_PARAMETER);
    }
    match at {
        Some(_) if how & ADD_IF_NEW != 0 => return Err(HEADER_ALREADY_EXISTS),
        Some(at) if how & (COALESCE_WITH_COMMA | COALESCE_WITH_SEMICOLON) != 0 => {
            all[at].1 += if how & COALESCE_WITH_COMMA != 0 { ", " } else { "; " };
            all[at].1 += &field.1;
        }
        _ => all.push(field),
    }
    Ok(())
}

/// The fields HttpSendRequest brings along: they replace those of the same
/// name. A bad line is ERROR_HTTP_HEADER_NOT_FOUND here (measured).
pub fn bring(fields: &mut Fields, text: &str) -> Result<(), u32> {
    if text.is_empty() { Ok(()) } else { change(fields, text, ADD | REPLACE).map_err(|_| HEADER_NOT_FOUND) }
}

/// Puts in what is missing.
fn complete(object: &Object, request: &Request, ask: &mut Ask) -> Result<(), u32> {
    let session = object.session()?;
    let has = |ask: &Ask, name: &str| ask.fields.get(name).is_some();
    let flag = |f: u32| request.flags & f != 0;
    let plain = matches!(ask.verb.as_str(), "GET" | "HEAD");
    let agent = session.agent.lock().clone();
    if !has(ask, "User-Agent") && !agent.is_empty() {
        ask.fields.push("User-Agent", &agent);
    }
    if !has(ask, "Host") {
        ask.fields.push("Host", &ask.host());
    }
    if !has(ask, "Content-Length") && !has(ask, "Transfer-Encoding") && (ask.length > 0 || !plain) {
        ask.fields.push("Content-Length", &format!("{}", ask.length));
        request.counted.store(true, Ordering::Relaxed);
    }
    if ask.fields.get("Connection").is_some_and(|v| v.eq_ignore_ascii_case("close")) {
        ask.fields.remove("Connection");
        ask.fields.push("Connection", "Close");
    } else if flag(KEEP_CONNECTION) && !has(ask, "Connection") {
        ask.fields.push("Connection", "Keep-Alive");
    }
    if !has(ask, "Cache-Control") && (flag(RELOAD | PRAGMA_NOCACHE) || !plain) {
        ask.fields.push("Cache-Control", "no-cache");
    }
    if request.again.swap(true, Ordering::Relaxed) && !has(ask, "Connection") {
        ask.fields.push("Connection", "Keep-Alive");
    }
    if !flag(NO_COOKIES) {
        // The program's own do not count then.
        ask.fields.remove("Cookie");
        if let Some(cookies) = JAR.lock().get(&ask.to.host, &ask.target, ask.secure, now()) {
            ask.fields.push("Cookie", &cookies);
        }
    }
    Ok(())
}

/// The request's head, and what there is of its body.
pub fn message(object: &Object, request: &Request, ask: &mut Ask) -> Result<Vec<u8>, u32> {
    complete(object, request, ask)?;
    let mut out = raw(&ask.fields.lines(&format!("{} {} {}", ask.verb, ask.target, ask.version), "\r\n"));
    out.extend_from_slice(&ask.body);
    Ok(out)
}
