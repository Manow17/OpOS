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
//! | `rx-to MAC SEQ LEN` | sends test frame SEQ of LEN bytes to MAC (another address, broadcast, multicast); "sent 1" |
//! | `echo-ipv4 N` | checks the IPv4, TCP and UDP checksums of each of the next N IPv4 frames ([`ipv4::check`]) and sends it back with the addresses swapped; "echoed N: ok bad-l4 ..." |
//!
//! There is one peer per network device the guest is given, each on its
//! own link ([`Peer::listen_for`]): the guest names the peer after the
//! line's first word (`OPOS-NETPEER@1 <script>`; no `@` is peer 0), and
//! every device model in [`MODELS`] runs the same tests.
//!
//! The scripts above Ethernet (ARP, IPv4, ICMP, UDP, DHCP) are in
//! [`scripts`], with the peer's own encoders in [`ip`]; IPv6's (neighbour
//! discovery, autoconfiguration, redirects, path MTU, fragments) in
//! [`ip6`]; TCP in [`tcp`], DNS (a server for UDP and TCP, on two
//! addresses) in [`dns`].
//!
//! The scripts that expect frames skip any that are not test frames
//! (EtherType 0x88B5), counting them in [`Peer::foreign`]: the firmware's
//! own network drivers send a few while the machine boots.
//!
//! The verdict ends with ` |N`, its length in bytes, so the guest can tell
//! a line QEMU's serial input cut short; it then asks for it again with an
//! `OPOS-NETPEER-AGAIN` line ([`Peer::last_verdict`]).

mod dns;
pub mod frame;
pub mod ip;
pub mod ip6;
pub mod ipv4;
mod scripts;
pub mod tcp;

use crate::qemu::Qmp;
use frame::{Decoder, Ether, GUEST_MAC, PEER_MAC};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

/// The network device models the guest is tested on, each on a link of its
/// own: QEMU's virtio-net (modern only) and e1000e (Intel's 82574L).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Model {
    VirtioNet,
    E1000e,
}

pub const MODELS: [Model; 2] = [Model::VirtioNet, Model::E1000e];

impl Model {
    /// What the kernel's driver calls itself (`net` and the tests).
    pub fn name(self) -> &'static str {
        match self {
            Model::VirtioNet => "virtio-net",
            Model::E1000e => "e1000e",
        }
    }

    /// QEMU's `-device` argument for this model.
    fn device(self, netdev: &str, id: &str, mac: [u8; 6]) -> String {
        let mac = mac.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(":");
        match self {
            Model::VirtioNet => format!("virtio-net-pci,netdev={netdev},id={id},disable-legacy=on,mac={mac}"),
            Model::E1000e => format!("e1000e,netdev={netdev},id={id},mac={mac}"),
        }
    }
}

/// The guest's address on link `link`: the harness's address with `link`
/// added to its last byte.
pub fn guest_mac(link: usize) -> [u8; 6] {
    let mut m = GUEST_MAC;
    m[5] = m[5].wrapping_add(link as u8);
    m
}
/// How long a script waits for frames it expects.
const FRAME_TIMEOUT: Duration = Duration::from_secs(60);

pub struct Peer {
    port: u16,
    /// Which link (0, 1, ...): the QEMU ids and the guest's address.
    pub link: usize,
    pub model: Model,
    /// The guest's address on this link.
    guest: [u8; 6],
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
    /// The IP side's state (the DHCP server's lease, reassembly).
    ip: scripts::IpState,
}

impl Peer {
    /// The peer of link 0, a virtio-net.
    pub fn listen() -> Result<Peer, String> {
        Self::listen_for(0, Model::VirtioNet)
    }

    /// Listens on 127.0.0.1 (never the wildcard address: the host's
    /// firewall would ask about it) for QEMU's connection to link `link`,
    /// whose guest device is a `model`.
    pub fn listen_for(link: usize, model: Model) -> Result<Peer, String> {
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
        Ok(Peer {
            port,
            link,
            model,
            guest: guest_mac(link),
            frames,
            stream,
            broken,
            sent: 0,
            received: 0,
            foreign: 0,
            foreign_types: Default::default(),
            last_verdict: String::new(),
            ip: Default::default(),
        })
    }

    /// QEMU arguments for the guest's device on this peer's link.
    pub fn qemu_args(&self) -> Vec<String> {
        qemu_args_for(self.port, self.link, self.model)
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
        self.next_frame_of(frame::ETHERTYPE_TEST, timeout)
    }

    /// The next frame of `ethertype` from the guest; others are skipped and
    /// counted.
    fn next_frame_of(&mut self, ethertype: u16, timeout: Duration) -> Result<Vec<u8>, String> {
        let end = Instant::now() + timeout;
        loop {
            let f = self.next_any_frame(end.saturating_duration_since(Instant::now()))?;
            if self.is_frame_of(&f, ethertype) {
                return Ok(f);
            }
        }
    }

    /// Whether `f` is a test frame; counts it as foreign if not.
    fn is_test_frame(&mut self, f: &[u8]) -> bool {
        self.is_frame_of(f, frame::ETHERTYPE_TEST)
    }

    fn is_frame_of(&mut self, f: &[u8], ethertype: u16) -> bool {
        match Ether::parse(f) {
            Some((h, _)) if h.ethertype == ethertype => true,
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
                let guest = self.guest;
                let n = self.send_all((from..=to).map(|l| frame::test_frame(guest, PEER_MAC, l as u32, l)))?;
                Ok(format!("sent {n}"))
            }
            Some("tx-lengths") => {
                let (from, to) = (num(1)?, num(2)?);
                for len in from..=to {
                    let f = match self.next_frame(FRAME_TIMEOUT) {
                        Ok(f) => f,
                        Err(e) => return Ok(format!("fail waiting for the {len}-byte frame: {e}")),
                    };
                    if let Some(why) = frame::check_sent_by(&f, self.guest, len as u32, len) {
                        return Ok(format!("fail {why}"));
                    }
                }
                Ok(format!("ok {}", to + 1 - from))
            }
            Some("rx-burst") => {
                let (n, len) = (num(1)?, num(2)?);
                let start = Instant::now();
                let guest = self.guest;
                let sent = self.send_all((0..n).map(|i| frame::test_frame(guest, PEER_MAC, i as u32, len)))?;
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
                    if let Some(why) = frame::check_sent_by(&f, self.guest, i as u32, len) {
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
                qmp.execute("set_link", &format!("{{\"name\": \"{}\", \"up\": {up}}}", device_id(self.link)))?;
                Ok(format!("link {}", if up { "up" } else { "down" }))
            }
            Some("expect-none") => {
                let ms = num(1)?;
                match self.next_frame(Duration::from_millis(ms as u64)) {
                    Ok(f) => Ok(format!("fail a {}-byte frame came", f.len())),
                    Err(_) => Ok("none".into()),
                }
            }
            Some("rx-to") => {
                let mac: Vec<u8> = words.get(1).map_or(Vec::new(), |m| m.split(':').filter_map(|b| u8::from_str_radix(b, 16).ok()).collect());
                let Ok(dst) = <[u8; 6]>::try_from(mac.as_slice()) else { return Err(format!("network peer: bad address in {script:?}")) };
                let (seq, len) = (num(2)?, num(3)?);
                if !(frame::HEADER..=frame::MAX_FRAME).contains(&len) {
                    return Err(format!("network peer: bad length in {script:?}"));
                }
                let n = self.send_all(std::iter::once(frame::test_frame(dst, PEER_MAC, seq as u32, len)))?;
                Ok(format!("sent {n}"))
            }
            Some("echo-ipv4") => {
                let n = num(1)?;
                let mut w = self.writer()?;
                let mut found = Vec::new();
                for i in 0..n {
                    let mut f = match self.next_frame_of(ipv4::ETHERTYPE_IPV4, FRAME_TIMEOUT) {
                        Ok(f) => f,
                        Err(e) => return Ok(format!("fail after {i} echoes: {e}")),
                    };
                    found.push(ipv4::check(&f));
                    let src: [u8; 6] = f[6..12].try_into().unwrap();
                    f[..6].copy_from_slice(&src);
                    f[6..12].copy_from_slice(&PEER_MAC);
                    w.write_all(&frame::encode(&f)).map_err(|e| format!("writing to the link: {e}"))?;
                    self.sent += 1;
                }
                Ok(format!("echoed {n}: {}", found.join(" ")))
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
            _ => self.run_ip(&words, script),
        }
    }

    /// Why the link broke, if it did.
    pub fn broken(&self) -> Option<String> {
        self.broken.lock().unwrap().clone()
    }
}

/// The QEMU id of the guest's device on link `link`.
pub fn device_id(link: usize) -> String {
    format!("opos-net{link}")
}

/// QEMU arguments for link `link`: its stream backend and a `model` on it
/// with the guest's address on that link.
pub fn qemu_args_for(port: u16, link: usize, model: Model) -> Vec<String> {
    let netdev = format!("peer{link}");
    vec![
        "-netdev".into(),
        format!("stream,id={netdev},server=off,addr.type=inet,addr.host=127.0.0.1,addr.port={port}"),
        "-device".into(),
        model.device(&netdev, &device_id(link), guest_mac(link)),
    ]
}

/// A guest line that asks a peer for a script: `OPOS-NETPEER <script>`
/// (peer 0) or `OPOS-NETPEER@<n> <script>`. Returns the peer and the
/// script; None for other lines (`OPOS-NETPEER-AGAIN` among them).
pub fn parse_request(line: &str) -> Option<(usize, String)> {
    let rest = line.split_once("OPOS-NETPEER")?.1;
    let (peer, script) = if let Some(r) = rest.strip_prefix('@') {
        let (n, s) = r.split_once(' ')?;
        (n.parse().ok()?, s)
    } else {
        (0, rest.strip_prefix(' ')?)
    };
    Some((peer, script.trim().to_string()))
}

/// The network step's link to QEMU's user-mode network: link 1 (QEMU id
/// `opos-net1`, the guest's address 52:54:00:12:34:57), beside the peer's
/// link 0.
pub const SLIRP_LINK: usize = 1;

/// QEMU arguments: QEMU's user-mode network (slirp: 10.0.2.0/24, its
/// DHCP server leases 10.0.2.15, the host's 127.0.0.1 is 10.0.2.2) and a
/// device of `model` on it.
pub fn slirp_args(model: Model) -> Vec<String> {
    vec!["-netdev".into(), "user,id=slirp0".into(), "-device".into(), model.device("slirp0", &device_id(SLIRP_LINK), guest_mac(SLIRP_LINK))]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_device_is_named_and_on_the_peers_link() {
        let a = qemu_args_for(4321, 0, Model::VirtioNet);
        assert_eq!(a[0], "-netdev");
        assert_eq!(a[1], "stream,id=peer0,server=off,addr.type=inet,addr.host=127.0.0.1,addr.port=4321");
        assert_eq!(a[2], "-device");
        assert_eq!(a[3], "virtio-net-pci,netdev=peer0,id=opos-net0,disable-legacy=on,mac=52:54:00:12:34:56");
        let b = qemu_args_for(4322, 1, Model::E1000e);
        assert_eq!(b[1], "stream,id=peer1,server=off,addr.type=inet,addr.host=127.0.0.1,addr.port=4322");
        assert_eq!(b[3], "e1000e,netdev=peer1,id=opos-net1,mac=52:54:00:12:34:57");
    }

    #[test]
    fn requests_name_their_peer() {
        assert_eq!(parse_request("OPOS-NETPEER drain 200"), Some((0, "drain 200".into())));
        assert_eq!(parse_request("[x] OPOS-NETPEER@1 rx-burst 5 60\r"), Some((1, "rx-burst 5 60".into())));
        assert_eq!(parse_request("OPOS-NETPEER-AGAIN"), None);
        assert_eq!(parse_request("OPOS-NETPEER@x drain"), None);
        assert_eq!(parse_request("nothing"), None);
    }

    #[test]
    fn slirp_has_a_link_of_its_own() {
        assert_eq!(guest_mac(SLIRP_LINK), [0x52, 0x54, 0x00, 0x12, 0x34, 0x57]);
        assert_eq!(slirp_args(Model::VirtioNet), ["-netdev", "user,id=slirp0", "-device", "virtio-net-pci,netdev=slirp0,id=opos-net1,disable-legacy=on,mac=52:54:00:12:34:57"]);
        assert_eq!(slirp_args(Model::E1000e)[3], "e1000e,netdev=slirp0,id=opos-net1,mac=52:54:00:12:34:57");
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
