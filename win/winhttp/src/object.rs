//! Sessions, connections and requests, and the handles that stand for them.

use crate::steps::{Run, Step};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicUsize, Ordering};
use opos_webclient::ask::Ask;
use opos_webclient::cookies::Jar;
use opos_webclient::errors::*;
use opos_webclient::fields::Fields;
use opos_webclient::lock::Lock;
use opos_webclient::queue::Queue;
use opos_webclient::table::Table;
use opos_webclient::talk::{Pool, Server, Times};
use opos_webclient::wire::Cancel;

static HANDLES: Table<Object> = Table::new();

/// WINHTTP_DISABLE_*. (4, logging in by itself, changes nothing: OpOS has no
/// login of the user to send.)
pub const NO_COOKIES: u32 = 1;
pub const NO_REDIRECTS: u32 = 2;
pub const NO_KEEP_ALIVE: u32 = 8;

/// WINHTTP_STATUS_CALLBACK.
pub type Callback = unsafe extern "system" fn(handle: usize, context: usize, status: u32, info: *const u8, length: u32);

#[derive(Clone)]
pub struct Proxy {
    /// WINHTTP_ACCESS_TYPE_*.
    pub access: u32,
    pub name: Option<Vec<u16>>,
    /// The one of `name` for plain HTTP.
    pub to: Option<Server>,
    pub bypass: Option<Vec<u16>>,
}

/// What options say. A connection starts with its session's, a request with
/// its connection's.
#[derive(Clone)]
pub struct Settings {
    pub times: Times,
    pub retries: u32,
    pub redirect_policy: u32,
    pub most_redirects: u32,
    pub most_connections: u32,
    pub most_header: u32,
    pub most_drained: u32,
    pub logon: u32,
    /// NO_*.
    pub disabled: u32,
    pub security: u32,
    pub read_buffer: u32,
    pub write_buffer: u32,
    pub proxy: Proxy,
}

impl Settings {
    pub fn new(proxy: Proxy) -> Settings {
        let times = Times { resolve: u32::MAX, connect: 60_000, send: 30_000, receive: 30_000, answer: 90_000 };
        Settings { times, retries: 5, redirect_policy: 1, most_redirects: 10, most_connections: u32::MAX, most_header: 65536, most_drained: 1_024_000, logon: 0, disabled: 0, security: 0, read_buffer: 8192, write_buffer: 8192, proxy }
    }
}

pub struct Session {
    pub asynchronous: bool,
    pub agent: Lock<Vec<u16>>,
    pub pool: Pool,
    pub jar: Lock<Jar>,
}

/// How far a request is.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// Not sent, or it failed.
    New,
    /// A step is being taken that changes this.
    Busy,
    /// Sent but for `left` bytes of the body; `u64::MAX` for as many as the
    /// program likes.
    Sent { left: u64 },
    /// The answer's head is there.
    Answered,
}

/// An answer's head.
pub struct Head {
    pub status: u16,
    /// Its first line: version, status, text.
    pub first: String,
    pub fields: Fields,
}

pub struct Request {
    pub ask: Lock<Ask>,
    /// Caches are to ask the server itself (WINHTTP_FLAG_REFRESH).
    pub refresh: bool,
    pub stage: Lock<Stage>,
    pub head: Lock<Option<Arc<Head>>>,
    pub run: Lock<Run>,
    pub cancel: Cancel,
    pub queue: Queue<Step>,
}

pub enum Kind {
    Session(Box<Session>),
    Connection(Server),
    Request(Box<Request>),
    /// WinHttpCreateProxyResolver's.
    Resolver,
}

pub struct Object {
    handle: AtomicUsize,
    pub parent: Option<Arc<Object>>,
    pub kind: Kind,
    pub settings: Lock<Settings>,
    /// The callback and the news it wants.
    pub callback: Lock<Option<(Callback, u32)>>,
    pub context: AtomicUsize,
}

impl Object {
    /// Makes an object and its handle.
    pub fn make(parent: Option<Arc<Object>>, kind: Kind, settings: Settings) -> Result<Arc<Object>, u32> {
        let (callback, context) = parent.as_ref().map_or((None, 0), |p| (*p.callback.lock(), p.context.load(Ordering::Relaxed)));
        let object = Arc::new(Object { handle: AtomicUsize::new(0), parent, kind, settings: Lock::new(settings), callback: Lock::new(callback), context: AtomicUsize::new(context) });
        let handle = HANDLES.insert(object.clone()).ok_or(INVALID_PARAMETER)?;
        object.handle.store(handle, Ordering::Relaxed);
        Ok(object)
    }

    pub fn handle(&self) -> usize {
        self.handle.load(Ordering::Relaxed)
    }

    /// The session it belongs to; itself for a session.
    pub fn session(&self) -> Option<&Session> {
        match &self.kind {
            Kind::Session(session) => Some(session),
            _ => self.parent.as_deref()?.session(),
        }
    }

    /// Tells the callback, if there is one that wants it. No lock may be
    /// held: the program can call back in from there.
    pub fn tell(&self, status: u32, info: &[u8], length: usize) {
        let callback = *self.callback.lock();
        if let Some((callback, wanted)) = callback
            && wanted & status != 0
        {
            let info = if info.is_empty() { core::ptr::null() } else { info.as_ptr() };
            // SAFETY: the program's callback, with what it documents.
            unsafe { callback(self.handle(), self.context.load(Ordering::Relaxed), status, info, length as u32) };
        }
    }
}

/// The object of a handle: ERROR_INVALID_HANDLE without one.
pub fn get(handle: usize) -> Result<Arc<Object>, u32> {
    HANDLES.get(handle).ok_or(INVALID_HANDLE)
}

/// Takes a handle back.
pub fn remove(handle: usize) -> Result<Arc<Object>, u32> {
    HANDLES.remove(handle).ok_or(INVALID_HANDLE)
}

/// The request of a handle.
pub fn request(handle: usize) -> Result<Arc<Object>, u32> {
    let object = get(handle)?;
    if matches!(object.kind, Kind::Request(_)) { Ok(object) } else { Err(INCORRECT_HANDLE_TYPE) }
}

impl Object {
    /// The request; an error for another kind.
    pub fn as_request(&self) -> Result<&Request, u32> {
        match &self.kind {
            Kind::Request(request) => Ok(request),
            _ => Err(INCORRECT_HANDLE_TYPE),
        }
    }
}
