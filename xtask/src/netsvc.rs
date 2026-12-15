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

use crate::netpeer::tcp::pattern;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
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
/// redirected to `catalog-now.txt`), 404 for anything else. One request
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
        let served = Arc::new(AtomicU64::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let (n, halt) = (served.clone(), stop.clone());
        thread::spawn(move || {
            while !halt.load(Ordering::Relaxed) {
                match l.accept() {
                    Ok((s, _)) => {
                        let (n, files) = (n.clone(), files.clone());
                        thread::spawn(move || {
                            if http_serve(s, &files).is_ok() {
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

/// One request of [`HttpRepo`].
fn http_serve(mut s: TcpStream, files: &std::collections::BTreeMap<String, Vec<u8>>) -> std::io::Result<()> {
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
    let (method, path) = (words.next().unwrap_or(""), words.next().unwrap_or(""));
    let mut out = Vec::new();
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
        assert_eq!(e.echoed.load(Ordering::Relaxed), 4);
    }

    #[test]
    fn the_http_repository_serves_its_files() {
        let mut files = std::collections::BTreeMap::new();
        files.insert("/r/a.txt".to_string(), b"hello".to_vec());
        files.insert("/r/a.txt.sig".to_string(), vec![b'x'; 100]);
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
    }
}
