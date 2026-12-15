//! Mutated and truncated packets of every protocol (TCP's segments too)
//! through a whole stack:
//! no panic, every call returns, and nothing the stack keeps grows beyond
//! its limits. Checksums are put right after most mutations, so the
//! mutations reach the parsers behind them. A million packets of each
//! protocol in release builds (`cargo xtask test`), fewer in debug builds.

use super::*;
use crate::arp::{HELD_IN_ALL, MAX_ENTRIES};
use crate::frag::{MAX_BYTES, MAX_DATAGRAMS};

const PER_PROTOCOL: usize = if cfg!(debug_assertions) { 20_000 } else { 1_000_000 };

/// xorshift64*: the tests' own generator (seeded, so a failure replays).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// Puts the checksum of an Ethernet/IPv6 frame's ICMPv6 message, UDP
/// datagram or TCP segment right, past whatever extension headers there
/// are, where the lengths allow it (not in a fragment).
fn fix6(f: &mut [u8]) {
    if f.len() < 54 {
        return;
    }
    let p = &mut f[14..];
    let end = (40 + usize::from(u16::from_be_bytes([p[4], p[5]]))).min(p.len());
    let (mut next, mut at) = (p[6], 40usize);
    for _ in 0..10 {
        match next {
            0 | 43 | 60 if at + 2 <= end => {
                next = p[at];
                at += (usize::from(p[at + 1]) + 1) * 8;
            }
            _ => break,
        }
    }
    if at > end {
        return;
    }
    let field = match next {
        58 => 2,
        17 => 6,
        6 => 16,
        _ => return,
    };
    if end - at < field + 2 {
        return;
    }
    let (src, dst): ([u8; 16], [u8; 16]) = (p[8..24].try_into().unwrap(), p[24..40].try_into().unwrap());
    let t = &mut p[at..end];
    t[field] = 0;
    t[field + 1] = 0;
    let mut ps = Vec::new();
    ps.extend_from_slice(&src);
    ps.extend_from_slice(&dst);
    ps.extend_from_slice(&(t.len() as u32).to_be_bytes());
    ps.extend_from_slice(&[0, 0, 0, next]);
    ps.extend_from_slice(t);
    let c = csum(&ps);
    t[field..field + 2].copy_from_slice(&c.to_be_bytes());
}

/// Puts the checksums of an Ethernet/IPv4 frame right where the lengths
/// allow it.
fn fix(f: &mut [u8]) {
    if f.len() >= 14 && f[12..14] == [0x86, 0xDD] {
        return fix6(f);
    }
    if f.len() < 34 || f[12..14] != [8, 0] {
        return;
    }
    let p = &mut f[14..];
    let hl = usize::from(p[0] & 15) * 4;
    if hl < 20 || hl > p.len() {
        return;
    }
    p[10] = 0;
    p[11] = 0;
    let c = csum(&p[..hl]);
    p[10..12].copy_from_slice(&c.to_be_bytes());
    let total = usize::from(u16::from_be_bytes([p[2], p[3]])).min(p.len());
    if total < hl {
        return;
    }
    let frag = u16::from_be_bytes([p[6], p[7]]);
    if frag & 0x3FFF != 0 {
        return;
    }
    let (src, dst) = (Ipv4(p[12..16].try_into().unwrap()), Ipv4(p[16..20].try_into().unwrap()));
    let proto = p[9];
    let t = &mut p[hl..total];
    match proto {
        1 if t.len() >= 8 => {
            t[2] = 0;
            t[3] = 0;
            let c = csum(t);
            t[2..4].copy_from_slice(&c.to_be_bytes());
        }
        6 if t.len() >= 20 => {
            t[16] = 0;
            t[17] = 0;
            let mut ps = Vec::new();
            ps.extend_from_slice(&src.0);
            ps.extend_from_slice(&dst.0);
            ps.extend_from_slice(&[0, 6]);
            ps.extend_from_slice(&(t.len() as u16).to_be_bytes());
            ps.extend_from_slice(t);
            let c = csum(&ps);
            t[16..18].copy_from_slice(&c.to_be_bytes());
        }
        17 if t.len() >= 8 => {
            let len = usize::from(u16::from_be_bytes([t[4], t[5]]));
            if (8..=t.len()).contains(&len) {
                t[6] = 0;
                t[7] = 0;
                let mut ps = Vec::new();
                ps.extend_from_slice(&src.0);
                ps.extend_from_slice(&dst.0);
                ps.extend_from_slice(&[0, 17]);
                ps.extend_from_slice(&(len as u16).to_be_bytes());
                ps.extend_from_slice(&t[..len]);
                let c = csum(&ps);
                t[6..8].copy_from_slice(&c.to_be_bytes());
            }
        }
        _ => {}
    }
}

fn mutate(r: &mut Rng, base: &[u8], keep_header: usize) -> Vec<u8> {
    let mut f = base.to_vec();
    match r.below(10) {
        0 => f.truncate(r.below(f.len() + 1)),
        1 => {
            let n = r.below(64);
            for _ in 0..n {
                f.push(r.next() as u8);
            }
        }
        _ => {
            let n = 1 + r.below(4);
            for _ in 0..n {
                if f.len() > keep_header {
                    let at = keep_header + r.below(f.len() - keep_header);
                    f[at] = if r.below(2) == 0 { r.next() as u8 } else { f[at] ^ (1 << r.below(8)) };
                }
            }
        }
    }
    if r.below(8) != 0 {
        fix(&mut f);
    }
    f
}

fn check_limits(s: &Stack) {
    let i = s.interface(IF).unwrap();
    assert!(i.arp.len() <= MAX_ENTRIES);
    assert!(i.arp.held() <= HELD_IN_ALL);
    assert!(s.reassembly().len() <= MAX_DATAGRAMS && s.reassembly().bytes() <= MAX_BYTES);
    assert!(s.reassembly6().len() <= MAX_DATAGRAMS && s.reassembly6().bytes() <= MAX_BYTES);
    assert!(s.buffered() <= 2 * MAX_BYTES + HELD_IN_ALL * 1600 + HELD_IN_ALL * 65_576 + 4 * 65_536 + (8 << 20), "{} bytes buffered", s.buffered());
    assert!(i.addrs.len() <= crate::stack::MAX_ADDRESSES);
    let v6 = &i.v6;
    assert!(v6.nd.len() <= MAX_ENTRIES && v6.nd.held() <= HELD_IN_ALL);
    assert!(v6.addrs.len() <= crate::stack::MAX_ADDRESSES);
    assert!(v6.routers.len() <= crate::stack::v6::MAX_ROUTERS && v6.prefixes.len() <= crate::stack::v6::MAX_PREFIXES);
    assert!(v6.rdnss.len() <= crate::ip6::MAX_RDNSS && v6.redirects.len() <= crate::stack::v6::MAX_REDIRECTS);
    assert!(v6.groups.len() <= crate::stack::v6::MAX_GROUPS);
    assert!((1280..=1500).contains(&v6.mtu));
}

/// Feeds `PER_PROTOCOL` mutations of `bases` to `s`, time going on.
fn feed(s: &mut Stack, w: &mut Wire, seed: u64, bases: &[Vec<u8>], keep: usize, mut between: impl FnMut(&mut Stack, &mut Wire, u64)) {
    let mut r = Rng(seed);
    let mut t = 1_000_000;
    for n in 0..PER_PROTOCOL {
        let base = &bases[r.below(bases.len())];
        let f = mutate(&mut r, base, keep);
        s.receive(t, w, IF, &f);
        t += 1 + r.below(2000) as u64;
        if n % 64 == 0 {
            s.poll(t, w);
            w.frames.clear();
            between(s, w, t);
            check_limits(s);
            while s.take_event().is_some() {}
        }
    }
    check_limits(s);
}

fn sockets(s: &mut Stack) {
    for port in [7u16, 53, 68, 4000] {
        let id = s.udp_open().unwrap();
        let _ = s.udp_bind(id, SockAddr::v4(Ipv4::UNSPECIFIED, port));
    }
}

#[test]
fn mutated_arp() {
    let (mut s, mut w) = stack(true);
    let bases = vec![
        eth(BCAST, PEER_MAC, 0x0806, &arp(1, PEER_MAC, PEER, [0; 6], ME)),
        eth(OUR_MAC, PEER_MAC, 0x0806, &arp(2, PEER_MAC, PEER, OUR_MAC, ME)),
        eth(BCAST, OTHER_MAC, 0x0806, &arp(1, OTHER_MAC, Ipv4::UNSPECIFIED, [0; 6], ME)),
        eth(BCAST, OTHER_MAC, 0x0806, &arp(1, OTHER_MAC, Ipv4::new(192, 0, 2, 77), [0; 6], Ipv4::new(192, 0, 2, 77))),
    ];
    // Sends now and then, so entries are being resolved while it runs.
    let id = s.udp_open().unwrap();
    let mut k = 0u32;
    feed(&mut s, &mut w, 0xA11CE, &bases, 0, |s, w, t| {
        k += 1;
        let _ = s.udp_send_to(t, w, id, SockAddr::v4(Ipv4::from_u32(0xC000_0200 + (k % 200)), 9), b"x");
    });
}

#[test]
fn mutated_ipv4_and_icmp() {
    let (mut s, mut w) = stack(false);
    sockets(&mut s);
    let e = s.echo_open().unwrap();
    let ident = s.echo_ident(e).unwrap();
    let mut q = ip(ME, PEER, 17, 1, 0, 64, &udp(ME, 7, PEER, 9, b"quoted"));
    q.truncate(28);
    let mut eq = ip(ME, PEER, 1, 1, 0, 64, &echo(8, ident, 1, b"q"));
    eq.truncate(28);
    let bases = vec![
        ip_frame(OUR_MAC, PEER, ME, 1, &echo(8, 1, 1, &[0x61; 56])),
        ip_frame(OUR_MAC, PEER, ME, 1, &echo(0, ident, 1, b"reply")),
        ip_frame(OUR_MAC, PEER, ME, 1, &icmp(3, 3, [0; 4], &q)),
        ip_frame(OUR_MAC, PEER, ME, 1, &icmp(11, 0, [0; 4], &eq)),
        ip_frame(OUR_MAC, PEER, ME, 1, &icmp(12, 0, [20, 0, 0, 0], &q)),
        ip_frame(BCAST, PEER, Ipv4::BROADCAST, 1, &echo(8, 1, 1, b"b")),
        ip_frame(OUR_MAC, PEER, ME, 200, b"unknown protocol"),
        {
            let mut p = vec![0x47];
            let base = ip(PEER, ME, 1, 1, 0, 64, &echo(8, 1, 1, b"opt"));
            p.extend_from_slice(&base[1..20]);
            p.extend_from_slice(&[1, 7, 7, 4, 0, 0, 0, 0]);
            p.extend_from_slice(&base[20..]);
            p[3] += 8;
            eth(OUR_MAC, PEER_MAC, 0x0800, &p)
        },
    ];
    feed(&mut s, &mut w, 0x1C3B, &bases, 14, |s, _, _| while s.echo_recv(e).is_ok() {});
}

#[test]
fn mutated_udp() {
    let (mut s, mut w) = stack(false);
    sockets(&mut s);
    let bases = vec![
        ip_frame(OUR_MAC, PEER, ME, 17, &udp(PEER, 1000, ME, 7, b"echo me")),
        ip_frame(OUR_MAC, PEER, ME, 17, &udp(PEER, 1000, ME, 53, &[0x55; 300])),
        ip_frame(OUR_MAC, PEER, ME, 17, &udp(PEER, 1000, ME, 9999, b"closed")),
        ip_frame(BCAST, PEER, Ipv4::BROADCAST, 17, &udp(PEER, 1000, Ipv4::BROADCAST, 7, b"all")),
    ];
    feed(&mut s, &mut w, 0x0D9, &bases, 34, |_, _, _| {});
}

#[test]
fn mutated_fragments() {
    let (mut s, mut w) = stack(false);
    sockets(&mut s);
    let dgram = udp(PEER, 5, ME, 4000, &[0x33; 2000]);
    let mut bases = Vec::new();
    for id in 0..4u16 {
        for (k, c) in dgram.chunks(504).enumerate() {
            let more = if (k + 1) * 504 < dgram.len() { 0x2000 } else { 0 };
            bases.push(eth(OUR_MAC, PEER_MAC, 0x0800, &ip(PEER, ME, 17, id, more | (k * 504 / 8) as u16, 64, c)));
        }
    }
    let mut r = Rng(77);
    feed(&mut s, &mut w, 0xF4A6, &bases, 14, |s, w, t| {
        // Whole datagrams now and then, with ids that change, so
        // reassembly keeps starting and finishing.
        let id = 100 + r.below(500) as u16;
        for b in &bases[..4] {
            let mut f = b.clone();
            f[18..20].copy_from_slice(&id.to_be_bytes());
            fix(&mut f);
            s.receive(t, w, IF, &f);
        }
    });
}

#[test]
fn mutated_dhcp() {
    let mut s = Stack::new([9; 32], Timing::default());
    let mut w = Wire::default();
    s.add_ethernet(IF, OUR_MAC, true);
    s.enable_dhcp(0, &mut w, IF, b"OPOS", None);
    let xid_of = |w: &mut Wire| -> Option<u32> { w.frames.iter().rev().find(|(_, f)| f.len() > 300 && f[12..14] == [8, 0]).map(|(_, f)| u32::from_be_bytes(f[46..50].try_into().unwrap())) };
    let reply = |xid: u32, kind: u8| -> Vec<u8> {
        let mut b = vec![0u8; 240];
        b[0] = 2;
        b[1] = 1;
        b[2] = 6;
        b[4..8].copy_from_slice(&xid.to_be_bytes());
        b[16..20].copy_from_slice(&ME.0);
        b[28..34].copy_from_slice(&OUR_MAC);
        b[236..240].copy_from_slice(&[99, 130, 83, 99]);
        b.extend_from_slice(&[53, 1, kind, 54, 4, 192, 0, 2, 1, 51, 4, 0, 0, 0, 60, 1, 4, 255, 255, 255, 0, 3, 4, 192, 0, 2, 1, 6, 8, 1, 1, 1, 1, 8, 8, 8, 8, 15, 3, b'l', b'a', b'n', 52, 1, 3, 255]);
        b.extend_from_slice(&[0; 64]);
        ip_frame(BCAST, PEER, Ipv4::BROADCAST, 17, &udp(PEER, 67, Ipv4::BROADCAST, 68, &b))
    };
    let mut xid = xid_of(&mut w).unwrap();
    let mut r = Rng(0xD4C9);
    let mut t = 1_000_000;
    for n in 0..PER_PROTOCOL {
        let kind = [2u8, 5, 6][r.below(3)];
        let f = mutate(&mut r, &reply(xid, kind), 42);
        s.receive(t, &mut w, IF, &f);
        t += 1 + r.below(2000) as u64;
        if n % 64 == 0 {
            s.poll(t, &mut w);
            // Start the client again now and then, and follow its
            // transaction, so every state meets mutated replies.
            if n % 1024 == 0 {
                w.frames.clear();
                s.restart_dhcp(t, &mut w, IF);
            }
            if let Some(x) = xid_of(&mut w) {
                xid = x;
            }
            w.frames.clear();
            check_limits(&s);
            while s.take_event().is_some() {}
        }
    }
    check_limits(&s);
}

// ------------------------------------------------------------ IPv6 ----

use super::v6::{icmp6, ip6, udp6, frame6, mcast_mac, solicited, ra, na, ns, opt_ll, opt_prefix, opt_mtu, opt_rdnss};
use crate::stack::Family;

const ME6: Ipv6 = Ipv6::new([0x2001, 0xdb8, 1, 0, 0, 0, 0, 0xF]);
const PEER6: Ipv6 = Ipv6::new([0x2001, 0xdb8, 1, 0, 0, 0, 0, 1]);
const LL_PEER: Ipv6 = Ipv6::new([0xfe80, 0, 0, 0, 0, 0, 0, 1]);

/// A stack with IPv6 on, 2001:db8:1::f/64 ready and IPv6 sockets on
/// ports 7, 53 and 4000, and a TCP listener on [::]:80.
fn stack6() -> (Stack, Wire) {
    let mut s = Stack::new([6; 32], Timing { dad_transmits: 0, ..timing() });
    let mut w = Wire::default();
    s.add_ethernet(IF, OUR_MAC, true);
    s.enable_ipv6(0, &mut w, IF, [5; 32]);
    s.add_address6(0, IF, ME6, 64).unwrap();
    s.poll(0, &mut w);
    for port in [7u16, 53, 4000] {
        let id = s.udp_open_in(Family::V6 { only: true }).unwrap();
        s.udp_bind(id, SockAddr::v6(Ipv6::UNSPECIFIED, port)).unwrap();
    }
    let l = s.tcp_open_in(Family::V6 { only: false }).unwrap();
    s.tcp_bind(l, SockAddr::v6(Ipv6::UNSPECIFIED, 80)).unwrap();
    s.tcp_listen(l, 8).unwrap();
    w.frames.clear();
    (s, w)
}

fn to_me(next: u8, payload: &[u8]) -> Vec<u8> {
    frame6(OUR_MAC, PEER_MAC, &ip6(PEER6, ME6, next, 64, payload))
}

#[test]
fn mutated_icmpv6_and_neighbour_discovery() {
    let (mut s, mut w) = stack6();
    let e = s.echo_open().unwrap();
    let ident = s.echo_ident(e).unwrap();
    let mut quoted = ip6(ME6, PEER6, 17, 64, &udp6(ME6, 7, PEER6, 9, b"quoted"));
    quoted.truncate(48);
    let mut quoted_echo = ip6(ME6, PEER6, 58, 64, &icmp6(ME6, PEER6, 128, 0, &[(ident >> 8) as u8, ident as u8, 0, 1]));
    quoted_echo.truncate(48);
    let all = super::v6::a("ff02::1");
    let ll = s.link_local_of(IF).unwrap();
    let router_opts = [opt_ll(1, PEER_MAC), opt_mtu(1400), opt_prefix(super::v6::a("2001:db8:7::"), 64, 0xC0, 600, 300), opt_rdnss(600, &[PEER6])].concat();
    let redirect = {
        let mut b = vec![0, 0, 0, 0];
        b.extend_from_slice(&super::v6::a("fe80::9").0);
        b.extend_from_slice(&super::v6::a("2001:db8:9::9").0);
        b.extend(opt_ll(2, OTHER_MAC));
        b.extend_from_slice(&[4, 6, 0, 0, 0, 0, 0, 0]);
        b.extend_from_slice(&quoted);
        while b.len() % 8 != 4 {
            b.push(0);
        }
        frame6(OUR_MAC, PEER_MAC, &ip6(LL_PEER, ll, 58, 255, &icmp6(LL_PEER, ll, 137, 0, &b)))
    };
    let mld_query = frame6(mcast_mac(all), PEER_MAC, &ip6(LL_PEER, all, 0, 1, &[vec![58, 0, 5, 2, 0, 0, 1, 0], icmp6(LL_PEER, all, 130, 0, &[vec![0x03, 0xE8, 0, 0], vec![0; 16], vec![0, 0, 0, 0]].concat())].concat()));
    let bases = vec![
        to_me(58, &icmp6(PEER6, ME6, 128, 0, &[0, 1, 0, 1, 0x61, 0x62])),
        to_me(58, &icmp6(PEER6, ME6, 129, 0, &[(ident >> 8) as u8, ident as u8, 0, 1, 1, 2, 3])),
        to_me(58, &icmp6(PEER6, ME6, 1, 4, &[vec![0; 4], quoted.clone()].concat())),
        to_me(58, &icmp6(PEER6, ME6, 2, 0, &[vec![0, 0, 5, 0], quoted.clone()].concat())),
        to_me(58, &icmp6(PEER6, ME6, 3, 0, &[vec![0; 4], quoted_echo.clone()].concat())),
        to_me(58, &icmp6(PEER6, ME6, 4, 1, &[vec![0, 0, 0, 6], quoted.clone()].concat())),
        ra(1800, 30_000, 1000, &router_opts),
        na(PEER6, PEER_MAC, ME6, OUR_MAC, PEER6, 0x60, Some(PEER_MAC)),
        na(LL_PEER, PEER_MAC, all, mcast_mac(all), ME6, 0x20, Some(PEER_MAC)),
        ns(PEER6, PEER_MAC, solicited(ME6), mcast_mac(solicited(ME6)), ME6, Some(PEER_MAC)),
        ns(Ipv6::UNSPECIFIED, PEER_MAC, solicited(ME6), mcast_mac(solicited(ME6)), ME6, None),
        redirect,
        mld_query,
    ];
    let u = s.udp_open_in(Family::V6 { only: true }).unwrap();
    let mut k = 0u16;
    feed(&mut s, &mut w, 0x1C36, &bases, 14, |s, w, t| {
        // Sends to neighbours on and off the link now and then, so
        // entries are being resolved, held packets wait and redirects are
        // followed while it runs.
        k = k.wrapping_add(1);
        let to = Ipv6::new([0x2001, 0xdb8, 1 + (k % 9), 0, 0, 0, 0, k % 300]);
        let _ = s.udp_send_to(t, w, u, SockAddr::v6(to, 9), &[0x41; 1400]);
        let _ = s.echo_send(t, w, e, IpAddr::V6(super::v6::a("2001:db8:9::9")), k, b"x", false);
        while s.echo_recv(e).is_ok() {}
        while s.udp_recv(u).is_ok() {}
        // The address back, if a mutated advertisement claimed it.
        if s.source_address(IpAddr::V6(PEER6)).is_none() {
            let _ = s.add_address6(t, IF, ME6, 64);
        }
    });
    let st = &s.stats;
    assert!(st.icmp6_in > PER_PROTOCOL as u64 / 2 && st.router_adverts_in > 0 && st.redirects_in > 0 && st.solicits_out > 0 && st.adverts_out > 0 && st.mld_reports_out > 0 && st.icmp6_errors_out > 0);
}

#[test]
fn mutated_ipv6_extension_headers_udp_and_tcp() {
    let (mut s, mut w) = stack6();
    let dgram = udp6(PEER6, 1000, ME6, 7, b"echo me");
    let hbh = |next: u8, opt: u8| vec![next, 0, opt, 2, 0, 0, 1, 0];
    let syn = {
        let mut t = vec![0x13, 0x88, 0, 80, 0, 0, 0, 1, 0, 0, 0, 0, 0x60, 0x02, 0xFF, 0xFF, 0, 0, 0, 0, 2, 4, 5, 0xA0];
        let mut ps = Vec::new();
        ps.extend_from_slice(&PEER6.0);
        ps.extend_from_slice(&ME6.0);
        ps.extend_from_slice(&(t.len() as u32).to_be_bytes());
        ps.extend_from_slice(&[0, 0, 0, 6]);
        ps.extend_from_slice(&t);
        let c = csum(&ps);
        t[16..18].copy_from_slice(&c.to_be_bytes());
        t
    };
    let bases = vec![
        to_me(17, &dgram),
        to_me(17, &udp6(PEER6, 1000, ME6, 53, &[0x55; 300])),
        to_me(17, &udp6(PEER6, 1000, ME6, 9999, b"closed")),
        to_me(0, &[hbh(17, 0x1E), dgram.clone()].concat()),
        to_me(60, &[hbh(60, 0x9E), hbh(17, 0x01), dgram.clone()].concat()),
        to_me(43, &[vec![17, 2, 0, 1, 0, 0, 0, 0], ME6.0.to_vec(), dgram.clone()].concat()),
        to_me(43, &[vec![17, 0, 4, 0, 0, 0, 0, 0], dgram.clone()].concat()),
        to_me(44, &[vec![17, 0, 0, 0, 0, 0, 0, 9], dgram.clone()].concat()),
        to_me(60, &[hbh(59, 0xC2), b"nothing after".to_vec()].concat()),
        to_me(6, &syn),
        to_me(60, &[hbh(6, 0x1E), syn.clone()].concat()),
        frame6(mcast_mac(super::v6::a("ff02::1")), PEER_MAC, &ip6(PEER6, super::v6::a("ff02::1"), 17, 64, &udp6(PEER6, 1000, super::v6::a("ff02::1"), 7, b"all"))),
    ];
    feed(&mut s, &mut w, 0x6E7, &bases, 14, |s, w, t| {
        while let Ok(l) = s.tcp_sockets().iter().find(|i| i.state == crate::tcp::State::Listen).map(|i| i.id).ok_or(()) {
            match s.tcp_accept(l) {
                Ok((c, _)) => {
                    let _ = s.tcp_abort(t, w, c);
                }
                Err(_) => break,
            }
        }
    });
    check_tcp(&s);
    let st = &s.stats;
    assert!(st.tcp.segs_in > PER_PROTOCOL as u64 / 20 && st.ip6_delivered > PER_PROTOCOL as u64 / 20 && st.icmp6_errors_out > 0, "{st:?}");
    assert!(st.dropped(crate::stack::Drop::Ip6Option) > 0 && st.dropped(crate::stack::Drop::Ip6Problem) + st.dropped(crate::stack::Drop::Ip6Chain) > 0, "{st:?}");
}

#[test]
fn mutated_ipv6_fragments() {
    let (mut s, mut w) = stack6();
    let whole = udp6(PEER6, 5, ME6, 4000, &[0x33; 3000]);
    let mut bases = Vec::new();
    for id in 0..4u32 {
        for (k, c) in whole.chunks(1232).enumerate() {
            let more = u16::from((k + 1) * 1232 < whole.len());
            let mut p = vec![17, 0];
            p.extend_from_slice(&(((k * 1232 / 8) as u16) << 3 | more).to_be_bytes());
            p.extend_from_slice(&id.to_be_bytes());
            p.extend_from_slice(c);
            bases.push(to_me(44, &p));
        }
    }
    let mut r = Rng(0x6F6);
    let n = bases.len();
    feed(&mut s, &mut w, 0xF6A6, &bases, 14, |s, w, t| {
        // Whole datagrams now and then, with identifications that change.
        let id = 100 + r.below(500) as u32;
        for b in &bases[..n / 4] {
            let mut f = b.clone();
            f[14 + 44..14 + 48].copy_from_slice(&id.to_be_bytes());
            s.receive(t, w, IF, &f);
        }
    });
    assert!(s.stats.reassembled6 > 0);
}

/// TCP's limits: sockets, buffers, out-of-order ranges, half-open
/// connections.
fn check_tcp(s: &Stack) {
    let t = &s.timing;
    let socks = s.tcp_sockets();
    assert!(socks.len() <= t.max_sockets, "{} TCP sockets", socks.len());
    let half = socks.iter().filter(|i| i.state == crate::tcp::State::SynReceived).count();
    assert!(half <= t.tcp.half_open_max);
    for i in &socks {
        assert!(i.unread + i.out_of_order <= t.tcp.rcvbuf, "{i:?}");
        assert!(i.ooo_ranges <= t.tcp.ooo_ranges, "{i:?}");
        assert!(i.unsent <= t.tcp.sndbuf, "{i:?}");
    }
}

#[test]
fn mutated_tcp() {
    use crate::addr::SockAddr;
    use crate::tcp::State;
    let (mut s, mut w) = stack(false);
    let l = s.tcp_open().unwrap();
    s.tcp_bind(l, SockAddr::v4(Ipv4::UNSPECIFIED, 7)).unwrap();
    s.tcp_listen(l, 8).unwrap();
    // A connection of ours to the peer's port 80, kept going: (socket,
    // our port, the peer's next sequence number, ours).
    let connect = |s: &mut Stack, w: &mut Wire, t: u64| -> (crate::stack::SocketId, u16, u32, u32) {
        let id = s.tcp_open().unwrap();
        s.tcp_connect(t, w, id, SockAddr::v4(PEER, 80)).unwrap();
        let syn = seen_tcp(&w.take().pop().unwrap());
        let sa = tcp(PEER, 80, ME, syn.sport, 5000, syn.seq.wrapping_add(1), F_SYN | F_ACK, 30_000, &[2, 4, 5, 0xB4, 1, 3, 3, 7, 4, 2, 1, 1], &[]);
        s.receive(t, w, IF, &ip_frame(OUR_MAC, PEER, ME, 6, &sa));
        w.frames.clear();
        (id, syn.sport, 5001, syn.seq.wrapping_add(1))
    };
    let mut conn = connect(&mut s, &mut w, 1_000_000);
    let bases_for = |(_, port, them, us): (crate::stack::SocketId, u16, u32, u32)| -> Vec<Vec<u8>> {
        let seg = |seq: u32, ack: u32, flags: u8, opts: &[u8], data: &[u8]| ip_frame(OUR_MAC, PEER, ME, 6, &tcp(PEER, 80, ME, port, seq, ack, flags, 30_000, opts, data));
        let to7 = |sport: u16, seq: u32, ack: u32, flags: u8, opts: &[u8]| ip_frame(OUR_MAC, PEER, ME, 6, &tcp(PEER, sport, ME, 7, seq, ack, flags, 8000, opts, &[]));
        // SACK blocks for data in flight, and D-SACK below the ACK.
        let sack = |blocks: &[(u32, u32)]| {
            let mut o = vec![1, 1, 5, 2 + 8 * blocks.len() as u8];
            for (l, r) in blocks {
                o.extend_from_slice(&us.wrapping_add(*l).to_be_bytes());
                o.extend_from_slice(&us.wrapping_add(*r).to_be_bytes());
            }
            o
        };
        vec![
            seg(them, us, F_ACK, &sack(&[(1460, 2920), (4380, 5840)]), &[]),
            seg(them, us.wrapping_add(1460), F_ACK, &sack(&[(0, 1460), (2920, 4380), (5840, 7300)]), &[]),
            to7(2002, 99, 0, F_SYN, &[2, 4, 5, 0xB4, 4, 2, 8, 10, 0, 0, 0, 5, 0, 0, 0, 0, 1, 3, 3, 7]),
            seg(them, us, F_ACK | F_PSH, &[], &[0x41; 700]),
            seg(them.wrapping_add(3000), us, F_ACK, &[], &[0x42; 1460]),
            seg(them.wrapping_add(700), us, F_ACK | F_FIN, &[1, 1, 8, 10, 0, 0, 0, 1, 0, 0, 0, 2], &[0x43; 300]),
            seg(them, us, F_ACK, &[], &[]),
            seg(them, us.wrapping_add(1), F_ACK, &[], &[]),
            seg(them, 0, F_RST, &[], &[]),
            seg(them.wrapping_add(100), 0, F_RST, &[], &[]),
            seg(them, us, F_SYN, &[2, 4, 2, 0], &[]),
            to7(2000, 77, 0, F_SYN, &[2, 4, 5, 0xB4]),
            to7(2001, 88, 0, F_SYN, &[2, 4, 5, 0xB4, 3, 3, 9, 0]),
            to7(2000, 78, 1, F_ACK, &[]),
            ip_frame(OUR_MAC, PEER, ME, 6, &tcp(PEER, 3000, ME, 9, 5, 0, F_SYN, 100, &[], b"to a closed port")),
        ]
    };
    let mut bases = bases_for(conn);
    let mut r = Rng(0x7C9);
    let mut t = 1_000_000;
    let mut buf = vec![0u8; 65_536];
    for n in 0..PER_PROTOCOL {
        let k = r.below(bases.len());
        let f = mutate(&mut r, &bases[k], 34);
        s.receive(t, &mut w, IF, &f);
        t += 1 + r.below(2000) as u64;
        if n % 64 == 0 {
            s.poll(t, &mut w);
            w.frames.clear();
            // Read, write, accept and close, so every path stays busy;
            // a connection that ended is made again.
            let id = conn.0;
            while s.tcp_recv(t, &mut w, id, &mut buf).is_ok_and(|k| k > 0) {}
            let _ = s.tcp_send(t, &mut w, id, &[0x55; 3000]);
            while let Ok((a, _)) = s.tcp_accept(l) {
                if r.below(2) == 0 {
                    let _ = s.tcp_close(t, &mut w, a);
                } else {
                    let _ = s.tcp_abort(t, &mut w, a);
                    let _ = s.tcp_close(t, &mut w, a);
                }
            }
            if !matches!(s.tcp_state(id), Ok(State::Established)) || n % 4096 == 0 {
                let _ = s.tcp_close(t, &mut w, id);
                conn = connect(&mut s, &mut w, t);
            } else if let Some(c) = s.tcp_conn(id) {
                conn.2 = c.rcv_nxt;
                conn.3 = c.snd_una;
            }
            bases = bases_for(conn);
            w.frames.clear();
            check_limits(&s);
            check_tcp(&s);
        }
    }
    check_limits(&s);
    check_tcp(&s);
    assert!(s.stats.tcp.segs_in > PER_PROTOCOL as u64 / 4, "{:?}", s.stats.tcp);
}
