//! The client against responses written out byte by byte, each one also
//! fed in every split, and against mutated responses (bytes flipped,
//! inserted, removed, cut short), which must give an answer or an error
//! without a panic, a hang or a body past the limit.

use super::*;
use std::collections::VecDeque;
use std::string::String;

use std::vec::Vec;

fn url(s: &str) -> Url {
    Url::parse(s).unwrap()
}

/// Feeds `r` whole, then cut in two at every point, then a byte at a
/// time; every way must give the same result.
fn parse(r: &[u8], limit: u64) -> Result<Response, Error> {
    let whole = parse_pieces(&[r], limit);
    for cut in 0..=r.len() {
        assert_eq!(parse_pieces(&[&r[..cut], &r[cut..]], limit), whole, "cut at {cut}");
    }
    let bytes: Vec<&[u8]> = r.chunks(1).collect();
    assert_eq!(parse_pieces(&bytes, limit), whole, "a byte at a time");
    whole
}

fn parse_pieces(pieces: &[&[u8]], limit: u64) -> Result<Response, Error> {
    let mut p = Parser::new(Limits::with_body(limit));
    for piece in pieces {
        p.feed(piece)?;
    }
    if !p.done() {
        p.eof()?;
    }
    p.finish()
}

#[test]
fn urls() {
    let u = url("http://Example.COM:8080/a/b?c=d#frag");
    assert_eq!((u.host.as_str(), u.port, u.target.as_str()), ("example.com", 8080, "/a/b?c=d"));
    assert_eq!(url("http://10.0.2.2").target, "/");
    assert_eq!(url("HTTP://h/").port, 80);
    assert_eq!(url("http://[fec0::2]:81/x").host, "fec0::2");
    assert_eq!(url("http://[fec0::2]:81/x").to_string(), "http://[fec0::2]:81/x");
    assert_eq!(url("http://h:80/x").to_string(), "http://h/x");
    for bad in ["https://h/", "ftp://h", "http://", "http://u@h/", "http://h:0/", "http://h:65536/", "http://h:x/", "http://h/a b", "http://h_/", "http://[zz]/", "file:C:\\x"] {
        assert!(Url::parse(bad).is_err(), "{bad}");
    }
    let base = url("http://h:81/repo/catalog.txt");
    assert_eq!(base.join("pkg.zip").unwrap().to_string(), "http://h:81/repo/pkg.zip");
    assert_eq!(base.join("/other/x").unwrap().to_string(), "http://h:81/other/x");
    assert_eq!(base.join("http://elsewhere/x").unwrap().host, "elsewhere");
    assert_eq!(base.join("//elsewhere:81/x").unwrap().host, "elsewhere");
}

#[test]
fn the_request() {
    let r = String::from_utf8(request(&url("http://10.0.2.2:8080/repo/catalog.txt"))).unwrap();
    assert_eq!(
        r,
        "GET /repo/catalog.txt HTTP/1.1\r\nHost: 10.0.2.2:8080\r\nUser-Agent: OpOS-Store/1.0\r\nAccept: */*\r\nAccept-Encoding: identity\r\nConnection: close\r\n\r\n"
    );
}

#[test]
fn content_length() {
    let r = parse(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nX-A:  b \r\n\r\nhello", 100).unwrap();
    assert_eq!(r.status, 200);
    assert_eq!(r.body, b"hello");
    assert_eq!(r.field("x-a"), Some("b"));
    // The same value twice, and as a list.
    assert_eq!(parse(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nContent-Length: 2, 2\r\n\r\nhi", 100).unwrap().body, b"hi");
    // LF alone ends lines too.
    assert_eq!(parse(b"HTTP/1.0 200 OK\nContent-Length: 2\n\nhi", 100).unwrap().body, b"hi");
    // Zero length, and a reason left out.
    assert_eq!(parse(b"HTTP/1.1 200\r\nContent-Length: 0\r\n\r\n", 100).unwrap().body, b"");
    // Shorter than said.
    assert_eq!(parse(b"HTTP/1.1 200 OK\r\nContent-Length: 6\r\n\r\nhello", 100), Err(Error::Truncated));
    // Longer than said: bytes after the end.
    assert_eq!(parse(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nhello", 100), Err(Error::Malformed("data after the end of the response")));
    for bad in ["Content-Length: 2\r\nContent-Length: 3", "Content-Length: -1", "Content-Length: 0x2", "Content-Length: ", "Content-Length: 1 2", "Content-Length: 99999999999999999999"] {
        let r = std::format!("HTTP/1.1 200 OK\r\n{bad}\r\n\r\nhi");
        assert!(matches!(parse(r.as_bytes(), 100), Err(Error::Malformed(_))), "{bad}");
    }
}

#[test]
fn chunked() {
    let r = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5;ext=1\r\nhello\r\n1\r\n \r\nA \r\n0123456789\r\n0\r\nTrailer: x\r\n\r\n";
    assert_eq!(parse(r, 100).unwrap().body, b"hello 0123456789");
    assert_eq!(parse(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: Chunked\r\n\r\n0\r\n\r\n", 100).unwrap().body, b"");
    for bad in [
        &b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhelloX\r\n0\r\n\r\n"[..],
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nG\r\n",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n11111111111111111\r\n",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: gzip, chunked\r\n\r\n0\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nContent-Length: 1\r\n\r\n0\r\n\r\n",
    ] {
        assert!(matches!(parse(bad, 100), Err(Error::Malformed(_))), "{}", String::from_utf8_lossy(bad));
    }
    // Cut before the last chunk or in the trailer.
    assert_eq!(parse(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nhi\r\n", 100), Err(Error::Truncated));
    // A chunk bigger than the limit is refused before its data comes.
    assert_eq!(parse_pieces(&[b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nFFFFFFFF\r\n"], 100), Err(Error::BodyTooLarge));
    // Many small chunks are not many head lines.
    let mut many = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec();
    for _ in 0..500 {
        many.extend_from_slice(b"1\r\nx\r\n");
    }
    many.extend_from_slice(b"0\r\n\r\n");
    assert_eq!(parse_pieces(&[&many], 1000).unwrap().body.len(), 500);
}

#[test]
fn bodies_to_the_close_and_none() {
    assert_eq!(parse(b"HTTP/1.1 200 OK\r\n\r\nall of it", 100).unwrap().body, b"all of it");
    assert_eq!(parse(b"HTTP/1.1 204 No Content\r\nContent-Length: 5\r\n\r\n", 100).unwrap().body, b"");
    // Interim responses go by.
    let r = parse(b"HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 103 Early Hints\r\nLink: x\r\n\r\nHTTP/1.1 200 OK\r\nContent-Length: 1\r\n\r\n!", 100).unwrap();
    assert_eq!((r.status, r.body.as_slice(), r.fields.len()), (200, &b"!"[..], 1));
    assert!(parse(b"HTTP/1.1 101 Switching\r\n\r\n", 100).is_err());
}

#[test]
fn heads_that_break_the_rules() {
    for bad in [
        &b"HTTP/2 200 OK\r\n\r\n"[..],
        b"HTTP/1.1 20 OK\r\n\r\n",
        b"HTTP/1.1 2000 OK\r\n\r\n",
        b"HTTP/1.1 099 x\r\n\r\n",
        b"http/1.1 200 OK\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nBad Name: x\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nName : x\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nNoColon\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nA: b\r\n folded\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nA: b\x01c\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nA: b\rc\r\n\r\n",
        b"HTTP/1.1 200 O\x00K\r\n\r\n",
    ] {
        assert!(matches!(parse(bad, 100), Err(Error::Malformed(_))), "{}", String::from_utf8_lossy(bad));
    }
    // 101 lines, or a field of 64 KiB.
    let mut long = b"HTTP/1.1 200 OK\r\n".to_vec();
    for i in 0..100 {
        long.extend_from_slice(std::format!("X{i}: y\r\n").as_bytes());
    }
    long.extend_from_slice(b"\r\n");
    assert_eq!(parse_pieces(&[&long], 10), Err(Error::HeadTooLarge));
    let mut big = b"HTTP/1.1 200 OK\r\nX: ".to_vec();
    big.resize(70_000, b'a');
    assert_eq!(parse_pieces(&[&big], 10), Err(Error::HeadTooLarge));
    // A body longer than the limit: by its length at once, or as it comes.
    assert_eq!(parse_pieces(&[b"HTTP/1.1 200 OK\r\nContent-Length: 11\r\n\r\n"], 10), Err(Error::BodyTooLarge));
    assert_eq!(parse(b"HTTP/1.1 200 OK\r\n\r\n01234567890", 10), Err(Error::BodyTooLarge));
}

/// A scripted server: each connection gets the next response, cut into
/// pieces; the requests are kept.
struct Script {
    responses: VecDeque<Vec<Vec<u8>>>,
    requests: Vec<(String, u16, Vec<u8>)>,
}

struct Conn<'a> {
    s: &'a mut Script,
    pieces: VecDeque<Vec<u8>>,
}

impl Connector for Script {
    fn connect(&mut self, host: &str, port: u16) -> Result<Box<dyn Connection + '_>, String> {
        let pieces = self.responses.pop_front().ok_or("refused")?.into();
        self.requests.push((host.into(), port, Vec::new()));
        Ok(Box::new(Conn { s: self, pieces }))
    }
}

impl Connection for Conn<'_> {
    fn send(&mut self, data: &[u8]) -> Result<(), String> {
        self.s.requests.last_mut().unwrap().2.extend_from_slice(data);
        Ok(())
    }
    fn receive(&mut self, buf: &mut [u8]) -> Result<usize, String> {
        match self.pieces.pop_front() {
            None => Ok(0),
            Some(p) if p == b"TIMEOUT" => Err("timed out".into()),
            Some(mut p) => {
                let n = p.len().min(buf.len());
                buf[..n].copy_from_slice(&p[..n]);
                if n < p.len() {
                    self.pieces.push_front(p.split_off(n));
                }
                Ok(n)
            }
        }
    }
    fn now_ms(&mut self) -> u64 {
        0
    }
}

fn script(responses: &[&[&[u8]]]) -> Script {
    Script { responses: responses.iter().map(|r| r.iter().map(|p| p.to_vec()).collect()).collect(), requests: Vec::new() }
}

#[test]
fn downloads_and_redirects() {
    let mut s = script(&[
        &[b"HTTP/1.1 301 Moved\r\nLocation: /b/new.txt\r\nContent-Length: 0\r\n\r\n"],
        &[b"HTTP/1.1 302 Found\r\nLocation: other.txt\r\n\r\n"],
        &[b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\n", b"da", b"ta"],
    ]);
    let mut seen = Vec::new();
    let body = get(&mut s, &url("http://h:81/a/x.txt"), Limits::with_body(100), &mut |n, t| seen.push((n, t))).unwrap();
    assert_eq!(body, b"data");
    assert_eq!(seen, [(2, Some(4)), (4, Some(4))]);
    let targets: Vec<String> = s.requests.iter().map(|r| String::from_utf8_lossy(&r.2).lines().next().unwrap().to_string()).collect();
    assert_eq!(targets, ["GET /a/x.txt HTTP/1.1", "GET /b/new.txt HTTP/1.1", "GET /b/other.txt HTTP/1.1"]);
    assert!(s.requests.iter().all(|r| r.0 == "h" && r.1 == 81));

    // Elsewhere: another host, another port.
    for loc in ["http://evil/x", "http://h:82/x", "//evil/x", "https://h:81/x"] {
        let r = std::format!("HTTP/1.1 307 Temporary\r\nLocation: {loc}\r\n\r\n");
        let mut s = script(&[&[r.as_bytes()]]);
        assert!(matches!(get(&mut s, &url("http://h:81/x"), Limits::with_body(10), &mut |_, _| {}), Err(Error::RedirectElsewhere(_))), "{loc}");
    }
    // A loop.
    let r: &[&[u8]] = &[b"HTTP/1.1 302 Found\r\nLocation: /x\r\n\r\n"];
    let mut s = script(&[r, r, r, r, r, r, r]);
    assert_eq!(get(&mut s, &url("http://h/x"), Limits::with_body(10), &mut |_, _| {}), Err(Error::TooManyRedirects));
    // A status that is neither.
    let mut s = script(&[&[b"HTTP/1.1 404 Not Found\r\nContent-Length: 3\r\n\r\nno!"]]);
    assert_eq!(get(&mut s, &url("http://h/x"), Limits::with_body(10), &mut |_, _| {}), Err(Error::Status(404)));
    // A receive that times out, a refused connection.
    let mut s = script(&[&[b"HTTP/1.1 200 OK\r\n", b"TIMEOUT"]]);
    assert!(matches!(get(&mut s, &url("http://h/x"), Limits::with_body(10), &mut |_, _| {}), Err(Error::Connection(_))));
    let mut s = script(&[]);
    assert!(matches!(get(&mut s, &url("http://h/x"), Limits::with_body(10), &mut |_, _| {}), Err(Error::Connection(_))));
}

/// Mutated responses: the outcome is a response or an error, the body
/// never past the limit, and no panic.
#[test]
fn mutated_responses() {
    let samples: [&[u8]; 4] = [
        b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\nServer: x\r\n\r\n0123456789",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4;a=b\r\nabcd\r\n6\r\nefghij\r\n0\r\nT: v\r\n\r\n",
        b"HTTP/1.1 100 Continue\r\n\r\nHTTP/1.0 200 OK\r\n\r\nto the close",
        b"HTTP/1.1 301 Moved\r\nLocation: /x\r\nContent-Length: 0\r\n\r\n",
    ];
    let mut seed = 0x9E37_79B9u32;
    let mut rand = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    const LIMIT: u64 = 12;
    for _ in 0..200_000 {
        let mut m = samples[rand() as usize % samples.len()].to_vec();
        for _ in 0..1 + rand() % 4 {
            let at = rand() as usize % (m.len() + 1);
            match rand() % 5 {
                0 if at < m.len() => m[at] ^= 1 << (rand() % 8),
                1 if at < m.len() => m[at] = b"\r\n:; 0F9\x00-"[rand() as usize % 10],
                2 => m.insert(at, b"\r\n:;, 0Ff9ax"[rand() as usize % 12]),
                3 if at < m.len() => {
                    m.remove(at);
                }
                _ => m.truncate(at),
            }
        }
        let cut = rand() as usize % (m.len() + 1);
        if let Ok(r) = parse_pieces(&[&m[..cut], &m[cut..]], LIMIT) {
            assert!(r.body.len() as u64 <= LIMIT);
            assert!((100..=599).contains(&r.status));
        }
    }
    // Every truncation of each sample is an error or (to the close) a
    // shorter body.
    for s in samples {
        for cut in 0..s.len() {
            if let Ok(r) = parse_pieces(&[&s[..cut]], 100) {
                assert!(s.starts_with(b"HTTP/1.1 100"), "{cut}: {r:?}");
            }
        }
    }

}

/// Only a scheme before the first `/`, `?` or `#` makes a reference
/// absolute.
#[test]
fn references_with_colons() {
    let base = url("http://h:81/repo/catalog.txt");
    assert_eq!(base.join("/x?u=http://a").unwrap().to_string(), "http://h:81/x?u=http://a");
    assert_eq!(base.join("next?from=http://h/").unwrap().to_string(), "http://h:81/repo/next?from=http://h/");
    assert_eq!(base.join("a/b://c").unwrap().to_string(), "http://h:81/repo/a/b://c");
    assert_eq!(base.join("HTTP://other:81/x").unwrap().host, "other");
    assert!(base.join("https://h:81/x").is_err());
    assert!(base.join("mailto:x@h").is_err());
}

/// A server that sends a byte every `step` milliseconds of a head that
/// never ends; the clock moves only as it does.
struct Drip {
    step: u64,
    now: u64,
    sent: usize,
}

struct DripConn<'a>(&'a mut Drip);

impl Connector for Drip {
    fn connect(&mut self, _host: &str, _port: u16) -> Result<Box<dyn Connection + '_>, String> {
        Ok(Box::new(DripConn(self)))
    }
}

impl Connection for DripConn<'_> {
    fn send(&mut self, _data: &[u8]) -> Result<(), String> {
        Ok(())
    }
    fn receive(&mut self, buf: &mut [u8]) -> Result<usize, String> {
        let head = b"HTTP/1.1 200 OK\r\nX: ";
        self.0.now += self.0.step;
        buf[0] = head.get(self.0.sent).copied().unwrap_or(b'a');
        self.0.sent += 1;
        Ok(1)
    }
    fn now_ms(&mut self) -> u64 {
        self.0.now
    }
}

/// A server that drips its response ends the download at the deadline,
/// which grows with the size allowed.
#[test]
fn slow_drip() {
    let mut d = Drip { step: 1000, now: 5_000_000, sent: 0 };
    assert_eq!(get(&mut d, &url("http://h/x"), Limits::with_body(1024), &mut |_, _| {}), Err(Error::TimedOut));
    let secs = Limits::with_body(1024).time_ms / 1000;
    assert!((d.sent as u64).abs_diff(secs) <= 1, "{} bytes in {secs} s", d.sent);
    // A large download is given longer.
    let big = Limits::with_body(256 << 20).time_ms;
    assert!(big > 30 * 60 * 1000 && big < 4 * 3600 * 1000, "{big}");
    // Bytes that come in time are not cut off.
    let mut s = script(&[&[b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n", b"o", b"k"]]);
    assert_eq!(get(&mut s, &url("http://h/x"), Limits::with_body(10), &mut |_, _| {}).unwrap(), b"ok");
}

/// What a client that hands the body on while it arrives needs.
#[test]
fn a_response_in_steps() {
    let text: &[u8] = b"HTTP/1.1 100 Continue\r\nA: 1\r\n\r\nHTTP/1.1 200 Fine\r\nX-Case: Kept\r\nTransfer-Encoding: chunked\r\n\r\n3\r\none\r\n4\r\ntwo!\r\n0\r\n\r\n";
    let mut p = Parser::new(Limits::with_body(7));
    let mut rest = text;
    while p.status() == 0 {
        assert_eq!(p.head(), None);
        p.step(&mut rest).unwrap();
    }
    assert_eq!(p.head().unwrap(), b"HTTP/1.1 200 Fine\r\nX-Case: Kept\r\nTransfer-Encoding: chunked\r\n");
    assert_eq!((p.field("x-case"), p.field("x-none")), (Some("Kept"), None));
    let mut pieces = Vec::new();
    while !rest.is_empty() {
        p.step(&mut rest).unwrap();
        let piece = p.take_body();
        if !piece.is_empty() {
            pieces.push(piece);
        }
    }
    assert_eq!(pieces, [b"one".to_vec(), b"two!".to_vec()]);
    assert_eq!((p.done(), p.progress(), p.persistent()), (true, (7, None), true));
    // What was taken still counts.
    let mut p = Parser::new(Limits::with_body(4));
    p.feed(b"HTTP/1.1 200 OK\r\n\r\nabc").unwrap();
    assert_eq!(p.take_body(), b"abc");
    assert_eq!(p.feed(b"de"), Err(Error::BodyTooLarge));
}

#[test]
fn answers_to_head_and_what_follows_them() {
    let after = |text: &[u8]| {
        let mut p = Parser::new(Limits::with_body(9)).without_body();
        p.feed(text).unwrap();
        assert!(p.done());
        p.persistent()
    };
    assert!(after(b"HTTP/1.1 200 OK\r\nContent-Length: 1000\r\n\r\n"));
    assert!(!after(b"HTTP/1.1 200 OK\r\nConnection: x, Close\r\n\r\n"));
    assert!(!after(b"HTTP/1.0 200 OK\r\n\r\n"));
    assert!(after(b"HTTP/1.0 200 OK\r\nConnection: Keep-Alive\r\n\r\n"));
    let mut p = Parser::new(Limits::with_body(9));
    p.feed(b"HTTP/1.1 200 OK\r\n\r\nabc").unwrap();
    p.eof().unwrap();
    assert!(!p.persistent());
}
