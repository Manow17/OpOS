//! Services on the host for the guest to reach through QEMU's user-mode
//! network (slirp), which carries the guest's 10.0.2.2 to the host's
//! 127.0.0.1 and its fec0::2 to the host's ::1. They listen on 127.0.0.1
//! or ::1 only (never the wildcard address: Windows's firewall would ask
//! about it), on ports chosen at run time.
//!
//! * [`UdpEcho`]: sends every datagram back to where it came from.
//! * [`TcpService`]: a TCP port whose connections say what they want in a
//!   first line: `echo` (everything after the line comes back, until the
//!   guest's FIN), `source N` (N bytes of [`pattern`], then FIN) or
//!   `sink N` (reads to the guest's FIN, then answers `ok N` if it got
//!   N bytes of the pattern, or `bad ...`).
//! * [`HttpRepo`]: an HTTP/1.1 server of the App Store's test
//!   repositories (the GUI test's store scenes).
//! * [`HttpSite`]: a small web site with persistent connections, chunked
//!   bodies and redirects (the C tests' HTTP downloader).

use crate::netpeer::tcp::pattern;
use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

pub struct UdpEcho {
    pub port: u16,
    /// Datagrams echoed.
    pub echoed: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
}

impl UdpEcho {
    pub fn start() -> Result<UdpEcho, String> {
        let sock = UdpSocket::bind("127.0.0.1:0").map_err(|e| format!("UDP echo service: {e}"))?;
        let port = sock.local_addr().map_err(|e| e.to_string())?.port();
        sock.set_read_timeout(Some(Duration::from_millis(200))).map_err(|e| e.to_string())?;
        let echoed = Arc::new(AtomicU64::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let (n, halt) = (echoed.clone(), stop.clone());
        thread::spawn(move || {
            let mut buf = vec![0u8; 65_536];
            while !halt.load(Ordering::Relaxed) {
                if let Ok((len, from)) = sock.recv_from(&mut buf) {
                    if sock.send_to(&buf[..len], from).is_ok() {
                        n.fetch_add(1, Ordering::Relaxed);
                    }
                }
            }
        });
        Ok(UdpEcho { port, echoed, stop })
    }
}

impl Drop for UdpEcho {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

pub struct TcpService {
    pub port: u16,
    /// Connections that ended as they should.
    pub served: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
}

impl TcpService {
    pub fn start() -> Result<TcpService, String> {
        Self::start_on("127.0.0.1:0")
    }

    /// The same service on the host's IPv6 loopback address.
    pub fn start6() -> Result<TcpService, String> {
        Self::start_on("[::1]:0")
    }

    fn start_on(addr: &str) -> Result<TcpService, String> {
        let l = TcpListener::bind(addr).map_err(|e| format!("TCP service on {addr}: {e}"))?;
        let port = l.local_addr().map_err(|e| e.to_string())?.port();
        l.set_nonblocking(true).map_err(|e| e.to_string())?;
        let served = Arc::new(AtomicU64::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let (n, halt) = (served.clone(), stop.clone());
        thread::spawn(move || {
            while !halt.load(Ordering::Relaxed) {
                match l.accept() {
                    Ok((s, _)) => {
                        let n = n.clone();
                        thread::spawn(move || {
                            if serve(s).is_ok() {
                                n.fetch_add(1, Ordering::Relaxed);
                            }
                        });
                    }
                    Err(_) => thread::sleep(Duration::from_millis(20)),
                }
            }
        });
        Ok(TcpService { port, served, stop })
    }
}

impl Drop for TcpService {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// One connection of [`TcpService`].
fn serve(mut s: TcpStream) -> std::io::Result<()> {
    s.set_nonblocking(false)?;
    s.set_read_timeout(Some(Duration::from_secs(120)))?;
    s.set_nodelay(true)?;
    let bad = |m: &str| std::io::Error::other(m.to_string());
    // The first line, a byte at a time so nothing after it is taken.
    let mut line = Vec::new();
    let mut b = [0u8; 1];
    while line.len() < 64 {
        if s.read(&mut b)? == 0 {
            return Err(bad("closed before the command"));
        }
        if b[0] == b'\n' {
            break;
        }
        line.push(b[0]);
    }
    let line = String::from_utf8_lossy(&line).into_owned();
    let mut w = line.split_whitespace();
    let (cmd, n) = (w.next().unwrap_or(""), w.next().and_then(|x| x.parse::<usize>().ok()));
    let mut buf = vec![0u8; 65_536];
    match (cmd, n) {
        ("echo", _) => loop {
            let k = s.read(&mut buf)?;
            if k == 0 {
                s.shutdown(Shutdown::Write)?;
                return Ok(());
            }
            s.write_all(&buf[..k])?;
        },
        ("source", Some(n)) => {
            let mut k = 0;
            while k < n {
                let m = buf.len().min(n - k);
                for (i, b) in buf[..m].iter_mut().enumerate() {
                    *b = pattern(k + i);
                }
                s.write_all(&buf[..m])?;
                k += m;
            }
            s.shutdown(Shutdown::Write)?;
            // Until the guest closes too.
            while s.read(&mut buf)? > 0 {}
            Ok(())
        }
        ("sink", Some(n)) => {
            let (mut k, mut wrong) = (0usize, None);
            loop {
                let m = s.read(&mut buf)?;
                if m == 0 {
                    break;
                }
                if wrong.is_none() {
                    wrong = buf[..m].iter().enumerate().position(|(i, &b)| b != pattern(k + i)).map(|i| k + i);
                }
                k += m;
            }
            let answer = match wrong {
                _ if k != n => format!("bad {k} bytes\n"),
                Some(at) => format!("bad byte {at}\n"),
                None => format!("ok {k}\n"),
            };
            s.write_all(answer.as_bytes())?;
            s.shutdown(Shutdown::Write)?;
            if answer.starts_with("ok") { Ok(()) } else { Err(bad(&answer)) }
        }
        _ => {
            s.write_all(b"bad command\n")?;
            Err(bad("bad command"))
        }
    }
}

/// An HTTP/1.1 server for the store's test repositories: GET of the paths
/// in its map (Content-Length bodies; signature files chunked, to
/// exercise the client's chunked reading; `/update/catalog.txt`
/// redirected to `catalog-now.txt`), 404 for anything else. Two
/// repositories misbehave: a file of `/replay/` is answered from
/// `/replay-old/` when it is asked for again, and `/slow/` answers with a
/// byte every few seconds, for as long as the client stays. One request
/// per connection, then the server closes. Listens on 127.0.0.1 only,
/// for as long as the value lives.
pub struct HttpRepo {
    pub port: u16,
    /// Requests answered (any status).
    pub served: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
}

impl HttpRepo {
    pub fn start(files: std::collections::BTreeMap<String, Vec<u8>>) -> Result<HttpRepo, String> {
        let l = TcpListener::bind("127.0.0.1:0").map_err(|e| format!("HTTP repository on 127.0.0.1: {e}"))?;
        let port = l.local_addr().map_err(|e| e.to_string())?.port();
        l.set_nonblocking(true).map_err(|e| e.to_string())?;
        let files = Arc::new(files);
        let replayed = Arc::new(Mutex::new(BTreeSet::new()));
        let served = Arc::new(AtomicU64::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let (n, halt) = (served.clone(), stop.clone());
        thread::spawn(move || {
            while !halt.load(Ordering::Relaxed) {
                match l.accept() {
                    Ok((s, _)) => {
                        let (n, files, replayed, halt) = (n.clone(), files.clone(), replayed.clone(), halt.clone());
                        thread::spawn(move || {
                            if http_serve(s, &files, &replayed, &halt).is_ok() {
                                n.fetch_add(1, Ordering::Relaxed);
                            }
                        });
                    }
                    Err(_) => thread::sleep(Duration::from_millis(20)),
                }
            }
        });
        Ok(HttpRepo { port, served, stop })
    }
}

impl Drop for HttpRepo {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// One request of [`HttpRepo`]; `replayed` holds the files of `/replay/`
/// asked for so far.
fn http_serve(mut s: TcpStream, files: &std::collections::BTreeMap<String, Vec<u8>>, replayed: &Mutex<BTreeSet<String>>, stop: &AtomicBool) -> std::io::Result<()> {
    s.set_nonblocking(false)?;
    s.set_read_timeout(Some(Duration::from_secs(60)))?;
    let mut head = Vec::new();
    let mut b = [0u8; 1024];
    while !head.ends_with(b"\r\n\r\n") {
        let n = s.read(&mut b)?;
        if n == 0 || head.len() > 16 * 1024 {
            return Err(std::io::Error::other("no request"));
        }
        head.extend_from_slice(&b[..n]);
    }
    let text = String::from_utf8_lossy(&head);
    let mut words = text.split_whitespace();
    let (method, mut path) = (words.next().unwrap_or(""), words.next().unwrap_or("").to_string());
    if let Some(file) = path.strip_prefix("/replay/") {
        if !replayed.lock().unwrap().insert(file.to_string()) {
            path = format!("/replay-old/{file}");
        }
    }
    let path = path.as_str();
    let mut out = Vec::new();
    if method == "GET" && path.starts_with("/slow/") {
        s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1000\r\nConnection: close\r\n\r\n")?;
        // Never quiet for as long as the store's receive timeout; ends
        // when the client has gone.
        while !stop.load(Ordering::Relaxed) {
            s.write_all(b"#")?;
            thread::sleep(Duration::from_secs(3));
        }
        return Ok(());
    }
    if method != "GET" {
        out.extend_from_slice(b"HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    } else if path == "/update/catalog.txt" {
        out.extend_from_slice(b"HTTP/1.1 302 Found\r\nLocation: catalog-now.txt\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    } else if let Some(body) = files.get(path) {
        if path.ends_with(".sig") {
            out.extend_from_slice(b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n");
            for c in body.chunks(37) {
                out.extend_from_slice(format!("{:x}\r\n", c.len()).as_bytes());
                out.extend_from_slice(c);
                out.extend_from_slice(b"\r\n");
            }
            out.extend_from_slice(b"0\r\n\r\n");
        } else {
            out.extend_from_slice(format!("HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).as_bytes());
            out.extend_from_slice(body);
        }
    } else {
        out.extend_from_slice(b"HTTP/1.1 404 Not Found\r\nContent-Length: 9\r\nConnection: close\r\n\r\nNot found");
    }
    s.write_all(&out)?;
    s.flush()?;
    let _ = s.shutdown(Shutdown::Write);
    // Let the client read to the close before the socket goes.
    let _ = s.read(&mut b);
    Ok(())
}

/// The C tests' web site (Phase 6 piece 13), for the HTTP downloader of
/// `net/tests/apps`: HTTP/1.1 with persistent connections (requests are
/// answered in turn until the client closes, says `Connection: close` or
/// is quiet for 60 s). Listens on 127.0.0.1 and, on the same port when it
/// is free there, on ::1 (Windows's `localhost` is ::1 first). Every
/// answer is the same on every run (no dates), so what the downloader
/// prints can be compared with Windows.
///
/// | Path | Answer |
/// | --- | --- |
/// | `/hello.txt` | 200, a line of text, Content-Length |
/// | `/big.bin` | 200, 1 MiB of [`pattern`], Content-Length |
/// | `/chunked.txt` | 200, chunked: chunks of 1 to 1,000 bytes, one with an extension, a trailer |
/// | `/close.txt` | 200 without a length: the body ends when the server closes |
/// | `/moved` | 301 to `http://<the request's Host>/hello.txt` |
/// | `/found` | 302 to `big.bin` (relative) |
/// | `/loop` | 302 to `/loop` |
/// | anything else | 404 with a short body |
pub struct HttpSite {
    pub port: u16,
    /// Requests answered.
    pub served: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
}

impl HttpSite {
    pub fn start() -> Result<HttpSite, String> {
        let l = TcpListener::bind("127.0.0.1:0").map_err(|e| format!("web site on 127.0.0.1: {e}"))?;
        let port = l.local_addr().map_err(|e| e.to_string())?.port();
        let l6 = TcpListener::bind(("::1", port)).ok();
        let served = Arc::new(AtomicU64::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        for l in std::iter::once(l).chain(l6) {
            l.set_nonblocking(true).map_err(|e| e.to_string())?;
            let (n, halt) = (served.clone(), stop.clone());
            thread::spawn(move || {
                while !halt.load(Ordering::Relaxed) {
                    match l.accept() {
                        Ok((s, _)) => {
                            let n = n.clone();
                            thread::spawn(move || site_serve(s, &n));
                        }
                        Err(_) => thread::sleep(Duration::from_millis(20)),
                    }
                }
            });
        }
        Ok(HttpSite { port, served, stop })
    }
}

impl Drop for HttpSite {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// The site's answer to `path` asked with `host` (the Host header).
/// The bool: the connection ends after it.
fn site_answer(path: &str, host: &str) -> (Vec<u8>, bool) {
    let head = |status: &str, kind: &str, len: usize, extra: &str| format!("HTTP/1.1 {status}\r\nServer: opos-test-site\r\nContent-Type: {kind}\r\nContent-Length: {len}\r\n{extra}\r\n").into_bytes();
    let with_body = |mut h: Vec<u8>, body: &[u8]| {
        h.extend_from_slice(body);
        h
    };
    match path {
        "/hello.txt" => {
            let body = b"Hello from the test site.\n";
            (with_body(head("200 OK", "text/plain", body.len(), ""), body), false)
        }
        "/big.bin" => {
            let body: Vec<u8> = (0..1 << 20).map(pattern).collect();
            (with_body(head("200 OK", "application/octet-stream", body.len(), ""), &body), false)
        }
        "/chunked.txt" => {
            let mut out = b"HTTP/1.1 200 OK\r\nServer: opos-test-site\r\nContent-Type: text/plain\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec();
            let text: Vec<u8> = (0..5000).map(|i| b"abcdefghijklmnopqrstuvwxyz\n"[i % 27]).collect();
            let (mut at, mut size, mut k) = (0, 1, 0);
            while at < text.len() {
                let n = size.min(text.len() - at);
                let ext = if k == 3 { ";note=\"an extension\"" } else { "" };
                out.extend_from_slice(format!("{n:X}{ext}\r\n").as_bytes());
                out.extend_from_slice(&text[at..at + n]);
                out.extend_from_slice(b"\r\n");
                at += n;
                size = (size * 3 + 7) % 1000 + 1;
                k += 1;
            }
            out.extend_from_slice(b"0\r\nX-Checked: yes\r\n\r\n");
            (out, false)
        }
        "/close.txt" => {
            let mut out = b"HTTP/1.1 200 OK\r\nServer: opos-test-site\r\nContent-Type: text/plain\r\nConnection: close\r\n\r\n".to_vec();
            for i in 0..300 {
                out.extend_from_slice(format!("line {i} of a body that ends with the connection\n").as_bytes());
            }
            (out, true)
        }
        "/moved" => (head("301 Moved Permanently", "text/plain", 0, &format!("Location: http://{host}/hello.txt\r\n")), false),
        "/found" => (head("302 Found", "text/plain", 0, "Location: big.bin\r\n"), false),
        "/loop" => (head("302 Found", "text/plain", 0, "Location: /loop\r\n"), false),
        _ => {
            let body = b"Not found here.\n";
            (with_body(head("404 Not Found", "text/plain", body.len(), ""), body), false)
        }
    }
}

/// One connection of [`HttpSite`]: its requests in turn.
fn site_serve(mut s: TcpStream, served: &AtomicU64) {
    let _ = s.set_nonblocking(false);
    let _ = s.set_read_timeout(Some(Duration::from_secs(60)));
    let mut pending: Vec<u8> = Vec::new();
    let mut b = [0u8; 4096];
    loop {
        let end = loop {
            if let Some(i) = pending.windows(4).position(|w| w == b"\r\n\r\n") {
                break i + 4;
            }
            match s.read(&mut b) {
                Ok(0) | Err(_) => return,
                Ok(n) => pending.extend_from_slice(&b[..n]),
            }
            if pending.len() > 16 * 1024 {
                return;
            }
        };
        let head: Vec<u8> = pending.drain(..end).collect();
        let text = String::from_utf8_lossy(&head).into_owned();
        let mut lines = text.split("\r\n");
        let mut words = lines.next().unwrap_or("").split_whitespace();
        let (method, path) = (words.next().unwrap_or(""), words.next().unwrap_or(""));
        let header = |name: &str| text.split("\r\n").skip(1).find_map(|l| l.split_once(':').filter(|(k, _)| k.trim().eq_ignore_ascii_case(name)).map(|(_, v)| v.trim().to_string()));
        let host = header("Host").unwrap_or_default();
        let (out, mut close) = if method == "GET" {
            site_answer(path, &host)
        } else {
            (b"HTTP/1.1 405 Method Not Allowed\r\nServer: opos-test-site\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(), true)
        };
        close |= header("Connection").is_some_and(|c| c.eq_ignore_ascii_case("close"));
        if s.write_all(&out).is_err() {
            return;
        }
        served.fetch_add(1, Ordering::Relaxed);
        if close {
            let _ = s.shutdown(Shutdown::Write);
            // Let the client read to the close before the socket goes.
            let _ = s.read(&mut b);
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn connect(port: u16, line: &str) -> TcpStream {
        let mut c = TcpStream::connect(("127.0.0.1", port)).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        c.write_all(line.as_bytes()).unwrap();
        c
    }

    #[test]
    fn the_tcp_service_echoes_sources_and_sinks() {
        let svc = TcpService::start().unwrap();
        let mut c = connect(svc.port, "echo\nhello");
        let six = TcpService::start6().unwrap();
        let mut c6 = TcpStream::connect(("::1", six.port)).unwrap();
        c6.write_all(b"echo\nsix").unwrap();
        c6.shutdown(Shutdown::Write).unwrap();
        let mut got6 = Vec::new();
        c6.read_to_end(&mut got6).unwrap();
        assert_eq!(got6, b"six");
        c.shutdown(Shutdown::Write).unwrap();
        let mut got = Vec::new();
        c.read_to_end(&mut got).unwrap();
        assert_eq!(got, b"hello");

        let mut c = connect(svc.port, "source 200000\n");
        let mut got = Vec::new();
        c.read_to_end(&mut got).unwrap();
        assert!(got.len() == 200_000 && got.iter().enumerate().all(|(k, &b)| b == pattern(k)));
        drop(c);

        let mut c = connect(svc.port, "sink 100000\n");
        let data: Vec<u8> = (0..100_000).map(pattern).collect();
        c.write_all(&data).unwrap();
        c.shutdown(Shutdown::Write).unwrap();
        let mut got = String::new();
        c.read_to_string(&mut got).unwrap();
        assert_eq!(got, "ok 100000\n");

        let mut c = connect(svc.port, "sink 3\n");
        c.write_all(&[pattern(0), pattern(1), pattern(2) ^ 1]).unwrap();
        c.shutdown(Shutdown::Write).unwrap();
        let mut got = String::new();
        c.read_to_string(&mut got).unwrap();
        assert_eq!(got, "bad byte 2\n");
        let end = std::time::Instant::now() + Duration::from_secs(5);
        while svc.served.load(Ordering::Relaxed) < 3 && std::time::Instant::now() < end {
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(svc.served.load(Ordering::Relaxed), 3);
    }

    #[test]
    fn datagrams_come_back() {
        let e = UdpEcho::start().unwrap();
        let c = UdpSocket::bind("127.0.0.1:0").unwrap();
        c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        for n in [0usize, 1, 1472, 8000] {
            let d: Vec<u8> = (0..n).map(|i| i as u8).collect();
            c.send_to(&d, ("127.0.0.1", e.port)).unwrap();
            let mut b = vec![0u8; 65_536];
            let (len, _) = c.recv_from(&mut b).unwrap();
            assert_eq!(&b[..len], &d[..]);
        }
        // The service counts a datagram after its answer is sent, so the
        // answer can come back before the count moves.
        let end = std::time::Instant::now() + Duration::from_secs(5);
        while e.echoed.load(Ordering::Relaxed) < 4 && std::time::Instant::now() < end {
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(e.echoed.load(Ordering::Relaxed), 4);
    }

    #[test]
    fn the_http_repository_serves_its_files() {
        let mut files = std::collections::BTreeMap::new();
        files.insert("/r/a.txt".to_string(), b"hello".to_vec());
        files.insert("/r/a.txt.sig".to_string(), vec![b'x'; 100]);
        files.insert("/replay/a.txt".to_string(), b"new".to_vec());
        files.insert("/replay-old/a.txt".to_string(), b"old".to_vec());
        let h = HttpRepo::start(files).unwrap();
        let get = |path: &str| {
            let mut s = TcpStream::connect(("127.0.0.1", h.port)).unwrap();
            s.write_all(format!("GET {path} HTTP/1.1\r\nHost: x\r\n\r\n").as_bytes()).unwrap();
            let mut v = Vec::new();
            s.read_to_end(&mut v).unwrap();
            String::from_utf8_lossy(&v).to_string()
        };
        assert!(get("/r/a.txt").ends_with("Content-Length: 5\r\nConnection: close\r\n\r\nhello"));
        assert!(get("/r/a.txt.sig").contains("Transfer-Encoding: chunked"));
        assert!(get("/nothing").starts_with("HTTP/1.1 404"));
        assert!(get("/update/catalog.txt").contains("Location: catalog-now.txt"));
        assert!(get("/replay/a.txt").ends_with("\r\n\r\nnew"));
        assert!(get("/replay/a.txt").ends_with("\r\n\r\nold"));
    }

    #[test]
    fn the_web_site_keeps_its_connections() {
        let site = HttpSite::start().unwrap();
        let mut c = TcpStream::connect(("127.0.0.1", site.port)).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        c.write_all(b"GET /hello.txt HTTP/1.1\r\nHost: h:1\r\n\r\nGET /moved HTTP/1.1\r\nHost: h:1\r\n\r\nGET /chunked.txt HTTP/1.1\r\nHost: h:1\r\nConnection: close\r\n\r\n").unwrap();
        let mut got = Vec::new();
        c.read_to_end(&mut got).unwrap();
        let text = String::from_utf8_lossy(&got);
        assert!(text.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(text.contains("Hello from the test site.\nHTTP/1.1 301 Moved Permanently\r\n"));
        assert!(text.contains("Location: http://h:1/hello.txt\r\n"));
        assert!(text.contains(";note=\"an extension\"\r\n"));
        assert!(text.ends_with("0\r\nX-Checked: yes\r\n\r\n"));
        assert_eq!(site.served.load(Ordering::Relaxed), 3);
    }
}
