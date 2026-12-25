//! A request sent and its answer read, over a connection that is kept for
//! the next request when the server allows it (RFC 9112 section 9).

use crate::errors::*;
use crate::lock::Lock;
use crate::wire::{By, Cancel, Wire, resolve, ticks};
use alloc::string::String;
use alloc::vec::Vec;
use opos_http::{Limits, Parser};

/// The most connections that are kept, and for how long.
const KEPT: usize = 32;
const KEPT_MS: u64 = 60_000;
/// The most that is read of an answer nobody wants, to keep its connection,
/// and for how long in all.
const DRAINED: usize = 256 * 1024;
const DRAINED_MS: u32 = 2000;
/// How much is received at once.
const PIECE: usize = 8192;

/// A server.
#[derive(Clone, PartialEq, Eq)]
pub struct Server {
    pub host: String,
    pub port: u16,
}

/// Connections nobody is using.
#[derive(Default)]
pub struct Pool(Lock<Vec<(Server, Wire, u64)>>);

impl Pool {
    pub const fn new() -> Pool {
        Pool(Lock::new(Vec::new()))
    }

    fn take(&self, to: &Server) -> Option<Wire> {
        let now = ticks();
        let mut all = self.0.lock();
        all.retain(|(_, _, since)| now - since < KEPT_MS);
        while let Some(at) = all.iter().rposition(|(s, _, _)| s == to) {
            let (_, wire, _) = all.remove(at);
            if wire.quiet() {
                return Some(wire);
            }
        }
        None
    }

    fn keep(&self, to: &Server, wire: Wire) {
        let mut all = self.0.lock();
        if all.len() == KEPT {
            all.remove(0);
        }
        all.push((to.clone(), wire, ticks()));
    }

    /// Closes them all.
    pub fn clear(&self) {
        self.0.lock().clear();
    }
}

/// How long the steps may take, in milliseconds; 0 and -1 are no limit.
#[derive(Clone, Copy)]
pub struct Times {
    pub resolve: u32,
    pub connect: u32,
    pub send: u32,
    pub receive: u32,
    /// All of an answer's head.
    pub answer: u32,
}

/// What happens on the way, for the DLLs' callbacks.
pub enum News<'a> {
    Resolving(&'a str),
    /// The address.
    Resolved(&'a str),
    Connecting(&'a str),
    Connected(&'a str),
    Sending,
    Sent(u32),
    Receiving,
    Received(u32),
}

/// What every step needs.
pub struct Way<'a> {
    pub pool: &'a Pool,
    pub times: Times,
    pub cancel: &'a Cancel,
    pub news: &'a dyn Fn(News),
}

impl Way<'_> {
    /// Nothing more is done once the request is cancelled.
    fn going_on(&self) -> Result<(), u32> {
        if self.cancel.cancelled() { Err(OPERATION_CANCELLED) } else { Ok(()) }
    }
}

/// How much of a body is to come when nobody can tell.
pub const UNKNOWN: u64 = u64::MAX;

/// A request as it is sent.
pub struct Message {
    /// Its head, and as much of its body as there is.
    pub bytes: Vec<u8>,
    /// How much of its body is still to come, or [`UNKNOWN`].
    pub owed: u64,
    /// It may be sent twice: it is complete, and asks for nothing that would
    /// then happen twice.
    pub again: bool,
    /// It is a HEAD, whose answer has no body.
    pub to_head: bool,
}

/// A request that has been sent, and what has come of its answer.
pub struct Talk {
    to: Server,
    wire: Wire,
    /// How much of the request's body the server still waits for. Until it
    /// has all of it, it would take another request for the rest.
    owed: u64,
    /// The connection had carried another request before.
    old: bool,
    /// The request, to send it again when an old connection turns out to be
    /// closed; empty when it must not be sent twice.
    message: Vec<u8>,
    parser: Parser,
    /// What came and is not parsed.
    rest: Vec<u8>,
    /// What has come of the body and was not taken.
    pub body: Vec<u8>,
    /// The connection ended before the body did.
    pub cut: bool,
}

fn open(to: &Server, way: &Way) -> Result<Wire, u32> {
    (way.news)(News::Resolving(&to.host));
    way.going_on()?;
    let found = resolve(&to.host, to.port)?;
    way.going_on()?;
    (way.news)(News::Resolved(&found[0].text()));
    let mut last = CANNOT_CONNECT;
    for address in &found {
        let text = address.text();
        (way.news)(News::Connecting(&text));
        match Wire::connect(address, By::after(way.times.connect), way.cancel) {
            Ok(wire) => {
                (way.news)(News::Connected(&text));
                return Ok(wire);
            }
            Err(OPERATION_CANCELLED) => return Err(OPERATION_CANCELLED),
            Err(error) => last = error,
        }
    }
    Err(last)
}

fn say(wire: &Wire, data: &[u8], way: &Way) -> Result<(), u32> {
    way.going_on()?;
    (way.news)(News::Sending);
    wire.send(data, way.times.send, way.cancel)?;
    (way.news)(News::Sent(data.len() as u32));
    // Closed as that was told: the call fails all the same (whsend.c).
    way.going_on()
}

impl Talk {
    /// Sends a request.
    pub fn send(to: &Server, message: Message, way: &Way) -> Result<Talk, u32> {
        let Message { bytes: message, owed, again, to_head } = message;
        let parser = Parser::new(Limits::with_body(u64::MAX));
        let parser = if to_head { parser.without_body() } else { parser };
        let kept = way.pool.take(to);
        let old = kept.is_some();
        let mut wire = match kept {
            Some(wire) => wire,
            None => open(to, way)?,
        };
        match say(&wire, &message, way) {
            Err(CONNECTION_ERROR) if old && again => {
                wire = open(to, way)?;
                say(&wire, &message, way)?;
            }
            other => other?,
        }
        Ok(Talk { to: to.clone(), wire, owed, old, message: if old && again { message } else { Vec::new() }, parser, rest: Vec::new(), body: Vec::new(), cut: false })
    }

    /// Sends a further part of the body.
    pub fn write(&mut self, data: &[u8], way: &Way) -> Result<(), u32> {
        say(&self.wire, data, way)?;
        if self.owed != UNKNOWN {
            self.owed = self.owed.checked_sub(data.len() as u64).unwrap_or(UNKNOWN);
        }
        Ok(())
    }

    /// Reads the answer's head.
    pub fn head(&mut self, way: &Way) -> Result<(), u32> {
        let by = By::after(way.times.answer);
        while self.parser.head().is_none() {
            if self.rest.is_empty() {
                let got = self.receive(by, way);
                if got == Err(CONNECTION_ERROR) && self.old && !self.parser.started() && !self.message.is_empty() {
                    // The server had given it up before the request came.
                    // (One that ends it in good order has read the request:
                    // an error, measured with whasync.c.)
                    self.old = false;
                    self.wire = open(&self.to, way)?;
                    say(&self.wire, &core::mem::take(&mut self.message), way)?;
                    continue;
                }
                if got? == 0 {
                    return Err(INVALID_SERVER_RESPONSE);
                }
            }
            self.parse()?;
        }
        self.message = Vec::new();
        Ok(())
    }

    fn receive(&mut self, by: By, way: &Way) -> Result<usize, u32> {
        way.going_on()?;
        (way.news)(News::Receiving);
        let mut piece = [0u8; PIECE];
        let n = self.wire.receive(&mut piece, by.or(By::after(way.times.receive)), way.cancel)?;
        if n > 0 {
            (way.news)(News::Received(n as u32));
        }
        self.rest.extend_from_slice(&piece[..n]);
        Ok(n)
    }

    /// Parses what has come, up to the head's end or one piece of the body.
    fn parse(&mut self) -> Result<(), u32> {
        let mut data = &self.rest[..];
        let headless = self.parser.head().is_none();
        while !data.is_empty() && self.body.is_empty() && !self.parser.done() && !(headless && self.parser.head().is_some()) {
            self.parser.step(&mut data).map_err(|_| INVALID_SERVER_RESPONSE)?;
            self.body.append(&mut self.parser.take_body());
        }
        let used = self.rest.len() - data.len();
        self.rest.drain(..used);
        Ok(())
    }

    /// The status line and fields as they came, once [`Talk::head`] is done.
    pub fn lines(&self) -> &[u8] {
        self.parser.head().unwrap_or_default()
    }

    pub fn status(&self) -> u16 {
        self.parser.status()
    }

    /// Waits until some of the body is there; false at its end.
    pub fn more(&mut self, way: &Way) -> Result<bool, u32> {
        self.more_by(By::after(0), way)
    }

    fn more_by(&mut self, by: By, way: &Way) -> Result<bool, u32> {
        loop {
            if !self.body.is_empty() {
                return Ok(true);
            }
            if self.parser.done() || self.cut {
                return Ok(false);
            }
            if self.rest.is_empty() {
                match self.receive(by, way) {
                    Ok(0) | Err(CONNECTION_ERROR) => {
                        self.cut = self.parser.eof().is_err();
                        continue;
                    }
                    other => other?,
                };
            }
            self.parse()?;
        }
    }

    /// Fills `into` with the body, or as much as there is.
    pub fn read(&mut self, into: &mut [u8], way: &Way) -> Result<usize, u32> {
        let mut have = 0;
        while have < into.len() && self.more(way)? {
            let n = self.body.len().min(into.len() - have);
            into[have..have + n].copy_from_slice(&self.body[..n]);
            self.body.drain(..n);
            have += n;
        }
        Ok(have)
    }

    /// Lets go of the answer; the connection is kept if it can be, for which
    /// a little more of the body is read if `wait`, but never waited for
    /// otherwise.
    pub fn done(mut self, wait: bool, way: &Way) {
        if self.owed != 0 || !self.parser.persistent() {
            return;
        }
        let (mut left, by) = (DRAINED, By::after(DRAINED_MS));
        let quiet = Way { news: &|_| {}, ..*way };
        while wait && left > 0 {
            left = left.saturating_sub(self.body.len().max(1));
            self.body.clear();
            if !self.more_by(by, &quiet).unwrap_or(false) {
                break;
            }
        }
        if self.parser.done() && self.rest.is_empty() {
            way.pool.keep(&self.to, self.wire);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    const TIMES: Times = Times { resolve: 0, connect: 5000, send: 5000, receive: 5000, answer: 5000 };

    /// A server on this computer for as many connections as there are
    /// scripts; each script answers its requests one by one, and closes.
    fn serve(scripts: Vec<Vec<&'static [u8]>>) -> (Server, std::thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let to = Server { host: "127.0.0.1".into(), port: listener.local_addr().unwrap().port() };
        let read = |s: &mut TcpStream| {
            let (mut text, mut byte) = (Vec::new(), [0]);
            while !text.ends_with(b"\r\n\r\n") && s.read(&mut byte).unwrap_or(0) == 1 {
                text.push(byte[0]);
            }
            String::from_utf8(text).unwrap()
        };
        let thread = std::thread::spawn(move || {
            let mut asked = Vec::new();
            for script in scripts {
                let (mut s, _) = listener.accept().unwrap();
                for answer in script {
                    asked.push(read(&mut s));
                    s.write_all(answer).unwrap();
                }
            }
            asked
        });
        (to, thread)
    }

    fn message(text: &str, owed: u64) -> Message {
        Message { bytes: text.as_bytes().to_vec(), owed, again: owed == 0, to_head: false }
    }

    fn ask(to: &Server, text: &str, way: &Way) -> Result<(u16, Vec<u8>, bool), u32> {
        let mut talk = Talk::send(to, message(text, 0), way)?;
        talk.head(way)?;
        let mut body = vec![0; 100];
        let n = talk.read(&mut body, way)?;
        body.truncate(n);
        let got = (talk.status(), body, talk.cut);
        talk.done(true, way);
        Ok(got)
    }

    #[test]
    fn connections_are_kept_and_replaced() {
        let ok: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok";
        let (to, server) = serve(vec![vec![ok, ok], vec![b"HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 404 No\r\n\r\nto the end"], vec![b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nshort"], vec![b"what?"], vec![b""]]);
        let (pool, cancel, told) = (Pool::new(), Cancel::new().unwrap(), Mutex::new(Vec::new()));
        let way = Way { pool: &pool, times: TIMES, cancel: &cancel, news: &|n| if let News::Connected(at) = n { told.lock().unwrap().push(at.to_string()) } };
        assert_eq!(ask(&to, "GET 1\r\n\r\n", &way), Ok((200, b"ok".to_vec(), false)));
        assert_eq!(ask(&to, "GET 2\r\n\r\n", &way), Ok((200, b"ok".to_vec(), false)));
        assert_eq!(told.lock().unwrap().len(), 1);
        std::thread::sleep(Duration::from_millis(50));
        // The server has closed it by now.
        assert_eq!(ask(&to, "GET 3\r\n\r\n", &way), Ok((404, b"to the end".to_vec(), false)));
        assert_eq!(ask(&to, "GET 4\r\n\r\n", &way), Ok((200, b"short".to_vec(), true)));
        assert_eq!(ask(&to, "GET 5\r\n\r\n", &way), Err(INVALID_SERVER_RESPONSE));
        assert_eq!(ask(&to, "GET 6\r\n\r\n", &way), Err(INVALID_SERVER_RESPONSE));
        assert_eq!(told.lock().unwrap()[..], ["127.0.0.1"; 5]);
        assert_eq!(server.join().unwrap(), ["GET 1\r\n\r\n", "GET 2\r\n\r\n", "GET 3\r\n\r\n", "GET 4\r\n\r\n", "GET 5\r\n\r\n", "GET 6\r\n\r\n"]);
    }

    const OK: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok";

    /// A kept connection that the server closes in answer to a request: it
    /// has read it, so it is not asked again.
    #[test]
    fn a_connection_closed_as_the_answer() {
        let (to, server) = serve(vec![vec![OK, b""]]);
        let (pool, cancel) = (Pool::new(), Cancel::new().unwrap());
        let way = Way { pool: &pool, times: TIMES, cancel: &cancel, news: &|_| {} };
        assert_eq!(ask(&to, "GET 1\r\n\r\n", &way), Ok((200, b"ok".to_vec(), false)));
        assert_eq!(ask(&to, "GET 2\r\n\r\n", &way), Err(INVALID_SERVER_RESPONSE));
        assert_eq!(server.join().unwrap(), ["GET 1\r\n\r\n", "GET 2\r\n\r\n"]);
    }

    /// The server answers before it has the whole body: what comes next on
    /// this connection would be the rest of it.
    #[test]
    fn a_body_is_owed() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let to = Server { host: "127.0.0.1".into(), port: listener.local_addr().unwrap().port() };
        std::thread::spawn(move || {
            for s in listener.incoming() {
                let mut s = s.unwrap();
                s.write_all(OK).unwrap();
                std::thread::spawn(move || std::io::copy(&mut s, &mut std::io::sink()));
            }
        });
        let (pool, cancel) = (Pool::new(), Cancel::new().unwrap());
        let way = Way { pool: &pool, times: TIMES, cancel: &cancel, news: &|_| {} };
        for (owed, written, kept) in [(100, 50, 0), (UNKNOWN, 50, 0), (50, 60, 0), (50, 50, 1)] {
            let mut talk = Talk::send(&to, message("POST\r\n\r\n", owed), &way).unwrap();
            talk.write(&[b'x'; 60][..written], &way).unwrap();
            talk.head(&way).unwrap();
            talk.done(true, &way);
            assert_eq!(pool.0.lock().len(), kept, "{written} of {owed}");
        }
    }

    /// An answer nobody wants, a byte now and then.
    #[test]
    fn draining_ends() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let to = Server { host: "127.0.0.1".into(), port: listener.local_addr().unwrap().port() };
        std::thread::spawn(move || {
            for kind in ["", "Connection: close\r\n"] {
                let (mut s, _) = listener.accept().unwrap();
                write!(s, "HTTP/1.1 302 Found\r\n{kind}Content-Length: 1000\r\n\r\n").unwrap();
                while s.write_all(b"x").is_ok() {
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        });
        let (pool, cancel) = (Pool::new(), Cancel::new().unwrap());
        let way = Way { pool: &pool, times: TIMES, cancel: &cancel, news: &|_| {} };
        for most in [4000, 1000] {
            let mut talk = Talk::send(&to, message("GET\r\n\r\n", 0), &way).unwrap();
            talk.head(&way).unwrap();
            let start = Instant::now();
            talk.done(true, &way);
            assert!(start.elapsed() < Duration::from_millis(most), "{:?}", start.elapsed());
        }
        assert!(pool.0.lock().is_empty());
    }

    /// Cancelled while it connects: nothing is sent, and nothing told.
    #[test]
    fn nothing_is_sent_once_cancelled() {
        let (to, server) = serve(vec![vec![OK], vec![OK]]);
        let (pool, cancel, sent) = (Pool::new(), Cancel::new().unwrap(), Mutex::new(0));
        let news = |n: News| match n {
            News::Connected(_) => cancel.cancel(),
            News::Sending | News::Sent(_) => *sent.lock().unwrap() += 1,
            _ => {}
        };
        let way = Way { pool: &pool, times: TIMES, cancel: &cancel, news: &news };
        assert_eq!(ask(&to, "GET 1\r\n\r\n", &way), Err(OPERATION_CANCELLED));
        assert_eq!(*sent.lock().unwrap(), 0);
        let way = Way { cancel: &Cancel::new().unwrap(), news: &|_| {}, ..way };
        assert_eq!(ask(&to, "GET 2\r\n\r\n", &way), Ok((200, b"ok".to_vec(), false)));
        assert_eq!(server.join().unwrap(), ["", "GET 2\r\n\r\n"]);
    }

    #[test]
    fn waits_end() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let to = Server { host: "127.0.0.1".into(), port: listener.local_addr().unwrap().port() };
        let (pool, cancel) = (Pool::new(), Cancel::new().unwrap());
        let start = Instant::now();
        let way = Way { pool: &pool, times: Times { receive: 200, ..TIMES }, cancel: &cancel, news: &|_| {} };
        assert_eq!(ask(&to, "GET 1\r\n\r\n", &way), Err(TIMEOUT));
        assert!(start.elapsed() >= Duration::from_millis(190));
        std::thread::scope(|s| {
            s.spawn(|| {
                std::thread::sleep(Duration::from_millis(100));
                cancel.cancel();
            });
            let way = Way { times: TIMES, ..way };
            assert_eq!(ask(&to, "GET 1\r\n\r\n", &way), Err(OPERATION_CANCELLED));
        });
        assert!(start.elapsed() < Duration::from_secs(4));
        drop(listener);
        let way = Way { cancel: &Cancel::new().unwrap(), times: TIMES, ..way };
        assert_eq!(ask(&to, "GET 1\r\n\r\n", &way), Err(CANNOT_CONNECT));
    }
}
