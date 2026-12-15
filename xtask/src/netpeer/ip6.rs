//! The peer's IPv6 (Phase 6 piece 8): it is fe80::1, the router of
//! 2001:db8:1::/64 (its own global address 2001:db8:1::1, a DNS server
//! 2001:db8:1::53 in its advertisements), and in its redirects a second
//! router fe80::2 at another MAC address. It answers neighbour
//! solicitations for these addresses in every script below. Its own
//! encoders and parsers are here.
//!
//! | Script | What the peer does |
//! | --- | --- |
//! | `ra6 PREFIX` | advertises PREFIX/64 (autonomous, on-link), MTU 1500 and the DNS server; watches the guest's duplicate address detection; "dad ADDR N" (N probes from ::) |
//! | `dad6-defend PREFIX` | advertises PREFIX/64 and claims the first address the guest probes for; "defended A then B" when it probes for another |
//! | `ns6-silent MS` | answers no solicitation for others' addresses for MS ms; "ignored N for ADDR" |
//! | `echo6 N` | answers N echo requests or UDP datagrams to port 7 sent to its addresses; "served N" |
//! | `ping6-guest N SIZE` | finds the guest's address (from `ra6`) with a solicitation, then N echo requests of SIZE bytes; "replied N avg_us A min_us B" |
//! | `redirect6 DEST` | answers an echo request to DEST as the router and redirects the guest to fe80::2; "redirected" when the next comes to fe80::2's MAC address |
//! | `ptb6 DEST MTU` | answers an echo request to DEST with packet too big (MTU); "fragments K max L" for the next, reassembled and answered |
//! | `frags6 MODE LEN PORT` | a UDP datagram of LEN bytes to the guest's PORT in 1232-byte fragments, in MODE order (forward, reverse, overlap); "sent K fragments" |

use super::Peer;
use super::frame::{GUEST_MAC, PEER_MAC};
use super::ip::{Mac, OTHER_MAC, checksum, ether};
use super::scripts::IpState;
use std::collections::BTreeMap;
use std::net::Ipv6Addr;
use std::time::{Duration, Instant};

pub type Ip6 = [u8; 16];
pub const ETHERTYPE_IPV6: u16 = 0x86DD;

pub fn a6(s: &str) -> Ip6 {
    s.parse::<Ipv6Addr>().map(|a| a.octets()).unwrap_or([0; 16])
}

pub fn ip6_str(a: Ip6) -> String {
    Ipv6Addr::from(a).to_string()
}

pub fn router_ll() -> Ip6 {
    a6("fe80::1")
}

pub fn other_ll() -> Ip6 {
    a6("fe80::2")
}

pub fn peer6() -> Ip6 {
    a6("2001:db8:1::1")
}

pub fn dns6() -> Ip6 {
    a6("2001:db8:1::53")
}

pub const ALL_NODES: Ip6 = [0xFF, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1];

/// The multicast MAC address of group `g` (33:33 and its last 32 bits).
pub fn mcast_mac(g: Ip6) -> Mac {
    [0x33, 0x33, g[12], g[13], g[14], g[15]]
}

/// The solicited-node group of `t`.
pub fn solicited(t: Ip6) -> Ip6 {
    let mut g = [0xFF, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0xFF, 0, 0, 0];
    g[13..].copy_from_slice(&t[13..]);
    g
}

fn same64(a: Ip6, b: Ip6) -> bool {
    a[..8] == b[..8]
}

/// The upper-layer checksum over the pseudo-header.
pub fn checksum6(src: Ip6, dst: Ip6, next: u8, body: &[u8]) -> u16 {
    let len = (body.len() as u32).to_be_bytes();
    checksum(&[&src, &dst, &len, &[0, 0, 0, next], body])
}

pub fn ipv6(src: Ip6, dst: Ip6, next: u8, hop: u8, payload: &[u8]) -> Vec<u8> {
    let mut p = vec![0x60, 0, 0, 0];
    p.extend_from_slice(&(payload.len() as u16).to_be_bytes());
    p.push(next);
    p.push(hop);
    p.extend_from_slice(&src);
    p.extend_from_slice(&dst);
    p.extend_from_slice(payload);
    p
}

/// An ICMPv6 message: type, code and what follows the checksum.
pub fn icmp6(src: Ip6, dst: Ip6, kind: u8, code: u8, body: &[u8]) -> Vec<u8> {
    let mut m = vec![kind, code, 0, 0];
    m.extend_from_slice(body);
    let c = checksum6(src, dst, 58, &m);
    m[2..4].copy_from_slice(&c.to_be_bytes());
    m
}

pub fn udp6(src: Ip6, sport: u16, dst: Ip6, dport: u16, data: &[u8]) -> Vec<u8> {
    let mut u = Vec::with_capacity(8 + data.len());
    u.extend_from_slice(&sport.to_be_bytes());
    u.extend_from_slice(&dport.to_be_bytes());
    u.extend_from_slice(&((8 + data.len()) as u16).to_be_bytes());
    u.extend_from_slice(&[0, 0]);
    u.extend_from_slice(data);
    let mut c = checksum6(src, dst, 17, &u);
    if c == 0 {
        c = 0xFFFF;
    }
    u[6..8].copy_from_slice(&c.to_be_bytes());
    u
}

/// A packet's fragments (each fragment's fragmentable part at most `chunk`
/// bytes, a multiple of 8 but the last), as whole IPv6 packets.
pub fn fragments6(src: Ip6, dst: Ip6, next: u8, id: u32, payload: &[u8], chunk: usize) -> Vec<Vec<u8>> {
    if 40 + payload.len() <= chunk + 40 + 8 && payload.len() <= chunk {
        return vec![ipv6(src, dst, next, 64, payload)];
    }
    let chunk = chunk & !7;
    payload
        .chunks(chunk)
        .enumerate()
        .map(|(k, c)| {
            let more = (k + 1) * chunk < payload.len();
            frag_packet(src, dst, next, id, k * chunk, more, c)
        })
        .collect()
}

pub fn frag_packet(src: Ip6, dst: Ip6, next: u8, id: u32, offset: usize, more: bool, data: &[u8]) -> Vec<u8> {
    let mut f = vec![next, 0];
    f.extend_from_slice(&(((offset / 8) as u16) << 3 | u16::from(more)).to_be_bytes());
    f.extend_from_slice(&id.to_be_bytes());
    f.extend_from_slice(data);
    ipv6(src, dst, 44, 64, &f)
}

pub fn opt_ll(kind: u8, mac: Mac) -> Vec<u8> {
    let mut o = vec![kind, 1];
    o.extend_from_slice(&mac);
    o
}

/// An IPv6 packet as the peer sees it: its extension headers (hop-by-hop,
/// destination options, fragment) walked.
#[derive(Clone, Debug)]
pub struct Pkt6 {
    pub dst_mac: Mac,
    pub src_mac: Mac,
    pub src: Ip6,
    pub dst: Ip6,
    pub hop: u8,
    /// The upper layer's protocol and its bytes.
    pub next: u8,
    pub payload: Vec<u8>,
    /// Offset (bytes), more, identification.
    pub frag: Option<(usize, bool, u32)>,
    /// The whole packet (fixed header on).
    pub raw: Vec<u8>,
}

pub fn parse_ipv6(f: &[u8]) -> Option<Pkt6> {
    if f.len() < 54 || f[12..14] != [0x86, 0xDD] || f[14] >> 4 != 6 {
        return None;
    }
    let p = &f[14..];
    let len = usize::from(u16::from_be_bytes([p[4], p[5]]));
    let p = p.get(..40 + len)?;
    let (mut next, mut at, mut frag) = (p[6], 40usize, None);
    for _ in 0..8 {
        match next {
            0 | 60 => {
                let l = (usize::from(*p.get(at + 1)?) + 1) * 8;
                next = p[at];
                at += l;
            }
            44 => {
                let h = p.get(at..at + 8)?;
                let off = usize::from(u16::from_be_bytes([h[2], h[3]]) >> 3) * 8;
                frag = Some((off, h[3] & 1 == 1, u32::from_be_bytes([h[4], h[5], h[6], h[7]])));
                next = h[0];
                at += 8;
            }
            _ => break,
        }
    }
    Some(Pkt6 {
        dst_mac: f[..6].try_into().ok()?,
        src_mac: f[6..12].try_into().ok()?,
        src: p[8..24].try_into().ok()?,
        dst: p[24..40].try_into().ok()?,
        hop: p[7],
        next,
        payload: p.get(at..)?.to_vec(),
        frag,
        raw: p.to_vec(),
    })
}

/// An ICMPv6 message with a good checksum: (type, code, what follows the
/// checksum).
pub fn parse_icmp6(p: &Pkt6) -> Option<(u8, u8, Vec<u8>)> {
    if p.next != 58 || p.frag.is_some() || p.payload.len() < 4 || checksum6(p.src, p.dst, 58, &p.payload) != 0 {
        return None;
    }
    Some((p.payload[0], p.payload[1], p.payload[4..].to_vec()))
}

/// A neighbour solicitation's target.
pub fn ns_target(p: &Pkt6) -> Option<Ip6> {
    match parse_icmp6(p)? {
        (135, 0, b) if p.hop == 255 && b.len() >= 20 => b[4..20].try_into().ok(),
        _ => None,
    }
}

/// Reassembles fragmented packets (no overlap checks: the guest sends
/// none).
#[derive(Default)]
pub struct Reassembly6 {
    parts: BTreeMap<u32, (Option<usize>, BTreeMap<usize, Vec<u8>>)>,
    /// The largest fragment (whole IPv6 packet) seen.
    pub largest: usize,
    pub count: usize,
}

impl Reassembly6 {
    pub fn add(&mut self, mut p: Pkt6) -> Option<Pkt6> {
        let Some((off, more, id)) = p.frag else { return Some(p) };
        self.largest = self.largest.max(p.raw.len());
        self.count += 1;
        let e = self.parts.entry(id).or_default();
        if !more {
            e.0 = Some(off + p.payload.len());
        }
        e.1.insert(off, std::mem::take(&mut p.payload));
        let total = e.0?;
        let mut data = Vec::with_capacity(total);
        for (&o, d) in &e.1 {
            if o != data.len() {
                return None;
            }
            data.extend_from_slice(d);
        }
        if data.len() != total {
            return None;
        }
        self.parts.remove(&id);
        p.payload = data;
        p.frag = None;
        Some(p)
    }
}

/// The IPv6 side's state between scripts.
#[derive(Default)]
pub struct State6 {
    /// The guest's address on 2001:db8:1::/64 (from its probes).
    pub guest: Option<Ip6>,
    pub reasm: Reassembly6,
    pub id: u32,
}

/// The answer to a solicitation for one of the peer's addresses (fe80::1,
/// 2001:db8:1::1 at the peer's MAC address, fe80::2 at the other's).
fn answer_ns(f: &[u8], out: &mut Vec<Vec<u8>>) {
    let Some(p) = parse_ipv6(f) else { return };
    let Some(t) = ns_target(&p) else { return };
    let mac = if t == router_ll() || t == peer6() {
        PEER_MAC
    } else if t == other_ll() {
        OTHER_MAC
    } else {
        return;
    };
    let router = t == router_ll() || t == other_ll();
    let (dst, flags) = if p.src == [0; 16] { (ALL_NODES, 0x20) } else { (p.src, 0x60) };
    let mut b = vec![flags | if router { 0x80 } else { 0 }, 0, 0, 0];
    b.extend_from_slice(&t);
    b.extend(opt_ll(2, mac));
    let m = icmp6(t, dst, 136, 0, &b);
    out.push(ether(p.src_mac, mac, ETHERTYPE_IPV6, &ipv6(t, dst, 58, 255, &m)));
}

/// A router advertisement from fe80::1: router lifetime and options.
fn ra(lifetime: u16, opts: &[u8]) -> Vec<u8> {
    let mut b = vec![64, 0];
    b.extend_from_slice(&lifetime.to_be_bytes());
    b.extend_from_slice(&[0; 8]);
    b.extend_from_slice(opts);
    let m = icmp6(router_ll(), ALL_NODES, 134, 0, &b);
    ether(mcast_mac(ALL_NODES), PEER_MAC, ETHERTYPE_IPV6, &ipv6(router_ll(), ALL_NODES, 58, 255, &m))
}

fn opt_prefix(p: Ip6, valid: u32, preferred: u32) -> Vec<u8> {
    let mut o = vec![3, 4, 64, 0xC0];
    o.extend_from_slice(&valid.to_be_bytes());
    o.extend_from_slice(&preferred.to_be_bytes());
    o.extend_from_slice(&[0; 4]);
    o.extend_from_slice(&p);
    o
}

const WAIT: Duration = Duration::from_secs(60);

impl Peer {
    /// Like [`Peer::wait`], answering solicitations for the peer's IPv6
    /// addresses too; `want` sees the frames as IPv6 packets.
    fn wait6<T>(&mut self, timeout: Duration, mut want: impl FnMut(&mut IpState, Pkt6, &mut Vec<Vec<u8>>) -> Option<T>) -> Result<Option<T>, String> {
        self.wait(timeout, |st, f, out| {
            answer_ns(f, out);
            let p = parse_ipv6(f)?;
            want(st, p, out)
        })
    }

    fn next_id6(&mut self) -> u32 {
        self.ip.v6.id = self.ip.v6.id.wrapping_add(1) | 0x10_0000;
        self.ip.v6.id
    }

    /// Echo request `p` (reassembled) answered from its destination, out of
    /// MAC address `mac`, fragmented to `mtu`.
    fn echo_reply(p: &Pkt6, mac: Mac, id: u32, mtu: usize) -> Vec<Vec<u8>> {
        let mut m = p.payload.clone();
        m[0] = 129;
        m[2] = 0;
        m[3] = 0;
        let c = checksum6(p.dst, p.src, 58, &m);
        m[2..4].copy_from_slice(&c.to_be_bytes());
        fragments6(p.dst, p.src, 58, id, &m, mtu - 48).into_iter().map(|q| ether(p.src_mac, mac, ETHERTYPE_IPV6, &q)).collect()
    }

    pub(super) fn run_ip6(&mut self, words: &[&str], script: &str) -> Option<Result<String, String>> {
        let bad = || Err(format!("network peer: bad script {script:?}"));
        let num = |i: usize| -> Option<usize> { words.get(i).and_then(|w| w.parse().ok()) };
        let addr = |i: usize| -> Option<Ip6> { words.get(i).and_then(|w| w.parse::<Ipv6Addr>().ok()).map(|a| a.octets()) };
        let r = match words.first().copied()? {
            "ra6" => {
                let Some(prefix) = addr(1) else { return Some(bad()) };
                self.ra6(prefix)
            }
            "dad6-defend" => {
                let Some(prefix) = addr(1) else { return Some(bad()) };
                self.dad6_defend(prefix)
            }
            "ns6-silent" => {
                let Some(ms) = num(1) else { return Some(bad()) };
                let mut seen: BTreeMap<Ip6, usize> = BTreeMap::new();
                let ours = [router_ll(), peer6(), other_ll()];
                let r = self.wait6(Duration::from_millis(ms as u64), |_, p, _| {
                    if let Some(t) = ns_target(&p).filter(|t| !ours.contains(t) && p.src != [0; 16]) {
                        *seen.entry(t).or_default() += 1;
                    }
                    None::<()>
                });
                r.map(|_| match seen.iter().max_by_key(|e| *e.1) {
                    Some((t, n)) => format!("ignored {n} for {}", ip6_str(*t)),
                    None => "ignored 0".into(),
                })
            }
            "echo6" => {
                let Some(n) = num(1) else { return Some(bad()) };
                self.echo6(n)
            }
            "ping6-guest" => {
                let (Some(n), Some(size)) = (num(1), num(2)) else { return Some(bad()) };
                self.ping6_guest(n, size)
            }
            "redirect6" => {
                let Some(dest) = addr(1) else { return Some(bad()) };
                self.redirect6(dest)
            }
            "ptb6" => {
                let (Some(dest), Some(mtu)) = (addr(1), num(2)) else { return Some(bad()) };
                self.ptb6(dest, mtu)
            }
            "frags6" => {
                let (Some(mode), Some(len), Some(port)) = (words.get(1).copied(), num(2), num(3)) else { return Some(bad()) };
                self.frags6(mode, len, port as u16, script)
            }
            _ => return None,
        };
        Some(r)
    }

    fn ra6(&mut self, prefix: Ip6) -> Result<String, String> {
        let mut rdnss = vec![25, 3, 0, 0];
        rdnss.extend_from_slice(&600u32.to_be_bytes());
        rdnss.extend_from_slice(&dns6());
        let mut mtu = vec![5, 1, 0, 0];
        mtu.extend_from_slice(&1500u32.to_be_bytes());
        let opts = [opt_ll(1, PEER_MAC), mtu, opt_prefix(prefix, 3600, 1800), rdnss].concat();
        self.send_all(std::iter::once(ra(1800, &opts)))?;
        // The guest's probes: from ::, to the target's solicited-node
        // group, a second apart.
        let mut probes: BTreeMap<Ip6, usize> = BTreeMap::new();
        let mut first: Option<Instant> = None;
        let _ = self.wait6(Duration::from_secs(6), |_, p, _| {
            let t = ns_target(&p).filter(|t| p.src == [0; 16] && same64(*t, prefix) && p.dst == solicited(*t) && p.dst_mac == mcast_mac(p.dst))?;
            *probes.entry(t).or_default() += 1;
            first.get_or_insert_with(Instant::now);
            // A last look past the third for a fourth.
            (probes[&t] > 3).then_some(())
        })?;
        let Some((&t, &n)) = probes.iter().max_by_key(|e| *e.1) else { return Ok("fail no duplicate address detection".into()) };
        if prefix == a6("2001:db8:1::") {
            self.ip.v6.guest = Some(t);
        }
        Ok(format!("dad {} {n}", ip6_str(t)))
    }

    fn dad6_defend(&mut self, prefix: Ip6) -> Result<String, String> {
        self.send_all(std::iter::once(ra(1800, &[opt_ll(1, PEER_MAC), opt_prefix(prefix, 3600, 1800)].concat())))?;
        let first = self.wait6(Duration::from_secs(10), |_, p, out| {
            let t = ns_target(&p).filter(|t| p.src == [0; 16] && same64(*t, prefix))?;
            let mut b = vec![0x20, 0, 0, 0];
            b.extend_from_slice(&t);
            b.extend(opt_ll(2, OTHER_MAC));
            let m = icmp6(t, ALL_NODES, 136, 0, &b);
            out.push(ether(mcast_mac(ALL_NODES), OTHER_MAC, ETHERTYPE_IPV6, &ipv6(t, ALL_NODES, 58, 255, &m)));
            Some(t)
        })?;
        let Some(first) = first else { return Ok("fail no probe".into()) };
        let second = self.wait6(Duration::from_secs(10), |_, p, _| ns_target(&p).filter(|t| p.src == [0; 16] && same64(*t, prefix) && *t != first))?;
        Ok(match second {
            Some(s) => format!("defended {} then {}", ip6_str(first), ip6_str(s)),
            None => format!("fail no probe after defending {}", ip6_str(first)),
        })
    }

    fn echo6(&mut self, n: usize) -> Result<String, String> {
        let ours = [router_ll(), peer6()];
        for k in 0..n {
            let id = self.next_id6();
            let done = self.wait6(WAIT, |st, p, out| {
                if !ours.contains(&p.dst) {
                    return None;
                }
                let p = st.v6.reasm.add(p)?;
                match p.next {
                    58 if p.payload.first() == Some(&128) && checksum6(p.src, p.dst, 58, &p.payload) == 0 => out.extend(Self::echo_reply(&p, PEER_MAC, id, 1500)),
                    17 if p.payload.len() >= 8 && u16::from_be_bytes([p.payload[2], p.payload[3]]) == 7 => {
                        let sport = u16::from_be_bytes([p.payload[0], p.payload[1]]);
                        let u = udp6(p.dst, 7, p.src, sport, &p.payload[8..]);
                        out.extend(fragments6(p.dst, p.src, 17, id, &u, 1452).into_iter().map(|q| ether(p.src_mac, PEER_MAC, ETHERTYPE_IPV6, &q)));
                    }
                    _ => return None,
                }
                Some(())
            })?;
            if done.is_none() {
                return Ok(format!("fail served {k} of {n}"));
            }
        }
        Ok(format!("served {n}"))
    }

    fn ping6_guest(&mut self, n: usize, size: usize) -> Result<String, String> {
        let Some(guest) = self.ip.v6.guest else { return Ok("fail no address of the guest's known (ra6 first)".into()) };
        // Its MAC address, the proper way.
        let mut b = vec![0, 0, 0, 0];
        b.extend_from_slice(&guest);
        b.extend(opt_ll(1, PEER_MAC));
        let g = solicited(guest);
        let m = icmp6(peer6(), g, 135, 0, &b);
        self.send_all(std::iter::once(ether(mcast_mac(g), PEER_MAC, ETHERTYPE_IPV6, &ipv6(peer6(), g, 58, 255, &m))))?;
        let mac: Option<Mac> = self.wait6(Duration::from_secs(10), |_, p, _| match parse_icmp6(&p)? {
            (136, 0, b) if b.len() >= 28 && b[4..20] == guest && b[20] == 2 && b[0] & 0x40 != 0 => b[22..28].try_into().ok(),
            _ => None,
        })?;
        let Some(mac) = mac else { return Ok("fail no advertisement for the guest's address".into()) };
        if mac != GUEST_MAC {
            return Ok(format!("fail the guest's address is at {mac:02x?}"));
        }
        let data: Vec<u8> = (0..size).map(|i| (i % 23) as u8 + b'a').collect();
        let (mut sum, mut min) = (0u128, u128::MAX);
        for seq in 0..n as u16 {
            let mut body = vec![0x60, 0x60];
            body.extend_from_slice(&seq.to_be_bytes());
            body.extend_from_slice(&data);
            let m = icmp6(peer6(), guest, 128, 0, &body);
            let id = self.next_id6();
            let t = Instant::now();
            let frames: Vec<Vec<u8>> = fragments6(peer6(), guest, 58, id, &m, 1452).into_iter().map(|q| ether(GUEST_MAC, PEER_MAC, ETHERTYPE_IPV6, &q)).collect();
            self.send_all(frames.into_iter())?;
            let reply = self.wait6(Duration::from_secs(10), |st, p, _| {
                let p = st.v6.reasm.add(p)?;
                (p.next == 58 && p.src == guest && p.payload.first() == Some(&129) && p.payload.get(4..8) == Some(&body[..4])).then_some(p)
            })?;
            let Some(p) = reply else { return Ok(format!("fail no reply to echo {seq}")) };
            if checksum6(p.src, p.dst, 58, &p.payload) != 0 || p.payload[8..] != data[..] {
                return Ok(format!("fail reply {seq} differs"));
            }
            let us = t.elapsed().as_micros();
            sum += us;
            min = min.min(us);
        }
        Ok(format!("replied {n} avg_us {} min_us {min}", sum / n.max(1) as u128))
    }

    fn redirect6(&mut self, dest: Ip6) -> Result<String, String> {
        let id = self.next_id6();
        // The first echo comes to the router: answered, then redirected.
        let first = self.wait6(WAIT, |_, p, out| {
            if p.dst != dest || p.next != 58 || p.payload.first() != Some(&128) {
                return None;
            }
            if p.dst_mac != PEER_MAC {
                return Some(Err(format!("fail the first echo came to {:02x?}", p.dst_mac)));
            }
            out.extend(Self::echo_reply(&p, PEER_MAC, id, 1500));
            let mut b = vec![0, 0, 0, 0];
            b.extend_from_slice(&other_ll());
            b.extend_from_slice(&dest);
            b.extend(opt_ll(2, OTHER_MAC));
            let quote = &p.raw[..p.raw.len().min(1280 - 40 - 8 - 40 - 8 - 8)];
            let pad = (8 - (quote.len() + 8) % 8) % 8;
            b.extend_from_slice(&[4, ((quote.len() + 8 + pad) / 8) as u8, 0, 0, 0, 0, 0, 0]);
            b.extend_from_slice(quote);
            b.extend(std::iter::repeat_n(0, pad));
            let m = icmp6(router_ll(), p.src, 137, 0, &b);
            out.push(ether(p.src_mac, PEER_MAC, ETHERTYPE_IPV6, &ipv6(router_ll(), p.src, 58, 255, &m)));
            Some(Ok(()))
        })?;
        match first {
            None => return Ok("fail no echo request".into()),
            Some(Err(v)) => return Ok(v),
            Some(Ok(())) => {}
        }
        let id = self.next_id6();
        let second = self.wait6(WAIT, |_, p, out| {
            if p.dst != dest || p.next != 58 || p.payload.first() != Some(&128) {
                return None;
            }
            out.extend(Self::echo_reply(&p, if p.dst_mac == OTHER_MAC { OTHER_MAC } else { PEER_MAC }, id, 1500));
            Some(p.dst_mac)
        })?;
        Ok(match second {
            None => "fail no second echo request".into(),
            Some(m) if m == OTHER_MAC => "redirected".into(),
            Some(m) => format!("fail the second echo came to {m:02x?}"),
        })
    }

    fn ptb6(&mut self, dest: Ip6, mtu: usize) -> Result<String, String> {
        let first = self.wait6(WAIT, |_, p, out| {
            if p.dst != dest || p.next != 58 || p.frag.is_some() || p.payload.first() != Some(&128) {
                return None;
            }
            let mut b = (mtu as u32).to_be_bytes().to_vec();
            b.extend_from_slice(&p.raw[..p.raw.len().min(1280 - 48)]);
            let m = icmp6(peer6(), p.src, 2, 0, &b);
            out.push(ether(p.src_mac, PEER_MAC, ETHERTYPE_IPV6, &ipv6(peer6(), p.src, 58, 64, &m)));
            Some(p.raw.len())
        })?;
        let Some(len) = first else { return Ok("fail no echo request".into()) };
        if len <= mtu {
            return Ok(format!("fail the echo request has {len} bytes, not more than {mtu}"));
        }
        self.ip.v6.reasm = Reassembly6::default();
        let id = self.next_id6();
        let second = self.wait6(WAIT, |st, p, out| {
            if p.dst != dest {
                return None;
            }
            let p = st.v6.reasm.add(p)?;
            if p.next != 58 || p.payload.first() != Some(&128) || checksum6(p.src, p.dst, 58, &p.payload) != 0 {
                return None;
            }
            out.extend(Self::echo_reply(&p, PEER_MAC, id, mtu));
            Some(())
        })?;
        let (k, max) = (self.ip.v6.reasm.count, self.ip.v6.reasm.largest);
        Ok(match second {
            None => "fail no second echo request".into(),
            Some(()) => format!("fragments {k} max {max}"),
        })
    }

    fn frags6(&mut self, mode: &str, len: usize, port: u16, script: &str) -> Result<String, String> {
        let Some(guest) = self.ip.v6.guest else { return Ok("fail no address of the guest's known (ra6 first)".into()) };
        let data: Vec<u8> = (0..len).map(super::scripts::frag_byte).collect();
        let id = self.next_id6();
        let u = udp6(peer6(), 5555, guest, port, &data);
        let mut pieces: Vec<Vec<u8>> = u.chunks(1232).enumerate().map(|(k, c)| frag_packet(peer6(), guest, 17, id, k * 1232, (k + 1) * 1232 < u.len(), c)).collect();
        match mode {
            "forward" => {}
            "reverse" => pieces.reverse(),
            "overlap" => {
                // Sixteen bytes of other data over the end of the first
                // fragment: the whole datagram is dropped (RFC 5722).
                pieces.insert(1, frag_packet(peer6(), guest, 17, id, 1224, true, &[0xEE; 16]));
            }
            _ => return Err(format!("network peer: bad script {script:?}")),
        }
        let k = pieces.len();
        self.send_all(pieces.into_iter().map(|p| ether(GUEST_MAC, PEER_MAC, ETHERTYPE_IPV6, &p)))?;
        Ok(format!("sent {k} fragments"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_carry_good_checksums_and_parse_back() {
        let (s, d) = (peer6(), a6("2001:db8:1::f"));
        let m = icmp6(s, d, 128, 0, &[0, 1, 0, 2, 9, 9]);
        let f = ether(GUEST_MAC, PEER_MAC, ETHERTYPE_IPV6, &ipv6(s, d, 58, 64, &m));
        let p = parse_ipv6(&f).unwrap();
        assert_eq!(parse_icmp6(&p), Some((128, 0, vec![0, 1, 0, 2, 9, 9])));
        let u = udp6(s, 1, d, 2, b"hello");
        assert_eq!(checksum6(s, d, 17, &u), 0);
        assert_eq!(solicited(d), a6("ff02::1:ff00:f"));
        assert_eq!(mcast_mac(solicited(d)), [0x33, 0x33, 0xFF, 0, 0, 0x0F]);
    }

    #[test]
    fn fragments_reassemble_in_any_order() {
        let (s, d) = (peer6(), a6("2001:db8:1::f"));
        let data: Vec<u8> = (0..4000).map(|i| i as u8).collect();
        let mut frames: Vec<Vec<u8>> = fragments6(s, d, 17, 7, &data, 1232).into_iter().map(|p| ether(GUEST_MAC, PEER_MAC, ETHERTYPE_IPV6, &p)).collect();
        assert_eq!(frames.len(), 4);
        frames.reverse();
        let mut r = Reassembly6::default();
        let mut whole = None;
        for f in &frames {
            whole = r.add(parse_ipv6(f).unwrap());
        }
        let w = whole.unwrap();
        assert_eq!((w.next, w.payload), (17, data));
        assert_eq!(r.largest, 40 + 8 + 1232);
    }
}
