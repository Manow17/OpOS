//! Addresses made whole: InternetCanonicalizeUrl and InternetCombineUrl
//! (RFC 3986 section 5, as far as `wiurl.c` saw Windows follow it). They
//! work on the bytes of the address.

use crate::sys::answer;
use crate::text::{self, show, wire};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use opos_shelltext::both;
use opos_webclient::errors::*;

/// ICU_*.
const NO_ENCODE: u32 = 0x2000_0000;
const DECODE: u32 = 0x1000_0000;
const NO_META: u32 = 0x0800_0000;
const ENCODE_SPACES_ONLY: u32 = 0x0400_0000;
const ENCODE_PERCENT: u32 = 0x1000;

/// A path without `.` and `..`. Those that lead above the root vanish, or
/// stay if `above`.
pub fn undotted(path: &str, above: bool) -> String {
    let root = usize::from(path.starts_with('/'));
    let mut out: Vec<&str> = Vec::new();
    let mut parts = path.split('/').peekable();
    while let Some(part) = parts.next() {
        let last = parts.peek().is_none();
        match part {
            "." => {}
            ".." if out.len() > root && out.last() != Some(&"..") => {
                out.pop();
            }
            ".." if above => {
                out.push(part);
                continue;
            }
            ".." => {}
            _ => {
                out.push(part);
                continue;
            }
        }
        if last {
            out.push("");
        }
    }
    out.join("/")
}

fn escape(text: &str, flags: u32) -> String {
    let mut out = String::new();
    for c in text.chars() {
        let escaped = match c {
            ' ' => true,
            '%' => flags & ENCODE_PERCENT != 0,
            _ => flags & ENCODE_SPACES_ONLY == 0 && (!c.is_ascii() || "<>\"{}|\\^[]`".contains(c)),
        };
        if escaped && flags & NO_ENCODE == 0 {
            out += &format!("%{:02X}", c as u8);
        } else {
            out.push(c);
        }
    }
    out
}

fn unescape(text: &str) -> String {
    let wide: Vec<u16> = text.encode_utf16().collect();
    String::from_utf16_lossy(&opos_webclient::url::unescape(&wide))
}

/// A path in its final form.
fn finish(path: &str, flags: u32) -> String {
    let path = if flags & NO_META == 0 { undotted(path, true) } else { path.to_string() };
    escape(&path, flags)
}

/// The scheme of an address, and what is behind its colon.
fn scheme(text: &str) -> Option<(&str, &str)> {
    let (name, rest) = text.split_once(':')?;
    (!name.is_empty() && !name.contains(['/', '\\', '?', '#'])).then_some((name, rest))
}

/// Without spaces around it and line ends in it.
fn clean(text: &str) -> String {
    text.trim_matches(' ').chars().filter(|c| !"\t\r\n".contains(*c)).collect()
}

/// `C:/a`, which is no scheme.
fn is_drive(text: &str) -> bool {
    let b = text.as_bytes();
    b.len() > 1 && b[0].is_ascii_alphabetic() && b[1] == b':'
}

fn canonical(text: &str, flags: u32) -> String {
    let text = clean(text);
    let file = |path: &str| {
        let path = path.replace('/', "\\");
        let kept: Vec<String> = path.split('\\').map(|p| escape(p, flags)).collect();
        format!("file://{}", kept.join("\\"))
    };
    if is_drive(&text) {
        return file(&text);
    }
    let split = |rest: &str| {
        let (path, more) = rest.split_at(rest.find(['?', '#']).unwrap_or(rest.len()));
        let more = if flags & ENCODE_SPACES_ONLY != 0 && flags & NO_ENCODE == 0 { more.replace(' ', "%20") } else { more.to_string() };
        (path.replace('\\', "/"), more)
    };
    let out = match scheme(&text) {
        None => {
            let (path, more) = split(&text);
            finish(&path, flags) + &more
        }
        Some((name, rest)) => {
            let Some(rest) = rest.strip_prefix("//") else { return text };
            let name = name.to_ascii_lowercase();
            if name == "file" && is_drive(rest.trim_start_matches('/')) {
                return file(rest.trim_start_matches('/'));
            }
            let (authority, rest) = rest.split_at(rest.find(['/', '\\', '?', '#']).unwrap_or(rest.len()));
            let port = [("http", ":80"), ("https", ":443"), ("ftp", ":21")].iter().find(|s| s.0 == name).map(|s| s.1);
            let authority = match port {
                Some(port) => {
                    let (who, host) = authority.split_at(authority.rfind('@').map_or(0, |i| i + 1));
                    format!("{who}{}", host.to_ascii_lowercase().strip_suffix(port).unwrap_or(&host.to_ascii_lowercase()))
                }
                None => authority.to_string(),
            };
            let (path, more) = split(rest);
            let path = if path.is_empty() { "/" } else { &path };
            format!("{name}://{authority}{}{more}", finish(path, flags))
        }
    };
    if flags & (DECODE | NO_ENCODE) == DECODE | NO_ENCODE { unescape(&out) } else { out }
}

/// `more` as it is meant on the page `base`.
fn combined(base: &str, more: &str, flags: u32) -> String {
    let (base, more) = (clean(base), clean(more));
    let Some((name, rest)) = scheme(&base).filter(|(_, r)| r.starts_with("//")) else { return canonical(&more, flags) };
    if scheme(&more).is_some() || is_drive(&more) {
        return canonical(&more, flags);
    }
    if more.starts_with("//") {
        return canonical(&format!("{name}:{more}"), flags);
    }
    let rest = &rest[2..];
    let (authority, rest) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
    let page = rest.split('#').next().unwrap_or_default();
    let path = page.split('?').next().unwrap_or_default();
    let place = if more.starts_with('#') {
        format!("{page}{more}")
    } else if more.starts_with('?') {
        format!("{path}{more}")
    } else {
        let (to, query) = more.split_at(more.find(['?', '#']).unwrap_or(more.len()));
        let folder = if to.starts_with('/') { "" } else { path.rfind('/').map_or("/", |i| &path[..=i]) };
        undotted(&format!("{folder}{to}"), false) + query
    };
    canonical(&format!("{name}://{authority}{place}"), flags)
}

/// Gives an address: its size counts characters, with the NUL if it does
/// not fit.
///
/// # Safety
/// `len` is null or the room that `out` has.
unsafe fn give<C: text::Kind>(address: &str, out: *mut C, len: *mut u32) -> Result<(), u32> {
    let units: Vec<C> = show::<C>(address).into_iter().chain([C::default()]).collect();
    // SAFETY: the caller's word.
    unsafe {
        let room = len.read() as usize;
        len.write(units.len() as u32);
        if out.is_null() || room < units.len() {
            return Err(INSUFFICIENT_BUFFER);
        }
        out.copy_from_nonoverlapping(units.as_ptr(), units.len());
        len.write(units.len() as u32 - 1);
    }
    Ok(())
}

/// # Safety
/// `address` is null or a string, `len` null or the room that `out` has.
unsafe fn canonicalize<C: text::Kind>(address: *const C, out: *mut C, len: *mut u32, flags: u32) -> i32 {
    answer((|| {
        if address.is_null() || len.is_null() {
            return Err(INVALID_PARAMETER);
        }
        // SAFETY: the caller's word.
        unsafe { give(&canonical(&wire(address, u32::MAX), flags), out, len) }
    })())
}

/// # Safety
/// `base` and `more` are null or strings, `len` null or the room that `out`
/// has.
unsafe fn combine<C: text::Kind>(base: *const C, more: *const C, out: *mut C, len: *mut u32, flags: u32) -> i32 {
    answer((|| {
        if base.is_null() || more.is_null() || len.is_null() {
            return Err(INVALID_PARAMETER);
        }
        // SAFETY: the caller's word.
        unsafe { give(&combined(&wire(base, u32::MAX), &wire(more, u32::MAX), flags), out, len) }
    })())
}

both! {
    InternetCanonicalizeUrlA InternetCanonicalizeUrlW = canonicalize(address: *const C, out: *mut C, len: *mut u32, flags: u32) -> i32;
    InternetCombineUrlA InternetCombineUrlW = combine(base: *const C, more: *const C, out: *mut C, len: *mut u32, flags: u32) -> i32;
}
