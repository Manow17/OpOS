//! Sessions, connections and requests, and the handles that stand for them.
//! Closing one closes what was made with it, the latter first (measured).

use crate::queue;
use crate::steps::{Run, Step};
use crate::text::Kind as Units;
use alloc::boxed::Box;
use alloc::string::String;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use opos_webclient::ask::Ask;
use opos_webclient::errors::*;
use opos_webclient::fields::Fields;
use opos_webclient::lock::Lock;
use opos_webclient::queue::Queue;
use opos_webclient::table::Table;
use opos_webclient::talk::{Pool, Server, Times};
use opos_webclient::wire::Cancel;

static HANDLES: Table<Object> = Table::new();

/// What new sessions start with: options set without a handle.
pub static DEFAULTS: Lock<Settings> = Lock::new(Settings::new());

/// INTERNET_STATUS_*.
const HANDLE_CREATED: u32 = 60;
const HANDLE_CLOSING: u32 = 70;
const REQUEST_COMPLETE: u32 = 100;

/// INTERNET_STATUS_CALLBACK.
pub type Callback = unsafe extern "system" fn(handle: usize, context: usize, status: u32, info: *const u8, length: u32);

#[derive(Clone, Copy)]
pub struct Told {
    pub callback: Callback,
    /// It wants UTF-16.
    pub wide: bool,
}

/// What options say. A connection starts with its session's, a request with
/// its connection's.
#[derive(Clone)]
pub struct Settings {
    pub times: Times,
    pub retries: u32,
    pub read_buffer: u32,
    pub write_buffer: u32,
    pub security: u32,
    /// INTERNET_OPTION_ERROR_MASK's: for dialogs, of which there are none.
    pub error_mask: u32,
    /// The most connections to a server, of HTTP/1.1 and of 1.0. Told, but
    /// there is no such limit.
    pub most: [u32; 2],
    pub user: Option<String>,
    pub password: Option<String>,
}

impl Settings {
    const fn new() -> Settings {
        let times = Times { resolve: u32::MAX, connect: 60_000, send: 30_000, receive: 30_000, answer: 0 };
        Settings { times, retries: 5, read_buffer: 4096, write_buffer: 4096, security: 0, error_mask: 0, most: [2, 4], user: None, password: None }
    }
}

pub struct Session {
    pub asynchronous: bool,
    /// INTERNET_FLAG_*.
    pub flags: u32,
    pub agent: Lock<String>,
    pub pool: Pool,
}

pub struct Connection {
    pub server: Server,
    /// InternetOpenUrl's: it goes with its request, and nobody hears of it.
    pub hidden: bool,
}

/// How far a request is.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    New,
    /// A step is being taken that changes this.
    Busy,
    /// Sent but for `left` bytes of the body; `u64::MAX` for as many as the
    /// program likes.
    Sent { left: u64 },
    /// The answer's head is there.
    Answered,
    Failed,
}

/// An answer's head.
pub struct Head {
    pub status: u16,
    /// Its first line: version, status, text.
    pub first: String,
    pub fields: Fields,
}

pub struct Request {
    /// INTERNET_FLAG_*.
    pub flags: u32,
    pub ask: Lock<Ask>,
    /// Content-Length is not the program's own.
    pub counted: AtomicBool,
    /// It was sent before.
    pub again: AtomicBool,
    pub stage: Lock<Stage>,
    pub head: Lock<Option<Arc<Head>>>,
    pub run: Lock<Run>,
    pub cancel: Cancel,
    pub queue: Queue<Step>,
}

pub enum Kind {
    Session(Box<Session>),
    Connection(Connection),
    Request(Box<Request>),
}

pub struct Object {
    handle: AtomicUsize,
    pub parent: Option<Arc<Object>>,
    /// None once it is closed.
    children: Lock<Option<Vec<Weak<Object>>>>,
    pub kind: Kind,
    pub settings: Lock<Settings>,
    pub told: Lock<Option<Told>>,
    pub context: AtomicUsize,
}

impl Object {
    /// Makes an object and its handle, and tells its maker.
    pub fn make(parent: Option<Arc<Object>>, kind: Kind, settings: Settings, context: usize) -> Result<Arc<Object>, u32> {
        let told = parent.as_ref().and_then(|p| *p.told.lock());
        let object = Arc::new(Object {
            handle: AtomicUsize::new(0),
            parent,
            children: Lock::new(Some(Vec::new())),
            kind,
            settings: Lock::new(settings),
            told: Lock::new(told),
            context: AtomicUsize::new(context),
        });
        let handle = HANDLES.insert(object.clone()).ok_or(INVALID_PARAMETER)?;
        object.handle.store(handle, Ordering::Relaxed);
        let Some(parent) = &object.parent else { return Ok(object) };
        let known = parent.children.lock().as_mut().map(|all| {
            all.retain(|c| c.strong_count() > 0);
            all.push(Arc::downgrade(&object));
        });
        if known.is_none() {
            // It has been closed meanwhile.
            HANDLES.remove(handle);
            return Err(INVALID_HANDLE);
        }
        if !matches!(&object.kind, Kind::Connection(c) if c.hidden) {
            let whose = if context == 0 { parent.context.load(Ordering::Relaxed) } else { context };
            // The size is that of the handle, though a whole
            // INTERNET_ASYNC_RESULT is there.
            parent.tell_as(whose, HANDLE_CREATED, &result(handle, 0), 8);
        }
        Ok(object)
    }

    pub fn handle(&self) -> usize {
        self.handle.load(Ordering::Relaxed)
    }

    /// The session it belongs to; itself for a session.
    pub fn session(&self) -> Result<&Session, u32> {
        match &self.kind {
            Kind::Session(session) => Ok(session),
            _ => self.parent.as_deref().ok_or(INVALID_HANDLE)?.session(),
        }
    }

    pub fn as_request(&self) -> Result<&Request, u32> {
        match &self.kind {
            Kind::Request(request) => Ok(request),
            _ => Err(INCORRECT_HANDLE_TYPE),
        }
    }

    pub fn asynchronous(&self) -> bool {
        self.session().is_ok_and(|s| s.asynchronous)
    }

    /// Tells the callback, if there is one and the handle has a context. No
    /// lock may be held: the program can call back in from there.
    pub fn tell(&self, status: u32, info: &[u8], length: usize) {
        self.tell_as(self.context.load(Ordering::Relaxed), status, info, length);
    }

    fn tell_as(&self, context: usize, status: u32, info: &[u8], length: usize) {
        let told = *self.told.lock();
        if let Some(told) = told
            && context != 0
        {
            let info = if info.is_empty() { core::ptr::null() } else { info.as_ptr() };
            // SAFETY: the program's callback, with what it documents.
            unsafe { (told.callback)(self.handle(), context, status, info, length as u32) };
        }
    }

    /// [`Object::tell`] with a string. Its length counts the NUL, but not in
    /// UTF-16 where `bare` (measured).
    pub fn tell_text(&self, status: u32, text: &str, bare: bool) {
        let wide = self.told.lock().is_some_and(|t| t.wide);
        let (bytes, units): (Vec<u8>, usize) = if wide {
            let units = u16::show(&crate::text::raw(text));
            (units.iter().chain(&[0]).flat_map(|c| c.to_le_bytes()).collect(), units.len())
        } else {
            let bytes = crate::text::raw(text);
            let units = bytes.len();
            ([bytes, [0].into()].concat(), units)
        };
        self.tell(status, &bytes, units + usize::from(!(wide && bare)));
    }

    /// Tells that a call is done which had answered ERROR_IO_PENDING.
    pub fn complete(&self, context: usize, value: usize, error: u32) {
        self.tell_as(context, REQUEST_COMPLETE, &result(value, error), 16);
    }

    /// Tells that the handle is no more.
    pub fn tell_closed(&self) {
        self.tell(HANDLE_CLOSING, &self.handle().to_le_bytes(), 8);
    }
}

/// An INTERNET_ASYNC_RESULT.
fn result(value: usize, error: u32) -> [u8; 16] {
    let mut out = [0; 16];
    out[..8].copy_from_slice(&value.to_le_bytes());
    out[8..12].copy_from_slice(&error.to_le_bytes());
    out
}

/// The object of a handle: ERROR_INVALID_HANDLE without one.
pub fn get(handle: usize) -> Result<Arc<Object>, u32> {
    HANDLES.get(handle).ok_or(INVALID_HANDLE)
}

/// The request of a handle.
pub fn request(handle: usize) -> Result<Arc<Object>, u32> {
    let object = get(handle)?;
    object.as_request()?;
    Ok(object)
}

/// Takes a handle back, and those made with it.
pub fn close(handle: usize) -> Result<(), u32> {
    let object = HANDLES.remove(handle).ok_or(INVALID_HANDLE)?;
    let children = object.children.lock().take().unwrap_or_default();
    for child in children.iter().filter_map(Weak::upgrade) {
        // The program may have closed it from a callback.
        let _ = close(child.handle());
    }
    if let Kind::Session(session) = &object.kind {
        session.pool.clear();
    }
    queue::close(&object);
    if let Some(parent) = &object.parent
        && matches!(&parent.kind, Kind::Connection(c) if c.hidden)
    {
        let _ = close(parent.handle());
    }
    Ok(())
}
