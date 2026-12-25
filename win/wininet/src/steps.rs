//! What each step of a request does. A step runs on the program's thread or
//! on one of the pool; nothing is locked while it waits or tells news.

use crate::message::*;
use crate::object::*;
use crate::queue::at_once;
use crate::sys::{FILE_NOT_FOUND, REDIRECT_NEEDS_CONFIRMATION, now};
use crate::text::raw;
use alloc::string::String;
use alloc::sync::Arc;
use opos_webclient::ask::{Ask, latin};
use opos_webclient::errors::*;
use opos_webclient::fields::Fields;
use opos_webclient::talk::{News, Talk, Way};

/// INTERNET_STATUS_*.
const RESOLVING_NAME: u32 = 10;
const NAME_RESOLVED: u32 = 11;
const CONNECTING: u32 = 20;
const CONNECTED: u32 = 21;
const SENDING_REQUEST: u32 = 30;
const REQUEST_SENT: u32 = 31;
const RECEIVING_RESPONSE: u32 = 40;
const RESPONSE_RECEIVED: u32 = 41;
const REDIRECT: u32 = 110;

/// The most redirects that are followed (measured).
const MOST_REDIRECTS: u32 = 10;

/// A program's buffer: where, how large, and where to say how much came.
/// The program leaves them alone until it is told.
#[derive(Clone, Copy)]
pub struct Buffer {
    pub at: usize,
    pub len: usize,
    pub got: usize,
    /// Only what is there already.
    pub partly: bool,
}

pub enum Step {
    /// The whole request, and its answer's head.
    Send,
    /// The request but for a part of its body.
    Begin,
    /// The answer's head after the body's last part.
    End,
    Read(Buffer),
    /// How much is there, for this DWORD.
    Available(usize),
}

/// The answer being read.
#[derive(Default)]
pub struct Run {
    pub talk: Option<Talk>,
    /// All of the body has been read.
    ended: bool,
}

impl Run {
    pub const fn new() -> Run {
        Run { talk: None, ended: false }
    }
}

/// Runs `f` with what a [`Talk`] needs of this request.
pub fn with_way<R>(object: &Object, f: impl FnOnce(&Way) -> Result<R, u32>) -> Result<R, u32> {
    let (request, session) = (object.as_request()?, object.session()?);
    let news = |news: News| match news {
        News::Resolving(name) => object.tell_text(RESOLVING_NAME, name, true),
        News::Resolved(address) => object.tell_text(NAME_RESOLVED, address, false),
        News::Connecting(address) => object.tell_text(CONNECTING, address, false),
        News::Connected(address) => object.tell_text(CONNECTED, address, false),
        News::Sending => object.tell(SENDING_REQUEST, &[], 0),
        News::Sent(n) => object.tell(REQUEST_SENT, &n.to_le_bytes(), 4),
        News::Receiving => object.tell(RECEIVING_RESPONSE, &[], 0),
        News::Received(n) => object.tell(RESPONSE_RECEIVED, &n.to_le_bytes(), 4),
    };
    let times = object.settings.lock().times;
    f(&Way { pool: &session.pool, times, cancel: &request.cancel, news: &news })
}

/// Sends what the request asks for. HTTPS is refused before anything goes
/// out.
fn transmit(object: &Object, request: &Request, way: &Way) -> Result<Talk, u32> {
    let (server, message) = {
        let mut ask = request.ask.lock();
        let server = ask.server()?;
        let message = message(object, request, &mut ask)?;
        (server, ask.message(message))
    };
    Talk::send(&server, message, way)
}

/// Reads the answer's head, and keeps its cookies.
fn read_head(request: &Request, talk: &mut Talk, way: &Way) -> Result<Head, u32> {
    talk.head(way)?;
    let text = latin(talk.lines());
    let (first, rest) = text.split_once("\r\n").unwrap_or((&text, ""));
    let mut fields = Fields::new();
    for (name, value) in rest.split("\r\n").filter_map(|l| l.split_once(':')) {
        fields.push(name, value.trim_matches([' ', '\t']));
    }
    if request.flags & NO_COOKIES == 0 {
        let ask = request.ask.lock();
        let mut jar = JAR.lock();
        for (_, cookie) in fields.iter().filter(|(n, _)| n.eq_ignore_ascii_case("Set-Cookie")) {
            jar.set(&ask.to.host, &ask.target, cookie, now());
        }
    }
    Ok(Head { status: talk.status(), first: first.into(), fields })
}

/// The Authorization for a server that asks for a name and a password:
/// those of the connection, only for its own server and only as Basic.
fn login(object: &Object, request: &Request, head: &Head) -> Option<String> {
    let (user, password) = {
        let settings = object.settings.lock();
        (settings.user.clone()?, settings.password.clone().unwrap_or_default())
    };
    let Kind::Connection(own) = &object.parent.as_ref()?.kind else { return None };
    let ask = request.ask.lock();
    let basic = |v: &str| v.get(..5).is_some_and(|v| v.eq_ignore_ascii_case("basic"));
    let asked = head.status == 401 && head.fields.iter().any(|(n, v)| n.eq_ignore_ascii_case("WWW-Authenticate") && basic(v));
    let can = request.flags & NO_AUTH == 0 && ask.to == own.server && ask.fields.get("Authorization").is_none() && ask.length == ask.body.len() as u64;
    (asked && can && !user.is_empty()).then(|| alloc::format!("Basic {}", base64(&raw(&alloc::format!("{user}:{password}")))))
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

/// The answer to what was sent, after a login and as many redirects as are
/// allowed. A POST that is sent elsewhere as a POST wants the program's
/// word: ERROR_HTTP_REDIRECT_NEEDS_CONFIRMATION, and sending it once more
/// goes there (measured).
fn receive(object: &Object, request: &Request, mut talk: Talk, way: &Way) -> Result<(), u32> {
    let mut redirects = 0;
    loop {
        let head = Arc::new(read_head(request, &mut talk, way)?);
        if let Some(login) = login(object, request, &head) {
            {
                let mut ask = request.ask.lock();
                if ask.fields.get("Connection").is_none() {
                    ask.fields.push("Connection", "Keep-Alive");
                }
                ask.fields.push("Authorization", &login);
            }
            talk.done(true, way);
            talk = transmit(object, request, way)?;
            continue;
        }
        let wanted = request.flags & NO_AUTO_REDIRECT == 0 && Ask::redirects(head.status);
        let Some(to) = head.fields.get("Location").filter(|_| wanted) else {
            *request.head.lock() = Some(head);
            *request.run.lock() = Run { talk: Some(talk), ended: false };
            return Ok(());
        };
        let refused = if redirects == MOST_REDIRECTS {
            Some(REDIRECT_FAILED)
        } else {
            let mut ask = request.ask.lock();
            ask.follow(head.status, to)?;
            (matches!(head.status, 307 | 308) && !matches!(ask.verb.as_str(), "GET" | "HEAD")).then_some(REDIRECT_NEEDS_CONFIRMATION)
        };
        talk.done(true, way);
        if let Some(error) = refused {
            // This much of the answer is still to be seen.
            *request.head.lock() = Some(head);
            return Err(error);
        }
        redirects += 1;
        let address = request.ask.lock().address();
        object.tell_text(REDIRECT, &address, true);
        talk = transmit(object, request, way)?;
    }
}

/// Writes a DWORD of the program's, if there is one.
fn say(at: usize, n: usize) {
    if at != 0 {
        // SAFETY: the program's DWORD, which it leaves alone until it is
        // told.
        unsafe { (at as *mut u32).write_unaligned(n as u32) };
    }
}

impl Step {
    /// Whether it need not wait: what is to be read is there.
    pub fn ready(&self, request: &Request) -> bool {
        let run = request.run.lock();
        let there = run.talk.as_ref().map_or(0, |t| t.body.len());
        match self {
            Step::Read(buffer) => run.ended || there > 0 && (there >= buffer.len || buffer.partly),
            Step::Available(_) => run.ended || there > 0,
            _ => false,
        }
    }

    pub fn run(self, object: &Object) -> Result<(), u32> {
        let request = object.as_request()?;
        let reads = matches!(self, Step::Read(_) | Step::Available(_));
        let done = if request.cancel.cancelled() { Err(OPERATION_CANCELLED) } else { with_way(object, |way| self.take(object, request, way)) };
        if done.is_err() {
            let seen = !reads && request.head.lock().is_some();
            *request.run.lock() = Run { talk: None, ended: true };
            *request.stage.lock() = if seen { Stage::Answered } else { Stage::Failed };
        }
        done
    }

    fn take(self, object: &Object, request: &Request, way: &Way) -> Result<(), u32> {
        let talk = || request.run.lock().talk.take().ok_or(INCORRECT_HANDLE_STATE);
        match self {
            Step::Send | Step::Begin => {
                *request.head.lock() = None;
                let old = core::mem::take(&mut *request.run.lock());
                if let Some(old) = old.talk {
                    old.done(false, way);
                }
                if (request.flags | object.session()?.flags) & FROM_CACHE != 0 {
                    // Nothing is cached.
                    return Err(FILE_NOT_FOUND);
                }
                let talk = transmit(object, request, way)?;
                if matches!(self, Step::Send) {
                    receive(object, request, talk, way)?;
                    *request.stage.lock() = Stage::Answered;
                } else {
                    request.run.lock().talk = Some(talk);
                    let ask = request.ask.lock();
                    let left = if ask.fields.get("Transfer-Encoding").is_some() { u64::MAX } else { ask.length - ask.body.len() as u64 };
                    *request.stage.lock() = Stage::Sent { left };
                }
            }
            Step::End => {
                receive(object, request, talk()?, way)?;
                *request.stage.lock() = Stage::Answered;
            }
            Step::Read(_) | Step::Available(_) if request.run.lock().ended => match self {
                Step::Read(buffer) => say(buffer.got, 0),
                Step::Available(at) => say(at, 0),
                _ => {}
            },
            Step::Read(buffer) => {
                let mut talk = talk()?;
                // SAFETY: the program's buffer, which it leaves alone until
                // it is told.
                let to = unsafe { core::slice::from_raw_parts_mut(buffer.at.max(1) as *mut u8, buffer.len) };
                let wanted = if buffer.partly && talk.more(way)? { talk.body.len().min(to.len()) } else { to.len() };
                let n = talk.read(&mut to[..wanted], way)?;
                say(buffer.got, n);
                keep(request, talk, n < wanted, way);
            }
            Step::Available(at) => {
                let mut talk = talk()?;
                let more = talk.more(way)?;
                say(at, talk.body.len());
                keep(request, talk, !more, way);
            }
        }
        Ok(())
    }
}

/// Puts the answer back, or gives its connection back at its end.
fn keep(request: &Request, talk: Talk, ended: bool, way: &Way) {
    if ended {
        talk.done(false, way);
        request.run.lock().ended = true;
    } else {
        request.run.lock().talk = Some(talk);
    }
}

/// Sends a further part of the body: at once, also in an asynchronous
/// session, as Windows does.
pub fn write(object: &Object, data: &[u8]) -> Result<(), u32> {
    let request = object.as_request()?;
    at_once(object, || {
        let mut talk = request.run.lock().talk.take().ok_or(INCORRECT_HANDLE_STATE)?;
        let done = with_way(object, |way| talk.write(data, way));
        if done.is_ok() {
            request.run.lock().talk = Some(talk);
        } else {
            *request.stage.lock() = Stage::Failed;
        }
        done
    })
}
