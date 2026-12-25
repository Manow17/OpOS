//! Options. A new connection starts with its session's time limits, a new
//! request with its connection's; set without a handle, they are what new
//! sessions start with.
//!
//! What OpOS cannot do is no option it knows (ERROR_INTERNET_INVALID_
//! OPTION): unpacking answers (INTERNET_OPTION_HTTP_DECODING), HTTP/2.

use crate::message::JAR;
use crate::object::*;
use crate::session::agent_name;
use crate::sys::{BAD_OPTION_LENGTH, answer, connected};
use crate::text::{self, give, give_text, show, units};
use alloc::string::String;
use alloc::sync::Arc;
use core::sync::atomic::Ordering;
use opos_shelltext::both;
use opos_webclient::ask::latin;
use opos_webclient::cookies::Jar;
use opos_webclient::errors::*;

/// INTERNET_OPTION_*.
const CALLBACK: u32 = 1;
const CONNECT_TIMEOUT: u32 = 2;
const CONNECT_RETRIES: u32 = 3;
const SEND_TIMEOUT: u32 = 5;
const RECEIVE_TIMEOUT: u32 = 6;
const DATA_SEND_TIMEOUT: u32 = 7;
const DATA_RECEIVE_TIMEOUT: u32 = 8;
const HANDLE_TYPE: u32 = 9;
const READ_BUFFER_SIZE: u32 = 12;
const WRITE_BUFFER_SIZE: u32 = 13;
const PARENT_HANDLE: u32 = 21;
const REQUEST_FLAGS: u32 = 23;
const EXTENDED_ERROR: u32 = 24;
const USERNAME: u32 = 28;
const PASSWORD: u32 = 29;
const SECURITY_FLAGS: u32 = 31;
const URL: u32 = 34;
const REFRESH: u32 = 37;
const PROXY: u32 = 38;
const SETTINGS_CHANGED: u32 = 39;
const VERSION: u32 = 40;
const USER_AGENT: u32 = 41;
const END_BROWSER_SESSION: u32 = 42;
const CONTEXT_VALUE: u32 = 45;
const CONNECTED_STATE: u32 = 50;
const HTTP_VERSION: u32 = 59;
const ERROR_MASK: u32 = 62;
const MAX_CONNS_PER_SERVER: u32 = 73;
const MAX_CONNS_PER_1_0_SERVER: u32 = 74;

/// INTERNET_HANDLE_TYPE_*.
const TYPE_INTERNET: u32 = 1;
const TYPE_CONNECT_HTTP: u32 = 4;
const TYPE_HTTP_REQUEST: u32 = 13;
/// INTERNET_REQFLAG_*: there is no answer yet; none is ever cached.
const NO_HEADERS: u32 = 8;
const CACHE_WRITE_DISABLED: u32 = 64;
/// INTERNET_STATE_*.
const STATE_CONNECTED: u32 = 1;
const STATE_DISCONNECTED: u32 = 2;
/// INTERNET_OPEN_TYPE_DIRECT.
const DIRECT: u32 = 1;

/// The option that is a number of the settings.
fn number(settings: &mut Settings, option: u32) -> Option<&mut u32> {
    Some(match option {
        CONNECT_TIMEOUT => &mut settings.times.connect,
        CONNECT_RETRIES => &mut settings.retries,
        SEND_TIMEOUT | DATA_SEND_TIMEOUT => &mut settings.times.send,
        RECEIVE_TIMEOUT | DATA_RECEIVE_TIMEOUT => &mut settings.times.receive,
        READ_BUFFER_SIZE => &mut settings.read_buffer,
        WRITE_BUFFER_SIZE => &mut settings.write_buffer,
        ERROR_MASK => &mut settings.error_mask,
        MAX_CONNS_PER_SERVER => &mut settings.most[0],
        MAX_CONNS_PER_1_0_SERVER => &mut settings.most[1],
        _ => return None,
    })
}

/// Whether a kind of handle has the option.
fn belongs(option: u32, object: Option<&Object>) -> bool {
    let kind = object.map(|o| &o.kind);
    match option {
        USER_AGENT => matches!(kind, Some(Kind::Session(_))),
        URL | REQUEST_FLAGS | SECURITY_FLAGS => matches!(kind, Some(Kind::Request(_))),
        USERNAME | PASSWORD | READ_BUFFER_SIZE | WRITE_BUFFER_SIZE => matches!(kind, Some(Kind::Connection(_) | Kind::Request(_))),
        CALLBACK | HANDLE_TYPE | PARENT_HANDLE | CONTEXT_VALUE => kind.is_some(),
        _ => true,
    }
}

/// The object of a handle, none for 0.
fn whose(handle: usize) -> Result<Option<Arc<Object>>, u32> {
    if handle == 0 { Ok(None) } else { get(handle).map(Some) }
}

/// The options that are strings.
fn string(object: &Object, option: u32) -> Result<Option<String>, u32> {
    Ok(match option {
        USER_AGENT => Some(object.session()?.agent.lock().clone()),
        URL => Some(object.as_request()?.ask.lock().address()),
        USERNAME => Some(object.settings.lock().user.clone().unwrap_or_default()),
        PASSWORD => Some(object.settings.lock().password.clone().unwrap_or_default()),
        _ => None,
    })
}

/// The options that are numbers and handles, as bytes, and how many of them.
fn value(object: Option<&Object>, option: u32) -> Result<([u8; 24], usize), u32> {
    let mut out = [0; 24];
    let mut put = |parts: &[&[u8]]| {
        let all = parts.concat();
        out[..all.len()].copy_from_slice(&all);
        all.len()
    };
    let len = match (option, object) {
        (HANDLE_TYPE, Some(o)) => {
            let kind = match o.kind {
                Kind::Session(_) => TYPE_INTERNET,
                Kind::Connection(_) => TYPE_CONNECT_HTTP,
                Kind::Request(_) => TYPE_HTTP_REQUEST,
            };
            put(&[&kind.to_le_bytes()])
        }
        (CALLBACK, Some(o)) => put(&[&o.told.lock().map_or(0, |t| t.callback as usize).to_le_bytes()]),
        (PARENT_HANDLE, Some(o)) => put(&[&o.parent.as_ref().map_or(0, |p| p.handle()).to_le_bytes()]),
        (CONTEXT_VALUE, Some(o)) => put(&[&o.context.load(Ordering::Relaxed).to_le_bytes()]),
        (REQUEST_FLAGS, Some(o)) => put(&[&if o.as_request()?.head.lock().is_some() { CACHE_WRITE_DISABLED } else { NO_HEADERS }.to_le_bytes()]),
        (SECURITY_FLAGS, Some(o)) => put(&[&o.settings.lock().security.to_le_bytes()]),
        (EXTENDED_ERROR, _) => put(&[&0u32.to_le_bytes()]),
        (CONNECTED_STATE, _) => put(&[&if connected() { STATE_CONNECTED } else { STATE_DISCONNECTED }.to_le_bytes()]),
        // INTERNET_VERSION_INFO, HTTP_VERSION_INFO.
        (VERSION, _) => put(&[&1u32.to_le_bytes(), &2u32.to_le_bytes()]),
        (HTTP_VERSION, _) => put(&[&1u32.to_le_bytes(), &1u32.to_le_bytes()]),
        // INTERNET_PROXY_INFO, without names.
        (PROXY, _) => put(&[&DIRECT.to_le_bytes(), &[0; 20]]),
        _ => {
            let mut settings = object.map_or_else(|| DEFAULTS.lock().clone(), |o| o.settings.lock().clone());
            put(&[&number(&mut settings, option).ok_or(INVALID_PARAMETER)?.to_le_bytes()])
        }
    };
    Ok((out, len))
}

/// InternetQueryOptionW counts characters where the string fits, and bytes
/// where it does not (measured).
///
/// # Safety
/// `buffer` is null or as large as `size` says.
unsafe fn query_option<C: text::Kind>(handle: usize, option: u32, buffer: *mut u8, size: *mut u32) -> i32 {
    answer((|| {
        if size.is_null() {
            return Err(INVALID_PARAMETER);
        }
        let object = whose(handle)?;
        let object = object.as_deref();
        if !belongs(option, object) {
            // SAFETY: the caller's word, here and below.
            unsafe { size.write(0) };
            return Err(INCORRECT_HANDLE_TYPE);
        }
        if let Some(object) = object
            && let Some(text) = string(object, option)?
        {
            let text = show::<C>(&text);
            // SAFETY: the same.
            unsafe {
                give_text(&text, buffer, size)?;
                size.write(text.len() as u32);
            }
            return Ok(());
        }
        let found = value(object, option);
        if found.is_err() {
            // SAFETY: the same.
            unsafe { size.write(0) };
        }
        let (bytes, len) = found?;
        // SAFETY: the same.
        unsafe { give(&bytes[..len], buffer, size) }
    })())
}

/// # Safety
/// `buffer` is null or holds `len` bytes, or characters for a string.
unsafe fn set_option<C: text::Kind>(handle: usize, option: u32, buffer: *const u8, len: u32) -> i32 {
    answer((|| {
        let object = whose(handle)?;
        let object = object.as_deref();
        match option {
            // The system's settings, which are never kept, and the cookies.
            REFRESH | SETTINGS_CHANGED => return Ok(()),
            END_BROWSER_SESSION => {
                *JAR.lock() = Jar::new();
                return Ok(());
            }
            CALLBACK | HANDLE_TYPE | PARENT_HANDLE | REQUEST_FLAGS | EXTENDED_ERROR | VERSION | CONNECTED_STATE => return Err(OPTION_NOT_SETTABLE),
            URL => return Err(INVALID_OPTION),
            _ if buffer.is_null() => return Err(INVALID_PARAMETER),
            _ if !belongs(option, object) => return Err(INCORRECT_HANDLE_TYPE),
            _ => {}
        }
        if let (Some(object), USER_AGENT | USERNAME | PASSWORD) = (object, option) {
            // SAFETY: the caller's word.
            let text = unsafe { units(buffer.cast::<C>(), len) };
            let text = latin(&C::bytes(text.split(|&c| c == C::default()).next().unwrap_or_default()));
            match option {
                USER_AGENT => *object.session()?.agent.lock() = agent_name(&text),
                USERNAME => object.settings.lock().user = Some(text),
                _ => object.settings.lock().password = Some(text),
            }
            return Ok(());
        }
        // SAFETY: the caller's word, here and below.
        let dword = || if len < 4 { Err(BAD_OPTION_LENGTH) } else { Ok(unsafe { buffer.cast::<u32>().read_unaligned() }) };
        match (option, object) {
            (CONTEXT_VALUE, Some(object)) => {
                if (len as usize) < size_of::<usize>() {
                    return Err(BAD_OPTION_LENGTH);
                }
                // SAFETY: the same.
                object.context.store(unsafe { buffer.cast::<usize>().read_unaligned() }, Ordering::Relaxed);
            }
            (SECURITY_FLAGS, Some(object)) => object.settings.lock().security = dword()?,
            // Without a proxy or as the system's settings say, which is the
            // same.
            (PROXY, _) if dword()? <= DIRECT => {}
            (PROXY, _) => return Err(NOT_SUPPORTED),
            _ => {
                let mut settings = object.map_or_else(|| DEFAULTS.lock(), |o| o.settings.lock());
                *number(&mut settings, option).ok_or(INVALID_OPTION)? = dword()?;
            }
        }
        Ok(())
    })())
}

both! {
    InternetQueryOptionA InternetQueryOptionW = query_option(handle: usize, option: u32, buffer: *mut u8, size: *mut u32) -> i32;
    InternetSetOptionA InternetSetOptionW = set_option(handle: usize, option: u32, buffer: *const u8, len: u32) -> i32;
}
