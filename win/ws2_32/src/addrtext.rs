//! Socket addresses to and from text: WSAStringToAddress and
//! WSAAddressToString.
//!
//! Measured on Windows 11 (win/tests/c/sockdb.c): `a.b.c.d:port` (the
//! address in inet_addr's forms, but with nothing before or after it) and
//! `[v6%scope]:port`, brackets only with a port or for themselves; port 0
//! is no port, neither read nor written; what is no address, or no family
//! known, is WSAEINVAL; room too small is WSAEFAULT with the size needed.

use super::conv::parse_bsd;
use super::resolver::{AF_INET, AF_INET6, decimal, numeric, numeric_text, sockaddr, to_utf8};
use super::{done, started, wsa};
use alloc::vec::Vec;
use opos_dns::Addr;

/// A port as text, 1 to 65535.
fn port_of(s: &[u8]) -> Option<u16> {
    if s.is_empty() || s.len() > 5 || !s.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let v = s.iter().fold(0u32, |v, &c| v * 10 + u32::from(c - b'0'));
    u16::try_from(v).ok().filter(|&p| p != 0)
}

/// The address, port and scope that `s` says.
fn parse(s: &[u8], family: i32) -> Option<(Addr, u16, u32)> {
    if family == AF_INET {
        let (host, port) = match s.iter().position(|&c| c == b':') {
            Some(k) => (&s[..k], port_of(&s[k + 1..])?),
            None => (s, 0),
        };
        let plain = !host.is_empty() && host.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'.');
        let a = parse_bsd(host);
        let none = a == u32::MAX && host != b"255.255.255.255";
        return (plain && !none).then_some((Addr::V4(a.to_ne_bytes()), port, 0));
    }
    let (host, port) = match s {
        [b'[', rest @ ..] => {
            let k = rest.iter().position(|&c| c == b']')?;
            let port = match &rest[k + 1..] {
                [] => 0,
                [b':', p @ ..] => port_of(p)?,
                _ => return None,
            };
            (&rest[..k], port)
        }
        _ => (s, 0),
    };
    let (a, scope) = numeric(host, false)?;
    (family == AF_INET6 && !a.is_v4()).then_some((a, port, scope))
}

/// WSAStringToAddress on UTF-8.
///
/// # Safety
/// `out` is null or writable for `*size` bytes, `size` null or valid.
unsafe fn from_text(s: Option<Vec<u8>>, family: i32, out: *mut u8, size: *mut i32) -> i32 {
    done(started().and_then(|()| {
        let (Some(s), false) = (s, size.is_null()) else { return Err(wsa::WSAEFAULT) };
        let (a, port, scope) = parse(&s, family).ok_or(wsa::WSAEINVAL)?;
        let mut sa = [0u8; 28];
        sa[..2].copy_from_slice(&(family as u16).to_le_bytes());
        sa[2..4].copy_from_slice(&port.to_be_bytes());
        let n = match a {
            Addr::V4(b) => {
                sa[4..8].copy_from_slice(&b);
                16
            }
            Addr::V6(b) => {
                sa[8..24].copy_from_slice(&b);
                sa[24..].copy_from_slice(&scope.to_le_bytes());
                28
            }
        };
        // SAFETY: the caller's size, and its room if that is enough.
        unsafe {
            let room = size.replace(n as i32);
            if out.is_null() || room < n as i32 {
                return Err(wsa::WSAEFAULT);
            }
            core::ptr::copy_nonoverlapping(sa.as_ptr(), out, n);
        }
        super::set_error(0);
        Ok(0)
    }))
}

/// WSAAddressToString: the text of characters `T`.
///
/// # Safety
/// `sa` has `len` bytes, `out` `*n` characters.
unsafe fn to_text<T: From<u8>>(sa: *const u8, len: u32, out: *mut T, n: *mut u32) -> i32 {
    done(started().and_then(|()| {
        // SAFETY: the caller's address.
        let (a, port, scope) = unsafe { sockaddr(sa, len as i32) }.map_err(|e| if e == wsa::WSAEAFNOSUPPORT { wsa::WSAEINVAL } else { e })?;
        let mut t = numeric_text(&a, scope);
        if port != 0 {
            if !a.is_v4() {
                t.insert(0, b'[');
                t.push(b']');
            }
            t.push(b':');
            t.append(&mut decimal(u32::from(port)));
        }
        t.push(0);
        if n.is_null() {
            return Err(wsa::WSAEFAULT);
        }
        // SAFETY: the caller's count, and its room if that is enough.
        unsafe {
            let room = n.replace(t.len() as u32);
            if out.is_null() || (room as usize) < t.len() {
                return Err(wsa::WSAEFAULT);
            }
            for (k, c) in t.into_iter().enumerate() {
                out.add(k).write(T::from(c));
            }
        }
        super::set_error(0);
        Ok(0)
    }))
}

/// # Safety
/// `s` is null or NUL-terminated; `sa` has `*size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSAStringToAddressW(s: *const u16, family: i32, _provider: usize, sa: *mut u8, size: *mut i32) -> i32 {
    // SAFETY: forwarded.
    unsafe { from_text(to_utf8(s), family, sa, size) }
}

/// # Safety
/// `s` is null or NUL-terminated; `sa` has `*size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSAStringToAddressA(s: *const u8, family: i32, _provider: usize, sa: *mut u8, size: *mut i32) -> i32 {
    // SAFETY: forwarded.
    unsafe { from_text(super::resolver::cstr(s).map(<[u8]>::to_vec), family, sa, size) }
}

/// # Safety
/// `sa` has `len` bytes, `out` `*n` characters.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSAAddressToStringW(sa: *const u8, len: u32, _provider: usize, out: *mut u16, n: *mut u32) -> i32 {
    // SAFETY: forwarded.
    unsafe { to_text(sa, len, out, n) }
}

/// # Safety
/// `sa` has `len` bytes, `out` `*n` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSAAddressToStringA(sa: *const u8, len: u32, _provider: usize, out: *mut u8, n: *mut u32) -> i32 {
    // SAFETY: forwarded.
    unsafe { to_text(sa, len, out, n) }
}
