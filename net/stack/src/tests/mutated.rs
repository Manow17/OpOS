//! Mutated and truncated packets of every protocol through a whole stack:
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

/// Puts the checksums of an Ethernet/IPv4 frame right where the lengths
/// allow it.
fn fix(f: &mut [u8]) {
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
    assert!(s.buffered() <= MAX_BYTES + HELD_IN_ALL * 1600 + 4 * 65_536 + (8 << 20), "{} bytes buffered", s.buffered());
    assert!(i.addrs.len() <= crate::stack::MAX_ADDRESSES);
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
        let _ = s.udp_bind(id, Ipv4::UNSPECIFIED, port);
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
        let _ = s.udp_send_to(t, w, id, Ipv4::from_u32(0xC000_0200 + (k % 200)), 9, b"x");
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
