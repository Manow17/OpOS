//! Addresses taken apart and put together (URL_COMPONENTS), and dates.

use crate::headers::system_time;
use crate::sys::{Room, answer};
use alloc::string::String;
use alloc::vec::Vec;
use opos_shelltext::wide;
use opos_webclient::date::Date;
use opos_webclient::errors::*;
use opos_webclient::url::{self, Style};

/// ICU_*.
const ESCAPE: u32 = 0x8000_0000;
const DECODE: u32 = 0x1000_0000;
const REJECT_USERPWD: u32 = 0x4000;

/// A string of [`Components`]: where, and how many characters.
#[repr(C)]
#[derive(Clone, Copy)]
struct Piece {
    at: *mut u16,
    len: u32,
}

/// URL_COMPONENTS. The scheme's and the port's numbers lie in the holes
/// behind the lengths.
#[repr(C)]
pub struct Components {
    size: u32,
    scheme: *mut u16,
    scheme_len: u32,
    kind: i32,
    host: *mut u16,
    host_len: u32,
    port: u16,
    user: Piece,
    password: Piece,
    path: Piece,
    extra: Piece,
}

/// Gives a part of the address: a copy where the program has a buffer, the
/// place in the address where it only asked for one.
///
/// # Safety
/// `to.at` is null or has room for `to.len` characters.
unsafe fn give(part: Option<&[u16]>, to: &mut Piece, style: Option<Style>, decode: bool) -> Result<(), u32> {
    let text = part.unwrap_or_default();
    if to.at.is_null() {
        if to.len != 0 {
            to.at = part.map_or(core::ptr::null_mut(), |t| t.as_ptr().cast_mut());
            to.len = text.len() as u32;
        }
        return Ok(());
    }
    let mut text: Vec<u16> = match style {
        Some(style) => url::escape(text, style).encode_utf16().collect(),
        None if decode => url::unescape(text),
        None => text.to_vec(),
    };
    text.push(0);
    let room = core::mem::replace(&mut to.len, text.len() as u32) as usize;
    if room < text.len() {
        return Err(INSUFFICIENT_BUFFER);
    }
    // SAFETY: there is room.
    unsafe { to.at.copy_from_nonoverlapping(text.as_ptr(), text.len()) };
    to.len -= 1;
    Ok(())
}

/// # Safety
/// `text` is `len` long, or a string if that is 0; `out` is a
/// URL_COMPONENTS.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinHttpCrackUrl(text: *const u16, len: u32, flags: u32, out: *mut Components) -> i32 {
    answer((|| {
        // SAFETY: the caller's word.
        let Some(out) = (unsafe { out.as_mut() }) else { return Err(INVALID_PARAMETER) };
        if text.is_null() || out.size as usize != size_of::<Components>() {
            return Err(INVALID_PARAMETER);
        }
        // SAFETY: the same.
        let text = unsafe { if len == 0 { wide(text) } else { core::slice::from_raw_parts(text, len as usize) } };
        let parts = url::split(text)?;
        if parts.user.is_some() && flags & REJECT_USERPWD != 0 {
            return Err(INVALID_URL);
        }
        let mut scheme = Piece { at: out.scheme, len: out.scheme_len };
        let mut host = Piece { at: out.host, len: out.host_len };
        // Without a place for the rest, it belongs to the path.
        let alone = out.extra.at.is_null() && out.extra.len == 0;
        let path = if alone { &text[text.len() - parts.path.len() - parts.extra.len()..] } else { parts.path };
        // Only the path and what follows it is ever escaped.
        let (decode, style) = (flags & DECODE != 0, (flags & ESCAPE != 0).then_some(Style::Whole));
        let mut all = [
            (Some(parts.scheme), &mut scheme, None),
            (Some(parts.host), &mut host, None),
            (parts.user, &mut out.user, None),
            (parts.password, &mut out.password, None),
            (Some(path), &mut out.path, style),
            (Some(parts.extra), &mut out.extra, style),
        ];
        // What is changed cannot be shown in place, and a buffer has room.
        let in_place = |to: &Piece| to.at.is_null() && to.len != 0;
        if all.iter().any(|(_, to, _)| (decode || style.is_some()) && in_place(to) || !to.at.is_null() && to.len == 0) {
            return Err(INVALID_PARAMETER);
        }
        // SAFETY: the caller's buffers.
        let gave = all.iter_mut().try_for_each(|(part, to, style)| unsafe { give(*part, to, *style, decode) });
        (out.scheme, out.scheme_len) = (scheme.at, scheme.len);
        (out.host, out.host_len) = (host.at, host.len);
        gave?;
        (out.kind, out.port) = (parts.kind, parts.port);
        Ok(())
    })())
}

/// # Safety
/// `parts` is a URL_COMPONENTS of strings, as long as their lengths say or
/// up to a NUL where that is 0; `out` has room for `*len` characters.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinHttpCreateUrl(parts: *const Components, flags: u32, out: *mut u16, len: *mut u32) -> i32 {
    answer((|| {
        // SAFETY: the caller's word.
        let Some(parts) = (unsafe { parts.as_ref() }) else { return Err(INVALID_PARAMETER) };
        if parts.size as usize != size_of::<Components>() || len.is_null() {
            return Err(INVALID_PARAMETER);
        }
        // SAFETY: the same.
        let text = |at: *mut u16, len: u32| unsafe { if at.is_null() || len == 0 { wide(at) } else { core::slice::from_raw_parts(at, len as usize) } };
        let show = |text: &[u16], style: Option<Style>| style.map_or_else(|| String::from_utf16_lossy(text), |s| url::escape(text, s));
        let usual = match parts.kind {
            url::HTTP => 80,
            url::HTTPS => 443,
            _ => return Err(INVALID_PARAMETER),
        };
        let mut address = String::from(if parts.kind == url::HTTP { "http://" } else { "https://" });
        match (parts.user.at.is_null(), parts.password.at.is_null()) {
            (true, false) => return Err(INVALID_PARAMETER),
            (true, true) => {}
            (false, none) => {
                address += &show(text(parts.user.at, parts.user.len), None);
                if !none {
                    address.push(':');
                    address += &show(text(parts.password.at, parts.password.len), None);
                }
                address.push('@');
            }
        }
        address += &show(text(parts.host, parts.host_len), None);
        if parts.port != usual && parts.port != 0 {
            address += &alloc::format!(":{}", parts.port);
        }
        let style = (flags & ESCAPE != 0).then_some(Style::Target);
        let path = text(parts.path.at, parts.path.len);
        if path.first().is_some_and(|&c| c != u16::from(b'/')) {
            address.push('/');
        }
        address += &show(path, style);
        address += &show(text(parts.extra.at, parts.extra.len), style);
        let wide: Vec<u16> = address.encode_utf16().chain([0]).collect();
        // SAFETY: the caller's word.
        unsafe {
            let room = len.read() as usize;
            len.write(wide.len() as u32);
            if out.is_null() || room < wide.len() {
                return Err(INSUFFICIENT_BUFFER);
            }
            out.copy_from_nonoverlapping(wide.as_ptr(), wide.len());
            len.write(wide.len() as u32 - 1);
        }
        Ok(())
    })())
}

/// WINHTTP_TIME_FORMAT_BUFSIZE.
const TIME_SIZE: u32 = 62;

/// # Safety
/// `time` is a SYSTEMTIME, `out` has room for WINHTTP_TIME_FORMAT_BUFSIZE.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinHttpTimeFromSystemTime(time: *const [u16; 8], out: *mut u16) -> i32 {
    answer((|| {
        if time.is_null() || out.is_null() {
            return Err(INVALID_PARAMETER);
        }
        // SAFETY: the caller's word.
        let [year, month, weekday, day, hour, minute, second, _] = unsafe { time.read() };
        let text = Date { year, month, day, weekday, hour, minute, second }.text().ok_or(INVALID_PARAMETER)?;
        // SAFETY: the same: the text has 29 characters.
        unsafe { Room { to: out.cast(), size: &mut { TIME_SIZE } }.text(&text) }
    })())
}

/// # Safety
/// `text` is null or a string, `time` a place for a SYSTEMTIME.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinHttpTimeToSystemTime(text: *const u16, time: *mut [u8; 16]) -> i32 {
    answer((|| {
        if text.is_null() || time.is_null() {
            return Err(INVALID_PARAMETER);
        }
        // SAFETY: the caller's word.
        let date = Date::parse(&String::from_utf16_lossy(unsafe { wide(text) })).ok_or(INVALID_PARAMETER)?;
        // SAFETY: the same.
        unsafe { time.write(system_time(&date)) };
        Ok(())
    })())
}
