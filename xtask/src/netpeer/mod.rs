//! The harness's frame-level network peer: the other end of a QEMU
//! `-netdev stream` link, reached by the guest's network device.
//!
//! QEMU connects to the peer's TCP listener on 127.0.0.1 (a port chosen at
//! run time) and carries every Ethernet frame both ways with its length in
//! front ([`frame`]). The link is lossless and ordered: frames are lost,
//! duplicated or reordered only where a script says so, so the tests are
//! deterministic.
//!
//! A test in the guest asks for a script with an `OPOS-NETPEER <script>
//! [arguments]` line on the serial port; the harness runs it here and
//! types the verdict back on the serial port as `netpeer: <verdict>`
//! (scripts that need QEMU itself, such as taking the link down, use QMP).
//! The scripts ([`Peer::run`]):
//!
//! | Script | What the peer does |
//! | --- | --- |
//! | `rx-lengths FROM TO` | sends test frame `len` of every length `len` from FROM to TO; "sent N" |
//! | `tx-lengths FROM TO` | expects test frame `len` of every length from FROM to TO, in order, padded to 60 bytes; "ok N" or "fail ..." |
//! | `rx-burst N LEN` | sends N test frames of LEN bytes (sequence 0 to N-1) as fast as QEMU takes them; "sent N in T us" |
//! | `tx-burst N LEN` | expects N test frames of LEN bytes in order; "ok N in T us" (first to last frame) or "fail ..." |
//! | `echo N` | sends each of the next N frames back with the addresses swapped; "echoed N" |
//! | `link down`, `link up` | QMP `set_link` on the guest's device; "link down" / "link up" |
//! | `expect-none MS` | checks that no frame comes for MS milliseconds; "none" or "fail ..." |
//! | `drain MS` | throws away what the guest sent until it has been quiet for MS milliseconds; "drained N" |
//!
//! The scripts that expect frames skip any that are not test frames
//! (EtherType 0x88B5), counting them in [`Peer::foreign`]: the firmware's
//! own network drivers send a few while the machine boots.
//!
//! The verdict ends with ` |N`, its length in bytes, so the guest can tell
//! a line QEMU's serial input cut short; it then asks for it again with an
//! `OPOS-NETPEER-AGAIN` line ([`Peer::last_verdict`]).

pub mod frame;

use crate::qemu::Qmp;
use frame::{Decoder, Ether, GUEST_MAC, PEER_MAC};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

/// The QEMU id of the guest's device on the peer's link.
pub const DEVICE_ID: &str = "opos-net0";
/// The QEMU id of the stream backend.
const NETDEV_ID: &str = "peer0";
/// How long a script waits for frames it expects.
const FRAME_TIMEOUT: Duration = Duration::from_secs(60);

pub struct Peer {
    port: u16,
    /// Frames from the guest, in order.
    frames: Receiver<Vec<u8>>,
    /// The connection from QEMU, once it is there.
    stream: Arc<Mutex<Option<TcpStream>>>,
    /// Why the reader stopped, if it did.
    broken: Arc<Mutex<Option<String>>>,
    /// Frames sent and received over the whole run.
    pub sent: u64,
    pub received: u64,
    /// Frames from the guest that were not test frames, skipped or
    /// drained, and their EtherTypes.
    pub foreign: u64,
    pub foreign_types: std::collections::BTreeSet<u16>,
    /// The last verdict, for the guest to ask for again.
    pub last_verdict: String,
}

impl Peer {
    /// Listens on 127.0.0.1 (never the wildcard address: the host's
    /// firewall would ask about it) for QEMU's connection.
    pub fn listen() -> Result<Peer, String> {
        let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| format!("network peer: listening: {e}"))?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let (tx, frames) = mpsc::channel();
        let stream: Arc<Mutex<Option<TcpStream>>> = Arc::new(Mutex::new(None));
        let broken: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
        let (slot, why) = (stream.clone(), broken.clone());
        thread::spawn(move || {
            let mut s = match listener.accept() {
                Ok((s, _)) => s,
                Err(e) => {
                    *why.lock().unwrap() = Some(format!("accepting QEMU's connection: {e}"));
                    return;
                }
            };
            let _ = s.set_nodelay(true);
            if let Ok(w) = s.try_clone() {
                let _ = w.set_write_timeout(Some(FRAME_TIMEOUT));
                *slot.lock().unwrap() = Some(w);
            }
            let mut d = Decoder::default();
            let mut buf = vec![0u8; 64 * 1024];
            loop {
                let n = match s.read(&mut buf) {
                    Ok(0) => {
                        *why.lock().unwrap() = Some("QEMU closed the link".into());
                        return;
                    }
                    Ok(n) => n,
                    Err(e) => {
                        *why.lock().unwrap() = Some(format!("reading the link: {e}"));
                        return;
                    }
                };
                d.push(&buf[..n]);
                loop {
                    match d.next_frame() {
                        Ok(Some(f)) => {
                            if tx.send(f).is_err() {
                                return;
                            }
                        }
                        Ok(None) => break,
                        Err(e) => {
                            *why.lock().unwrap() = Some(format!("the link's framing broke: {e:?}"));
                            return;
                        }
                    }
                }
            }
        });
        Ok(Peer { port, frames, stream, broken, sent: 0, received: 0, foreign: 0, foreign_types: Default::default(), last_verdict: String::new() })
    }

    /// QEMU arguments for the guest's virtio-net device on this peer's link.
    pub fn qemu_args(&self) -> Vec<String> {
        qemu_args(self.port)
    }

    fn writer(&self) -> Result<TcpStream, String> {
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            if let Some(s) = self.stream.lock().unwrap().as_ref() {
                return s.try_clone().map_err(|e| e.to_string());
            }
            if let Some(why) = self.broken.lock().unwrap().clone() {
                return Err(why);
            }
            if Instant::now() > end {
                return Err("QEMU never connected to the network peer".into());
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// Sends frames (as one write per batch, so QEMU reads them as fast as
    /// it can).
    fn send_all(&mut self, frames: impl Iterator<Item = Vec<u8>>) -> Result<u64, String> {
        let mut w = self.writer()?;
        let mut batch = Vec::with_capacity(256 * 1024);
        let mut n = 0;
        for f in frames {
            batch.extend_from_slice(&frame::encode(&f));
            n += 1;
            if batch.len() >= 192 * 1024 {
                w.write_all(&batch).map_err(|e| format!("writing to the link: {e}"))?;
                batch.clear();
            }
        }
        w.write_all(&batch).map_err(|e| format!("writing to the link: {e}"))?;
        w.flush().map_err(|e| e.to_string())?;
        self.sent += n;
        Ok(n)
    }

    fn next_any_frame(&mut self, timeout: Duration) -> Result<Vec<u8>, String> {
        match self.frames.recv_timeout(timeout) {
            Ok(f) => {
                self.received += 1;
                Ok(f)
            }
            Err(RecvTimeoutError::Timeout) => Err(format!("no frame within {} ms", timeout.as_millis())),
            Err(RecvTimeoutError::Disconnected) => Err(self.broken.lock().unwrap().clone().unwrap_or_else(|| "the link is gone".into())),
        }
    }

    /// The next test frame (EtherType 0x88B5) from the guest; others are
    /// skipped and counted.
    fn next_frame(&mut self, timeout: Duration) -> Result<Vec<u8>, String> {
        let end = Instant::now() + timeout;
        loop {
            let f = self.next_any_frame(end.saturating_duration_since(Instant::now()))?;
            if self.is_test_frame(&f) {
                return Ok(f);
            }
        }
    }

    /// Whether `f` is a test frame; counts it as foreign if not.
    fn is_test_frame(&mut self, f: &[u8]) -> bool {
        match Ether::parse(f) {
            Some((h, _)) if h.ethertype == frame::ETHERTYPE_TEST => true,
            h => {
                self.foreign += 1;
                self.foreign_types.insert(h.map_or(0, |h| h.0.ethertype));
                false
            }
        }
    }

    /// Runs `script` and keeps its verdict, with its length after it.
    pub fn answer(&mut self, script: &str, qmp: &mut Qmp) -> Result<String, String> {
        let v = self.run(script, qmp)?;
        self.last_verdict = format!("{v} |{}", v.len());
        Ok(self.last_verdict.clone())
    }

    /// Runs `script` (the text after `OPOS-NETPEER `); returns the verdict
    /// for the guest. Errors are the harness's own failures (the link is
    /// gone, a bad script): the run fails with them.
    pub fn run(&mut self, script: &str, qmp: &mut Qmp) -> Result<String, String> {
        let words: Vec<&str> = script.split_whitespace().collect();
        let num = |i: usize| -> Result<usize, String> {
            words.get(i).and_then(|w| w.parse().ok()).ok_or_else(|| format!("network peer: bad script {script:?}"))
        };
        match words.first().copied() {
            Some("rx-lengths") => {
                let (from, to) = (num(1)?, num(2)?);
                if from < frame::HEADER || to > frame::MAX_FRAME || from > to {
                    return Err(format!("network peer: bad lengths in {script:?}"));
                }
                let n = self.send_all((from..=to).map(|l| frame::test_frame(GUEST_MAC, PEER_MAC, l as u32, l)))?;
                Ok(format!("sent {n}"))
            }
            Some("tx-lengths") => {
                let (from, to) = (num(1)?, num(2)?);
                for len in from..=to {
                    let f = match self.next_frame(FRAME_TIMEOUT) {
                        Ok(f) => f,
                        Err(e) => return Ok(format!("fail waiting for the {len}-byte frame: {e}")),
                    };
                    if let Some(why) = frame::check_sent(&f, len as u32, len) {
                        return Ok(format!("fail {why}"));
                    }
                }
                Ok(format!("ok {}", to + 1 - from))
            }
            Some("rx-burst") => {
                let (n, len) = (num(1)?, num(2)?);
                let start = Instant::now();
                let sent = self.send_all((0..n).map(|i| frame::test_frame(GUEST_MAC, PEER_MAC, i as u32, len)))?;
                Ok(format!("sent {sent} in {} us", start.elapsed().as_micros()))
            }
            Some("tx-burst") => {
                let (n, len) = (num(1)?, num(2)?);
                let mut first = None;
                for i in 0..n {
                    let f = match self.next_frame(FRAME_TIMEOUT) {
                        Ok(f) => f,
                        Err(e) => return Ok(format!("fail after {i} of {n} frames: {e}")),
                    };
                    first.get_or_insert_with(Instant::now);
                    if let Some(why) = frame::check_sent(&f, i as u32, len) {
                        return Ok(format!("fail {why} (it carries sequence number {:?})", frame::test_seq(&f)));
                    }
                }
                let us = first.map_or(0, |t| t.elapsed().as_micros());
                Ok(format!("ok {n} in {us} us"))
            }
            Some("echo") => {
                let n = num(1)?;
                let mut w = self.writer()?;
                for i in 0..n {
                    let mut f = match self.next_frame(FRAME_TIMEOUT) {
                        Ok(f) => f,
                        Err(e) => return Ok(format!("fail after {i} echoes: {e}")),
                    };
                    let Some((h, _)) = Ether::parse(&f) else { return Ok(format!("fail frame {i} has {} bytes", f.len())) };
                    f[..6].copy_from_slice(&h.src);
                    f[6..12].copy_from_slice(&PEER_MAC);
                    w.write_all(&frame::encode(&f)).map_err(|e| format!("writing to the link: {e}"))?;
                    self.sent += 1;
                }
                Ok(format!("echoed {n}"))
            }
            Some("link") => {
                let up = match words.get(1).copied() {
                    Some("up") => true,
                    Some("down") => false,
                    _ => return Err(format!("network peer: bad script {script:?}")),
                };
                qmp.execute("set_link", &format!("{{\"name\": \"{DEVICE_ID}\", \"up\": {up}}}"))?;
                Ok(format!("link {}", if up { "up" } else { "down" }))
            }
            Some("expect-none") => {
                let ms = num(1)?;
                match self.next_frame(Duration::from_millis(ms as u64)) {
                    Ok(f) => Ok(format!("fail a {}-byte frame came", f.len())),
                    Err(_) => Ok("none".into()),
                }
            }
            Some("drain") => {
                let ms = num(1)?;
                let mut n = 0;
                while let Ok(f) = self.next_any_frame(Duration::from_millis(ms as u64)) {
                    self.is_test_frame(&f);
                    n += 1;
                }
                Ok(format!("drained {n}"))
            }
            _ => Err(format!("network peer: unknown script {script:?}")),
        }
    }

    /// Why the link broke, if it did.
    pub fn broken(&self) -> Option<String> {
        self.broken.lock().unwrap().clone()
    }
}

/// QEMU arguments: a stream backend that connects to `port` on 127.0.0.1,
/// and a virtio-net (modern only) on it with the guest's address.
pub fn qemu_args(port: u16) -> Vec<String> {
    let m = GUEST_MAC;
    vec![
        "-netdev".into(),
        format!("stream,id={NETDEV_ID},server=off,addr.type=inet,addr.host=127.0.0.1,addr.port={port}"),
        "-device".into(),
        format!(
            "virtio-net-pci,netdev={NETDEV_ID},id={DEVICE_ID},disable-legacy=on,mac={:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}",
            m[0], m[1], m[2], m[3], m[4], m[5]
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_device_is_named_and_on_the_peers_link() {
        let a = qemu_args(4321);
        assert_eq!(a[0], "-netdev");
        assert_eq!(a[1], "stream,id=peer0,server=off,addr.type=inet,addr.host=127.0.0.1,addr.port=4321");
        assert_eq!(a[2], "-device");
        assert_eq!(a[3], "virtio-net-pci,netdev=peer0,id=opos-net0,disable-legacy=on,mac=52:54:00:12:34:56");
    }

    #[test]
    fn frames_cross_a_real_connection_in_order() {
        // The peer against a client that plays QEMU: frames written in
        // pieces arrive whole, and frames the peer sends arrive framed.
        let mut peer = Peer::listen().unwrap();
        let mut qemu = TcpStream::connect(("127.0.0.1", peer.port)).unwrap();
        let frames: Vec<Vec<u8>> = (0..200u32).map(|i| frame::test_frame(PEER_MAC, GUEST_MAC, i, 60 + i as usize)).collect();
        let bytes: Vec<u8> = frames.iter().flat_map(|f| frame::encode(f)).collect();
        for piece in bytes.chunks(1000) {
            qemu.write_all(piece).unwrap();
        }
        for (i, f) in frames.iter().enumerate() {
            assert_eq!(&peer.next_frame(Duration::from_secs(5)).unwrap(), f, "frame {i}");
        }
        let sent = peer.send_all((14..=20).map(|l| frame::test_frame(GUEST_MAC, PEER_MAC, l as u32, l))).unwrap();
        assert_eq!(sent, 7);
        let mut d = Decoder::default();
        let mut got = Vec::new();
        let mut buf = [0u8; 512];
        qemu.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        while got.len() < 7 {
            let n = qemu.read(&mut buf).unwrap();
            d.push(&buf[..n]);
            while let Some(f) = d.next_frame().unwrap() {
                got.push(f);
            }
        }
        assert_eq!(got.iter().map(Vec::len).collect::<Vec<_>>(), [14, 15, 16, 17, 18, 19, 20]);
        // A broken length ends the link with a reason.
        qemu.write_all(&[0, 0, 0, 0]).unwrap();
        assert!(peer.next_frame(Duration::from_secs(5)).is_err());
        assert!(peer.broken().unwrap().contains("framing"));
    }
}
