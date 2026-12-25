//! InternetOpenUrl: a connection, a request and its answer in one call.
//!
//! In an asynchronous session all of it happens on another thread, and even
//! an address that is none is only told there (measured): the call answers
//! ERROR_IO_PENDING, and the session's callback gets the handle. A name and
//! a password in the address are not sent (measured).

use crate::crack::{HTTP, HTTPS, split};
use crate::message::SECURE;
use crate::object::*;
use crate::queue::{at_once, drain, later};
use crate::request::{ask, make, prepare, target};
use crate::session::{hand_out, host_name};
use crate::steps::Step;
use crate::sys::IO_PENDING;
use crate::text::{self, show, wire};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_shelltext::both;
use opos_webclient::errors::*;
use opos_webclient::fields::Fields;
use opos_webclient::talk::Server;

struct Wanted {
    address: String,
    headers: String,
    flags: u32,
    context: usize,
}

/// The request for an address, ready to be sent.
fn request_for(session: Arc<Object>, wanted: &Wanted) -> Result<Arc<Object>, u32> {
    let text: Vec<u16> = show(&wanted.address);
    let parts = split(&text)?;
    if !matches!(parts.kind, HTTP | HTTPS) {
        return Err(UNRECOGNIZED_SCHEME);
    }
    let server = Server { host: host_name(parts.host.unwrap_or_default())?, port: parts.port };
    let path = String::from_utf16_lossy(&[parts.path, parts.extra].concat()).into_bytes();
    let target = target(&opos_webclient::ask::latin(path.split(|&b| b == b'#').next().unwrap_or_default()));
    let mut settings = session.settings.lock().clone();
    (settings.user, settings.password) = (None, None);
    let connection = Object::make(Some(session), Kind::Connection(Connection { server: server.clone(), hidden: true }), settings, 0)?;
    let secure = parts.kind == HTTPS || wanted.flags & SECURE != 0;
    let made = make(connection.clone(), ask(server, secure, "GET", target, Fields::new()), wanted.flags, wanted.context);
    let ready = made.and_then(|object| {
        prepare(object.as_request()?, &wanted.headers, Vec::new(), 0)?;
        Ok(object)
    });
    if ready.is_err() {
        // The request, if there is one, goes with it.
        let _ = close(connection.handle());
    }
    ready
}

fn open_now(session: Arc<Object>, wanted: &Wanted) -> Result<Arc<Object>, u32> {
    let object = request_for(session, wanted)?;
    match at_once(&object, || Step::Send.run(&object)) {
        Ok(()) => Ok(object),
        Err(e) => {
            let _ = close(object.handle());
            Err(e)
        }
    }
}

/// On a thread of the pool.
fn open_later(session: &Arc<Object>, wanted: &Wanted) {
    let object = match request_for(session.clone(), wanted) {
        Ok(object) => object,
        Err(e) => return session.complete(wanted.context, 0, e),
    };
    if !object.as_request().is_ok_and(|r| r.queue.occupy()) {
        return session.complete(wanted.context, 0, OPERATION_CANCELLED);
    }
    match Step::Send.run(&object) {
        Ok(()) => session.complete(wanted.context, object.handle(), 0),
        Err(e) => {
            session.complete(wanted.context, 0, e);
            let _ = close(object.handle());
        }
    }
    drain(&object);
}

/// # Safety
/// The strings are null or as long as their lengths say.
unsafe fn open_url<C: text::Kind>(session: usize, address: *const C, headers: *const C, headers_len: u32, flags: u32, context: usize) -> usize {
    hand_out((|| {
        let session = get(session)?;
        if !matches!(session.kind, Kind::Session(_)) {
            return Err(INCORRECT_HANDLE_TYPE);
        }
        // SAFETY: the caller's word.
        let wanted = unsafe { Wanted { address: wire(address, u32::MAX), headers: wire(headers, headers_len), flags, context } };
        if wanted.address.is_empty() {
            return Err(INVALID_PARAMETER);
        }
        if !session.asynchronous() {
            return open_now(session, &wanted);
        }
        if later(Box::new(move || open_later(&session, &wanted))) { Err(IO_PENDING) } else { Err(CONNECTION_ERROR) }
    })())
}

both! {
    InternetOpenUrlA InternetOpenUrlW = open_url(session: usize, address: *const C, headers: *const C, headers_len: u32, flags: u32, context: usize) -> usize;
}
