//! The stack's targets: one `opos-net` stack each, kept from input to
//! input (so state built by one packet meets the next), fed the
//! protocol's packets wrapped in what carries them. An input is a list of
//! records ([`crate::engine::records`]): a byte of flags, then the bytes
//! of the protocol under test. Flag bit 0 puts the checksums right after
//! the mutation, so the mutated bytes reach the parsers behind them.
//!
//! The features of a run are the stack's drop reasons and counters it
//! moved, how many frames the stack sent in answer, the events it raised,
//! and the TCP connection's state.

use crate::engine::{self, Memory, Target, bucket, records, sig};
use crate::rng::Rng;
use crate::wire::*;
use opos_net::stack::{DROP_KINDS, Family, SocketId};
use opos_net::tcp::State;
use opos_net::{Driver, Ipv4, Ipv6, SockAddr, Stack, Timing};

/// The interface's index.
const IF: u32 = 2;
/// A listener's port, and the bound UDP ports.
const LISTEN: u16 = 80;
const UDP_PORTS: [u16; 4] = [7, 53, 68, 4000];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Proto {
    Ethernet,
    Arp,
    Ipv4,
    Icmp,
    Udp,
    Tcp,
    Ipv6,
    Icmpv6,
    Dhcp,
}

pub const ALL: [Proto; 9] = [Proto::Ethernet, Proto::Arp, Proto::Ipv4, Proto::Icmp, Proto::Udp, Proto::Tcp, Proto::Ipv6, Proto::Icmpv6, Proto::Dhcp];

/// What the stack sends: kept (the last ones), to learn its sequence
/// numbers and DHCP transactions.
#[derive(Default)]
struct Wire {
    frames: Vec<Vec<u8>>,
    sent: usize,
}

impl Driver for Wire {
    fn transmit(&mut self, _iface: u32, len: usize, fill: &mut dyn FnMut(&mut [u8])) -> bool {
        assert!((14..=1514).contains(&len), "the stack sent a frame of {len} bytes");
        let mut b = vec![0u8; len];
        fill(&mut b);
        self.sent += 1;
        if self.frames.len() >= 64 {
            self.frames.remove(0);
        }
        self.frames.push(b);
        true
    }
}

pub struct StackTarget {
    proto: Proto,
    s: Stack,
    w: Wire,
    now: u64,
    /// The established connection (accepted from the listener) and the
    /// peer's port of it.
    conn: Option<(SocketId, u16)>,
    next_port: u16,
    echo_ident: u16,
    runs: u64,
    /// The bound UDP sockets, and the IPv4 listener.
    udp: Vec<SocketId>,
    listener: Option<SocketId>,
    /// The counters before and after an input, and the text they are
    /// read from.
    before: Vec<u64>,
    after: Vec<u64>,
    text: String,
}

fn timing() -> Timing {
    Timing { probes: 0, announcements: 0, dad_transmits: 0, ..Timing::default() }
}

impl StackTarget {
    pub fn new(proto: Proto) -> StackTarget {
        let mut s = Stack::new([0x5A; 32], timing());
        let mut w = Wire::default();
        s.add_ethernet(IF, OUR_MAC, true);
        if proto == Proto::Dhcp {
            s.enable_dhcp(0, &mut w, IF, b"OPOS", None);
        } else {
            s.add_address(0, IF, Ipv4(ME), 24, Some(Ipv4(PEER))).expect("an address");
            s.add_neighbour(IF, Ipv4(PEER), PEER_MAC);
        }
        s.enable_ipv6(0, &mut w, IF, [3; 32]);
        let _ = s.add_address6(0, IF, Ipv6(ME6), 64);
        s.add_neighbour6(IF, Ipv6(PEER6), PEER_MAC);
        s.poll(0, &mut w);
        let mut udp = Vec::new();
        for port in UDP_PORTS {
            if let Ok(id) = s.udp_open() {
                let _ = s.udp_bind(id, SockAddr::v4(Ipv4::UNSPECIFIED, port));
                udp.push(id);
            }
            if let Ok(id) = s.udp_open_in(Family::V6 { only: true }) {
                let _ = s.udp_bind(id, SockAddr::v6(Ipv6::UNSPECIFIED, port));
                udp.push(id);
            }
        }
        let mut listener = None;
        for fam in [Family::V4, Family::V6 { only: true }] {
            let l = s.tcp_open_in(fam).expect("a socket");
            let any = if fam == Family::V4 { SockAddr::v4(Ipv4::UNSPECIFIED, LISTEN) } else { SockAddr::v6(Ipv6::UNSPECIFIED, LISTEN) };
            s.tcp_bind(l, any).expect("bound");
            s.tcp_listen(l, 16).expect("listening");
            listener.get_or_insert(l);
        }
        let e = s.echo_open().expect("an echo socket");
        let echo_ident = s.echo_ident(e).unwrap_or(0);
        StackTarget { proto, s, w, now: 1_000_000, conn: None, next_port: 40_000, echo_ident, runs: 0, udp, listener, before: Vec::new(), after: Vec::new(), text: String::new() }
    }

    /// A connection from the peer to the listener, made by a handshake of
    /// the harness's own (not part of an input), with data in flight from
    /// the stack.
    fn connect(&mut self) {
        if let Some((id, _)) = self.conn {
            if matches!(self.s.tcp_state(id), Ok(State::Established | State::CloseWait)) {
                return;
            }
            let _ = self.s.tcp_close(self.now, &mut self.w, id);
            let _ = self.s.tcp_abort(self.now, &mut self.w, id);
            self.conn = None;
        }
        self.next_port = if self.next_port >= 60_000 { 40_000 } else { self.next_port + 1 };
        let port = self.next_port;
        let irs = 0x1000_0000u32.wrapping_mul(u32::from(port));
        self.w.frames.clear();
        self.feed4(6, &tcp(port, LISTEN, irs, 0, SYN, 65_535, &[2, 4, 5, 0xB4, 1, 3, 3, 7, 4, 2], &[]), true);
        let Some(iss) = self.w.frames.iter().rev().find_map(|f| syn_ack(f, port)) else { return };
        self.feed4(6, &tcp(port, LISTEN, irs.wrapping_add(1), iss.wrapping_add(1), ACK, 65_535, &[], &[]), true);
        let Some(l) = self.listener else { return };
        if let Ok((id, _)) = self.s.tcp_accept(l) {
            let _ = self.s.tcp_send(self.now, &mut self.w, id, &[0x42; 6000]);
            self.conn = Some((id, port));
        }
    }

    fn feed(&mut self, frame: &[u8]) {
        self.s.receive(self.now, &mut self.w, IF, frame);
        self.now += 50;
    }

    fn feed4(&mut self, proto: u8, seg: &[u8], fix: bool) {
        let mut seg = seg.to_vec();
        if fix {
            fix4(&mut seg, proto, PEER, ME);
        }
        let p = ipv4(PEER, ME, proto, 7, 0, 64, &[], &seg);
        self.feed(&eth(OUR_MAC, PEER_MAC, 0x0800, &p));
    }

    /// The client's current DHCP transaction id (from its last message).
    fn xid(&self) -> Option<u32> {
        self.w.frames.iter().rev().find(|f| f.len() > 300 && f[12..14] == [8, 0] && f[23] == 17 && f[36..38] == [0, 67]).map(|f| u32::from_be_bytes([f[46], f[47], f[48], f[49]]))
    }

    /// One record's frame.
    fn frame_of(&mut self, flags: u8, b: &[u8]) -> Vec<u8> {
        let fix = flags & 1 != 0;
        let dst_mac = if flags & 2 != 0 { BCAST } else { OUR_MAC };
        match self.proto {
            Proto::Ethernet => b.to_vec(),
            Proto::Arp => eth(dst_mac, PEER_MAC, 0x0806, b),
            Proto::Ipv4 => {
                let mut p = b.to_vec();
                if fix && p.len() >= 20 {
                    let hl = (usize::from(p[0] & 15) * 4).clamp(20, p.len());
                    p[10] = 0;
                    p[11] = 0;
                    let c = csum(&[&p[..hl]]);
                    p[10..12].copy_from_slice(&c.to_be_bytes());
                }
                eth(dst_mac, PEER_MAC, 0x0800, &p)
            }
            Proto::Icmp | Proto::Udp => {
                let proto = if self.proto == Proto::Icmp { 1 } else { 17 };
                let dst = if flags & 2 != 0 { [255; 4] } else { ME };
                let mut seg = b.to_vec();
                if fix {
                    fix4(&mut seg, proto, PEER, dst);
                }
                eth(dst_mac, PEER_MAC, 0x0800, &ipv4(PEER, dst, proto, self.runs as u16, 0, 64, &[], &seg))
            }
            Proto::Tcp => {
                let mut seg = b.to_vec();
                // Bit 1: the sequence and acknowledgment numbers are
                // offsets from the connection's (and its ports are its).
                if flags & 2 != 0 && seg.len() >= 20 {
                    self.connect();
                    if let Some((id, port)) = self.conn {
                        if let Some(c) = self.s.tcp_conn(id) {
                            let (irs, iss) = (c.irs, c.iss);
                            let seq = irs.wrapping_add(1).wrapping_add(u32::from_be_bytes([seg[4], seg[5], seg[6], seg[7]]));
                            let ack = iss.wrapping_add(1).wrapping_add(u32::from_be_bytes([seg[8], seg[9], seg[10], seg[11]]));
                            seg[0..2].copy_from_slice(&port.to_be_bytes());
                            seg[2..4].copy_from_slice(&LISTEN.to_be_bytes());
                            seg[4..8].copy_from_slice(&seq.to_be_bytes());
                            seg[8..12].copy_from_slice(&ack.to_be_bytes());
                        }
                    }
                }
                if flags & 4 != 0 && seg.len() >= 4 {
                    seg[2..4].copy_from_slice(&LISTEN.to_be_bytes());
                }
                if fix {
                    fix4(&mut seg, 6, PEER, ME);
                }
                eth(OUR_MAC, PEER_MAC, 0x0800, &ipv4(PEER, ME, 6, self.runs as u16, 0x4000, 64, &[], &seg))
            }
            Proto::Ipv6 => {
                let mut p = b.to_vec();
                if fix {
                    fix6_packet(&mut p);
                }
                let mac = if p.len() >= 40 && p[24] == 0xFF { mcast_mac(p[24..40].try_into().unwrap_or([0; 16])) } else { OUR_MAC };
                eth(mac, PEER_MAC, 0x86DD, &p)
            }
            Proto::Icmpv6 => {
                // Bit 1: from the router's link-local address to all
                // nodes; bit 2: hop limit 64 instead of 255.
                let (src, dst) = if flags & 2 != 0 { (PEER_LL, ALL_NODES) } else { (PEER6, ME6) };
                let hops = if flags & 4 != 0 { 64 } else { 255 };
                let mut m = b.to_vec();
                if fix {
                    fix6(&mut m, 58, src, dst);
                }
                let mac = if dst[0] == 0xFF { mcast_mac(dst) } else { OUR_MAC };
                eth(mac, PEER_MAC, 0x86DD, &ipv6(src, dst, 58, hops, &m))
            }
            Proto::Dhcp => {
                let mut m = b.to_vec();
                // Bit 1: the client's own transaction id.
                if flags & 2 == 0 && m.len() >= 8 {
                    if let Some(x) = self.xid() {
                        m[4..8].copy_from_slice(&x.to_be_bytes());
                    }
                }
                let dst = if flags & 4 != 0 { ME } else { [255; 4] };
                let mut u = udp(67, 68, &m);
                if fix {
                    fix4(&mut u, 17, PEER, dst);
                }
                eth(if flags & 4 != 0 { OUR_MAC } else { BCAST }, PEER_MAC, 0x0800, &ipv4(PEER, dst, 17, self.runs as u16, 0, 64, &[], &u))
            }
        }
    }
}

/// The stack's counters in order (all but the drops, counted apart),
/// read from their Debug form so that new counters count without a change
/// here; `text` is a buffer kept between calls.
fn counters(stats: &opos_net::stack::Stats, text: &mut String, out: &mut Vec<u64>) {
    use std::fmt::Write;
    text.clear();
    out.clear();
    let _ = write!(text, "{stats:?}");
    for part in text.split(", ") {
        if let Some((_, value)) = part.split_once(": ") {
            if let Ok(v) = value.trim_end_matches(" }").parse::<u64>() {
                out.push(v);
            }
        }
    }
}

/// Our ISS from a SYN-ACK to the peer's `port`.
fn syn_ack(f: &[u8], port: u16) -> Option<u32> {
    if f.len() < 54 || f[12..14] != [8, 0] || f[23] != 6 {
        return None;
    }
    let t = &f[14 + usize::from(f[14] & 15) * 4..];
    (t.len() >= 20 && u16::from_be_bytes([t[2], t[3]]) == port && t[13] & (SYN | ACK) == SYN | ACK).then(|| u32::from_be_bytes([t[4], t[5], t[6], t[7]]))
}

/// Puts an IPv6 packet's payload length and its upper layer's checksum
/// right, past its extension headers (not in a fragment).
fn fix6_packet(p: &mut [u8]) {
    if p.len() < 40 {
        return;
    }
    let len = (p.len() - 40).min(0xFFFF) as u16;
    p[4..6].copy_from_slice(&len.to_be_bytes());
    let (mut next, mut at) = (p[6], 40usize);
    for _ in 0..12 {
        match next {
            0 | 43 | 60 if at + 2 <= p.len() => {
                next = p[at];
                at += (usize::from(p[at + 1]) + 1) * 8;
            }
            _ => break,
        }
    }
    if at > p.len() || !matches!(next, 6 | 17 | 58) {
        return;
    }
    let (src, dst): ([u8; 16], [u8; 16]) = (p[8..24].try_into().unwrap_or([0; 16]), p[24..40].try_into().unwrap_or([0; 16]));
    fix6(&mut p[at..], next, src, dst);
}

impl Target for StackTarget {
    fn name(&self) -> &'static str {
        match self.proto {
            Proto::Ethernet => "ethernet",
            Proto::Arp => "arp",
            Proto::Ipv4 => "ipv4",
            Proto::Icmp => "icmp",
            Proto::Udp => "udp",
            Proto::Tcp => "tcp",
            Proto::Ipv6 => "ipv6",
            Proto::Icmpv6 => "icmpv6",
            Proto::Dhcp => "dhcp",
        }
    }

    fn records(&self) -> bool {
        true
    }

    fn max_input(&self) -> usize {
        24 * 1600
    }

    fn memory(&self) -> Memory {
        // The stack's own limits (ARCHITECTURE's table): reassembly, held
        // packets, socket queues and the TCP connections' buffers, with
        // the campaign's own (corpus, records) on top.
        Memory::Live(96 << 20)
    }

    fn generate(&mut self, r: &mut Rng) -> Vec<u8> {
        let n = 1 + r.size(8);
        let recs: Vec<Vec<u8>> = (0..n).map(|_| gen_record(self.proto, r, self.echo_ident)).collect();
        engine::join(&recs)
    }

    fn run(&mut self, input: &[u8]) -> Vec<u64> {
        self.runs += 1;
        let before = self.s.stats.drops;
        counters(&self.s.stats, &mut self.text, &mut self.before);
        let sent = self.w.sent;
        for rec in records(input) {
            if rec.is_empty() {
                continue;
            }
            let f = self.frame_of(rec[0], &rec[1..]);
            if f.len() <= 1514 {
                self.feed(&f);
            }
        }
        self.now += 1 + (input.len() as u64 % 7) * 40_000;
        self.s.poll(self.now, &mut self.w);
        let mut features = Vec::new();
        while let Some(e) = self.s.take_event() {
            features.push(sig(&[1, engine::variant(&format!("{e:?}"))]));
        }
        // Drain what sockets got, as a program would.
        for &id in &self.udp {
            while self.s.udp_recv(id).is_ok() {}
        }
        if let Some((id, _)) = self.conn {
            let mut buf = [0u8; 4096];
            let _ = self.s.tcp_recv(self.now, &mut self.w, id, &mut buf);
            if self.runs % 64 == 0 {
                let _ = self.s.tcp_send(self.now, &mut self.w, id, &[0x43; 3000]);
            }
        }
        // A DHCP client started again now and then, so every state meets
        // the replies.
        if self.proto == Proto::Dhcp && self.runs % 512 == 0 {
            self.s.restart_dhcp(self.now, &mut self.w, IF);
        }
        for k in 0..DROP_KINDS {
            if self.s.stats.drops[k] != before[k] {
                features.push(sig(&[2, k as u64]));
            }
        }
        features.push(sig(&[3, bucket(self.w.sent - sent)]));
        // Each counter that moved, by how much (its order of magnitude).
        counters(&self.s.stats, &mut self.text, &mut self.after);
        for (k, (a, b)) in self.before.iter().zip(&self.after).enumerate() {
            if b != a {
                features.push(sig(&[5, k as u64, bucket(b.wrapping_sub(*a) as usize)]));
            }
        }
        // The TCP connection's state after the input.
        if let Some((id, _)) = self.conn {
            let state = self.s.tcp_state(id).map_or(String::new(), |st| format!("{st:?}"));
            features.push(sig(&[4, engine::variant(&state)]));
        }
        features
    }
}

// ------------------------------------------------------- generators ----

/// One record of `proto`: its flags byte (checksums put right, most of
/// the time) and a packet made from the protocol's structure.
fn gen_record(proto: Proto, r: &mut Rng, ident: u16) -> Vec<u8> {
    let mut flags = if r.one_in(8) { 0 } else { 1 };
    flags |= (r.byte() & 6) as u8;
    let body = match proto {
        Proto::Ethernet => gen_ethernet(r, ident),
        Proto::Arp => gen_arp(r),
        Proto::Ipv4 => gen_ipv4(r),
        Proto::Icmp => gen_icmp(r, ident),
        Proto::Udp => gen_udp(r),
        Proto::Tcp => {
            // Mostly the connection's own numbers.
            if !r.one_in(4) {
                flags |= 2;
            }
            gen_tcp(r)
        }
        Proto::Ipv6 => gen_ipv6(r),
        Proto::Icmpv6 => gen_icmpv6(r, ident),
        Proto::Dhcp => gen_dhcp(r),
    };
    let mut rec = vec![flags];
    rec.extend_from_slice(&body);
    rec
}

fn gen_ethernet(r: &mut Rng, ident: u16) -> Vec<u8> {
    let dst = *r.pick(&[OUR_MAC, BCAST, PEER_MAC, [0x01, 0, 0x5e, 0, 0, 1], [0x33, 0x33, 0, 0, 0, 1]]);
    match r.below(6) {
        0 => eth(dst, PEER_MAC, 0x0806, &gen_arp(r)),
        1 => eth(dst, PEER_MAC, 0x0800, &gen_ipv4(r)),
        2 => eth(dst, PEER_MAC, 0x86DD, &gen_ipv6(r)),
        3 => {
            let mut m = gen_icmp(r, ident);
            fix4(&mut m, 1, PEER, ME);
            eth(dst, PEER_MAC, 0x0800, &ipv4(PEER, ME, 1, 1, 0, 64, &[], &m))
        }
        4 => eth(dst, *r.pick(&[PEER_MAC, OUR_MAC, BCAST]), r.edgy(16) as u16, &r.bytes_upto(1500)),
        _ => r.bytes_upto(1514),
    }
}

fn gen_arp(r: &mut Rng) -> Vec<u8> {
    let ip = |r: &mut Rng| *r.pick(&[ME, PEER, [0; 4], [192, 0, 2, 77], [255; 4], [127, 0, 0, 1], [224, 0, 0, 1]]);
    let mac = |r: &mut Rng| *r.pick(&[PEER_MAC, OUR_MAC, BCAST, [0; 6], [0x02, 9, 9, 9, 9, 9]]);
    let op = if r.one_in(8) { r.u16() } else { 1 + r.below(2) as u16 };
    let mut a = arp(op, mac(r), ip(r), mac(r), ip(r));
    if r.one_in(6) {
        // Another hardware or protocol type, or lengths.
        let k = r.below(6);
        a[k] = r.byte();
    }
    if r.one_in(6) {
        a.truncate(r.below(a.len()));
    }
    a
}

fn gen_ip_options(r: &mut Rng) -> Vec<u8> {
    let mut o = Vec::new();
    for _ in 0..r.below(4) {
        match r.below(7) {
            0 => o.push(0),
            1 => o.push(1),
            2 => o.extend_from_slice(&[7, 11, 4, 0, 0, 0, 0, 0, 0, 0, 0]), // record route
            3 => o.extend_from_slice(&[68, 12, 5, 0, 0, 0, 0, 0, 0, 0, 0, 0]), // timestamp
            4 => o.extend_from_slice(&[131, 7, 4, 192, 0, 2, 9]), // loose source route
            5 => o.extend_from_slice(&[148, 4, 0, 0]),             // router alert
            _ => {
                let len = r.below(12) as u8;
                o.push(r.byte());
                o.push(len);
                o.extend(r.bytes(usize::from(len.saturating_sub(2))));
            }
        }
    }
    o
}

/// An IPv4 packet: whole, or one of a datagram's fragments.
fn gen_ipv4(r: &mut Rng) -> Vec<u8> {
    let proto = { let x = r.byte(); *r.pick(&[1u8, 6, 17, 17, 2, 253, x]) };
    let dst = *r.pick(&[ME, ME, [255; 4], [192, 0, 2, 255], [224, 0, 0, 1], [10, 9, 9, 9]]);
    let src = *r.pick(&[PEER, PEER, [0; 4], [127, 0, 0, 1], ME, [192, 0, 2, 255], [10, 1, 1, 1]]);
    let opts = if r.one_in(4) { gen_ip_options(r) } else { Vec::new() };
    let mut payload = match proto {
        17 => udp(r.u16(), *r.pick(&UDP_PORTS), &r.bytes_upto(3000)),
        1 => icmp(8, 0, [0, 1, 0, 1], &r.bytes_upto(3000)),
        _ => r.bytes_upto(3000),
    };
    fix4(&mut payload, proto, src, dst);
    let id = r.below(4) as u16;
    let ttl = *r.pick(&[64u8, 1, 0, 255]);
    if r.one_in(2) && payload.len() > 16 {
        // A fragment: an offset in eight-byte units, more to come or not,
        // overlapping, repeated or out of the datagram.
        let unit = 8 * (1 + r.below(64));
        let k = r.below(payload.len().div_ceil(unit));
        let start = if r.one_in(6) { r.below(payload.len()) & !7 } else { k * unit };
        let end = (start + if r.one_in(5) { r.size(1480) } else { unit }).min(payload.len());
        let more = end < payload.len() || r.one_in(8);
        let mut frag = ((start / 8) as u16 & 0x1FFF) | if more { 0x2000 } else { 0 };
        if r.one_in(10) {
            frag |= 0x8000; // the reserved flag
        }
        if r.one_in(12) {
            frag = r.u16();
        }
        let mut p = ipv4(src, dst, proto, id, frag, ttl, &opts, payload.get(start..end).unwrap_or(&[]));
        if r.one_in(10) {
            let t = r.edgy(16) as u16;
            p[2..4].copy_from_slice(&t.to_be_bytes());
        }
        return p;
    }
    let mut p = ipv4(src, dst, proto, id, if r.one_in(3) { 0x4000 } else { 0 }, ttl, &opts, &payload);
    if r.one_in(10) {
        p[0] = (p[0] & 0xF0) | r.below(16) as u8;
    }
    p
}

fn gen_icmp(r: &mut Rng, ident: u16) -> Vec<u8> {
    // A packet of ours being quoted: UDP from a bound port, TCP from the
    // listener, an echo request of the echo socket.
    let quoted = |r: &mut Rng| -> Vec<u8> {
        let inner = match r.below(3) {
            0 => {
                let mut u = udp(*r.pick(&UDP_PORTS), r.u16(), b"quoted");
                fix4(&mut u, 17, ME, PEER);
                ipv4(ME, PEER, 17, 9, 0, 64, &[], &u)
            }
            1 => ipv4(ME, PEER, 6, 9, 0x4000, 64, &[], &tcp(LISTEN, r.u16(), r.u32(), 0, SYN | ACK, 1000, &[], &[])),
            _ => ipv4(ME, PEER, 1, 9, 0, 64, &[], &icmp(8, 0, [(ident >> 8) as u8, ident as u8, 0, 1], b"q")),
        };
        let keep = if r.one_in(2) { 28 } else { r.size(inner.len()) };
        inner[..keep.min(inner.len())].to_vec()
    };
    match r.below(9) {
        0 => icmp(8, 0, [r.byte(), r.byte(), r.byte(), r.byte()], &r.bytes_upto(1400)),
        1 => icmp(0, 0, [(ident >> 8) as u8, ident as u8, 0, r.byte()], &r.bytes_upto(64)),
        2 => {
            let q = quoted(r);
            icmp(3, r.below(16) as u8, [0, 0, (r.size(1500) >> 8) as u8, r.byte()], &q)
        }
        3 => {
            let q = quoted(r);
            icmp(11, r.below(2) as u8, [0; 4], &q)
        }
        4 => {
            let q = quoted(r);
            icmp(12, 0, [r.byte(), 0, 0, 0], &q)
        }
        5 => {
            let q = quoted(r);
            icmp(5, r.below(4) as u8, [192, 0, 2, 9], &q)
        }
        6 => icmp(13, 0, [0, 1, 0, 1], &r.bytes(12)),
        7 => icmp(r.byte(), r.byte(), [r.byte(); 4], &r.bytes_upto(100)),
        _ => r.bytes_upto(64),
    }
}

fn gen_udp(r: &mut Rng) -> Vec<u8> {
    let dport = if r.one_in(5) { r.u16() } else { *r.pick(&UDP_PORTS) };
    let mut u = udp(r.u16(), dport, &r.bytes_upto(1400));
    if r.one_in(5) {
        let l = r.edgy(16) as u16;
        u[4..6].copy_from_slice(&l.to_be_bytes());
    }
    if r.one_in(10) {
        u.truncate(8); // an empty datagram
    }
    u
}

fn gen_tcp_options(r: &mut Rng) -> Vec<u8> {
    let mut o = Vec::new();
    for _ in 0..r.below(5) {
        match r.below(9) {
            0 => o.push(0),
            1 => o.push(1),
            2 => o.extend_from_slice(&[2, 4, r.byte(), r.byte()]),
            3 => o.extend_from_slice(&[3, 3, r.below(20) as u8]),
            4 => o.extend_from_slice(&[4, 2]),
            5 => {
                let n = 1 + r.below(4);
                o.extend_from_slice(&[5, (2 + 8 * n) as u8]);
                for _ in 0..n {
                    let a = r.size(20_000) as u32;
                    o.extend_from_slice(&a.to_be_bytes());
                    o.extend_from_slice(&(a + r.size(5000) as u32).to_be_bytes());
                }
            }
            6 => {
                o.extend_from_slice(&[8, 10]);
                o.extend_from_slice(&r.u32().to_be_bytes());
                o.extend_from_slice(&r.u32().to_be_bytes());
            }
            7 => {
                let len = r.below(10) as u8;
                o.push(r.byte());
                o.push(len);
                o.extend(r.bytes(usize::from(len.saturating_sub(2))));
            }
            _ => o.extend_from_slice(&[r.byte(), 0]),
        }
    }
    o
}

/// A segment; its sequence and acknowledgment numbers are offsets from
/// the connection's (the record's flag bit 1), near them or far.
fn gen_tcp(r: &mut Rng) -> Vec<u8> {
    let off = |r: &mut Rng| -> u32 {
        match r.below(6) {
            0 => 0,
            1 => r.size(10_000) as u32,
            2 => (r.size(70_000) as u32).wrapping_neg(),
            3 => 1 << 31,
            4 => r.u32(),
            _ => r.size(65_536) as u32,
        }
    };
    let flags = match r.below(8) {
        0 => SYN,
        1 => RST,
        2 => RST | ACK,
        3 => FIN | ACK,
        4 => SYN | ACK,
        5 => r.byte(),
        _ => ACK | if r.one_in(2) { PSH } else { 0 },
    };
    let n = if r.one_in(3) { 0 } else { r.size(1400) };
    let data = r.bytes(n);
    let opts = gen_tcp_options(r);
    let mut t = tcp(r.u16(), LISTEN, off(r), off(r), flags, r.edgy(16) as u16, &opts, &data);
    if r.one_in(8) {
        // The urgent pointer, or the header length.
        let k = *r.pick(&[12usize, 18, 19]);
        t[k] = r.byte();
    }
    t
}

fn gen_ext_header(r: &mut Rng, next: u8) -> (u8, Vec<u8>) {
    let kind = *r.pick(&[0u8, 43, 60, 60, 0]);
    let mut opts = Vec::new();
    for _ in 0..r.below(4) {
        match r.below(6) {
            0 => opts.push(0),
            1 => {
                let n = r.below(6);
                opts.push(1);
                opts.push(n as u8);
                opts.extend(vec![0; n]);
            }
            2 => opts.extend_from_slice(&[5, 2, 0, 0]),           // router alert
            3 => opts.extend_from_slice(&[0xC2, 4, 0, 1, 0, 0]),  // jumbo payload
            4 => {
                let t = r.byte();
                opts.extend_from_slice(&[t, 2, 0, 0]);
            }
            _ => opts.extend({ let n = r.below(8); r.bytes(n) }),
        }
    }
    let mut h = vec![next, 0];
    if kind == 43 {
        // Routing: type 0 (deprecated), 2, 3 or another; segments left.
        h.push({ let x = r.byte(); *r.pick(&[0u8, 2, 3, 4, x]) });
        h.push(r.below(3) as u8);
        h.extend_from_slice(&[0, 0, 0, 0]);
        h.extend_from_slice(&PEER6);
    } else {
        h.extend_from_slice(&opts);
    }
    while h.len() % 8 != 0 {
        h.push(0);
    }
    h[1] = (h.len() / 8 - 1) as u8;
    if r.one_in(12) {
        h[1] = r.byte();
    }
    (kind, h)
}

/// An IPv6 packet: a chain of extension headers (or a fragment of one)
/// over UDP, ICMPv6, TCP or no next header.
fn gen_ipv6(r: &mut Rng) -> Vec<u8> {
    let src = *r.pick(&[PEER6, PEER_LL, ME6, [0; 16], ALL_NODES]);
    let dst = *r.pick(&[ME6, ME6, ALL_NODES, PEER6]);
    let (upper, mut payload) = match r.below(5) {
        0 => (17u8, udp(r.u16(), *r.pick(&UDP_PORTS), &r.bytes_upto(2000))),
        1 => (58, icmp(128, 0, [0, 1, 0, 1], &r.bytes_upto(2000))),
        2 => (6, tcp(r.u16(), LISTEN, r.u32(), 0, SYN, 1000, &[], &[])),
        3 => (59, r.bytes_upto(64)),
        _ => (r.byte(), r.bytes_upto(200)),
    };
    fix6(&mut payload, upper, src, dst);
    let mut next = upper;
    for _ in 0..r.below(10) {
        let (kind, mut h) = gen_ext_header(r, next);
        h.extend_from_slice(&payload);
        payload = h;
        next = kind;
    }
    if r.one_in(3) {
        // A fragment header, and a piece of what follows it.
        let unit = 8 * (1 + r.below(40));
        let k = r.below(payload.len().max(1).div_ceil(unit));
        let start = k * unit;
        let end = (start + unit).min(payload.len());
        let more = end < payload.len() || r.one_in(8);
        let mut f = vec![next, 0];
        let off = ((start as u16) & 0xFFF8) | u16::from(more);
        f.extend_from_slice(&off.to_be_bytes());
        f.extend_from_slice(&(r.below(3) as u32).to_be_bytes());
        f.extend_from_slice(payload.get(start..end).unwrap_or(&[]));
        payload = f;
        next = 44;
    }
    let hops = *r.pick(&[64u8, 255, 1, 0]);
    let mut p = ipv6(src, dst, next, hops, &payload);
    if r.one_in(10) {
        let l = r.edgy(16) as u16;
        p[4..6].copy_from_slice(&l.to_be_bytes());
    }
    p
}

fn nd_opt(kind: u8, body: &[u8]) -> Vec<u8> {
    let mut o = vec![kind, 0];
    o.extend_from_slice(body);
    while o.len() % 8 != 0 {
        o.push(0);
    }
    o[1] = (o.len() / 8) as u8;
    o
}

fn gen_nd_options(r: &mut Rng) -> Vec<u8> {
    let mut o = Vec::new();
    for _ in 0..r.below(5) {
        match r.below(8) {
            0 | 1 => o.extend(nd_opt(1 + r.below(2) as u8, &PEER_MAC)),
            2 => {
                // Prefix information.
                let mut b = vec![r.edgy(8) as u8, { let x = r.byte(); *r.pick(&[0xC0u8, 0x80, 0x40, 0, x]) }];
                b.extend_from_slice(&(r.edgy(32) as u32).to_be_bytes());
                b.extend_from_slice(&(r.edgy(32) as u32).to_be_bytes());
                b.extend_from_slice(&[0; 4]);
                let mut p = [0x20, 0x01, 0x0d, 0xb8, 0, r.below(4) as u8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
                if r.one_in(4) {
                    p = [0xfe, 0x80, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
                }
                b.extend_from_slice(&p);
                o.extend(nd_opt(3, &b));
            }
            3 => {
                let mut b = vec![0, 0];
                b.extend_from_slice(&(r.edgy(32) as u32).to_be_bytes());
                o.extend(nd_opt(5, &b)); // MTU
            }
            4 => {
                let mut b = vec![0, 0];
                b.extend_from_slice(&(r.edgy(32) as u32).to_be_bytes());
                for _ in 0..r.below(4) {
                    let mut a = PEER6;
                    a[15] = r.byte();
                    b.extend_from_slice(&a);
                }
                o.extend(nd_opt(25, &b)); // RDNSS
            }
            5 => {
                // Redirected header.
                let mut b = vec![0; 6];
                b.extend(ipv6(ME6, PEER6, 17, 64, &udp(7, 9, b"quoted")));
                o.extend(nd_opt(4, &b));
            }
            6 => o.extend_from_slice(&[r.byte(), 0, 0, 0, 0, 0, 0, 0]), // length 0
            _ => o.extend(nd_opt(r.byte(), &{ let n = r.below(30); r.bytes(n) })),
        }
    }
    o
}

fn gen_icmpv6(r: &mut Rng, ident: u16) -> Vec<u8> {
    let target = *r.pick(&[ME6, PEER6, PEER_LL, ALL_NODES]);
    let quoted = |r: &mut Rng| -> Vec<u8> {
        let inner = match r.below(2) {
            0 => ipv6(ME6, PEER6, 17, 64, &udp(*r.pick(&UDP_PORTS), r.u16(), b"quoted")),
            _ => ipv6(ME6, PEER6, 58, 64, &icmp(128, 0, [(ident >> 8) as u8, ident as u8, 0, 1], b"q")),
        };
        let keep = if r.one_in(2) { inner.len() } else { r.size(inner.len()) };
        inner[..keep].to_vec()
    };
    match r.below(12) {
        0 => {
            // Router advertisement.
            let mut b = vec![134, 0, 0, 0, r.edgy(8) as u8, { let x = r.byte(); *r.pick(&[0u8, 0x80, 0x40, 0xC0, 0x08, x]) }];
            b.extend_from_slice(&(r.edgy(16) as u16).to_be_bytes());
            b.extend_from_slice(&(r.edgy(32) as u32).to_be_bytes());
            b.extend_from_slice(&(r.edgy(32) as u32).to_be_bytes());
            b.extend(gen_nd_options(r));
            b
        }
        1 => {
            let mut b = vec![135, 0, 0, 0, 0, 0, 0, 0];
            b.extend_from_slice(&target);
            b.extend(gen_nd_options(r));
            b
        }
        2 => {
            let mut b = vec![136, 0, 0, 0, { let x = r.byte(); *r.pick(&[0x60u8, 0x20, 0xE0, 0, x]) }, 0, 0, 0];
            b.extend_from_slice(&target);
            b.extend(gen_nd_options(r));
            b
        }
        3 => {
            let mut b = vec![137, 0, 0, 0, 0, 0, 0, 0];
            b.extend_from_slice(&PEER_LL);
            b.extend_from_slice(&target);
            b.extend(gen_nd_options(r));
            b
        }
        4 => icmp(128, 0, [r.byte(), r.byte(), 0, 1], &r.bytes_upto(1200)),
        5 => icmp(129, 0, [(ident >> 8) as u8, ident as u8, 0, r.byte()], &r.bytes_upto(64)),
        6 => {
            let q = quoted(r);
            icmp(1, r.below(8) as u8, [0; 4], &q)
        }
        7 => {
            let q = quoted(r);
            let mtu = r.edgy(32) as u32;
            icmp(2, 0, mtu.to_be_bytes(), &q)
        }
        8 => {
            let q = quoted(r);
            icmp(*r.pick(&[3u8, 4]), r.below(4) as u8, [0, 0, 0, r.byte()], &q)
        }
        9 => {
            // MLD queries: version 1 (24 bytes) and 2.
            let mut b = vec![130, 0, 0, 0];
            b.extend_from_slice(&(r.edgy(16) as u16).to_be_bytes());
            b.extend_from_slice(&[0, 0]);
            b.extend_from_slice(if r.one_in(2) { &[0u8; 16] } else { &ALL_NODES });
            if r.one_in(2) {
                b.extend_from_slice(&[r.byte(), r.byte()]);
                let n = r.below(4) as u16;
                b.extend_from_slice(&n.to_be_bytes());
                for _ in 0..n {
                    b.extend_from_slice(&PEER6);
                }
            }
            b
        }
        10 => icmp(r.byte(), r.byte(), [r.byte(); 4], &r.bytes_upto(100)),
        _ => r.bytes_upto(64),
    }
}

fn gen_dhcp_options(r: &mut Rng) -> Vec<u8> {
    let mut o = Vec::new();
    let kind = { let x = r.byte(); *r.pick(&[2u8, 5, 5, 6, x]) };
    o.extend_from_slice(&[53, 1, kind]);
    let ip = |r: &mut Rng| *r.pick(&[PEER, [192, 0, 2, 254], [0; 4], [255; 4]]);
    for _ in 0..r.below(10) {
        match r.below(12) {
            0 => {
                o.extend_from_slice(&[54, 4]);
                o.extend_from_slice(&ip(r));
            }
            1 => {
                o.extend_from_slice(&[51, 4]);
                o.extend_from_slice(&(r.edgy(32) as u32).to_be_bytes());
            }
            2 => {
                o.extend_from_slice(&[*r.pick(&[58u8, 59]), 4]);
                o.extend_from_slice(&(r.edgy(32) as u32).to_be_bytes());
            }
            3 => {
                o.extend_from_slice(&[1, 4, 255, 255, *r.pick(&[255u8, 254, 0, 1]), 0]);
            }
            4 => {
                let n = r.below(4);
                o.extend_from_slice(&[*r.pick(&[3u8, 6]), (4 * n) as u8]);
                for _ in 0..n {
                    o.extend_from_slice(&ip(r));
                }
            }
            5 => {
                let n = r.below(40);
                o.extend_from_slice(&[15, n as u8]);
                o.extend((0..n).map(|_| *r.pick(b"lan.example.")));
            }
            6 => o.extend_from_slice(&[52, 1, r.below(4) as u8]), // overload
            7 => o.push(0),
            8 => o.push(255),
            9 => {
                let n = r.byte();
                o.extend_from_slice(&[r.byte(), n]);
                let k = usize::from(n).min(r.size(255));
                o.extend(r.bytes(k));
            }
            10 => o.extend_from_slice(&[r.byte(), 255]), // runs past the end
            _ => o.extend_from_slice(&[61, 7, 1, 2, 0, 0, 0, 0, 15]),
        }
    }
    if !r.one_in(5) {
        o.push(255);
    }
    o
}

fn gen_dhcp(r: &mut Rng) -> Vec<u8> {
    let yi = *r.pick(&[ME, [192, 0, 2, 20], [0; 4], [255; 4], [127, 0, 0, 1]]);
    let mac = if r.one_in(8) { PEER_MAC } else { OUR_MAC };
    let mut m = dhcp(r.u32(), yi, mac, &gen_dhcp_options(r));
    if r.one_in(4) {
        // Options in sname and file (option 52 says which).
        for k in 44..236 {
            m[k] = if r.one_in(3) { 0 } else { r.byte() };
        }
    }
    if r.one_in(8) {
        let k = r.below(240);
        m[k] = r.byte();
    }
    m
}
