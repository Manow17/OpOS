//! Proxies. A program can name one; OpOS has no settings for them, and
//! finding one by itself (WPAD, a script) is refused, on which programs go
//! on without.

use crate::object::*;
use crate::session::{NO_PROXY, hand_out};
use crate::sys::answer;
use alloc::string::String;
use opos_webclient::errors::*;
use opos_webclient::talk::Server;

/// ERROR_WINHTTP_UNABLE_TO_DOWNLOAD_SCRIPT, _AUTODETECTION_FAILED.
const NO_SCRIPT: u32 = 12167;
const NOT_DETECTED: u32 = 12180;
/// WINHTTP_AUTOPROXY_CONFIG_URL.
const CONFIG_URL: u32 = 2;

/// Whether `name` is `pattern`, in which a `*` stands for anything.
fn matches(pattern: &str, name: &str) -> bool {
    match pattern.split_once('*') {
        None => pattern.eq_ignore_ascii_case(name),
        Some((start, rest)) => {
            name.get(..start.len()).is_some_and(|n| n.eq_ignore_ascii_case(start)) && (start.len()..=name.len()).any(|at| name.get(at..).is_some_and(|n| matches(rest, n)))
        }
    }
}

/// The proxy for requests to `server`; none if it is asked itself.
pub fn choose(proxy: &Proxy, server: &Server) -> Option<Server> {
    let to = proxy.to.as_ref()?;
    let bypass = String::from_utf16_lossy(proxy.bypass.as_deref().unwrap_or_default());
    if bypass.split([';', ' ']).filter(|p| !p.is_empty()).any(|p| if p == "<local>" { !server.host.contains('.') } else { matches(p, &server.host) }) {
        return None;
    }
    Some(to.clone())
}

/// WINHTTP_AUTOPROXY_OPTIONS begins with how the proxy is to be found.
///
/// # Safety
/// `options` is null or a WINHTTP_AUTOPROXY_OPTIONS.
unsafe fn not_found(options: *const u32) -> u32 {
    // SAFETY: the caller's word.
    match unsafe { options.as_ref() } {
        None | Some(0) => INVALID_PARAMETER,
        Some(&CONFIG_URL) => NO_SCRIPT,
        Some(_) => NOT_DETECTED,
    }
}

/// # Safety
/// `options` is null or a WINHTTP_AUTOPROXY_OPTIONS.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinHttpGetProxyForUrl(session: usize, _url: *const u16, options: *const u32, _info: usize) -> i32 {
    // SAFETY: the caller's word.
    answer(get(session).and_then(|_| Err(unsafe { not_found(options) })))
}

/// # Safety
/// `resolver` is a place for a handle.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinHttpCreateProxyResolver(session: usize, resolver: *mut usize) -> u32 {
    let made = get(session).and_then(|session| {
        if resolver.is_null() {
            return Err(INVALID_PARAMETER);
        }
        let settings = session.settings.lock().clone();
        let handle = hand_out(Object::make(Some(session), Kind::Resolver, settings));
        // SAFETY: the caller's word.
        unsafe { resolver.write(handle) };
        Ok(())
    });
    made.err().unwrap_or(0)
}

/// Finds no proxy, and says so at once.
///
/// # Safety
/// `options` is null or a WINHTTP_AUTOPROXY_OPTIONS.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinHttpGetProxyForUrlEx(resolver: usize, _url: *const u16, options: *const u32, _context: usize) -> u32 {
    // SAFETY: the caller's word.
    get(resolver).map_or_else(|e| e, |_| unsafe { not_found(options) })
}

/// No search came to an end, so there is no result.
#[unsafe(no_mangle)]
pub extern "system" fn WinHttpGetProxyResult(resolver: usize, _result: usize) -> u32 {
    get(resolver).map_or_else(|e| e, |_| INCORRECT_HANDLE_STATE)
}

/// Nothing was given.
#[unsafe(no_mangle)]
pub extern "system" fn WinHttpFreeProxyResult(_result: usize) {}

/// The user's settings: no proxy.
///
/// # Safety
/// `config` is null or a place for a WINHTTP_CURRENT_USER_IE_PROXY_CONFIG.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinHttpGetIEProxyConfigForCurrentUser(config: *mut [usize; 4]) -> i32 {
    // SAFETY: the caller's word.
    answer(unsafe { config.as_mut() }.map(|c| *c = [0; 4]).ok_or(INVALID_PARAMETER))
}

/// The computer's settings: no proxy.
///
/// # Safety
/// `info` is null or a place for a WINHTTP_PROXY_INFO.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinHttpGetDefaultProxyConfiguration(info: *mut [usize; 3]) -> i32 {
    // SAFETY: the caller's word.
    answer(unsafe { info.as_mut() }.map(|i| *i = [NO_PROXY as usize, 0, 0]).ok_or(INVALID_PARAMETER))
}
