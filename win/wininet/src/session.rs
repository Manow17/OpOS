//! Opening and closing, and who is told.

use crate::object::*;
use crate::sys::{answer, done, fail};
use crate::text::{self, wire};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::sync::Arc;
use opos_shelltext::both;
use opos_webclient::errors::*;
use opos_webclient::lock::Lock;
use opos_webclient::talk::{Pool, Server};
use opos_webclient::url::is_host;

/// INTERNET_FLAG_ASYNC.
const ASYNC: u32 = 0x1000_0000;
/// INTERNET_OPEN_TYPE_*: the system's settings, none, a proxy of the
/// program's, the system's settings without a script.
const PRECONFIG: u32 = 0;
const DIRECT: u32 = 1;
const PROXY: u32 = 3;
const PRECONFIG_WITH_NO_AUTOPROXY: u32 = 4;
/// INTERNET_SERVICE_HTTP.
const SERVICE_HTTP: u32 = 3;
const HTTP_PORT: u16 = 80;
/// INTERNET_INVALID_STATUS_CALLBACK.
const INVALID_CALLBACK: usize = usize::MAX;

/// The handle of what was made; 0 with the error.
pub fn hand_out(made: Result<Arc<Object>, u32>) -> usize {
    made.map_or_else(|e| fail(e) as usize, |object| done(object.handle()))
}

/// A host's name or address, as it may stand in a Host field; it goes into a
/// line of the request.
pub fn host_name(text: &[u16]) -> Result<String, u32> {
    String::from_utf16(text).ok().filter(|host| is_host(host)).ok_or(INVALID_URL)
}

/// A proxy of the program's own is refused: OpOS talks to servers directly.
/// The system's settings name none.
///
/// # Safety
/// The strings are null or NUL-terminated.
unsafe fn internet_open<C: text::Kind>(agent: *const C, access: u32, proxy: *const C, _bypass: *const C, flags: u32) -> usize {
    hand_out((|| {
        // SAFETY: the caller's word, here and below.
        let named = !unsafe { text::units(proxy, u32::MAX) }.is_empty();
        match access {
            PRECONFIG | DIRECT | PRECONFIG_WITH_NO_AUTOPROXY => {}
            PROXY if named => return Err(NOT_SUPPORTED),
            _ => return Err(INVALID_PARAMETER),
        }
        // SAFETY: the same.
        let agent = agent_name(&unsafe { wire(agent, u32::MAX) });
        let session = Session { asynchronous: flags & ASYNC != 0, flags, agent: Lock::new(agent), pool: Pool::new() };
        let settings = DEFAULTS.lock().clone();
        Object::make(None, Kind::Session(Box::new(session)), settings, 0)
    })())
}

/// A User-Agent without what would end its line.
pub fn agent_name(text: &str) -> String {
    text.chars().filter(|&c| c >= ' ' && c != '\x7F').collect()
}

/// Only HTTP: FTP is refused as Windows refuses Gopher, with
/// ERROR_INVALID_PARAMETER.
///
/// # Safety
/// The strings are null or NUL-terminated.
unsafe fn internet_connect<C: text::Kind>(
    session: usize,
    name: *const C,
    port: u16,
    user: *const C,
    password: *const C,
    service: u32,
    _flags: u32,
    context: usize,
) -> usize {
    hand_out((|| {
        let session = get(session)?;
        if !matches!(session.kind, Kind::Session(_)) {
            return Err(INCORRECT_HANDLE_TYPE);
        }
        // SAFETY: the caller's word, here and below.
        let name = unsafe { C::read(name) };
        if service != SERVICE_HTTP || name.is_empty() {
            return Err(INVALID_PARAMETER);
        }
        let server = Server { host: host_name(&name)?, port: if port == 0 { HTTP_PORT } else { port } };
        let mut settings = session.settings.lock().clone();
        // SAFETY: the same.
        let given = |p: *const C| (!p.is_null()).then(|| unsafe { wire(p, u32::MAX) });
        (settings.user, settings.password) = (given(user), given(password));
        Object::make(Some(session), Kind::Connection(Connection { server, hidden: false }), settings, context)
    })())
}

/// # Safety
/// `callback` is null or a callback that lives as long as the handle.
unsafe fn set_callback<C: text::Kind>(handle: usize, callback: Option<Callback>) -> usize {
    match get(handle) {
        Ok(object) => {
            let new = callback.map(|callback| Told { callback, wide: C::WIDE });
            done(core::mem::replace(&mut *object.told.lock(), new).map_or(0, |t| t.callback as usize))
        }
        Err(e) => {
            fail(e);
            INVALID_CALLBACK
        }
    }
}

both! {
    InternetOpenA InternetOpenW = internet_open(agent: *const C, access: u32, proxy: *const C, bypass: *const C, flags: u32) -> usize;
    InternetConnectA InternetConnectW = internet_connect(
        session: usize, name: *const C, port: u16, user: *const C, password: *const C,
        service: u32, flags: u32, context: usize
    ) -> usize;
    InternetSetStatusCallbackA InternetSetStatusCallbackW = set_callback(handle: usize, callback: Option<Callback>) -> usize;
}

/// The same as InternetSetStatusCallbackA.
///
/// # Safety
/// `callback` is null or a callback that lives as long as the handle.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetSetStatusCallback(handle: usize, callback: Option<Callback>) -> usize {
    // SAFETY: the caller's word.
    unsafe { set_callback::<u8>(handle, callback) }
}

#[unsafe(no_mangle)]
pub extern "system" fn InternetCloseHandle(handle: usize) -> i32 {
    answer(close(handle))
}
