//! `opos-http`: a small HTTP/1.1 client, written from RFC 9110 and RFC
//! 9112 (nothing taken from another implementation), for the App Store's
//! downloads.
//!
//! * [`Url`]: `http://host[:port]/path` URLs (RFC 3986's syntax for them;
//!   no user information, no fragments sent), and references resolved
//!   against them (redirects' `Location`).
//! * [`request`]: a GET request (RFC 9112 section 3): the target, `Host`,
//!   `Connection: close` and `Accept-Encoding: identity` (the client
//!   decodes no content codings).
//! * [`Parser`]: a response read as hostile input, byte by byte as it
//!   arrives: the status line, header fields (at most [`Limits::head`]
//!   bytes and [`Limits::lines`] lines; obsolete line folding, a space
//!   before the colon and bad characters refused), interim 1xx responses
//!   skipped, and the body framed as section 6.3 says: none for 204 and
//!   304, `Transfer-Encoding: chunked` (chunk sizes, extensions and
//!   trailers bounded like the head), `Content-Length` (one value; a list
//!   of the same value accepted, different values refused), or the rest
//!   of the connection. A response with both `Transfer-Encoding` and
//!   `Content-Length`, or another transfer coding, is refused (a client
//!   that reads it some other way than the server meant is how responses
//!   are smuggled). No body may be longer than [`Limits::body`].
//! * [`get`]: the whole exchange over a [`Connector`] (whatever opens a
//!   connection: the store's runs over Winsock, the tests' are scripted):
//!   one request per connection, redirects (301, 302, 303, 307, 308)
//!   followed five times at most and only on the same host and port,
//!   any other status than 200 an error. The whole exchange, redirects
//!   included, must end by a deadline ([`Limits::time_ms`]), so a server
//!   that sends a byte now and then cannot hold a download for ever.
//!
//! The crate does no I/O and keeps no clock of its own: each receive's
//! timeout belongs to the connection (the store sets one on every
//! receive), and the deadline is read on the connection's clock
//! ([`Connection::now_ms`]). There is no TLS:
//! the store checks every byte it downloads against a signature, so
//! plain HTTP cannot change what it installs; HTTPS comes with TLS (see
//! ARCHITECTURE.md, networking's "Out of scope").

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::boxed::Box;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

/// Why a download failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The URL is not one this client takes; the text says why.
    BadUrl(&'static str),
    /// The connection could not be made, or failed; the text is the
    /// transport's.
    Connection(String),
    /// The response breaks HTTP's rules; the text says which.
    Malformed(&'static str),
    /// The head (status line and fields) or a chunk's line is longer than
    /// the limits allow.
    HeadTooLarge,
    /// The body is longer than the limit (or than its catalogue entry).
    BodyTooLarge,
    /// The connection closed before the response ended.
    Truncated,
    /// A final status other than 200 (redirects aside).
    Status(u16),
    /// A redirect to another host or port, or to a URL this client does
    /// not take.
    RedirectElsewhere(String),
    /// More than [`MAX_REDIRECTS`] redirects.
    TooManyRedirects,
    /// The response had not ended by the deadline.
    TimedOut,
}

impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Error::BadUrl(why) => write!(f, "bad URL: {why}"),
            Error::Connection(why) => write!(f, "connection failed: {why}"),
            Error::Malformed(why) => write!(f, "malformed response: {why}"),
            Error::HeadTooLarge => f.write_str("the response's header is too large"),
            Error::BodyTooLarge => f.write_str("the response is larger than expected"),
            Error::Truncated => f.write_str("the connection closed before the response ended"),
            Error::Status(s) => write!(f, "the server answered {s}"),
            Error::RedirectElsewhere(u) => write!(f, "redirected to another server ({u})"),
            Error::TooManyRedirects => f.write_str("too many redirects"),
            Error::TimedOut => f.write_str("the server took too long"),
        }
    }
}

/// Redirects followed at most.
pub const MAX_REDIRECTS: usize = 5;

/// What a response may hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Bytes of a head (status line and fields, or a chunked body's
    /// trailer).
    pub head: usize,
    /// Lines of a head.
    pub lines: usize,
    /// Bytes of the body.
    pub body: u64,
    /// Milliseconds the whole exchange may take, redirects included.
    pub time_ms: u64,
}

impl Limits {
    /// 64 KiB and 100 lines of head (ARCHITECTURE.md's limits), a body of
    /// at most `body` bytes, and a minute plus the time `body` bytes take
    /// at 64 KB/s (70 minutes for the largest package).
    pub const fn with_body(body: u64) -> Limits {
        Limits { head: 64 * 1024, lines: 100, body, time_ms: 60_000 + body / 64 }
    }
}

/// An `http:` URL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Url {
    /// The host as written (a name, an IPv4 address, or an IPv6 address
    /// without its brackets), lower-cased.
    pub host: String,
    pub port: u16,
    /// The path and query, starting with `/`.
    pub target: String,
}

fn is_unreserved_or_sub(c: u8) -> bool {
    c.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=:@/?%".contains(&c)
}

impl Url {
    /// Parses `http://host[:port][/path][?query][#fragment]` (the
    /// fragment is dropped).
    pub fn parse(s: &str) -> Result<Url, Error> {
        let rest = match s.get(..7) {
            Some(p) if p.eq_ignore_ascii_case("http://") => &s[7..],
            _ => return Err(Error::BadUrl("only http: URLs")),
        };
        let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let (authority, mut path) = rest.split_at(end);
        if authority.contains('@') {
            return Err(Error::BadUrl("user information in the URL"));
        }
        let (host, port) = if let Some(r) = authority.strip_prefix('[') {
            let close = r.find(']').ok_or(Error::BadUrl("unclosed IPv6 address"))?;
            let host = &r[..close];
            if host.is_empty() || !host.bytes().all(|c| c.is_ascii_hexdigit() || c == b':' || c == b'.') {
                return Err(Error::BadUrl("bad IPv6 address"));
            }
            (host, &r[close + 1..])
        } else {
            match authority.find(':') {
                Some(i) => (&authority[..i], &authority[i..]),
                None => (authority, ""),
            }
        };
        let port = match port {
            "" | ":" => 80,
            p => {
                let digits = p.strip_prefix(':').ok_or(Error::BadUrl("bad port"))?;
                if digits.is_empty() || digits.len() > 5 || !digits.bytes().all(|c| c.is_ascii_digit()) {
                    return Err(Error::BadUrl("bad port"));
                }
                match digits.parse::<u32>() {
                    Ok(v) if (1..=65535).contains(&v) => v as u16,
                    _ => return Err(Error::BadUrl("bad port")),
                }
            }
        };
        if host.is_empty() || host.len() > 255 {
            return Err(Error::BadUrl("no host"));
        }
        if !authority.starts_with('[') && !host.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'.') {
            return Err(Error::BadUrl("bad host name"));
        }
        if let Some(i) = path.find('#') {
            path = &path[..i];
        }
        if !path.bytes().all(is_unreserved_or_sub) {
            return Err(Error::BadUrl("characters a URL may not hold"));
        }
        let target = if path.starts_with('/') { path.to_string() } else { format!("/{path}") };
        Ok(Url { host: host.to_ascii_lowercase(), port, target })
    }

    /// The URL a reference (a redirect's `Location`) names, relative to
    /// this one: absolute, absolute-path (`/x`) or relative-path (`x`,
    /// beside this URL's last segment). Scheme-relative references and
    /// other schemes are taken as given (and so refused as elsewhere or
    /// bad).
    pub fn join(&self, reference: &str) -> Result<Url, Error> {
        let r = reference.trim();
        // A scheme (RFC 3986 section 3.1) ends at a colon before any `/`,
        // `?` or `#`; a colon after them is the path's or the query's.
        let head = &r[..r.find(['/', '?', '#']).unwrap_or(r.len())];
        if let Some((scheme, _)) = head.split_once(':') {
            let mut c = scheme.bytes();
            if c.next().is_some_and(|b| b.is_ascii_alphabetic()) && c.all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(&b)) {
                return Url::parse(r);
            }
        }
        if r.starts_with("//") {
            return Url::parse(&format!("http:{r}"));
        }
        let path = if r.starts_with('/') {
            r.to_string()
        } else {
            let base = self.target.split(['?', '#']).next().unwrap_or("/");
            let dir = &base[..base.rfind('/').map_or(0, |i| i + 1)];
            format!("{dir}{r}")
        };
        Url::parse(&format!("http://{}{path}", self.authority()))
    }

    /// `host[:port]` as the Host field gives it (the port left out when
    /// it is 80).
    pub fn authority(&self) -> String {
        let host = if self.host.contains(':') { format!("[{}]", self.host) } else { self.host.clone() };
        if self.port == 80 { host } else { format!("{host}:{}", self.port) }
    }
}

impl core::fmt::Display for Url {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "http://{}{}", self.authority(), self.target)
    }
}

/// The GET request for `url` (RFC 9112 section 3).
pub fn request(url: &Url) -> Vec<u8> {
    format!(
        "GET {} HTTP/1.1\r\nHost: {}\r\nUser-Agent: OpOS-Store/1.0\r\nAccept: */*\r\nAccept-Encoding: identity\r\nConnection: close\r\n\r\n",
        url.target,
        url.authority()
    )
    .into_bytes()
}

/// A response once its head and body are read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    /// Field names lower-cased, values with surrounding white space
    /// removed, in order.
    pub fields: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Response {
    /// The first value of field `name` (lower case).
    pub fn field(&self, name: &str) -> Option<&str> {
        self.fields.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }
}

/// How the body is framed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Framing {
    None,
    Length(u64),
    Chunked,
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// Reading the head; the bytes so far are in `line`/`head_bytes`.
    Head,
    /// Body bytes left of a Content-Length body.
    Length(u64),
    /// Reading a chunk's size line.
    ChunkSize,
    /// Bytes left of a chunk's data.
    ChunkData(u64),
    /// The CRLF after a chunk's data.
    ChunkEnd,
    /// Trailer lines after the last chunk.
    Trailer,
    /// Everything up to the end of the connection.
    Close,
    Done,
}

/// A response read as it arrives.
pub struct Parser {
    limits: Limits,
    state: State,
    /// The line being read.
    line: Vec<u8>,
    head_bytes: usize,
    head_lines: usize,
    status: u16,
    fields: Vec<(String, String)>,
    /// What has come of the body and was not taken.
    body: Vec<u8>,
    /// How much has come of it in all.
    got: u64,
    /// The body's length when the head gave it.
    expected: Option<u64>,
    /// The status line and the field lines, each with a CRLF.
    head: Vec<u8>,
    /// The request was a HEAD: whatever the head says, no body follows.
    bodiless: bool,
    /// The body goes on to the end of the connection.
    to_close: bool,
}

impl Parser {
    pub fn new(limits: Limits) -> Parser {
        Parser { limits, state: State::Head, line: Vec::new(), head_bytes: 0, head_lines: 0, status: 0, fields: Vec::new(), body: Vec::new(), got: 0, expected: None, head: Vec::new(), bodiless: false, to_close: false }
    }

    /// For the answer to a HEAD request, which has no body.
    pub fn without_body(self) -> Parser {
        Parser { bodiless: true, ..self }
    }

    /// The final response's status line and fields as they came, a line
    /// each, once they are read.
    pub fn head(&self) -> Option<&[u8]> {
        (self.state != State::Head).then_some(&self.head)
    }

    /// The first value of field `name` (lower case) in the head.
    pub fn field(&self, name: &str) -> Option<&str> {
        self.fields.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }

    /// Whether the connection can carry another request once this response
    /// has ended (RFC 9112 section 9.3).
    pub fn persistent(&self) -> bool {
        let says = |what: &str| self.fields.iter().filter(|(n, _)| n == "connection").flat_map(|(_, v)| v.split(',')).any(|v| v.trim().eq_ignore_ascii_case(what));
        !self.to_close && !says("close") && (self.head.starts_with(b"HTTP/1.1") || says("keep-alive"))
    }

    /// Whether anything of a response has come.
    pub fn started(&self) -> bool {
        self.state != State::Head || self.head_bytes > 0
    }

    /// Takes what has come of the body since the last time.
    pub fn take_body(&mut self) -> Vec<u8> {
        core::mem::take(&mut self.body)
    }

    /// Whether the response has ended.
    pub fn done(&self) -> bool {
        self.state == State::Done
    }

    /// The body's bytes so far, and its length when known.
    pub fn progress(&self) -> (u64, Option<u64>) {
        (self.got, self.expected)
    }

    /// The status once the head is read (0 before).
    pub fn status(&self) -> u16 {
        if self.state == State::Head { 0 } else { self.status }
    }

    /// Takes the next bytes from the connection. Bytes after the end of
    /// the response are an error (one request per connection, and the
    /// server said where it ends).
    pub fn feed(&mut self, mut data: &[u8]) -> Result<(), Error> {
        while !data.is_empty() {
            self.step(&mut data)?;
        }
        Ok(())
    }

    /// [`feed`](Parser::feed) for one line or one piece of the body, taken
    /// off the front of `data`.
    pub fn step(&mut self, data: &mut &[u8]) -> Result<(), Error> {
        if !data.is_empty() {
            match self.state {
                State::Done => return Err(Error::Malformed("data after the end of the response")),
                State::Head | State::ChunkSize | State::ChunkEnd | State::Trailer => {
                    let Some(line) = self.take_line(data)? else { return Ok(()) };
                    if self.state == State::Head && !line.is_empty() {
                        self.head.extend_from_slice(&line);
                        self.head.extend_from_slice(b"\r\n");
                    }
                    let chunk_line = matches!(self.state, State::ChunkSize | State::ChunkEnd);
                    self.on_line(&line)?;
                    if chunk_line {
                        // Each chunk's lines are bounded on their own; the
                        // trailer's count from its start.
                        self.head_bytes = 0;
                        self.head_lines = 0;
                    }
                }
                State::Length(left) => {
                    let n = (data.len() as u64).min(left) as usize;
                    self.push_body(&data[..n])?;
                    *data = &data[n..];
                    self.state = if left - n as u64 == 0 { State::Done } else { State::Length(left - n as u64) };
                }
                State::ChunkData(left) => {
                    let n = (data.len() as u64).min(left) as usize;
                    self.push_body(&data[..n])?;
                    *data = &data[n..];
                    self.state = if left - n as u64 == 0 { State::ChunkEnd } else { State::ChunkData(left - n as u64) };
                }
                State::Close => {
                    self.push_body(data)?;
                    *data = &[];
                }
            }
        }
        Ok(())
    }

    /// The connection has closed: ends a body read to the close, and is
    /// an error anywhere else before the end.
    pub fn eof(&mut self) -> Result<(), Error> {
        match self.state {
            State::Done => Ok(()),
            State::Close => {
                self.state = State::Done;
                Ok(())
            }
            _ => Err(Error::Truncated),
        }
    }

    /// The response, once [`Parser::done`].
    pub fn finish(self) -> Result<Response, Error> {
        if self.state != State::Done {
            return Err(Error::Truncated);
        }
        Ok(Response { status: self.status, fields: self.fields, body: self.body })
    }

    fn push_body(&mut self, b: &[u8]) -> Result<(), Error> {
        self.got += b.len() as u64;
        if self.got > self.limits.body {
            return Err(Error::BodyTooLarge);
        }
        self.body.try_reserve(b.len()).map_err(|_| Error::BodyTooLarge)?;
        self.body.extend_from_slice(b);
        Ok(())
    }

    /// Bytes up to the end of a line (CRLF, or LF alone, which RFC 9112
    /// section 2.2 lets a recipient take), within the head's limits; None
    /// when the line goes on past `data`.
    fn take_line(&mut self, data: &mut &[u8]) -> Result<Option<Vec<u8>>, Error> {
        let (part, found) = match data.iter().position(|&b| b == b'\n') {
            Some(i) => (&data[..=i], true),
            None => (*data, false),
        };
        self.head_bytes += part.len();
        if self.head_bytes > self.limits.head || self.line.len() + part.len() > self.limits.head {
            return Err(Error::HeadTooLarge);
        }
        self.line.extend_from_slice(part);
        *data = &data[part.len()..];
        if !found {
            return Ok(None);
        }
        self.head_lines += 1;
        if self.head_lines > self.limits.lines {
            return Err(Error::HeadTooLarge);
        }
        let mut line = core::mem::take(&mut self.line);
        line.pop();
        if line.last() == Some(&b'\r') {
            line.pop();
        }
        if line.contains(&b'\r') {
            return Err(Error::Malformed("a bare CR"));
        }
        Ok(Some(line))
    }

    fn on_line(&mut self, line: &[u8]) -> Result<(), Error> {
        match self.state {
            State::Head if self.status == 0 => self.status_line(line),
            State::Head => {
                if line.is_empty() {
                    self.end_of_head()
                } else {
                    let f = field(line)?;
                    self.fields.push(f);
                    Ok(())
                }
            }
            State::ChunkSize => {
                // chunk-size [ chunk-ext ]: hex digits, then ';' and
                // extensions (ignored) or white space before them.
                let end = line.iter().position(|&b| !b.is_ascii_hexdigit()).unwrap_or(line.len());
                let rest = &line[end..];
                if end == 0 || end > 16 || !(rest.is_empty() || rest[0] == b';' || rest[0] == b' ' || rest[0] == b'\t') {
                    return Err(Error::Malformed("bad chunk size"));
                }
                let size = u64::from_str_radix(core::str::from_utf8(&line[..end]).unwrap_or("x"), 16).map_err(|_| Error::Malformed("bad chunk size"))?;
                if size > self.limits.body.saturating_sub(self.got) {
                    return Err(Error::BodyTooLarge);
                }
                self.state = if size == 0 { State::Trailer } else { State::ChunkData(size) };
                Ok(())
            }
            State::ChunkEnd => {
                if !line.is_empty() {
                    return Err(Error::Malformed("no CRLF after a chunk"));
                }
                self.state = State::ChunkSize;
                Ok(())
            }
            State::Trailer => {
                if line.is_empty() {
                    self.state = State::Done;
                } else {
                    // Trailer fields are read and dropped.
                    field(line)?;
                }
                Ok(())
            }
            _ => Err(Error::Malformed("internal state")),
        }
    }

    fn status_line(&mut self, line: &[u8]) -> Result<(), Error> {
        // HTTP-version SP 3DIGIT SP [reason]
        let ok_version = line.len() >= 12 && line.starts_with(b"HTTP/1.") && matches!(line[7], b'0' | b'1') && line[8] == b' ';
        if !ok_version {
            return Err(Error::Malformed("bad status line"));
        }
        let code = &line[9..12];
        if !code.iter().all(u8::is_ascii_digit) || (line.len() > 12 && line[12] != b' ') {
            return Err(Error::Malformed("bad status code"));
        }
        if line[13.min(line.len())..].iter().any(|&b| b < 0x20 && b != b'\t' || b == 0x7F) {
            return Err(Error::Malformed("control characters in the reason"));
        }
        let status = u16::from(code[0] - b'0') * 100 + u16::from(code[1] - b'0') * 10 + u16::from(code[2] - b'0');
        if !(100..=599).contains(&status) {
            return Err(Error::Malformed("bad status code"));
        }
        self.status = status;
        Ok(())
    }

    fn end_of_head(&mut self) -> Result<(), Error> {
        if (100..200).contains(&self.status) {
            if self.status == 101 {
                return Err(Error::Malformed("a protocol switch nobody asked for"));
            }
            // An interim response: the final one follows.
            self.status = 0;
            self.fields.clear();
            self.head.clear();
            return Ok(());
        }
        let framing = self.framing()?;
        self.to_close = framing == Framing::Close;
        self.state = match framing {
            Framing::None => State::Done,
            Framing::Length(n) => {
                if n > self.limits.body {
                    return Err(Error::BodyTooLarge);
                }
                self.expected = Some(n);
                if n == 0 { State::Done } else { State::Length(n) }
            }
            Framing::Chunked => State::ChunkSize,
            Framing::Close => State::Close,
        };
        // The trailer's lines and bytes are counted on their own.
        self.head_bytes = 0;
        self.head_lines = 0;
        Ok(())
    }

    /// RFC 9112 section 6.3, as a client.
    fn framing(&self) -> Result<Framing, Error> {
        if self.bodiless || self.status == 204 || self.status == 304 {
            return Ok(Framing::None);
        }
        let te: Vec<&str> = self.fields.iter().filter(|(n, _)| n == "transfer-encoding").map(|(_, v)| v.as_str()).collect();
        let cl: Vec<&str> = self.fields.iter().filter(|(n, _)| n == "content-length").map(|(_, v)| v.as_str()).collect();
        if !te.is_empty() {
            if !cl.is_empty() {
                return Err(Error::Malformed("both Transfer-Encoding and Content-Length"));
            }
            let codings: Vec<&str> = te.iter().flat_map(|v| v.split(',')).map(str::trim).filter(|c| !c.is_empty()).collect();
            return match codings.as_slice() {
                [c] if c.eq_ignore_ascii_case("chunked") => Ok(Framing::Chunked),
                _ => Err(Error::Malformed("a transfer coding other than chunked")),
            };
        }
        if !cl.is_empty() {
            let mut value: Option<u64> = None;
            for v in cl.iter().flat_map(|v| v.split(',')) {
                let v = v.trim();
                if v.is_empty() || v.len() > 19 || !v.bytes().all(|c| c.is_ascii_digit()) {
                    return Err(Error::Malformed("bad Content-Length"));
                }
                let n: u64 = v.parse().map_err(|_| Error::Malformed("bad Content-Length"))?;
                if value.is_some_and(|m| m != n) {
                    return Err(Error::Malformed("different Content-Length values"));
                }
                value = Some(n);
            }
            return Ok(Framing::Length(value.unwrap_or(0)));
        }
        Ok(Framing::Close)
    }
}

/// A token's characters (RFC 9110 section 5.6.2).
fn tchar(c: u8) -> bool {
    c.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&c)
}

/// A field line: `name: value` (RFC 9112 section 5).
fn field(line: &[u8]) -> Result<(String, String), Error> {
    if line[0] == b' ' || line[0] == b'\t' {
        return Err(Error::Malformed("obsolete line folding"));
    }
    let colon = line.iter().position(|&b| b == b':').ok_or(Error::Malformed("a field line without a colon"))?;
    let name = &line[..colon];
    if name.is_empty() || !name.iter().all(|&c| tchar(c)) {
        return Err(Error::Malformed("bad field name"));
    }
    let value = &line[colon + 1..];
    if value.iter().any(|&b| (b < 0x20 && b != b'\t') || b == 0x7F) {
        return Err(Error::Malformed("control characters in a field"));
    }
    let value = String::from_utf8_lossy(value);
    Ok((String::from_utf8_lossy(name).to_ascii_lowercase(), value.trim_matches([' ', '\t']).to_string()))
}

/// A connection the client reads and writes.
pub trait Connection {
    /// Sends all of `data`.
    fn send(&mut self, data: &[u8]) -> Result<(), String>;
    /// Receives some bytes into `buf`: how many, 0 when the peer has
    /// closed. A receive that waits too long is an error.
    fn receive(&mut self, buf: &mut [u8]) -> Result<usize, String>;
    /// Milliseconds on a clock that never goes back, the same for every
    /// connection of a connector.
    fn now_ms(&mut self) -> u64;
}

/// Opens connections.
pub trait Connector {
    fn connect(&mut self, host: &str, port: u16) -> Result<Box<dyn Connection + '_>, String>;
}

/// Downloads `url`: the body of its 200 response, at most `limits.body`
/// bytes, by `limits.time_ms` after the first connection opened, following
/// redirects on the same host and port. `progress` hears the body's bytes
/// so far and its length when known.
pub fn get(c: &mut dyn Connector, url: &Url, limits: Limits, progress: &mut dyn FnMut(u64, Option<u64>)) -> Result<Vec<u8>, Error> {
    let mut url = url.clone();
    let mut deadline = None;
    for _ in 0..=MAX_REDIRECTS {
        let r = exchange(c, &url, limits, &mut deadline, progress)?;
        match r.status {
            200 => return Ok(r.body),
            301 | 302 | 303 | 307 | 308 => {
                let location = r.field("location").ok_or(Error::Malformed("a redirect without a Location"))?;
                let next = url.join(location).map_err(|_| Error::RedirectElsewhere(location.to_string()))?;
                if next.host != url.host || next.port != url.port {
                    return Err(Error::RedirectElsewhere(next.to_string()));
                }
                url = next;
            }
            s => return Err(Error::Status(s)),
        }
    }
    Err(Error::TooManyRedirects)
}

/// One request and its response, by `deadline` (set from the first
/// connection's clock when None).
fn exchange(c: &mut dyn Connector, url: &Url, limits: Limits, deadline: &mut Option<u64>, progress: &mut dyn FnMut(u64, Option<u64>)) -> Result<Response, Error> {
    let mut conn = c.connect(&url.host, url.port).map_err(Error::Connection)?;
    let now = conn.now_ms();
    let end = *deadline.get_or_insert(now.saturating_add(limits.time_ms));
    if now >= end {
        return Err(Error::TimedOut);
    }
    conn.send(&request(url)).map_err(Error::Connection)?;
    let mut p = Parser::new(limits);
    let mut buf = alloc::vec![0u8; 16 * 1024];
    let mut last = 0u64;
    loop {
        let n = conn.receive(&mut buf).map_err(Error::Connection)?;
        if n == 0 {
            p.eof()?;
            break;
        }
        p.feed(&buf[..n.min(buf.len())])?;
        let (got, total) = p.progress();
        if got != last {
            last = got;
            progress(got, total);
        }
        if p.done() {
            break;
        }
        if conn.now_ms() >= end {
            return Err(Error::TimedOut);
        }
    }
    p.finish()
}

#[cfg(test)]
mod tests;
