//! The peer's scripted TCP (Phase 6 piece 3): its own segment encoder and
//! decoder (RFC 9293 3.1, the checksum over the pseudo-header), written
//! apart from `opos-net`, and scripts that play one end of a connection
//! exactly as written: which segments to lose, what window to offer, which
//! RSTs to send. The peer is 192.0.2.1; it never loses its own segments
//! (the link is lossless) except where a script says so, and answers every
//! data segment with an ACK at once (so the guest sees duplicate ACKs).
//!
//! | Script | What the peer does |
//! | --- | --- |
//! | `tcp-sink PORT LEN DROPS` | accepts the guest's connection on PORT, reads LEN bytes of [`pattern`], losing the data segments numbered in DROPS (comma-separated, from 0; `-` for none) the first time they come; then the guest's FIN, its own FIN; "received LEN bytes, K dropped, R retransmitted, closed" |
//! | `tcp-source PORT LEN` | connects to the guest's PORT and sends LEN bytes of [`pattern`] in 1000-byte segments within the guest's window, each pair swapped and every fifth sent twice; then its FIN, and waits for the guest's; "sent LEN bytes, D duplicate ACKs, closed" |
//! | `tcp-zero-window PORT LEN` | accepts, offers a window of 4000, then closes it for 3 s, answering the guest's probes with a closed window; then opens it and reads the rest; "probes K, received LEN bytes, closed" |
//! | `tcp-rst PORT` | accepts; sends a RST outside the window (nothing must come back), one inside it but not exact (a challenge ACK must), then an exact one; a segment for the connection then draws a RST; "ignored, challenged, reset" |
//! | `tcp-refuse PORT CLOSED` | answers the guest's SYN to PORT with a RST; then sends a SYN to the guest's CLOSED port; "refused, rst-ack" |
//! | `tcp-syn-late PORT N` | ignores the guest's first N SYNs, then accepts and closes as `tcp-sink` does; "syns at T0 T1 ... ms, closed" |

use super::Peer;
use super::frame::{GUEST_MAC, PEER_MAC};
use super::ip::*;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

pub const FIN: u8 = 0x01;
pub const SYN: u8 = 0x02;
pub const RST: u8 = 0x04;
pub const PSH: u8 = 0x08;
pub const ACK: u8 = 0x10;

/// The peer's initial sequence number.
const PEER_ISS: u32 = 0x5EED_0000;
const WAIT: Duration = Duration::from_secs(60);

/// The bytes the kernel's tests and the peer stream to each other: byte
/// `k` of a stream (the kernel computes the same).
pub fn pattern(k: usize) -> u8 {
    (k.wrapping_mul(31) ^ (k >> 9)) as u8
}

/// A TCP segment as the peer sends or reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tcp {
    pub sport: u16,
    pub dport: u16,
    pub seq: u32,
    pub ack: u32,
    pub flags: u8,
    pub win: u16,
    pub mss: Option<u16>,
    pub data: Vec<u8>,
}

impl Tcp {
    pub fn has(&self, f: u8) -> bool {
        self.flags & f != 0
    }
}

fn pseudo(src: Ip, dst: Ip, len: usize) -> Vec<u8> {
    let mut p = Vec::with_capacity(12);
    p.extend_from_slice(&src);
    p.extend_from_slice(&dst);
    p.push(0);
    p.push(6);
    p.extend_from_slice(&(len as u16).to_be_bytes());
    p
}

/// The segment's bytes (the IPv4 payload), checksummed.
pub fn tcp_bytes(src: Ip, dst: Ip, t: &Tcp) -> Vec<u8> {
    let opt_len = if t.mss.is_some() { 4 } else { 0 };
    let mut b = Vec::with_capacity(20 + opt_len + t.data.len());
    b.extend_from_slice(&t.sport.to_be_bytes());
    b.extend_from_slice(&t.dport.to_be_bytes());
    b.extend_from_slice(&t.seq.to_be_bytes());
    b.extend_from_slice(&t.ack.to_be_bytes());
    b.push((((20 + opt_len) / 4) as u8) << 4);
    b.push(t.flags);
    b.extend_from_slice(&t.win.to_be_bytes());
    b.extend_from_slice(&[0, 0, 0, 0]);
    if let Some(m) = t.mss {
        b.extend_from_slice(&[2, 4]);
        b.extend_from_slice(&m.to_be_bytes());
    }
    b.extend_from_slice(&t.data);
    let c = checksum(&[&pseudo(src, dst, b.len()), &b]);
    b[16..18].copy_from_slice(&c.to_be_bytes());
    b
}

/// The segment in a datagram, if its checksum and data offset hold.
pub fn parse_tcp(p: &Ipv4) -> Option<Tcp> {
    let b = &p.payload;
    if p.proto != 6 || b.len() < 20 || p.mf || p.offset != 0 || checksum(&[&pseudo(p.src, p.dst, b.len()), b]) != 0 {
        return None;
    }
    let off = usize::from(b[12] >> 4) * 4;
    if off < 20 || off > b.len() {
        return None;
    }
    let mut mss = None;
    let mut k = 20;
    while k < off {
        match b[k] {
            0 => break,
            1 => k += 1,
            kind => {
                let len = usize::from(*b.get(k + 1)?);
                if len < 2 || k + len > off {
                    return None;
                }
                if kind == 2 && len == 4 {
                    mss = Some(u16::from_be_bytes([b[k + 2], b[k + 3]]));
                }
                k += len;
            }
        }
    }
    let be32 = |a: usize| u32::from_be_bytes([b[a], b[a + 1], b[a + 2], b[a + 3]]);
    Some(Tcp { sport: u16::from_be_bytes([b[0], b[1]]), dport: u16::from_be_bytes([b[2], b[3]]), seq: be32(4), ack: be32(8), flags: b[13], win: u16::from_be_bytes([b[14], b[15]]), mss, data: b[off..].to_vec() })
}

/// `a` before `b`, modulo 2^32.
fn before(a: u32, b: u32) -> bool {
    (a.wrapping_sub(b) as i32) < 0
}

/// One connection as the peer keeps it.
#[derive(Clone, Copy, Debug)]
struct Ep {
    /// The peer's port and the guest's.
    port: u16,
    guest: u16,
    /// The peer's next sequence number, and the next it expects.
    snd: u32,
    rcv: u32,
}

impl Ep {
    fn seg(&self, seq: u32, flags: u8, win: u16, data: &[u8]) -> Tcp {
        Tcp { sport: self.port, dport: self.guest, seq, ack: if flags & ACK != 0 { self.rcv } else { 0 }, flags, win, mss: None, data: data.to_vec() }
    }
}

impl Peer {
    fn tcp_frame(&mut self, t: &Tcp) -> Vec<u8> {
        let id = self.next_id();
        ether(GUEST_MAC, PEER_MAC, 0x0800, &ipv4(PEER_IP, GUEST_IP, 6, id, false, 0, &tcp_bytes(PEER_IP, GUEST_IP, t)))
    }

    fn tcp_send(&mut self, t: &Tcp) -> Result<(), String> {
        let f = self.tcp_frame(t);
        self.send_all(std::iter::once(f)).map(|_| ())
    }

    /// The next segment from the guest to the peer's `port` (any port: 0).
    fn tcp_next(&mut self, port: u16, timeout: Duration) -> Result<Option<Tcp>, String> {
        self.wait(timeout, |_, f, _| parse_ipv4(f).filter(|p| p.src == GUEST_IP && p.dst == PEER_IP).and_then(|p| parse_tcp(&p)).filter(|t| port == 0 || t.dport == port))
    }

    /// Waits for the guest's SYN to `port` and answers it with a SYN-ACK
    /// offering `win`.
    fn tcp_accept(&mut self, port: u16, win: u16) -> Result<Result<Ep, String>, String> {
        let Some(syn) = self.tcp_next(port, WAIT)? else { return Ok(Err(format!("fail no SYN to port {port}"))) };
        if syn.flags != SYN || syn.mss != Some(1460) || syn.win == 0 {
            return Ok(Err(format!("fail SYN {syn:?}")));
        }
        let ep = Ep { port, guest: syn.sport, snd: PEER_ISS.wrapping_add(1), rcv: syn.seq.wrapping_add(1) };
        let mut sa = ep.seg(PEER_ISS, SYN | ACK, win, &[]);
        sa.mss = Some(1460);
        self.tcp_send(&sa)?;
        Ok(Ok(ep))
    }

    /// Reads the guest's stream to its FIN, acknowledging every segment
    /// at once, losing the data segments numbered in `drops` the first
    /// time; `win` is the window offered. Returns the bytes, the segments
    /// lost and the retransmissions seen.
    fn tcp_read_to_fin(&mut self, ep: &mut Ep, drops: &[usize], win: u16, mut got: Vec<u8>, limit: usize) -> Result<Result<(Vec<u8>, usize, usize), String>, String> {
        let mut ooo: BTreeMap<u32, Vec<u8>> = BTreeMap::new();
        let mut fin_at: Option<u32> = None;
        let mut highest = ep.rcv;
        let (mut index, mut dropped, mut again) = (0usize, 0usize, 0usize);
        let mut lost: Vec<u32> = Vec::new();
        loop {
            let Some(t) = self.tcp_next(ep.port, WAIT)? else { return Ok(Err(format!("fail stalled after {} bytes", got.len()))) };
            if t.sport != ep.guest {
                continue;
            }
            if t.has(RST) {
                return Ok(Err(format!("fail RST after {} bytes", got.len())));
            }
            let end = t.seq.wrapping_add(t.data.len() as u32);
            if !t.data.is_empty() {
                if before(t.seq, highest) {
                    again += 1;
                } else {
                    if drops.contains(&index) && !lost.contains(&t.seq) {
                        lost.push(t.seq);
                        dropped += 1;
                        index += 1;
                        highest = end;
                        continue;
                    }
                    index += 1;
                    highest = end;
                }
                ooo.insert(t.seq, t.data.clone());
            }
            if t.has(FIN) {
                fin_at = Some(end);
            }
            // Everything that is now in order.
            while let Some(s) = ooo.keys().copied().find(|s| !before(ep.rcv, *s)) {
                let d = ooo.remove(&s).unwrap_or_default();
                let skip = ep.rcv.wrapping_sub(s) as usize;
                if skip < d.len() {
                    got.extend_from_slice(&d[skip..]);
                    ep.rcv = ep.rcv.wrapping_add((d.len() - skip) as u32);
                }
            }
            ooo.retain(|s, d| before(ep.rcv, s.wrapping_add(d.len() as u32)));
            if got.len() > limit {
                return Ok(Err(format!("fail more than {limit} bytes")));
            }
            let fin = fin_at == Some(ep.rcv);
            if fin {
                ep.rcv = ep.rcv.wrapping_add(1);
            }
            let a = ep.seg(ep.snd, ACK, win, &[]);
            self.tcp_send(&a)?;
            if fin {
                return Ok(Ok((got, dropped, again)));
            }
        }
    }

    /// After the guest's FIN: the peer's FIN, and the guest's ACK of it.
    fn tcp_close_after(&mut self, ep: &mut Ep) -> Result<Result<(), String>, String> {
        let f = ep.seg(ep.snd, FIN | ACK, 65_535, &[]);
        self.tcp_send(&f)?;
        ep.snd = ep.snd.wrapping_add(1);
        loop {
            let Some(t) = self.tcp_next(ep.port, Duration::from_secs(10))? else { return Ok(Err("fail no ACK of the peer's FIN".into())) };
            if t.sport == ep.guest && t.has(ACK) && t.ack == ep.snd {
                return Ok(Ok(()));
            }
        }
    }

    pub(super) fn run_tcp(&mut self, words: &[&str], script: &str) -> Option<Result<String, String>> {
        let num = |i: usize| -> Result<usize, String> { words.get(i).and_then(|w| w.parse().ok()).ok_or_else(|| format!("network peer: bad script {script:?}")) };
        let r = match words.first().copied()? {
            "tcp-sink" => (|| {
                let (port, len) = (num(1)? as u16, num(2)?);
                let drops: Vec<usize> = words.get(3).filter(|w| **w != "-").map(|w| w.split(',').filter_map(|x| x.parse().ok()).collect()).unwrap_or_default();
                let mut ep = match self.tcp_accept(port, 65_535)? {
                    Ok(ep) => ep,
                    Err(v) => return Ok(v),
                };
                let (got, dropped, again) = match self.tcp_read_to_fin(&mut ep, &drops, 65_535, Vec::new(), len)? {
                    Ok(x) => x,
                    Err(v) => return Ok(v),
                };
                if got.len() != len || got.iter().enumerate().any(|(k, &b)| b != pattern(k)) {
                    return Ok(format!("fail received {} bytes of {len}, or different ones", got.len()));
                }
                if let Err(v) = self.tcp_close_after(&mut ep)? {
                    return Ok(v);
                }
                Ok(format!("received {len} bytes, {dropped} dropped, {again} retransmitted, closed"))
            })(),
            "tcp-source" => (|| {
                let (port, len) = (num(1)? as u16, num(2)?);
                let mut ep = Ep { port: 40_000, guest: port, snd: PEER_ISS, rcv: 0 };
                let mut syn = ep.seg(PEER_ISS, SYN, 65_535, &[]);
                syn.mss = Some(1000);
                self.tcp_send(&syn)?;
                let Some(sa) = self.tcp_next(40_000, Duration::from_secs(10))? else { return Ok("fail no SYN-ACK".into()) };
                if sa.flags != SYN | ACK || sa.ack != PEER_ISS.wrapping_add(1) {
                    return Ok(format!("fail SYN-ACK {sa:?}"));
                }
                ep.snd = PEER_ISS.wrapping_add(1);
                ep.rcv = sa.seq.wrapping_add(1);
                let a = ep.seg(ep.snd, ACK, 65_535, &[]);
                self.tcp_send(&a)?;
                let base = ep.snd;
                let (mut una, mut wnd) = (0usize, usize::from(sa.win));
                let (mut next, mut dupacks, mut last_ack) = (0usize, 0usize, base);
                let mut stall = Instant::now();
                while una < len {
                    // A window's worth, in pairs swapped, every fifth twice.
                    let mut batch: Vec<(usize, usize)> = Vec::new();
                    while next < len && next + 1000.min(len - next) <= una + wnd {
                        let n = 1000.min(len - next);
                        batch.push((next, n));
                        next += n;
                    }
                    for pair in batch.chunks(2) {
                        for &(off, n) in pair.iter().rev() {
                            let data: Vec<u8> = (off..off + n).map(pattern).collect();
                            let s = ep.seg(base.wrapping_add(off as u32), ACK | PSH, 65_535, &data);
                            self.tcp_send(&s)?;
                            if (off / 1000) % 5 == 4 {
                                self.tcp_send(&s)?;
                            }
                        }
                    }
                    let Some(t) = self.tcp_next(40_000, Duration::from_millis(500))? else {
                        if stall.elapsed() > Duration::from_secs(20) {
                            return Ok(format!("fail stalled at {una} of {len}"));
                        }
                        // Nothing came: send from the first unacknowledged
                        // byte again.
                        next = una;
                        continue;
                    };
                    if !t.has(ACK) || t.has(RST) {
                        return Ok(format!("fail {t:?}"));
                    }
                    let acked = t.ack.wrapping_sub(base) as usize;
                    if acked > len {
                        return Ok(format!("fail ACK of {acked} bytes of {len}"));
                    }
                    if t.ack == last_ack && t.data.is_empty() && una < next {
                        dupacks += 1;
                    }
                    if acked > una {
                        una = acked;
                        stall = Instant::now();
                    }
                    last_ack = t.ack;
                    wnd = usize::from(t.win);
                    next = next.max(una);
                }
                ep.snd = base.wrapping_add(len as u32);
                let f = ep.seg(ep.snd, FIN | ACK, 65_535, &[]);
                self.tcp_send(&f)?;
                ep.snd = ep.snd.wrapping_add(1);
                // The guest acknowledges the FIN, reads to the end, closes.
                let mut fin_acked = false;
                let mut their_fin = false;
                let end = Instant::now() + Duration::from_secs(30);
                while !(fin_acked && their_fin) {
                    let Some(t) = self.tcp_next(40_000, end.saturating_duration_since(Instant::now()))? else { return Ok(format!("fail close: FIN acknowledged {fin_acked}, the guest's FIN {their_fin}")) };
                    if t.has(RST) {
                        return Ok(format!("fail RST while closing: {t:?}"));
                    }
                    fin_acked |= t.has(ACK) && t.ack == ep.snd;
                    if t.has(FIN) && t.seq == ep.rcv {
                        their_fin = true;
                        ep.rcv = ep.rcv.wrapping_add(1);
                        let a = ep.seg(ep.snd, ACK, 65_535, &[]);
                        self.tcp_send(&a)?;
                    }
                }
                Ok(format!("sent {len} bytes, {dupacks} duplicate ACKs, closed"))
            })(),
            "tcp-zero-window" => (|| {
                let (port, len) = (num(1)? as u16, num(2)?);
                let mut ep = match self.tcp_accept(port, 4000)? {
                    Ok(ep) => ep,
                    Err(v) => return Ok(v),
                };
                // 4000 bytes, then the window shuts.
                let mut got = Vec::new();
                while got.len() < 4000 {
                    let Some(t) = self.tcp_next(port, WAIT)? else { return Ok(format!("fail stalled at {}", got.len())) };
                    if t.seq != ep.rcv || t.data.is_empty() {
                        continue;
                    }
                    if got.len() + t.data.len() > 4000 {
                        return Ok(format!("fail {} bytes beyond a window of 4000", got.len() + t.data.len() - 4000));
                    }
                    got.extend_from_slice(&t.data);
                    ep.rcv = ep.rcv.wrapping_add(t.data.len() as u32);
                    let win = (4000 - got.len()) as u16;
                    let a = ep.seg(ep.snd, ACK, win, &[]);
                    self.tcp_send(&a)?;
                }
                let mut probes = 0;
                let end = Instant::now() + Duration::from_secs(3);
                while let Some(t) = self.tcp_next(port, end.saturating_duration_since(Instant::now()))? {
                    if t.data.len() > 1 {
                        return Ok(format!("fail {} bytes into a closed window", t.data.len()));
                    }
                    if t.data.len() == 1 && t.seq == ep.rcv {
                        probes += 1;
                    }
                    // Not taken: the window is still shut.
                    let a = ep.seg(ep.snd, ACK, 0, &[]);
                    self.tcp_send(&a)?;
                }
                let a = ep.seg(ep.snd, ACK, 65_535, &[]);
                self.tcp_send(&a)?;
                let (got, _, _) = match self.tcp_read_to_fin(&mut ep, &[], 65_535, got, len)? {
                    Ok(x) => x,
                    Err(v) => return Ok(v),
                };
                if got.len() != len || got.iter().enumerate().any(|(k, &b)| b != pattern(k)) {
                    return Ok(format!("fail received {} bytes of {len}, or different ones", got.len()));
                }
                if let Err(v) = self.tcp_close_after(&mut ep)? {
                    return Ok(v);
                }
                Ok(format!("probes {probes}, received {len} bytes, closed"))
            })(),
            "tcp-rst" => (|| {
                let port = num(1)? as u16;
                let ep = match self.tcp_accept(port, 65_535)? {
                    Ok(ep) => ep,
                    Err(v) => return Ok(v),
                };
                let Some(a) = self.tcp_next(port, Duration::from_secs(10))? else { return Ok("fail no ACK of the SYN-ACK".into()) };
                if a.flags & ACK == 0 || a.ack != ep.snd {
                    return Ok(format!("fail {a:?}"));
                }
                // Outside the window: nothing comes back.
                let r = ep.seg(ep.snd.wrapping_add(200_000), RST, 0, &[]);
                self.tcp_send(&r)?;
                if let Some(t) = self.tcp_next(port, Duration::from_millis(500))? {
                    return Ok(format!("fail answered a RST outside the window: {t:?}"));
                }
                // Inside, not exact: a challenge ACK.
                let r = ep.seg(ep.snd.wrapping_add(1000), RST, 0, &[]);
                self.tcp_send(&r)?;
                match self.tcp_next(port, Duration::from_secs(5))? {
                    Some(t) if t.flags == ACK && t.ack == ep.snd && t.seq == ep.rcv => {}
                    other => return Ok(format!("fail no challenge ACK: {other:?}")),
                }
                // Exact: the connection goes; what follows draws a RST.
                let r = ep.seg(ep.snd, RST, 0, &[]);
                self.tcp_send(&r)?;
                let d = ep.seg(ep.snd, ACK | PSH, 65_535, b"after the reset");
                self.tcp_send(&d)?;
                match self.tcp_next(port, Duration::from_secs(5))? {
                    Some(t) if t.has(RST) && t.seq == ep.rcv => {}
                    other => return Ok(format!("fail no RST after the reset: {other:?}")),
                }
                Ok("ignored, challenged, reset".into())
            })(),
            "tcp-refuse" => (|| {
                let (port, closed) = (num(1)? as u16, num(2)? as u16);
                let Some(syn) = self.tcp_next(port, WAIT)? else { return Ok("fail no SYN".into()) };
                let r = Tcp { sport: port, dport: syn.sport, seq: 0, ack: syn.seq.wrapping_add(1), flags: RST | ACK, win: 0, mss: None, data: Vec::new() };
                self.tcp_send(&r)?;
                let s = Tcp { sport: 40_001, dport: closed, seq: 777, ack: 0, flags: SYN, win: 1000, mss: Some(1460), data: Vec::new() };
                self.tcp_send(&s)?;
                Ok(match self.tcp_next(40_001, Duration::from_secs(5))? {
                    Some(t) if t.flags == RST | ACK && t.ack == 778 && t.seq == 0 => "refused, rst-ack".into(),
                    other => format!("fail answer to a SYN for a closed port: {other:?}"),
                })
            })(),
            "tcp-syn-late" => (|| {
                let (port, n) = (num(1)? as u16, num(2)?);
                let mut at = Vec::new();
                let start = Instant::now();
                let mut first = None;
                while at.len() < n {
                    let Some(t) = self.tcp_next(port, WAIT)? else { return Ok(format!("fail only {} SYNs", at.len())) };
                    if t.flags != SYN {
                        return Ok(format!("fail {t:?}"));
                    }
                    if *first.get_or_insert(t.clone()) != t {
                        return Ok(format!("fail the SYN changed: {t:?}"));
                    }
                    at.push(start.elapsed().as_millis());
                }
                let mut ep = match self.tcp_accept(port, 65_535)? {
                    Ok(ep) => ep,
                    Err(v) => return Ok(v),
                };
                at.push(start.elapsed().as_millis());
                let t0 = at[0];
                if let Err(v) = self.tcp_read_to_fin(&mut ep, &[], 65_535, Vec::new(), 0)? {
                    return Ok(v);
                }
                if let Err(v) = self.tcp_close_after(&mut ep)? {
                    return Ok(v);
                }
                Ok(format!("syns at {} ms, closed", at.iter().map(|t| (t - t0).to_string()).collect::<Vec<_>>().join(" ")))
            })(),
            _ => return None,
        };
        Some(r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segments_round_trip_with_their_checksum() {
        let t = Tcp { sport: 80, dport: 49152, seq: 0xFFFF_FFF0, ack: 7, flags: SYN | ACK, win: 1000, mss: Some(1460), data: b"hi".to_vec() };
        let b = tcp_bytes(PEER_IP, GUEST_IP, &t);
        let p = |payload: Vec<u8>| Ipv4 { src: PEER_IP, dst: GUEST_IP, proto: 6, ttl: 64, id: 0, df: false, mf: false, offset: 0, payload, header: Vec::new() };
        assert_eq!(parse_tcp(&p(b.clone())), Some(t));
        let mut bad = b.clone();
        bad[21] ^= 1;
        assert_eq!(parse_tcp(&p(bad)), None);
        // From another address the pseudo-header differs.
        let mut q = p(b);
        q.src = [192, 0, 2, 2];
        assert_eq!(parse_tcp(&q), None);
    }

    #[test]
    fn sequence_order_wraps() {
        assert!(before(0xFFFF_FFFF, 0) && !before(0, 0xFFFF_FFFF) && !before(5, 5));
    }

    #[test]
    fn the_pattern_is_not_periodic_in_a_segment() {
        let a: Vec<u8> = (0..1460).map(pattern).collect();
        let b: Vec<u8> = (1460..2920).map(pattern).collect();
        assert_ne!(a, b);
    }
}
