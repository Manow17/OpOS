//! Addresses taken apart and put together (URL_COMPONENTS), as measured
//! with `wiurl.c`: any scheme will do, the parts are as they were written.

use crate::sys::answer;
use crate::text::{self, units};
use alloc::vec::Vec;
use opos_shelltext::{both, utf16};
use opos_webclient::errors::*;
use opos_webclient::url::{self, Style};

/// INTERNET_SCHEME_*.
const UNKNOWN: i32 = -1;
const DEFAULT: i32 = 0;
const FTP: i32 = 1;
const GOPHER: i32 = 2;
pub const HTTP: i32 = 3;
pub const HTTPS: i32 = 4;
const FILE: i32 = 5;
const NEWS: i32 = 6;
const SOCKS: i32 = 8;
/// By name: the number, and the usual port.
static SCHEMES: [(&str, i32, u16); 11] = [
    ("ftp", FTP, 21),
    ("gopher", GOPHER, 0),
    ("http", HTTP, 80),
    ("https", HTTPS, 443),
    ("file", FILE, 0),
    ("news", NEWS, 0),
    ("mailto", 7, 0),
    ("socks", SOCKS, 0),
    ("javascript", 9, 0),
    ("vbscript", 10, 0),
    ("res", 11, 0),
];

/// ICU_*. In InternetCrackUrl both of these undo escapes; the first leaves
/// the length as it was (measured).
const DECODE: u32 = 0x1000_0000;
const ESCAPE: u32 = 0x8000_0000;

/// An address's parts, each a piece of the text.
pub struct Parts<'a> {
    pub kind: i32,
    pub scheme: &'a [u16],
    pub user: Option<&'a [u16]>,
    pub password: Option<&'a [u16]>,
    /// With the brackets of an IPv6 address.
    pub host: Option<&'a [u16]>,
    pub port: u16,
    pub path: &'a [u16],
    /// From the `?` or the `#`.
    pub extra: &'a [u16],
}

fn find(text: &[u16], any: &[u8]) -> Option<usize> {
    text.iter().position(|&c| u8::try_from(c).is_ok_and(|c| any.contains(&c)))
}

/// The number and the usual port of a scheme.
fn scheme(name: &[u16]) -> (i32, u16) {
    SCHEMES.iter().find(|s| url::is(name, s.0)).map_or((UNKNOWN, 0), |s| (s.1, s.2))
}

/// The name and the password before an `@`, and what is behind it.
type Who<'a> = (Option<&'a [u16]>, Option<&'a [u16]>, &'a [u16]);

fn who(authority: &[u16]) -> Who<'_> {
    let Some(at) = find(authority, b"@") else { return (None, None, authority) };
    let (who, host) = (&authority[..at], &authority[at + 1..]);
    match find(who, b":") {
        Some(i) => (Some(&who[..i]), Some(&who[i + 1..]), host),
        None => (Some(who), None, host),
    }
}

/// Takes an address apart.
pub fn split(url: &[u16]) -> Result<Parts<'_>, u32> {
    let colon = find(url, b":").filter(|&i| i > 0).ok_or(UNRECOGNIZED_SCHEME)?;
    let (name, rest) = (&url[..colon], &url[colon + 1..]);
    let (kind, usual) = scheme(name);
    let whole = Parts { kind, scheme: name, user: None, password: None, host: None, port: 0, path: rest, extra: &[] };
    let Some(rest) = rest.strip_prefix(&[u16::from(b'/'); 2]) else {
        // What needs a host has slashes before it; an unknown scheme's rest
        // is a path, that of the others a host.
        return match kind {
            FTP | GOPHER | HTTP | HTTPS | FILE | SOCKS => Err(UNRECOGNIZED_SCHEME),
            UNKNOWN | NEWS => Ok(whole),
            _ => {
                let (user, password, host) = who(rest);
                Ok(Parts { user, password, host: Some(host), path: &[], ..whole })
            }
        };
    };
    if rest.is_empty() || kind == SOCKS {
        return Err(UNRECOGNIZED_SCHEME);
    }
    if kind == FILE {
        return Ok(Parts { path: rest, ..whole });
    }
    let (authority, rest) = rest.split_at(find(rest, b"/?#").unwrap_or(rest.len()));
    let (path, extra) = rest.split_at(find(rest, b"?#").unwrap_or(rest.len()));
    let (user, password, at) = who(authority);
    // The colons of an IPv6 address are in its brackets.
    let from = if at.first() == Some(&u16::from(b'[')) { find(at, b"]").ok_or(INVALID_URL)? } else { 0 };
    let (host, port) = at.split_at(find(&at[from..], b":").map_or(at.len(), |i| from + i));
    if host.is_empty() || find(host, b"@").is_some() {
        return Err(INVALID_URL);
    }
    let digit = |c: u16| char::from_u32(c.into())?.to_digit(10);
    let port = match port.get(1..) {
        None | Some([]) => usual,
        Some(digits) => digits.iter().try_fold(0u16, |n, &c| n.checked_mul(10)?.checked_add(digit(c)? as u16)).ok_or(INVALID_URL)?,
    };
    Ok(Parts { user, password, host: Some(host), port, path, extra, ..whole })
}

/// A string of [`Components`]: where, and how many characters.
#[repr(C)]
#[derive(Clone, Copy)]
struct Piece<C> {
    at: *mut C,
    len: u32,
}

/// URL_COMPONENTSA and W. The scheme's and the port's numbers lie in the
/// holes behind the lengths.
#[repr(C)]
pub struct Components<C> {
    size: u32,
    scheme: *mut C,
    scheme_len: u32,
    kind: i32,
    host: *mut C,
    host_len: u32,
    port: u16,
    user: Piece<C>,
    password: Piece<C>,
    path: Piece<C>,
    extra: Piece<C>,
}

/// A file's path as Windows writes it: `/C:/a` is `C:\a`.
fn file_path(path: &[u16]) -> Vec<u16> {
    let slash = u16::from(b'/');
    let path = path.strip_prefix(&[slash]).filter(|p| p.get(1) == Some(&u16::from(b':'))).unwrap_or(path);
    path.iter().map(|&c| if c == slash { u16::from(b'\\') } else { c }).collect()
}

/// The program's address, once as it gave it and once in UTF-16: a place in
/// one is the same place in the other.
struct Address<'a, C> {
    own: &'a [C],
    text: &'a [u16],
    flags: u32,
    is_file: bool,
}

impl<C: text::Kind> Address<'_, C> {
    /// Gives a part: a copy where the program has a buffer, the place in the
    /// address where it only asked for one.
    ///
    /// # Safety
    /// `to.at` is null or has room for `to.len` characters.
    unsafe fn give(&self, part: Option<&[u16]>, to: &mut Piece<C>, is_path: bool) -> Result<(), u32> {
        let text = part.unwrap_or_default();
        if to.at.is_null() {
            if to.len != 0 {
                to.len = text.len() as u32;
                to.at = part.map_or(core::ptr::null_mut(), |t| {
                    // An empty part may be none of the address.
                    let place = (t.as_ptr() as usize).wrapping_sub(self.text.as_ptr() as usize) / 2;
                    self.own[place.min(self.own.len())..].as_ptr().cast_mut()
                });
            }
            return Ok(());
        }
        let before = if is_path && self.is_file { file_path(text) } else { text.to_vec() };
        let after = if self.flags & (DECODE | ESCAPE) != 0 { url::unescape(&before) } else { before.clone() };
        let units = opos_shelltext::ended::<C>(&after);
        if (to.len as usize) < units.len() {
            if !C::WIDE {
                to.len = units.len() as u32;
            }
            return Err(INSUFFICIENT_BUFFER);
        }
        // SAFETY: there is room.
        unsafe { to.at.copy_from_nonoverlapping(units.as_ptr(), units.len()) };
        to.len = if self.flags & DECODE != 0 { before.len() } else { after.len() } as u32;
        Ok(())
    }
}

/// # Safety
/// `address` is `len` long, or a string if that is 0; `out` is a
/// URL_COMPONENTS.
unsafe fn crack_url<C: text::Kind>(address: *const C, len: u32, flags: u32, out: *mut Components<C>) -> i32 {
    answer((|| {
        // SAFETY: the caller's word.
        let Some(out) = (unsafe { out.as_mut() }) else { return Err(INVALID_PARAMETER) };
        if address.is_null() || out.size as usize != size_of::<Components<C>>() {
            return Err(INVALID_PARAMETER);
        }
        // SAFETY: the same.
        let own = unsafe { units(address, if len == 0 { u32::MAX } else { len }) };
        let text = C::widen(own);
        let parts = split(&text)?;
        let address = Address { own, text: &text, flags, is_file: parts.kind == FILE };
        let mut scheme = Piece { at: out.scheme, len: out.scheme_len };
        let mut host = Piece { at: out.host, len: out.host_len };
        // Without a place for the rest, it belongs to the path.
        let alone = out.extra.at.is_null() && out.extra.len == 0;
        let path = if alone { &text[text.len() - parts.path.len() - parts.extra.len()..] } else { parts.path };
        let extra = Some(parts.extra).filter(|e| !e.is_empty());
        let mut all = [
            (Some(parts.scheme), &mut scheme, false),
            (parts.host, &mut host, false),
            (parts.user, &mut out.user, false),
            (parts.password, &mut out.password, false),
            (Some(path), &mut out.path, true),
            (extra, &mut out.extra, false),
        ];
        if flags & (DECODE | ESCAPE) != 0 && all.iter().any(|(_, to, _)| to.at.is_null() && to.len != 0) {
            // What is changed cannot be shown in place.
            return Err(INVALID_PARAMETER);
        }
        // SAFETY: the caller's buffers.
        let gave = all.iter_mut().try_for_each(|(part, to, is_path)| unsafe { address.give(*part, to, *is_path) });
        (out.scheme, out.scheme_len) = (scheme.at, scheme.len);
        (out.host, out.host_len) = (host.at, host.len);
        gave?;
        (out.kind, out.port) = (parts.kind, parts.port);
        Ok(())
    })())
}

/// Puts an address together. The port is left out only where it is the
/// scheme's usual one: a 0 is written (measured). A size that does not
/// suffice becomes the bytes that would.
///
/// # Safety
/// `parts` is a URL_COMPONENTS of strings, as long as their lengths say or
/// up to a NUL where that is 0; `out` has room for `*len` characters.
unsafe fn create_url<C: text::Kind>(parts: *const Components<C>, flags: u32, out: *mut C, len: *mut u32) -> i32 {
    answer((|| {
        // SAFETY: the caller's word.
        let Some(parts) = (unsafe { parts.as_ref() }) else { return Err(INVALID_PARAMETER) };
        if parts.size as usize != size_of::<Components<C>>() || len.is_null() {
            return Err(INVALID_PARAMETER);
        }
        // SAFETY: the same.
        let text = |at: *mut C, len: u32| C::widen(unsafe { units(at.cast_const(), if len == 0 { u32::MAX } else { len }) });
        let named = SCHEMES.iter().find(|s| s.1 == parts.kind);
        let mut address = match (parts.kind, named) {
            (DEFAULT, _) if parts.scheme.is_null() => utf16("http"),
            (DEFAULT, _) => text(parts.scheme, parts.scheme_len),
            (_, Some(s)) => utf16(s.0),
            _ if !parts.scheme.is_null() => text(parts.scheme, parts.scheme_len),
            _ => return Err(INVALID_PARAMETER),
        };
        let usual = scheme(&address).1;
        address.extend(utf16("://"));
        if parts.user.at.is_null() && !parts.password.at.is_null() {
            return Err(INVALID_PARAMETER);
        }
        if !parts.user.at.is_null() {
            address.extend(text(parts.user.at, parts.user.len));
            if !parts.password.at.is_null() {
                address.push(b':'.into());
                address.extend(text(parts.password.at, parts.password.len));
            }
            address.push(b'@'.into());
        }
        if !parts.host.is_null() {
            address.extend(text(parts.host, parts.host_len));
            if parts.port != usual {
                address.extend(utf16(&alloc::format!(":{}", parts.port)));
            }
        }
        let show = |text: Vec<u16>| if flags & ESCAPE != 0 { utf16(&url::escape(&text, Style::Target)) } else { text };
        let path = text(parts.path.at, parts.path.len);
        if path.first().is_some_and(|&c| c != u16::from(b'/')) {
            address.push(b'/'.into());
        }
        address.extend(show(path));
        address.extend(show(text(parts.extra.at, parts.extra.len)));
        let units = opos_shelltext::ended::<C>(&address);
        // SAFETY: the caller's word.
        unsafe {
            if out.is_null() || (len.read() as usize) < units.len() {
                len.write((units.len() * size_of::<C>()) as u32);
                return Err(INSUFFICIENT_BUFFER);
            }
            out.copy_from_nonoverlapping(units.as_ptr(), units.len());
            len.write(units.len() as u32 - 1);
        }
        Ok(())
    })())
}

both! {
    InternetCrackUrlA InternetCrackUrlW = crack_url(address: *const C, len: u32, flags: u32, out: *mut Components<C>) -> i32;
    InternetCreateUrlA InternetCreateUrlW = create_url(parts: *const Components<C>, flags: u32, out: *mut C, len: *mut u32) -> i32;
}
