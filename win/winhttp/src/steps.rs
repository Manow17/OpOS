//! What each step of a request does. A step runs on the program's thread or
//! on one of the pool; nothing is locked while it waits or tells news.

use crate::object::*;
use crate::proxies;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::Ordering;
use opos_webclient::ask::{Ask, latin};
use opos_webclient::errors::*;
use opos_webclient::fields::Fields;
use opos_webclient::talk::{News, Talk, Way};

/// WINHTTP_CALLBACK_STATUS_*.
const RESOLVING_NAME: u32 = 0x1;
const NAME_RESOLVED: u32 = 0x2;
const CONNECTING: u32 = 0x4;
const CONNECTED: u32 = 0x8;
const SENDING_REQUEST: u32 = 0x10;
const REQUEST_SENT: u32 = 0x20;
const RECEIVING_RESPONSE: u32 = 0x40;
const RESPONSE_RECEIVED: u32 = 0x80;
const REDIRECT: u32 = 0x4000;

/// A program's buffer.
#[derive(Clone, Copy)]
pub struct Buffer(pub usize, pub usize);

pub enum Step {
    Send,
    Write(Buffer),
    Receive,
    Available,
    Read(Buffer),
}

/// How a step went.
pub enum Done {
    Sent,
    Written(u32),
    Answered,
    Available(u32),
    /// The buffer, and how much of it.
    Read(usize, usize),
    /// It waits its turn.
    Later,
}

/// The answer being read.
#[derive(Default)]
pub struct Run {
    talk: Option<Talk>,
    /// All of the body has been read.
    ended: bool,
}

impl Run {
    pub const fn new() -> Run {
        Run { talk: None, ended: false }
    }

    /// Gives the connection back, if there is one, without waiting for it.
    pub fn let_go(&mut self, object: &Object) {
        if let Some(talk) = self.talk.take() {
            let _ = with_way(object, |way| {
                talk.done(false, way);
                Ok(())
            });
        }
    }
}

/// Runs `f` with what a [`Talk`] needs of this request.
fn with_way<R>(object: &Object, f: impl FnOnce(&Way) -> Result<R, u32>) -> Result<R, u32> {
    let (request, session) = (object.as_request()?, object.session().ok_or(INVALID_HANDLE)?);
    let text = |status: u32, text: &str| {
        let wide: Vec<u8> = text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
        object.tell(status, &wide, wide.len() / 2);
    };
    let news = |news: News| match news {
        News::Resolving(name) => text(RESOLVING_NAME, name),
        News::Resolved(address) => text(NAME_RESOLVED, address),
        News::Connecting(address) => text(CONNECTING, address),
        News::Connected(address) => text(CONNECTED, address),
        News::Sending => object.tell(SENDING_REQUEST, &[], 0),
        News::Sent(n) => object.tell(REQUEST_SENT, &n.to_le_bytes(), 4),
        News::Receiving => object.tell(RECEIVING_RESPONSE, &[], 0),
        News::Received(n) => object.tell(RESPONSE_RECEIVED, &n.to_le_bytes(), 4),
    };
    let times = object.settings.lock().times;
    f(&Way { pool: &session.pool, times, cancel: &request.cancel, news: &news })
}

/// The request's head and what there is of its body. The known fields come
/// in WinHTTP's order, the body's length, the program's own fields, and at
/// the end those that WinHTTP adds by itself.
fn message(object: &Object, ask: &Ask, whole_address: bool) -> Result<Vec<u8>, u32> {
    let session = object.session().ok_or(INVALID_HANDLE)?;
    let mut fields = ask.fields.clone();
    let host = fields.get("Host").map(String::from);
    let mut cookies = fields.get("Cookie").map(String::from);
    let in_parts = fields.get("Transfer-Encoding").is_some();
    let length = fields.get("Content-Length").is_none() && !in_parts && (ask.length > 0 || matches!(ask.verb.as_str(), "POST" | "PUT"));
    fields.remove("Cookie");
    if let Some(host) = &host {
        // However often it was given.
        fields.remove("Host");
        fields.push("Host", host);
    }
    fields.order_request();
    if length {
        fields.put_after_known("Content-Length", &alloc::format!("{}", ask.length));
    }
    if host.is_none() {
        fields.push("Host", &ask.host());
    }
    if let Some(login) = &ask.login
        && fields.get("Authorization").is_none()
    {
        fields.push("Authorization", login);
    }
    if object.settings.lock().disabled & NO_COOKIES == 0
        && let Some(kept) = session.jar.lock().get(&ask.to.host, &ask.target, ask.secure, crate::sys::now())
    {
        cookies = Some(cookies.map_or(kept.clone(), |own| alloc::format!("{own}; {kept}")));
    }
    if let Some(cookies) = cookies {
        fields.push("Cookie", &cookies);
    }
    let address = ask.address();
    let first = alloc::format!("{} {} {}", ask.verb, if whole_address { &address } else { &ask.target }, ask.version);
    let mut out = fields.lines(&first, "\r\n").into_bytes();
    out.extend_from_slice(&ask.body);
    Ok(out)
}

/// Sends what the request asks for.
fn send(object: &Object, way: &Way) -> Result<Talk, u32> {
    let ask = object.as_request()?.ask.lock().clone();
    let server = ask.server()?;
    let proxy = proxies::choose(&object.settings.lock().proxy, &server);
    let message = message(object, &ask, proxy.is_some())?;
    Talk::send(&proxy.unwrap_or(server), ask.message(message), way)
}

/// Reads the answer's head, and keeps its cookies.
fn read_head(object: &Object, talk: &mut Talk, way: &Way) -> Result<Head, u32> {
    talk.head(way)?;
    let text = latin(talk.lines());
    let (first, rest) = text.split_once("\r\n").unwrap_or((&text, ""));
    let mut fields = Fields::new();
    for (name, value) in rest.split("\r\n").filter_map(|l| l.split_once(':')) {
        fields.push(name, value.trim_matches([' ', '\t']));
    }
    fields.order_answer();
    if object.settings.lock().disabled & NO_COOKIES == 0
        && let Some(session) = object.session()
    {
        let (host, target) = {
            let ask = object.as_request()?.ask.lock();
            (ask.to.host.clone(), ask.target.clone())
        };
        let mut jar = session.jar.lock();
        for (_, cookie) in fields.iter().filter(|(n, _)| n.eq_ignore_ascii_case("Set-Cookie")) {
            jar.set(&host, &target, cookie, crate::sys::now());
        }
    }
    Ok(Head { status: talk.status(), first: first.into(), fields })
}

/// The answer, after as many redirects as are allowed.
fn receive(object: &Object, mut talk: Talk, way: &Way) -> Result<(Head, Talk), u32> {
    let request = object.as_request()?;
    let mut redirects = 0;
    loop {
        let head = read_head(object, &mut talk, way)?;
        let (wanted, most) = {
            let settings = object.settings.lock();
            (settings.disabled & NO_REDIRECTS == 0 && settings.redirect_policy != 0, settings.most_redirects)
        };
        let to = head.fields.get("Location").filter(|_| wanted && Ask::redirects(head.status));
        let Some(to) = to else { return Ok((head, talk)) };
        if redirects == most {
            return Err(REDIRECT_FAILED);
        }
        redirects += 1;
        let address = {
            let mut ask = request.ask.lock();
            ask.follow(head.status, to)?;
            ask.address()
        };
        let wide: Vec<u8> = address.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
        object.tell(REDIRECT, &wide, wide.len() / 2);
        talk.done(true, way);
        talk = send(object, way)?;
    }
}

impl Step {
    /// API_*: what a failure is told to belong to.
    pub fn api(&self) -> u64 {
        match self {
            Step::Receive => 1,
            Step::Available => 2,
            Step::Read(_) => 3,
            Step::Write(_) => 4,
            Step::Send => 5,
        }
    }

    pub fn run(self, object: &Arc<Object>) -> Result<Done, u32> {
        let request = object.as_request()?;
        let done = if request.cancel.cancelled() { Err(OPERATION_CANCELLED) } else { with_way(object, |way| self.take(object, request, way)) };
        if done.is_err() {
            *request.stage.lock() = Stage::New;
        }
        done
    }

    fn take(self, object: &Object, request: &Request, way: &Way) -> Result<Done, u32> {
        let talk = || request.run.lock().talk.take().ok_or(INCORRECT_HANDLE_STATE);
        match self {
            Step::Send => {
                *request.head.lock() = None;
                request.run.lock().let_go(object);
                let talk = send(object, way)?;
                *request.run.lock() = Run { talk: Some(talk), ended: false };
                let ask = request.ask.lock();
                let left = if ask.fields.get("Transfer-Encoding").is_some() { u64::MAX } else { ask.length - ask.body.len() as u64 };
                *request.stage.lock() = Stage::Sent { left };
                Ok(Done::Sent)
            }
            Step::Write(Buffer(at, len)) => {
                let mut talk = talk()?;
                // SAFETY: the program's buffer, which it leaves alone until
                // this is done.
                talk.write(unsafe { core::slice::from_raw_parts(at.max(1) as *const u8, len) }, way)?;
                request.run.lock().talk = Some(talk);
                Ok(Done::Written(len as u32))
            }
            Step::Receive => {
                let (head, talk) = receive(object, talk()?, way)?;
                *request.head.lock() = Some(Arc::new(head));
                request.run.lock().talk = Some(talk);
                *request.stage.lock() = Stage::Answered;
                Ok(Done::Answered)
            }
            Step::Available | Step::Read(_) => {
                if request.run.lock().ended {
                    return Ok(match self {
                        Step::Read(Buffer(at, _)) => Done::Read(at, 0),
                        _ => Done::Available(0),
                    });
                }
                let mut talk = talk()?;
                let (done, ended) = match self {
                    Step::Read(Buffer(at, len)) => {
                        // SAFETY: the program's buffer, which it leaves alone
                        // until this is done.
                        let n = talk.read(unsafe { core::slice::from_raw_parts_mut(at.max(1) as *mut u8, len) }, way)?;
                        (Done::Read(at, n), n < len)
                    }
                    _ => {
                        let more = talk.more(way)?;
                        (Done::Available(talk.body.len() as u32), !more)
                    }
                };
                if ended {
                    talk.done(false, way);
                    request.run.lock().ended = true;
                } else {
                    request.run.lock().talk = Some(talk);
                }
                Ok(done)
            }
        }
    }
}

/// What the program wants to be told with its news.
pub fn set_context(object: &Object, context: usize) {
    if context != 0 {
        object.context.store(context, Ordering::Relaxed);
    }
}
