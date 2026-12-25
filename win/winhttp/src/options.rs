//! Options: which handles have which, and what they are at first, as
//! whurl.c found them. An option that would need something OpOS does not
//! have (certificates, web sockets, other protocols) is refused.

use crate::object::*;
use crate::session::proxy;
use crate::sys::{Room, answer, given};
use core::sync::atomic::Ordering;
use opos_webclient::errors::*;

/// WINHTTP_OPTION_*.
const CALLBACK: u32 = 1;
const RESOLVE_TIMEOUT: u32 = 2;
const CONNECT_TIMEOUT: u32 = 3;
const CONNECT_RETRIES: u32 = 4;
const SEND_TIMEOUT: u32 = 5;
const RECEIVE_TIMEOUT: u32 = 6;
const RECEIVE_RESPONSE_TIMEOUT: u32 = 7;
const HANDLE_TYPE: u32 = 9;
const READ_BUFFER_SIZE: u32 = 12;
const WRITE_BUFFER_SIZE: u32 = 13;
const PARENT_HANDLE: u32 = 21;
const SECURITY_FLAGS: u32 = 31;
const URL: u32 = 34;
const PROXY: u32 = 38;
const USER_AGENT: u32 = 41;
const CONTEXT_VALUE: u32 = 45;
const CLIENT_CERT_CONTEXT: u32 = 47;
const DISABLE_FEATURE: u32 = 63;
const MAX_CONNS_PER_SERVER: u32 = 73;
const MAX_CONNS_PER_1_0_SERVER: u32 = 74;
const AUTOLOGON_POLICY: u32 = 77;
const SECURE_PROTOCOLS: u32 = 84;
const REDIRECT_POLICY: u32 = 88;
const MAX_REDIRECTS: u32 = 89;
const MAX_CONTINUE: u32 = 90;
const MAX_HEADER_SIZE: u32 = 91;
const MAX_DRAIN_SIZE: u32 = 92;
const REJECT_USERPWD_IN_URL: u32 = 100;
const ASSURED_NON_BLOCKING: u32 = 111;
const UPGRADE_TO_WEB_SOCKET: u32 = 114;
const DECOMPRESSION: u32 = 118;
const ENABLE_HTTP_PROTOCOL: u32 = 133;
const HTTP_PROTOCOL_USED: u32 = 134;
const IPV6_FAST_FALLBACK: u32 = 140;
const DISABLE_PROTOCOL_FALLBACK: u32 = 144;
const TCP_KEEPALIVE: u32 = 152;
const HTTP2_KEEPALIVE: u32 = 164;

/// SECURITY_FLAG_IGNORE_*: what may be wrong with a certificate.
const IGNORE: u32 = 0x3300;
/// WINHTTP_FLAG_SECURE_PROTOCOL_*.
const PROTOCOLS: u32 = 0x2AA8;

const SESSION: u32 = 1;
const CONNECTION: u32 = 2;
const REQUEST: u32 = 4;
const ALL: u32 = 7;

/// An option that is a number: which handles have it, and where it is.
fn number(option: u32, s: &mut Settings) -> Option<(u32, &mut u32)> {
    Some(match option {
        RESOLVE_TIMEOUT => (ALL, &mut s.times.resolve),
        CONNECT_TIMEOUT => (ALL, &mut s.times.connect),
        CONNECT_RETRIES => (ALL, &mut s.retries),
        SEND_TIMEOUT => (ALL, &mut s.times.send),
        RECEIVE_TIMEOUT => (ALL, &mut s.times.receive),
        RECEIVE_RESPONSE_TIMEOUT => (ALL, &mut s.times.answer),
        READ_BUFFER_SIZE => (REQUEST, &mut s.read_buffer),
        WRITE_BUFFER_SIZE => (REQUEST, &mut s.write_buffer),
        SECURITY_FLAGS => (REQUEST, &mut s.security),
        MAX_CONNS_PER_SERVER | MAX_CONNS_PER_1_0_SERVER => (SESSION, &mut s.most_connections),
        AUTOLOGON_POLICY => (SESSION | REQUEST, &mut s.logon),
        REDIRECT_POLICY => (SESSION | REQUEST, &mut s.redirect_policy),
        MAX_REDIRECTS => (SESSION | REQUEST, &mut s.most_redirects),
        MAX_HEADER_SIZE => (SESSION | REQUEST, &mut s.most_header),
        MAX_DRAIN_SIZE => (SESSION | REQUEST, &mut s.most_drained),
        _ => return None,
    })
}

fn kind(object: &Object) -> Result<u32, u32> {
    Ok(match object.kind {
        Kind::Session(_) => SESSION,
        Kind::Connection(_) => CONNECTION,
        Kind::Request(_) => REQUEST,
        Kind::Resolver => return Err(INCORRECT_HANDLE_TYPE),
    })
}

/// # Safety
/// `buffer` is null or as large as `size` says.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinHttpQueryOption(handle: usize, option: u32, buffer: *mut u8, size: *mut u32) -> i32 {
    answer((|| {
        let object = get(handle)?;
        let kind = kind(&object)?;
        let room = Room { to: buffer, size };
        // SAFETY: the caller's word, for every way out.
        unsafe {
            if let Some((who, value)) = number(option, &mut object.settings.lock()) {
                return if who & kind == 0 { Err(INCORRECT_HANDLE_TYPE) } else { room.fill(&value.to_le_bytes(), false) };
            }
            match (option, &object.kind) {
                (HANDLE_TYPE, _) => room.fill(&(kind.ilog2() + 1).to_le_bytes(), false),
                (PARENT_HANDLE, _) => room.fill(&object.parent.as_ref().map_or(0, |p| p.handle()).to_le_bytes(), false),
                (CONTEXT_VALUE, _) => room.fill(&object.context.load(Ordering::Relaxed).to_le_bytes(), false),
                (CALLBACK, _) => room.fill(&object.callback.lock().map_or(0, |(c, _)| c as usize).to_le_bytes(), false),
                (HTTP_PROTOCOL_USED, Kind::Request(_)) => room.fill(&0u32.to_le_bytes(), false),
                (URL, Kind::Request(request)) => {
                    let address = request.ask.lock().address();
                    room.text(&address)
                }
                (USER_AGENT, Kind::Session(session)) => {
                    let agent = alloc::string::String::from_utf16_lossy(&session.agent.lock());
                    room.text(&agent)
                }
                (PROXY, Kind::Session(_) | Kind::Request(_)) => {
                    if buffer.is_null() || size.is_null() || size.read() < 24 {
                        return room.fill(&[0; 24], false).and(Err(INSUFFICIENT_BUFFER));
                    }
                    let proxy = object.settings.lock().proxy.clone();
                    let mut info = [0; 24];
                    info[..4].copy_from_slice(&proxy.access.to_le_bytes());
                    info[8..16].copy_from_slice(&(given(proxy.name.as_deref()) as usize).to_le_bytes());
                    info[16..].copy_from_slice(&(given(proxy.bypass.as_deref()) as usize).to_le_bytes());
                    room.fill(&info, false)
                }
                (URL | USER_AGENT | PROXY | HTTP_PROTOCOL_USED, _) => Err(INCORRECT_HANDLE_TYPE),
                _ => Err(INVALID_PARAMETER),
            }
        }
    })())
}

/// # Safety
/// `value` is null or `len` long: in characters for a string, otherwise in
/// bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinHttpSetOption(handle: usize, option: u32, value: *const u8, len: u32) -> i32 {
    answer((|| {
        if handle == 0 {
            return Err(INCORRECT_HANDLE_TYPE);
        }
        let object = get(handle)?;
        let kind = kind(&object)?;
        // SAFETY: the caller's word.
        let data = if value.is_null() { &[] } else { unsafe { core::slice::from_raw_parts(value, len as usize) } };
        let int = || data.first_chunk().map(|b| u32::from_le_bytes(*b)).ok_or(INSUFFICIENT_BUFFER);
        let long = |at: usize| data.get(at..at + 8).and_then(|b| b.try_into().ok()).map(usize::from_le_bytes).ok_or(INSUFFICIENT_BUFFER);
        let only = |who: u32| if who & kind == 0 { Err(INCORRECT_HANDLE_TYPE) } else { Ok(()) };
        if let Some((who, place)) = number(option, &mut object.settings.lock()) {
            let value = int()?;
            let wrong = match option {
                REDIRECT_POLICY | AUTOLOGON_POLICY => value > 2,
                SECURITY_FLAGS => value & !IGNORE != 0,
                _ => false,
            };
            only(who)?;
            if wrong {
                return Err(INVALID_PARAMETER);
            }
            *place = value;
            return Ok(());
        }
        match option {
            CONTEXT_VALUE => {
                object.context.store(long(0)?, Ordering::Relaxed);
                Ok(())
            }
            DISABLE_FEATURE => {
                only(REQUEST)?;
                object.settings.lock().disabled |= int()?;
                Ok(())
            }
            USER_AGENT => {
                let Kind::Session(session) = &object.kind else { return Err(INCORRECT_HANDLE_TYPE) };
                if value.is_null() {
                    return Err(INVALID_PARAMETER);
                }
                // SAFETY: `len` characters, or fewer up to a NUL.
                let text = unsafe { core::slice::from_raw_parts(value.cast::<u16>(), len as usize) };
                *session.agent.lock() = text.split(|&c| c == 0).next().unwrap_or(text).to_vec();
                Ok(())
            }
            PROXY => {
                only(SESSION | REQUEST)?;
                let (access, name, bypass) = (int()?, long(8)?, long(16)?);
                // SAFETY: strings of the caller's WINHTTP_PROXY_INFO.
                let new = unsafe { proxy(access, name as *const u16, bypass as *const u16)? };
                object.settings.lock().proxy = new;
                Ok(())
            }
            SECURE_PROTOCOLS => {
                only(SESSION)?;
                if int()? & !PROTOCOLS != 0 { Err(INVALID_PARAMETER) } else { Ok(()) }
            }
            // Hints. An answer that nobody asked to have packed comes as it
            // is, and HTTP/1.1 is what every server speaks.
            DECOMPRESSION | ENABLE_HTTP_PROTOCOL | ASSURED_NON_BLOCKING | IPV6_FAST_FALLBACK | DISABLE_PROTOCOL_FALLBACK | TCP_KEEPALIVE | HTTP2_KEEPALIVE | MAX_CONTINUE | REJECT_USERPWD_IN_URL => Ok(()),
            // No certificate for the server, should it ask.
            CLIENT_CERT_CONTEXT if value.is_null() => only(REQUEST),
            CLIENT_CERT_CONTEXT | UPGRADE_TO_WEB_SOCKET => Err(NOT_SUPPORTED),
            HANDLE_TYPE | PARENT_HANDLE | URL | CALLBACK | HTTP_PROTOCOL_USED => Err(OPTION_NOT_SETTABLE),
            _ => Err(INVALID_OPTION),
        }
    })())
}

/// Time limits in milliseconds; 0 and -1 are none.
#[unsafe(no_mangle)]
pub extern "system" fn WinHttpSetTimeouts(handle: usize, resolve: i32, connect: i32, send: i32, receive: i32) -> i32 {
    answer((|| {
        let object = get(handle)?;
        if [resolve, connect, send, receive].iter().any(|&t| t < -1) {
            return Err(INVALID_PARAMETER);
        }
        let times = &mut object.settings.lock().times;
        (times.resolve, times.connect, times.send, times.receive) = (resolve as u32, connect as u32, send as u32, receive as u32);
        Ok(())
    })())
}
