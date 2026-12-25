//! URLs: characters escaped and back, files' URLs.
//!
//! Measured on Windows 11 over all short strings of `/ a # ? \ space` after
//! several schemes. UrlEscape takes a URL apart: the server's name is never
//! escaped and gets a `/` after it, the query and the fragment stay as they
//! are, and a fragment that has a `?` in it comes out behind the query.
//! Schemes that have no parts (`mailto:`) are escaped as a whole. Characters
//! above 255 stay unless URL_ESCAPE_AS_UTF8 is given. `%00` cannot be
//! unescaped.
//!
//! A buffer that is too small is E_POINTER and gets nothing but the size
//! needed; the size given back on success leaves the NUL out.

use crate::parts::{BACKSLASH, COLON, SLASH, SPACE, is_letter, scheme};
use crate::unit::{Unit, both};
use alloc::vec::Vec;
use opos_com::{E_INVALIDARG, E_OUTOFMEMORY, E_POINTER, S_FALSE, S_OK, alloc as task_alloc};
use opos_shelltext::{same, utf16, wide};

const URL_ESCAPE_PERCENT: u32 = 0x1000;
const URL_ESCAPE_SEGMENT_ONLY: u32 = 0x2000;
/// URL_ESCAPE_AS_UTF8 and URL_UNESCAPE_AS_UTF8.
const URL_AS_UTF8: u32 = 0x4_0000;
/// URL_ESCAPE_ASCII_URI_COMPONENT: only letters, digits and `-._~` stay.
const URL_ESCAPE_ASCII_URI_COMPONENT: u32 = 0x8_0000;
const URL_UNESCAPE_INPLACE: u32 = 0x10_0000;
/// URL_DONT_UNESCAPE_EXTRA_INFO: the query and the fragment stay.
const URL_DONT_UNESCAPE_EXTRA_INFO: u32 = 0x200_0000;

const PERCENT: u16 = b'%' as u16;
const QUERY: u16 = b'?' as u16;
const FRAGMENT: u16 = b'#' as u16;
const BAR: u16 = b'|' as u16;

/// Schemes in which `\` is a `/`.
const SLASHED: [&str; 9] = ["file", "ftp", "gopher", "http", "https", "news", "nntp", "snews", "telnet"];
/// Schemes whose URLs have no parts.
const OPAQUE: [&str; 5] = ["about", "javascript", "mailto", "shell", "vbscript"];

both! {
    UrlEscapeA UrlEscapeW = url_escape(url: *const C, to: *mut C, size: *mut u32, flags: u32) -> i32;
    UrlUnescapeA UrlUnescapeW = url_unescape(url: *mut C, to: *mut C, size: *mut u32, flags: u32) -> i32;
    UrlCreateFromPathA UrlCreateFromPathW = url_from_path(path: *const C, to: *mut C, size: *mut u32, reserved: u32) -> i32;
    PathCreateFromUrlA PathCreateFromUrlW = path_from_url(url: *const C, to: *mut C, size: *mut u32, reserved: u32) -> i32;
}

/// Whether `scheme` is one of `list`.
fn is_one(scheme: &[u16], list: &[&str]) -> bool {
    list.iter().any(|s| same(scheme, &utf16(s)))
}

/// Adds `byte` as `%XX`.
fn push_escaped(out: &mut Vec<u16>, byte: u8) {
    const DIGITS: &[u8; 16] = b"0123456789ABCDEF";
    out.extend([b'%', DIGITS[usize::from(byte >> 4)], DIGITS[usize::from(byte & 15)]].map(u16::from));
}

/// Adds `s` to `out` with everything escaped that is not plain; `/` counts
/// as plain if `slash` says so.
fn escape(out: &mut Vec<u16>, s: &[u16], flags: u32, slash: bool) {
    let marks: &[u8] = if flags & URL_ESCAPE_ASCII_URI_COMPONENT == 0 { b"-._~!$'()*+,:;=@" } else { b"-._~" };
    let percent = flags & (URL_ESCAPE_ASCII_URI_COMPONENT | URL_ESCAPE_PERCENT) == 0;
    for c in char::decode_utf16(s.iter().copied()) {
        let mut units = [0; 2];
        match c {
            Ok(c) if c.is_ascii_alphanumeric() || u8::try_from(c).is_ok_and(|c| marks.contains(&c)) => out.push(c as u16),
            Ok('/') if slash => out.push(SLASH),
            Ok('%') if percent => out.push(PERCENT),
            Ok(c) if flags & URL_AS_UTF8 != 0 => c.encode_utf8(&mut [0; 4]).bytes().for_each(|b| push_escaped(out, b)),
            Ok(c) => match u8::try_from(c) {
                Ok(byte) => push_escaped(out, byte),
                Err(_) => out.extend(&*c.encode_utf16(&mut units)),
            },
            Err(half) => out.push(half.unpaired_surrogate()),
        }
    }
}

/// Path, query and fragment. A file's URL has no fragment.
fn split(s: &[u16], fragments: bool) -> (&[u16], &[u16], &[u16]) {
    let none = &[][..];
    let Some(end) = s.iter().position(|&c| c == QUERY || c == FRAGMENT && fragments) else { return (s, none, none) };
    let (path, extra) = s.split_at(end);
    // With no path the rest stays in its order.
    if extra[0] == QUERY || path.is_empty() {
        return (path, extra, none);
    }
    let query = extra.iter().position(|&c| c == QUERY).unwrap_or(extra.len());
    (path, &extra[query..], &extra[..query])
}

/// Adds a path that starts with `//`: the server as it is, `/` if nothing
/// follows it, the rest escaped.
fn push_with_server(out: &mut Vec<u16>, path: &[u16], flags: u32) {
    let end = path[2..].iter().position(|&c| c == SLASH).map_or(path.len(), |i| i + 2);
    out.extend(&path[..end]);
    escape(out, if end == path.len() { &[SLASH] } else { &path[end..] }, flags, true);
}

/// A whole URL with its path escaped.
fn escaped_url(url: &[u16], flags: u32) -> Vec<u16> {
    let mut out = Vec::with_capacity(url.len() + 16);
    let (scheme, rest) = scheme(url).map_or((&[][..], url), |end| (&url[..end], &url[end + 1..]));
    if !scheme.is_empty() {
        out.extend(scheme.iter().map(|&c| opos_rtl::nls::lower(c)));
        out.push(COLON);
    }
    if is_one(scheme, &OPAQUE) {
        escape(&mut out, rest, flags, false);
        return out;
    }
    let file = is_one(scheme, &["file"]);
    let (path, query, fragment) = split(rest, !file);
    let mut path = path.to_vec();
    if is_one(scheme, &SLASHED) {
        path.iter_mut().filter(|c| **c == BACKSLASH).for_each(|c| *c = SLASH);
    } else if scheme.is_empty() && path.first() == Some(&BACKSLASH) {
        path[0] = SLASH;
    }
    match path[..] {
        [SLASH, SLASH, ..] => push_with_server(&mut out, &path, flags),
        [SLASH, ..] => {
            if file {
                out.extend([SLASH; 2]);
            }
            escape(&mut out, &path, flags, true);
        }
        // Below a scheme, a path without a start is one name.
        _ => escape(&mut out, &path, flags, scheme.is_empty() || file),
    }
    out.extend(query);
    out.extend(fragment);
    out
}

/// The escaped characters put back; None for a NUL among them.
fn unescaped(url: &[u16], flags: u32) -> Option<Vec<u16>> {
    let value = |c: Option<&u16>| c.and_then(|&c| char::from_u32(c.into())?.to_digit(16));
    let mut out = Vec::with_capacity(url.len());
    // The escaped bytes since the last plain character.
    let mut bytes = Vec::new();
    let mut i = 0;
    while i < url.len() {
        let c = url[i];
        if matches!(c, QUERY | FRAGMENT) && flags & URL_DONT_UNESCAPE_EXTRA_INFO != 0 {
            break;
        }
        if let (PERCENT, Some(high), Some(low)) = (c, value(url.get(i + 1)), value(url.get(i + 2))) {
            if high | low == 0 {
                return None;
            }
            bytes.push((high << 4 | low) as u8);
            i += 3;
        } else {
            push_bytes(&mut out, &mut bytes, flags);
            out.push(c);
            i += 1;
        }
    }
    push_bytes(&mut out, &mut bytes, flags);
    out.extend(&url[i..]);
    Some(out)
}

/// Adds unescaped bytes as UTF-8 or as one character each.
fn push_bytes(out: &mut Vec<u16>, bytes: &mut Vec<u8>, flags: u32) {
    if flags & URL_AS_UTF8 != 0 {
        out.extend(alloc::string::String::from_utf8_lossy(bytes).encode_utf16());
    } else {
        out.extend(bytes.iter().map(|&b| u16::from(b)));
    }
    bytes.clear();
}

/// Writes `s` for a caller that gives its buffer's size in `size`.
///
/// # Safety
/// `size` is writable and `to` takes as many units as it says.
unsafe fn give<C: Unit>(s: &[u16], to: *mut C, size: *mut u32, done: i32) -> i32 {
    // SAFETY: the caller's word.
    unsafe {
        if s.len() >= size.read() as usize {
            size.write(s.len() as u32 + 1);
            return E_POINTER;
        }
        size.write(s.len() as u32);
        C::put(to, s);
    }
    done
}

/// Whether a function got what it needs.
///
/// # Safety
/// `size` is null or readable.
unsafe fn asked<C>(from: *const C, to: *mut C, size: *mut u32) -> bool {
    // SAFETY: the caller's word.
    !from.is_null() && !to.is_null() && !size.is_null() && unsafe { size.read() } != 0
}

unsafe fn url_escape<C: Unit>(url: *const C, to: *mut C, size: *mut u32, flags: u32) -> i32 {
    // SAFETY: the caller's string and buffer.
    unsafe {
        if !asked(url, to, size) {
            return E_INVALIDARG;
        }
        let url = C::text(url);
        let mut out = Vec::new();
        if flags & URL_ESCAPE_SEGMENT_ONLY != 0 {
            escape(&mut out, &url, flags, false);
        } else {
            out = escaped_url(&url, flags);
        }
        give(&out, to, size, S_OK)
    }
}

/// Without a buffer, URL_UNESCAPE_INPLACE changes the URL itself.
unsafe fn url_unescape<C: Unit>(url: *mut C, to: *mut C, size: *mut u32, flags: u32) -> i32 {
    // SAFETY: the caller's string, which only gets shorter, and buffer.
    unsafe {
        let in_place = flags & URL_UNESCAPE_INPLACE != 0;
        if if in_place { url.is_null() } else { !asked(url, to, size) } {
            return E_INVALIDARG;
        }
        let Some(out) = unescaped(&C::text(url), flags) else { return E_INVALIDARG };
        if in_place {
            C::put(url, &out);
            return S_OK;
        }
        give(&out, to, size, S_OK)
    }
}

/// A path's URL: `file:///c:/a%20b`, `file://server/share`, `file:a/b`.
fn file_url(path: &[u16]) -> Vec<u16> {
    let start = path.iter().take_while(|&&c| c == SPACE).count();
    let end = path.len() - path[start..].iter().rev().take_while(|&&c| c == SPACE).count();
    let path: Vec<u16> = path[start..end].iter().map(|&c| if c == BACKSLASH { SLASH } else { c }).collect();
    let mut out = utf16("file:");
    match path[..] {
        [SLASH, SLASH] => out.extend([SLASH; 3]),
        [SLASH, SLASH, ..] => {
            let server = path[2..].iter().position(|&c| c == SLASH).map_or(path.len(), |i| i + 2);
            escape(&mut out, &path, URL_ESCAPE_PERCENT, true);
            if server == path.len() {
                out.push(SLASH);
            }
        }
        _ => {
            match path[..] {
                [SLASH, ..] => out.extend([SLASH; 2]),
                [drive, COLON, ..] if is_letter(drive) => out.extend([SLASH; 3]),
                _ => {}
            }
            escape(&mut out, &path, URL_ESCAPE_PERCENT, true);
        }
    }
    out
}

/// S_FALSE and a copy for what is a URL already.
unsafe fn url_from_path<C: Unit>(path: *const C, to: *mut C, size: *mut u32, _reserved: u32) -> i32 {
    // SAFETY: the caller's string and buffer.
    unsafe {
        if !asked(path, to, size) {
            return E_INVALIDARG;
        }
        let path = C::text(path);
        if scheme(&path).is_some() { give(&path, to, size, S_FALSE) } else { give(&file_url(&path), to, size, S_OK) }
    }
}

/// The path of a `file:` URL; None for another one. A query goes, a
/// fragment is part of the name.
fn file_path(url: &[u16]) -> Option<Vec<u16>> {
    let end = scheme(url).filter(|&end| is_one(&url[..end], &["file"]))?;
    let path: Vec<u16> = url[end + 1..].iter().take_while(|&&c| c != QUERY).map(|&c| if c == SLASH { BACKSLASH } else { c }).collect();
    let mut lead = path.iter().take_while(|&&c| c == BACKSLASH).count();
    let mut rest = &path[lead..];
    let local = utf16("localhost\\");
    if lead == 2 && rest.len() >= local.len() && same(&rest[..local.len()], &local) {
        rest = &rest[local.len()..];
        lead = 1;
    }
    let mut out = match *rest {
        [drive, COLON | BAR, ref below @ ..] if is_letter(drive) => [&[drive, COLON][..], below].concat(),
        [] => Vec::new(),
        _ => [&[BACKSLASH; 2][..if lead == 0 { 0 } else if lead == 1 || lead == 3 { 1 } else { 2 }], rest].concat(),
    };
    // A server alone needs no `\` after it.
    if out.starts_with(&[BACKSLASH; 2]) && out[2..].iter().position(|&c| c == BACKSLASH) == Some(out.len() - 3) {
        out.pop();
    }
    unescaped(&out, 0)
}

unsafe fn path_from_url<C: Unit>(url: *const C, to: *mut C, size: *mut u32, _reserved: u32) -> i32 {
    // SAFETY: the caller's string and buffer.
    unsafe {
        if !asked(url, to, size) {
            return E_INVALIDARG;
        }
        file_path(&C::text(url)).map_or(E_INVALIDARG, |path| give(&path, to, size, S_OK))
    }
}

/// PathCreateFromUrlAlloc: the path of a `file:` URL in task memory.
///
/// # Safety
/// `url` is null or NUL-terminated; `out` is null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathCreateFromUrlAlloc(url: *const u16, out: *mut *mut u16, _reserved: u32) -> i32 {
    if url.is_null() || out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's pointers; the block takes the path and its NUL.
    unsafe {
        out.write(core::ptr::null_mut());
        let Some(path) = file_path(wide(url)) else { return E_INVALIDARG };
        let block: *mut u16 = task_alloc(2 * (path.len() + 1)).cast();
        if block.is_null() {
            return E_OUTOFMEMORY;
        }
        u16::put(block, &path);
        out.write(block);
    }
    S_OK
}
