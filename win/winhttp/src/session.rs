//! Opening and closing, and who is told.

use crate::object::*;
use crate::queue;
use crate::sys::{answer, done, fail};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use opos_shelltext::wide;
use opos_webclient::cookies::Jar;
use opos_webclient::errors::*;
use opos_webclient::lock::Lock;
use opos_webclient::proxy::for_http;
use opos_webclient::talk::{Pool, Server};

/// WINHTTP_FLAG_*.
const ASYNC: u32 = 0x1000_0000;
const SECURE_DEFAULTS: u32 = 0x3000_0000;
/// WINHTTP_ACCESS_TYPE_*.
pub const NO_PROXY: u32 = 1;
pub const NAMED_PROXY: u32 = 3;
/// WINHTTP_CALLBACK_STATUS_*.
const HANDLE_CREATED: u32 = 0x400;
/// WINHTTP_INVALID_STATUS_CALLBACK.
const INVALID_CALLBACK: usize = usize::MAX;

/// A proxy as WinHttpOpen and WINHTTP_OPTION_PROXY name it.
///
/// # Safety
/// `name` and `bypass` are null or strings.
pub unsafe fn proxy(access: u32, name: *const u16, bypass: *const u16) -> Result<Proxy, u32> {
    // SAFETY: the caller's word.
    let text = |p: *const u16| (!p.is_null()).then(|| unsafe { wide(p) }.to_vec()).filter(|t| !t.is_empty());
    match access {
        // The settings of the system and automatic ones: there are none.
        0 | NO_PROXY | 4 => Ok(Proxy { access, name: None, to: None, bypass: None }),
        NAMED_PROXY => {
            let name = text(name).ok_or(INVALID_PARAMETER)?;
            let to = for_http(&String::from_utf16_lossy(&name))?;
            Ok(Proxy { access, name: Some(name), to, bypass: text(bypass) })
        }
        _ => Err(INVALID_PARAMETER),
    }
}

/// The handle of what `make` made, its maker told; 0 with the error.
pub fn hand_out(made: Result<alloc::sync::Arc<Object>, u32>) -> usize {
    match made {
        Ok(object) => {
            let handle = object.handle();
            if let Some(parent) = &object.parent {
                parent.tell(HANDLE_CREATED, &handle.to_le_bytes(), 8);
            }
            done(handle)
        }
        Err(e) => fail(e) as usize,
    }
}

/// # Safety
/// The strings are null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinHttpOpen(agent: *const u16, access: u32, proxy_name: *const u16, bypass: *const u16, flags: u32) -> usize {
    hand_out((|| {
        if flags & !(ASYNC | SECURE_DEFAULTS) != 0 {
            return Err(INVALID_PARAMETER);
        }
        // SAFETY: the caller's word.
        let (proxy, agent) = unsafe { (proxy(access, proxy_name, bypass)?, wide(agent).to_vec()) };
        let session = Session { asynchronous: flags & ASYNC != 0, agent: Lock::new(agent), pool: Pool::new(), jar: Lock::new(Jar::new()) };
        Object::make(None, Kind::Session(Box::new(session)), Settings::new(proxy))
    })())
}

/// # Safety
/// `name` is null or a string.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinHttpConnect(session: usize, name: *const u16, port: u16, _reserved: u32) -> usize {
    hand_out((|| {
        let session = get(session)?;
        if !matches!(session.kind, Kind::Session(_)) {
            return Err(INCORRECT_HANDLE_TYPE);
        }
        if name.is_null() {
            return Err(INVALID_PARAMETER);
        }
        // SAFETY: the caller's word.
        let host = String::from_utf16(unsafe { wide(name) }).map_err(|_| INVALID_URL)?;
        // It goes into a line of the request.
        if host.is_empty() || host.contains(|c: char| c <= ' ' || "/?#@".contains(c)) {
            return Err(INVALID_URL);
        }
        let settings = session.settings.lock().clone();
        Object::make(Some(session), Kind::Connection(Server { host, port }), settings)
    })())
}

#[unsafe(no_mangle)]
pub extern "system" fn WinHttpCloseHandle(handle: usize) -> i32 {
    answer(remove(handle).map(|object| {
        if let Kind::Session(session) = &object.kind {
            session.pool.clear();
        }
        queue::close(&object);
    }))
}

/// # Safety
/// `callback` is null or a callback that lives as long as the handle.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinHttpSetStatusCallback(handle: usize, callback: Option<Callback>, wanted: u32, _reserved: usize) -> usize {
    match get(handle) {
        Ok(object) => {
            let new = callback.map(|c| (c, wanted));
            done(core::mem::replace(&mut *object.callback.lock(), new).map_or(0, |(c, _)| c as usize))
        }
        Err(e) => {
            fail(e);
            INVALID_CALLBACK
        }
    }
}

/// Whether WinHTTP runs here.
#[unsafe(no_mangle)]
pub extern "system" fn WinHttpCheckPlatform() -> i32 {
    1
}

/// A name and a password for a server that asks for them. Only Basic: the
/// others need Windows's security packages.
///
/// # Safety
/// The strings are null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinHttpSetCredentials(handle: usize, target: u32, scheme: u32, user: *const u16, password: *const u16, _params: usize) -> i32 {
    const SERVER: u32 = 0;
    const BASIC: u32 = 1;
    answer((|| {
        let object = request(handle)?;
        if target > 1 || user.is_null() || password.is_null() {
            return Err(INVALID_PARAMETER);
        }
        if target != SERVER || scheme != BASIC {
            return Err(NOT_SUPPORTED);
        }
        // SAFETY: the caller's word.
        let (user, password) = unsafe { (wide(user), wide(password)) };
        let text: Vec<u16> = [user, &[u16::from(b':')], password].concat();
        object.as_request()?.ask.lock().login = Some(alloc::format!("Basic {}", base64(String::from_utf16_lossy(&text).as_bytes())));
        Ok(())
    })())
}

fn base64(data: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for part in data.chunks(3) {
        let bits = part.iter().chain(&[0, 0]).take(3).fold(0, |n, &b| n << 8 | usize::from(b));
        for i in 0..4 {
            out.push(if i <= part.len() { char::from(DIGITS[bits >> (18 - 6 * i) & 63]) } else { '=' });
        }
    }
    out
}
