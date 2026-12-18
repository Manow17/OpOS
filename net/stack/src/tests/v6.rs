//! IPv6 (Phase 6 piece 8), packet by packet: autoconfiguration from an
//! advertisement, duplicate address detection, neighbour unreachability,
//! redirects, path MTU, fragments in every order and against every rule,
//! hostile extension headers, MLD, lifetimes, source and destination
//! address selection, and dual-stack sockets. Packets are written with
//! this module's own encoders (not `crate::ip6`'s) and the frames the
//! stack sends are taken apart the same way.

use super::*;
use crate::stack::{Drop, EchoEvent, Error, Event, Family, Stack, Timing};
use crate::tcp::State;

const ROUTER_MAC: Mac = PEER_MAC;
const SECRET: [u8; 32] = [3; 32];

pub(super) fn a(s: &str) -> Ipv6 {
    Ipv6::parse(s).unwrap()
}

pub(super) fn router() -> Ipv6 {
    a("fe80::1")
}

pub(super) fn prefix() -> Ipv6 {
    a("2001:db8:1::")
}

// ------------------------------------------------- our own encoders ----

fn pseudo6(src: Ipv6, dst: Ipv6, next: u8, body: &[u8]) -> Vec<u8> {
    let mut p = Vec::new();
    p.extend_from_slice(&src.0);
    p.extend_from_slice(&dst.0);
    p.extend_from_slice(&(body.len() as u32).to_be_bytes());
    p.extend_from_slice(&[0, 0, 0, next]);
    p.extend_from_slice(body);
    p
}

/// An IPv6 packet; `next` names the first header of `payload`.
pub fn ip6(src: Ipv6, dst: Ipv6, next: u8, hop: u8, payload: &[u8]) -> Vec<u8> {
    let mut p = vec![0x60, 0, 0, 0];
    p.extend_from_slice(&(payload.len() as u16).to_be_bytes());
    p.push(next);
    p.push(hop);
    p.extend_from_slice(&src.0);
    p.extend_from_slice(&dst.0);
    p.extend_from_slice(payload);
    p
}

/// An ICMPv6 message: type, code and what follows the checksum.
pub fn icmp6(src: Ipv6, dst: Ipv6, kind: u8, code: u8, body: &[u8]) -> Vec<u8> {
    let mut m = vec![kind, code, 0, 0];
    m.extend_from_slice(body);
    let c = csum(&pseudo6(src, dst, 58, &m));
    m[2..4].copy_from_slice(&c.to_be_bytes());
    m
}

pub fn udp6(src: Ipv6, sport: u16, dst: Ipv6, dport: u16, data: &[u8]) -> Vec<u8> {
    let mut u = Vec::new();
    u.extend_from_slice(&sport.to_be_bytes());
    u.extend_from_slice(&dport.to_be_bytes());
    u.extend_from_slice(&((8 + data.len()) as u16).to_be_bytes());
    u.extend_from_slice(&[0, 0]);
    u.extend_from_slice(data);
    let mut c = csum(&pseudo6(src, dst, 17, &u));
    if c == 0 {
        c = 0xFFFF;
    }
    u[6..8].copy_from_slice(&c.to_be_bytes());
    u
}

pub fn frame6(dst_mac: Mac, src_mac: Mac, packet: &[u8]) -> Vec<u8> {
    eth(dst_mac, src_mac, 0x86DD, packet)
}

pub(super) fn mcast_mac(g: Ipv6) -> Mac {
    [0x33, 0x33, g.0[12], g.0[13], g.0[14], g.0[15]]
}

pub(super) fn solicited(t: Ipv6) -> Ipv6 {
    let mut b = [0u8; 16];
    b[..2].copy_from_slice(&[0xFF, 2]);
    b[11] = 1;
    b[12] = 0xFF;
    b[13..].copy_from_slice(&t.0[13..]);
    Ipv6(b)
}

/// A router advertisement from fe80::1: lifetime, reachable and retrans
/// times, and options.
pub(super) fn ra(lifetime: u16, reachable: u32, retrans: u32, opts: &[u8]) -> Vec<u8> {
    let mut b = vec![64, 0];
    b.extend_from_slice(&lifetime.to_be_bytes());
    b.extend_from_slice(&reachable.to_be_bytes());
    b.extend_from_slice(&retrans.to_be_bytes());
    b.extend_from_slice(opts);
    let m = icmp6(router(), Ipv6::ALL_NODES, 134, 0, &b);
    frame6(mcast_mac(Ipv6::ALL_NODES), ROUTER_MAC, &ip6(router(), Ipv6::ALL_NODES, 58, 255, &m))
}

pub(super) fn opt_ll(kind: u8, mac: Mac) -> Vec<u8> {
    let mut o = vec![kind, 1];
    o.extend_from_slice(&mac);
    o
}

pub(super) fn opt_prefix(p: Ipv6, len: u8, flags: u8, valid: u32, preferred: u32) -> Vec<u8> {
    let mut o = vec![3, 4, len, flags];
    o.extend_from_slice(&valid.to_be_bytes());
    o.extend_from_slice(&preferred.to_be_bytes());
    o.extend_from_slice(&[0; 4]);
    o.extend_from_slice(&p.0);
    o
}

pub(super) fn opt_mtu(mtu: u32) -> Vec<u8> {
    let mut o = vec![5, 1, 0, 0];
    o.extend_from_slice(&mtu.to_be_bytes());
    o
}

pub(super) fn opt_rdnss(life: u32, servers: &[Ipv6]) -> Vec<u8> {
    let mut o = vec![25, (1 + 2 * servers.len()) as u8, 0, 0];
    o.extend_from_slice(&life.to_be_bytes());
    for s in servers {
        o.extend_from_slice(&s.0);
    }
    o
}

/// A neighbour advertisement for `target` from `src`.
pub(super) fn na(src: Ipv6, src_mac: Mac, dst: Ipv6, dst_mac: Mac, target: Ipv6, flags: u8, tlla: Option<Mac>) -> Vec<u8> {
    let mut b = vec![flags, 0, 0, 0];
    b.extend_from_slice(&target.0);
    if let Some(m) = tlla {
        b.extend(opt_ll(2, m));
    }
    let m = icmp6(src, dst, 136, 0, &b);
    frame6(dst_mac, src_mac, &ip6(src, dst, 58, 255, &m))
}

pub(super) fn ns(src: Ipv6, src_mac: Mac, dst: Ipv6, dst_mac: Mac, target: Ipv6, slla: Option<Mac>) -> Vec<u8> {
    let mut b = vec![0, 0, 0, 0];
    b.extend_from_slice(&target.0);
    if let Some(m) = slla {
        b.extend(opt_ll(1, m));
    }
    let m = icmp6(src, dst, 135, 0, &b);
    frame6(dst_mac, src_mac, &ip6(src, dst, 58, 255, &m))
}

// ------------------------------------------------ taking frames apart ----

#[derive(Debug, Clone)]
pub struct Seen6 {
    pub dst_mac: Mac,
    #[allow(dead_code)]
    pub src_mac: Mac,
    pub src: Ipv6,
    pub dst: Ipv6,
    pub next: u8,
    pub hop: u8,
    pub payload: Vec<u8>,
}

pub fn seen6(f: &[u8]) -> Option<Seen6> {
    if f.len() < 54 || f[12..14] != [0x86, 0xDD] {
        return None;
    }
    let p = &f[14..];
    assert_eq!(p[0] >> 4, 6);
    let len = usize::from(u16::from_be_bytes([p[4], p[5]]));
    assert_eq!(40 + len, p.len(), "payload length");
    Some(Seen6 { dst_mac: f[..6].try_into().unwrap(), src_mac: f[6..12].try_into().unwrap(), src: Ipv6(p[8..24].try_into().unwrap()), dst: Ipv6(p[24..40].try_into().unwrap()), next: p[6], hop: p[7], payload: p[40..].to_vec() })
}

/// The ICMPv6 message of a frame (after a hop-by-hop header if there is
/// one), its checksum checked: (type, code, the rest).
pub fn seen_icmp6(s: &Seen6) -> Option<(u8, u8, Vec<u8>)> {
    let (next, body) = if s.next == 0 { (s.payload[0], &s.payload[(usize::from(s.payload[1]) + 1) * 8..]) } else { (s.next, &s.payload[..]) };
    if next != 58 {
        return None;
    }
    assert_eq!(csum(&pseudo6(s.src, s.dst, 58, body)), 0, "ICMPv6 checksum");
    Some((body[0], body[1], body[4..].to_vec()))
}

fn icmps(frames: &[Vec<u8>]) -> Vec<(Seen6, u8, u8, Vec<u8>)> {
    frames.iter().filter_map(|f| seen6(f)).filter_map(|s| seen_icmp6(&s).map(|(k, c, b)| (s, k, c, b))).collect()
}

/// The neighbour solicitations among `frames`: (source, target, the
/// destination MAC).
fn solicitations(frames: &[Vec<u8>]) -> Vec<(Ipv6, Ipv6, Mac)> {
    icmps(frames).into_iter().filter(|x| x.1 == 135).map(|(s, _, _, b)| (s.src, Ipv6(b[4..20].try_into().unwrap()), s.dst_mac)).collect()
}

// ---------------------------------------------------------- set-up ----

fn timing6(dad: u8) -> Timing {
    Timing { dad_transmits: dad, ..timing() }
}

fn stack6(dad: u8) -> (Stack, Wire) {
    let mut s = Stack::new([7; 32], timing6(dad));
    let mut w = Wire::default();
    s.add_ethernet(IF, OUR_MAC, true);
    s.enable_ipv6(0, &mut w, IF, SECRET);
    (s, w)
}

/// Runs the stack's timers from `*now` up to `to`, keeping the frames.
fn run(s: &mut Stack, w: &mut Wire, now: &mut u64, to: u64) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    loop {
        s.poll(*now, w);
        out.extend(w.take());
        match s.next_deadline() {
            Some(d) if d <= to => *now = (*now).max(d),
            _ => break,
        }
    }
    *now = to;
    s.poll(*now, w);
    out.extend(w.take());
    out
}

fn run_for(s: &mut Stack, w: &mut Wire, now: &mut u64, dt: u64) -> Vec<Vec<u8>> {
    let to = *now + dt;
    run(s, w, now, to)
}

fn link_local(s: &Stack) -> Ipv6 {
    s.interface(IF).unwrap().v6.addrs.iter().find(|x| x.ip.is_link_local()).unwrap().ip
}

fn ready(s: &Stack, ip: Ipv6) -> bool {
    s.interface(IF).unwrap().v6.addrs.iter().any(|x| x.ip == ip && x.usable())
}

fn global(s: &Stack) -> Option<Ipv6> {
    s.interface(IF).unwrap().v6.addrs.iter().find(|x| x.ip.same_prefix(prefix(), 64)).map(|x| x.ip)
}

fn events(s: &mut Stack) -> Vec<Event> {
    std::iter::from_fn(|| s.take_event()).collect()
}

/// A stack with its link-local address ready, then the router's
/// advertisement of 2001:db8:1::/64 taken and its address ready (no
/// duplicate address detection).
fn advertised() -> (Stack, Wire, u64, Ipv6) {
    let (mut s, mut w) = stack6(0);
    let mut now = 0;
    run(&mut s, &mut w, &mut now, 2 * SEC);
    s.receive(now, &mut w, IF, &ra(1800, 0, 0, &[opt_ll(1, ROUTER_MAC), opt_prefix(prefix(), 64, 0xC0, 3600, 1800)].concat()));
    run(&mut s, &mut w, &mut now, 3 * SEC);
    let g = global(&s).expect("an address from the prefix");
    assert!(ready(&s, g));
    events(&mut s);
    (s, w, now, g)
}

// ------------------------------------------------------------ tests ----

#[test]
fn an_advertisement_gives_an_address() {
    let (mut s, mut w) = stack6(3);
    let mut now = 0;
    // The link-local address: tentative, its group joined (a report from
    // the unspecified address), three solicitations a second apart, then
    // ready and a router solicitation from it.
    let f = run(&mut s, &mut w, &mut now, 6 * SEC);
    let ll = link_local(&s);
    assert!(ll.is_link_local() && ready(&s, ll));
    assert_eq!(ll.0[..8], [0xFE, 0x80, 0, 0, 0, 0, 0, 0]);
    let dad: Vec<_> = solicitations(&f).into_iter().filter(|x| x.1 == ll).collect();
    assert_eq!(dad.len(), 3, "{dad:?}");
    assert!(dad.iter().all(|x| x.0.is_unspecified() && x.2 == mcast_mac(solicited(ll))));
    let mld: Vec<_> = icmps(&f).into_iter().filter(|x| x.1 == 143).collect();
    assert!(!mld.is_empty());
    assert!(mld[0].0.src.is_unspecified() && mld[0].0.dst == a("ff02::16") && mld[0].0.hop == 1 && mld[0].0.next == 0);
    // Record: change to exclude, the solicited-node group.
    assert_eq!(mld[0].3[4], 4);
    assert_eq!(Ipv6(mld[0].3[8..24].try_into().unwrap()), solicited(ll));
    let rs: Vec<_> = icmps(&f).into_iter().filter(|x| x.1 == 133).collect();
    assert_eq!(rs.len(), 1);
    assert_eq!((rs[0].0.src, rs[0].0.dst, rs[0].0.hop), (ll, Ipv6::ALL_ROUTERS, 255));
    assert_eq!(&rs[0].3[4..12], &opt_ll(1, OUR_MAC)[..]);
    assert!(events(&mut s).contains(&Event::Address6Ready { iface: IF, addr: ll }));
    // Two more solicitations four seconds apart while no router answers.
    let f = run(&mut s, &mut w, &mut now, 20 * SEC);
    assert_eq!(icmps(&f).iter().filter(|x| x.1 == 133).count(), 2);
    // The advertisement: MTU, prefix, DNS server, the router.
    let opts = [opt_ll(1, ROUTER_MAC), opt_mtu(1400), opt_prefix(prefix(), 64, 0xC0, 3600, 1800), opt_rdnss(600, &[a("2001:db8::53")])].concat();
    s.receive(now, &mut w, IF, &ra(1800, 0, 0, &opts));
    assert!(events(&mut s).contains(&Event::Dns6 { iface: IF, servers: vec![a("2001:db8::53")] }));
    let g = global(&s).expect("an address from the prefix");
    assert!(!ready(&s, g));
    let f = run(&mut s, &mut w, &mut now, 25 * SEC);
    assert_eq!(solicitations(&f).iter().filter(|x| x.1 == g && x.0.is_unspecified()).count(), 3);
    assert!(ready(&s, g));
    assert!(events(&mut s).contains(&Event::Address6Ready { iface: IF, addr: g }));
    let i = s.interface(IF).unwrap();
    assert_eq!(i.v6.mtu, 1400);
    assert_eq!(i.v6.routers.iter().map(|r| r.addr).collect::<Vec<_>>(), [router()]);
    assert_eq!(s.dns_servers(), [IpAddr::V6(a("2001:db8::53"))]);
    // Sources: link-local toward link-local, global toward global.
    assert_eq!(s.source_address(IpAddr::V6(a("fe80::99"))), Some(IpAddr::V6(ll)));
    assert_eq!(s.source_address(IpAddr::V6(a("2001:db8:9::1"))), Some(IpAddr::V6(g)));
    // Off-link traffic goes to the router at once (its address came with
    // the advertisement).
    let u = s.udp_open_in(Family::V6 { only: true }).unwrap();
    s.udp_send_to(now, &mut w, u, SockAddr::v6(a("2001:db8:9::1"), 7), b"hi").unwrap();
    let f = w.take();
    let x = seen6(&f[0]).unwrap();
    assert_eq!((x.dst_mac, x.src, x.dst, x.next, x.hop), (ROUTER_MAC, g, a("2001:db8:9::1"), 17, 64));
    // The same secret, MAC and prefix give the same addresses; another
    // prefix another identifier.
    let (mut s2, mut w2) = stack6(0);
    let mut t2 = 0;
    run(&mut s2, &mut w2, &mut t2, 2 * SEC);
    s2.receive(t2, &mut w2, IF, &ra(1800, 0, 0, &[opt_prefix(prefix(), 64, 0xC0, 3600, 1800), opt_prefix(a("2001:db8:2::"), 64, 0xC0, 3600, 1800)].concat()));
    run(&mut s2, &mut w2, &mut t2, 4 * SEC);
    assert_eq!((link_local(&s2), global(&s2)), (ll, Some(g)));
    let other = s2.interface(IF).unwrap().v6.addrs.iter().find(|x| x.ip.same_prefix(a("2001:db8:2::"), 64)).unwrap().ip;
    assert_ne!(other.0[8..], g.0[8..]);
}

#[test]
fn a_duplicate_address_is_detected_and_another_tried() {
    let (mut s, mut w) = stack6(3);
    let mut now = 0;
    // Wait for the first probe.
    let mut first = None;
    while first.is_none() {
        let f = run_for(&mut s, &mut w, &mut now, 100_000);
        first = solicitations(&f).into_iter().next();
    }
    let ll = first.unwrap().1;
    // Another host has it.
    s.receive(now, &mut w, IF, &na(a("fe80::77"), OTHER_MAC, Ipv6::ALL_NODES, mcast_mac(Ipv6::ALL_NODES), ll, 0x20, Some(OTHER_MAC)));
    assert!(events(&mut s).contains(&Event::Duplicate6 { iface: IF, addr: ll, in_use: false }));
    let next = link_local(&s);
    assert_ne!(next, ll);
    assert_eq!(s.interface(IF).unwrap().v6.addrs.iter().find(|x| x.ip == next).unwrap().dad_count, 1);
    // Someone else probing for the new one at the same time: a duplicate
    // too (RFC 4862 5.4.3).
    let f = run_for(&mut s, &mut w, &mut now, 1_500_000);
    assert!(solicitations(&f).iter().any(|x| x.1 == next));
    s.receive(now, &mut w, IF, &ns(Ipv6::UNSPECIFIED, OTHER_MAC, solicited(next), mcast_mac(solicited(next)), next, None));
    assert!(events(&mut s).contains(&Event::Duplicate6 { iface: IF, addr: next, in_use: false }));
    let third = link_local(&s);
    assert!(third != next && third != ll);
    run_for(&mut s, &mut w, &mut now, 6 * SEC);
    assert!(ready(&s, third));
    assert_eq!(s.stats.dad_conflicts, 2);
    // A probe for an address in use is defended: an advertisement to all
    // nodes, not solicited, overriding.
    s.receive(now, &mut w, IF, &ns(Ipv6::UNSPECIFIED, OTHER_MAC, solicited(third), mcast_mac(solicited(third)), third, None));
    let f = w.take();
    let d = icmps(&f);
    assert_eq!(d.len(), 1);
    assert_eq!((d[0].1, d[0].0.dst, d[0].3[0]), (136, Ipv6::ALL_NODES, 0x20));
    // An advertisement for it from elsewhere is reported, not obeyed.
    s.receive(now, &mut w, IF, &na(a("fe80::77"), OTHER_MAC, Ipv6::ALL_NODES, mcast_mac(Ipv6::ALL_NODES), third, 0x20, Some(OTHER_MAC)));
    assert!(events(&mut s).contains(&Event::Duplicate6 { iface: IF, addr: third, in_use: true }));
    assert!(ready(&s, third));
}

#[test]
fn identifiers_are_tried_three_more_times_then_given_up() {
    let (mut s, mut w) = stack6(1);
    let mut now = 0;
    let mut tried = Vec::new();
    for _ in 0..4 {
        let mut probe = None;
        while probe.is_none() {
            let f = run_for(&mut s, &mut w, &mut now, 100_000);
            probe = solicitations(&f).into_iter().next();
        }
        let ll = probe.unwrap().1;
        tried.push(ll);
        s.receive(now, &mut w, IF, &ns(Ipv6::UNSPECIFIED, OTHER_MAC, solicited(ll), mcast_mac(solicited(ll)), ll, None));
    }
    tried.dedup();
    assert_eq!(tried.len(), 4);
    let a6 = &s.interface(IF).unwrap().v6.addrs;
    assert_eq!(a6.len(), 1);
    assert_eq!(a6[0].state, crate::stack::AddrState::Duplicate);
    assert_eq!(s.source_address(IpAddr::V6(a("fe80::5"))), None);
}

#[test]
fn an_unreachable_neighbour_is_reported_to_its_sender() {
    let (mut s, mut w, mut now, g) = advertised();
    let e = s.echo_open().unwrap();
    let u = s.udp_open_in(Family::V6 { only: true }).unwrap();
    let dst = a("2001:db8:1::99");
    s.echo_send(now, &mut w, e, IpAddr::V6(dst), 1, b"ping", false).unwrap();
    s.udp_send_to(now, &mut w, u, SockAddr::v6(dst, 9), b"x").unwrap();
    // Three multicast solicitations, a second apart, from our address on
    // that prefix, with our link-layer address.
    let f = [w.take(), run_for(&mut s, &mut w, &mut now, 3 * SEC + 1)].concat();
    let sol = solicitations(&f);
    assert_eq!(sol.len(), 3, "{sol:?}");
    assert!(sol.iter().all(|x| x.0 == g && x.1 == dst && x.2 == mcast_mac(solicited(dst))));
    // Then address unreachable, to both.
    match s.echo_recv(e) {
        Ok(EchoEvent::Error { from, kind: 1, code: 3, seq: 1 }) => assert_eq!(from, IpAddr::V6(g)),
        other => panic!("{other:?}"),
    }
    assert_eq!(s.udp_recv(u), Err(Error::Unreachable { from: IpAddr::V6(g), kind: 1, code: 3 }));
    assert_eq!(s.stats.dropped(Drop::NdUnresolved), 2);
}

#[test]
fn unreachability_detection_probes_then_forgets() {
    let (mut s, mut w, mut now, g) = advertised();
    let peer = a("2001:db8:1::1");
    let u = s.udp_open_in(Family::V6 { only: true }).unwrap();
    s.udp_send_to(now, &mut w, u, SockAddr::v6(peer, 9), b"1").unwrap();
    assert_eq!(solicitations(&w.take()).len(), 1);
    // A solicited advertisement: reachable, the datagram goes.
    s.receive(now, &mut w, IF, &na(peer, OTHER_MAC, g, OUR_MAC, peer, 0x60, Some(OTHER_MAC)));
    let f = w.take();
    assert_eq!(seen6(&f[0]).unwrap().dst_mac, OTHER_MAC);
    assert!(matches!(s.interface(IF).unwrap().v6.nd.get(peer).unwrap().state, crate::nd::State::Reachable { .. }));
    // At most 45 s later it is stale; a send starts the delay; five
    // seconds on, unicast probes, three; then it is gone.
    run_for(&mut s, &mut w, &mut now, 46 * SEC);
    assert_eq!(s.interface(IF).unwrap().v6.nd.get(peer).unwrap().state, crate::nd::State::Stale);
    s.udp_send_to(now, &mut w, u, SockAddr::v6(peer, 9), b"2").unwrap();
    assert_eq!(seen6(&w.take()[0]).unwrap().dst_mac, OTHER_MAC);
    let f = run_for(&mut s, &mut w, &mut now, 5 * SEC + 2_500_000);
    let probes = solicitations(&f);
    assert_eq!(probes.len(), 3, "{probes:?}");
    assert!(probes.iter().all(|x| x.1 == peer && x.2 == OTHER_MAC));
    run_for(&mut s, &mut w, &mut now, SEC);
    assert!(s.interface(IF).unwrap().v6.nd.get(peer).is_none());
    // An answer to a probe keeps it.
    s.udp_send_to(now, &mut w, u, SockAddr::v6(peer, 9), b"3").unwrap();
    s.receive(now, &mut w, IF, &na(peer, OTHER_MAC, g, OUR_MAC, peer, 0x60, Some(OTHER_MAC)));
    run_for(&mut s, &mut w, &mut now, 46 * SEC);
    s.udp_send_to(now, &mut w, u, SockAddr::v6(peer, 9), b"4").unwrap();
    run_for(&mut s, &mut w, &mut now, 6 * SEC);
    s.receive(now, &mut w, IF, &na(peer, OTHER_MAC, g, OUR_MAC, peer, 0x60, Some(OTHER_MAC)));
    run_for(&mut s, &mut w, &mut now, 3 * SEC);
    assert!(matches!(s.interface(IF).unwrap().v6.nd.get(peer).unwrap().state, crate::nd::State::Reachable { .. }));
}

#[test]
fn a_redirect_from_the_router_moves_the_next_hop() {
    let (mut s, mut w, now, g) = advertised();
    let e = s.echo_open().unwrap();
    let dest = a("2001:db8:9::5");
    let better = a("fe80::5:5");
    s.echo_send(now, &mut w, e, IpAddr::V6(dest), 1, b"x", false).unwrap();
    assert_eq!(seen6(&w.take()[0]).unwrap().dst_mac, ROUTER_MAC);
    let ll = link_local(&s);
    let redirect = |from: Ipv6, mac: Mac, target: Ipv6, dest: Ipv6, tlla: Option<Mac>| {
        let mut b = vec![0, 0, 0, 0];
        b.extend_from_slice(&target.0);
        b.extend_from_slice(&dest.0);
        if let Some(m) = tlla {
            b.extend(opt_ll(2, m));
        }
        let m = icmp6(from, ll, 137, 0, &b);
        frame6(OUR_MAC, mac, &ip6(from, ll, 58, 255, &m))
    };
    // From another router: refused.
    let f = redirect(a("fe80::2"), OTHER_MAC, better, dest, Some(OTHER_MAC));
    s.receive(now, &mut w, IF, &f);
    assert_eq!(s.stats.dropped(Drop::NdRedirectRefused), 1);
    // From the router in use: obeyed.
    let f = redirect(router(), ROUTER_MAC, better, dest, Some(OTHER_MAC));
    s.receive(now, &mut w, IF, &f);
    assert_eq!(s.stats.redirects_in, 1);
    s.echo_send(now, &mut w, e, IpAddr::V6(dest), 2, b"x", false).unwrap();
    let x = seen6(&w.take()[0]).unwrap();
    assert_eq!((x.dst_mac, x.dst, x.src), (OTHER_MAC, dest, g));
    // Another destination still goes to the router.
    s.echo_send(now, &mut w, e, IpAddr::V6(a("2001:db8:9::6")), 3, b"x", false).unwrap();
    assert_eq!(seen6(&w.take()[0]).unwrap().dst_mac, ROUTER_MAC);
    // A redirect saying the destination is on the link: resolved there.
    let onlink = a("2001:db8:9::7");
    s.echo_send(now, &mut w, e, IpAddr::V6(onlink), 4, b"x", false).unwrap();
    w.take();
    let f = redirect(router(), ROUTER_MAC, onlink, onlink, None);
    s.receive(now, &mut w, IF, &f);
    s.echo_send(now, &mut w, e, IpAddr::V6(onlink), 5, b"x", false).unwrap();
    let sol = solicitations(&w.take());
    assert_eq!(sol.len(), 1);
    assert_eq!(sol[0].1, onlink);
}

#[test]
fn a_smaller_path_mtu_fragments_what_follows() {
    let (mut s, mut w, now, g) = advertised();
    let e = s.echo_open().unwrap();
    let dest = a("2001:db8:9::5");
    let data = vec![0x5A; 1400];
    s.echo_send(now, &mut w, e, IpAddr::V6(dest), 1, &data, false).unwrap();
    let f = w.take();
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].len(), 14 + 40 + 8 + 1400);
    // Packet too big from the router: 1280.
    let quote = &f[0][14..14 + 1232];
    let mut body = 1280u32.to_be_bytes().to_vec();
    body.extend_from_slice(quote);
    let m = icmp6(router(), g, 2, 0, &body);
    s.receive(now, &mut w, IF, &frame6(OUR_MAC, ROUTER_MAC, &ip6(router(), g, 58, 64, &m)));
    s.echo_send(now, &mut w, e, IpAddr::V6(dest), 2, &data, false).unwrap();
    let f = w.take();
    assert_eq!(f.len(), 2);
    let parts: Vec<Seen6> = f.iter().map(|x| seen6(x).unwrap()).collect();
    assert!(f.iter().all(|x| x.len() - 14 <= 1280));
    assert!(parts.iter().all(|p| p.next == 44));
    let (o0, o1) = (u16::from_be_bytes([parts[0].payload[2], parts[0].payload[3]]), u16::from_be_bytes([parts[1].payload[2], parts[1].payload[3]]));
    assert_eq!((o0 & 1, o1 & 1, o0 >> 3), (1, 0, 0));
    assert_eq!(usize::from(o1 >> 3) * 8, parts[0].payload.len() - 8);
    assert_eq!(parts[0].payload[4..8], parts[1].payload[4..8], "one identification");
    assert_eq!(parts[0].payload.len() - 8 + parts[1].payload.len() - 8, 8 + 1400);
    // Below the minimum: ignored.
    let mut body = 1000u32.to_be_bytes().to_vec();
    body.extend_from_slice(&f[0][14..]);
    let m = icmp6(router(), g, 2, 0, &body);
    s.receive(now, &mut w, IF, &frame6(OUR_MAC, ROUTER_MAC, &ip6(router(), g, 58, 64, &m)));
    s.echo_send(now, &mut w, e, IpAddr::V6(dest), 3, &data, false).unwrap();
    assert_eq!(w.take().len(), 2);
    // TCP's segments follow it: the MSS of a new connection is 1220.
    let t = s.tcp_open_in(Family::V6 { only: true }).unwrap();
    s.tcp_connect(now, &mut w, t, SockAddr::v6(dest, 80)).unwrap();
    let synack = {
        let syn = seen6(&w.take()[0]).unwrap();
        let sport = u16::from_be_bytes([syn.payload[0], syn.payload[1]]);
        let seq = u32::from_be_bytes(syn.payload[4..8].try_into().unwrap());
        let mut t = Vec::new();
        t.extend_from_slice(&80u16.to_be_bytes());
        t.extend_from_slice(&sport.to_be_bytes());
        t.extend_from_slice(&1000u32.to_be_bytes());
        t.extend_from_slice(&seq.wrapping_add(1).to_be_bytes());
        t.extend_from_slice(&[0x60, 0x12, 0xFF, 0xFF, 0, 0, 0, 0, 2, 4, 0x05, 0xA0]);
        let c = csum(&pseudo6(dest, g, 6, &t));
        t[16..18].copy_from_slice(&c.to_be_bytes());
        frame6(OUR_MAC, ROUTER_MAC, &ip6(dest, g, 6, 64, &t))
    };
    s.receive(now, &mut w, IF, &synack);
    assert_eq!(s.tcp_info(t).unwrap().mss, 1220);
}

/// A UDP datagram of `n` bytes to our port 7 from 2001:db8:1::1, as
/// fragments: (offset, length) of the fragmentable part (the UDP header
/// and data), the last one without M.
fn udp_fragments(g: Ipv6, n: usize, id: u32, cuts: &[(usize, usize)]) -> Vec<Vec<u8>> {
    let src = a("2001:db8:1::1");
    let data: Vec<u8> = (0..n).map(|k| (k * 13) as u8).collect();
    let whole = udp6(src, 5000, g, 7, &data);
    cuts.iter()
        .map(|&(off, len)| {
            let more = off + len < whole.len();
            let mut p = vec![17, 0];
            p.extend_from_slice(&(((off / 8) as u16) << 3 | u16::from(more)).to_be_bytes());
            p.extend_from_slice(&id.to_be_bytes());
            p.extend_from_slice(&whole[off..off + len]);
            frame6(OUR_MAC, OTHER_MAC, &ip6(src, g, 44, 64, &p))
        })
        .collect()
}

#[test]
fn fragments_in_any_order_and_every_rule() {
    let (mut s, mut w, mut now, g) = advertised();
    s.add_neighbour6(IF, a("2001:db8:1::1"), OTHER_MAC);
    let u = s.udp_open_in(Family::V6 { only: true }).unwrap();
    s.udp_bind(u, SockAddr::v6(Ipv6::UNSPECIFIED, 7)).unwrap();
    let cuts = [(0, 1232), (1232, 1232), (2464, 544)];
    for (id, order) in [[0, 1, 2], [2, 1, 0], [1, 0, 2]].iter().enumerate() {
        let f = udp_fragments(g, 3000, id as u32, &cuts);
        for &k in order {
            s.receive(now, &mut w, IF, &f[k]);
        }
        let d = s.udp_recv(u).unwrap();
        assert_eq!(d.data.len(), 3000, "order {order:?}");
        assert!(d.data.iter().enumerate().all(|(k, &b)| b == (k * 13) as u8));
    }
    // A copy of a fragment is ignored.
    let f = udp_fragments(g, 3000, 10, &cuts);
    for k in [0, 0, 1, 2, 2] {
        s.receive(now, &mut w, IF, &f[k]);
    }
    assert_eq!(s.udp_recv(u).unwrap().data.len(), 3000);
    // Overlapping fragments drop the packet, silently (RFC 5722).
    let f = udp_fragments(g, 3000, 11, &[(0, 1232), (1224, 1240), (2464, 544)]);
    for x in &f {
        s.receive(now, &mut w, IF, x);
    }
    assert_eq!(s.udp_recv(u), Err(Error::WouldBlock));
    assert!(w.take().is_empty());
    assert!(s.stats.dropped(Drop::ReassemblyOverlap) >= 1);
    // A middle fragment whose length is not a multiple of eight: a
    // parameter problem pointing at the payload length.
    let f = udp_fragments(g, 3000, 12, &[(0, 1001)]);
    s.receive(now, &mut w, IF, &f[0]);
    let e = icmps(&w.take());
    assert_eq!((e[0].1, e[0].2, &e[0].3[..4]), (4, 0, &[0u8, 0, 0, 4][..]));
    // A first fragment without the whole header chain (RFC 7112): code 3.
    let src = a("2001:db8:1::1");
    let mut p = vec![60, 0, 0, 1];
    p.extend_from_slice(&99u32.to_be_bytes());
    p.extend_from_slice(&[17, 1, 1, 4, 0, 0, 0, 0]);
    s.receive(now, &mut w, IF, &frame6(OUR_MAC, OTHER_MAC, &ip6(src, g, 44, 64, &p)));
    let e = icmps(&w.take());
    assert_eq!((e[0].1, e[0].2), (4, 3));
    // A first fragment alone: after 60 s, time exceeded (reassembly).
    let f = udp_fragments(g, 3000, 13, &cuts);
    s.receive(now, &mut w, IF, &f[0]);
    let out = run_for(&mut s, &mut w, &mut now, 61 * SEC);
    let e: Vec<_> = icmps(&out).into_iter().filter(|x| x.1 == 3).collect();
    assert_eq!(e.len(), 1);
    assert_eq!(e[0].2, 1);
    // Only later fragments: nothing is sent when their time is up.
    s.receive(now, &mut w, IF, &f[1]);
    let out = run_for(&mut s, &mut w, &mut now, 61 * SEC);
    assert!(icmps(&out).iter().all(|x| x.1 != 3));
}

#[test]
fn hostile_extension_headers_draw_the_errors_rfc_8200_asks_for() {
    let (mut s, mut w, now, g) = advertised();
    s.add_neighbour6(IF, a("2001:db8:1::1"), OTHER_MAC);
    let src = a("2001:db8:1::1");
    let u = s.udp_open_in(Family::V6 { only: true }).unwrap();
    s.udp_bind(u, SockAddr::v6(Ipv6::UNSPECIFIED, 7)).unwrap();
    let dgram = udp6(src, 5000, g, 7, b"x");
    let opts = |next: u8, option: u8| -> Vec<u8> { [vec![next, 0, option, 2, 0, 0, 1, 0], vec![]].concat() };
    let send = |s: &mut Stack, w: &mut Wire, dst: Ipv6, first: u8, payload: &[u8]| {
        let mac = if dst.is_multicast() { mcast_mac(dst) } else { OUR_MAC };
        s.receive(now, w, IF, &frame6(mac, OTHER_MAC, &ip6(src, dst, first, 64, payload)));
        icmps(&w.take())
    };
    // A known option and padding: delivered.
    let ok = send(&mut s, &mut w, g, 60, &[opts(17, 0x1E), dgram.clone()].concat());
    assert!(ok.is_empty());
    assert_eq!(s.udp_recv(u).unwrap().data, b"x");
    // Unknown option, high bits 01: dropped silently.
    assert!(send(&mut s, &mut w, g, 60, &[opts(17, 0x5E), dgram.clone()].concat()).is_empty());
    assert_eq!(s.udp_recv(u), Err(Error::WouldBlock));
    // High bits 10: a parameter problem (code 2, pointing at the option),
    // even to a multicast address.
    let e = send(&mut s, &mut w, g, 60, &[opts(17, 0x9E), dgram.clone()].concat());
    assert_eq!((e[0].1, e[0].2, &e[0].3[..4]), (4, 2, &[0u8, 0, 0, 42][..]));
    let e = send(&mut s, &mut w, Ipv6::ALL_NODES, 60, &[opts(17, 0x9E), udp6(src, 5000, Ipv6::ALL_NODES, 7, b"x")].concat());
    assert_eq!((e.len(), e[0].1, e[0].2), (1, 4, 2));
    // High bits 11: only to a unicast address.
    assert_eq!(send(&mut s, &mut w, g, 60, &[opts(17, 0xDE), dgram.clone()].concat()).len(), 1);
    assert!(send(&mut s, &mut w, Ipv6::ALL_NODES, 60, &[opts(17, 0xDE), udp6(src, 5000, Ipv6::ALL_NODES, 7, b"x")].concat()).is_empty());
    // Hop-by-hop options after another header: code 1, pointing at the
    // next header field that names it.
    let e = send(&mut s, &mut w, g, 60, &[opts(0, 0x1E), opts(17, 0x1E), dgram.clone()].concat());
    assert_eq!((e[0].1, e[0].2, &e[0].3[..4]), (4, 1, &[0u8, 0, 0, 40][..]));
    // A type 0 routing header with segments left (RFC 5095): code 0,
    // pointing at its type.
    let e = send(&mut s, &mut w, g, 43, &[vec![17, 2, 0, 1, 0, 0, 0, 0], a("2001:db8::9").0.to_vec(), dgram.clone()].concat());
    assert_eq!((e[0].1, e[0].2, &e[0].3[..4]), (4, 0, &[0u8, 0, 0, 42][..]));
    // With none left it is passed over.
    assert!(send(&mut s, &mut w, g, 43, &[vec![17, 2, 0, 0, 0, 0, 0, 0], a("2001:db8::9").0.to_vec(), dgram.clone()].concat()).is_empty());
    assert!(s.udp_recv(u).is_ok());
    // An unknown upper layer: code 1, pointing at the fixed header's
    // next header (6) or the last extension header's (40).
    let e = send(&mut s, &mut w, g, 253, b"whatever");
    assert_eq!((e[0].1, e[0].2, &e[0].3[..4]), (4, 1, &[0u8, 0, 0, 6][..]));
    let e = send(&mut s, &mut w, g, 60, &[opts(253, 0x1E), b"whatever".to_vec()].concat());
    assert_eq!(&e[0].3[..4], &[0, 0, 0, 40]);
    // Nine extension headers: dropped, no answer; an option past its
    // header's end: code 0.
    let mut nine = Vec::new();
    for k in 0..9 {
        nine.extend(opts(if k == 8 { 17 } else { 60 }, 0x1E));
    }
    nine.extend(&dgram);
    assert!(send(&mut s, &mut w, g, 60, &nine).is_empty());
    assert!(s.stats.dropped(Drop::Ip6Chain) >= 1);
    let e = send(&mut s, &mut w, g, 60, &[vec![17, 0, 0x1E, 9, 0, 0, 0, 0], dgram.clone()].concat());
    assert_eq!((e[0].1, e[0].2, &e[0].3[..4]), (4, 0, &[0u8, 0, 0, 43][..]));
    // No error answers an error.
    let err = icmp6(src, g, 1, 4, &[vec![0; 4], vec![0x60; 48]].concat());
    let mut bad = err.clone();
    bad.truncate(8);
    assert!(send(&mut s, &mut w, g, 60, &[opts(58, 0x9E), err].concat()).is_empty());
    // A UDP datagram without a checksum is dropped (RFC 8200 8.1).
    let mut zero = dgram.clone();
    zero[6] = 0;
    zero[7] = 0;
    assert!(send(&mut s, &mut w, g, 17, &zero).is_empty());
    assert_eq!(s.stats.dropped(Drop::Udp6NoChecksum), 1);
}

#[test]
fn echoes_port_unreachable_and_the_rate_limit() {
    let (mut s, mut w, now, g) = advertised();
    let src = a("2001:db8:1::1");
    s.add_neighbour6(IF, src, OTHER_MAC);
    let req = icmp6(src, g, 128, 0, &[0, 7, 0, 1, b'h', b'i']);
    s.receive(now, &mut w, IF, &frame6(OUR_MAC, OTHER_MAC, &ip6(src, g, 58, 64, &req)));
    let r = icmps(&w.take());
    assert_eq!((r[0].0.src, r[0].0.dst, r[0].1, &r[0].3[..]), (g, src, 129, &[0u8, 7, 0, 1, b'h', b'i'][..]));
    assert_eq!(r[0].0.dst_mac, OTHER_MAC);
    // Echoes to all nodes are not answered.
    let req = icmp6(src, Ipv6::ALL_NODES, 128, 0, &[0, 7, 0, 2]);
    s.receive(now, &mut w, IF, &frame6(mcast_mac(Ipv6::ALL_NODES), OTHER_MAC, &ip6(src, Ipv6::ALL_NODES, 58, 64, &req)));
    assert!(w.take().is_empty());
    // A closed port: unreachable, code 4, quoting the datagram; twenty at
    // once draw ten.
    for k in 0..20 {
        s.receive(now, &mut w, IF, &frame6(OUR_MAC, OTHER_MAC, &ip6(src, g, 17, 64, &udp6(src, 5000 + k, g, 9, b"x"))));
    }
    let e = icmps(&w.take());
    assert_eq!(e.len(), 10);
    assert!(e.iter().all(|x| x.1 == 1 && x.2 == 4 && x.3.len() == 4 + 49));
}

#[test]
fn mld_answers_queries_with_its_groups() {
    let (mut s, mut w, mut now, g) = advertised();
    let ll = link_local(&s);
    let query = |alert: bool| {
        let m = icmp6(router(), Ipv6::ALL_NODES, 130, 0, &[vec![0x03, 0xE8, 0, 0], vec![0; 16], vec![0, 0, 0, 0]].concat());
        let p = if alert { ip6(router(), Ipv6::ALL_NODES, 0, 1, &[vec![58, 0, 5, 2, 0, 0, 1, 0], m].concat()) } else { ip6(router(), Ipv6::ALL_NODES, 58, 1, &m) };
        frame6(mcast_mac(Ipv6::ALL_NODES), ROUTER_MAC, &p)
    };
    s.receive(now, &mut w, IF, &query(false));
    assert!(run_for(&mut s, &mut w, &mut now, 2 * SEC).is_empty());
    s.receive(now, &mut w, IF, &query(true));
    let f = run_for(&mut s, &mut w, &mut now, 2 * SEC);
    let r: Vec<_> = icmps(&f).into_iter().filter(|x| x.1 == 143).collect();
    assert_eq!(r.len(), 1);
    assert_eq!((r[0].0.src, r[0].0.hop), (ll, 1));
    let n = usize::from(u16::from_be_bytes([r[0].3[2], r[0].3[3]]));
    let groups: Vec<(u8, Ipv6)> = (0..n).map(|k| (r[0].3[4 + 20 * k], Ipv6(r[0].3[8 + 20 * k..24 + 20 * k].try_into().unwrap()))).collect();
    assert!(groups.contains(&(2, solicited(ll))) && groups.contains(&(2, solicited(g))));
    assert!(groups.iter().all(|x| x.1 != Ipv6::ALL_NODES));
}

#[test]
fn lifetimes_run_out() {
    let (mut s, mut w, mut now, g) = advertised();
    // The two-hour rule: a short valid lifetime does not cut an address's
    // below two hours (it has an hour left: kept).
    s.receive(now, &mut w, IF, &ra(1800, 0, 0, &opt_prefix(prefix(), 64, 0xC0, 60, 30)));
    let x = *s.interface(IF).unwrap().v6.addrs.iter().find(|x| x.ip == g).unwrap();
    assert!(x.valid_until > now + 3000 * SEC);
    assert_eq!(x.preferred_until, now + 30 * SEC);
    // Preferred runs out: deprecated; a second prefix is preferred as a
    // source then.
    s.receive(now, &mut w, IF, &ra(1800, 0, 0, &opt_prefix(a("2001:db8:2::"), 64, 0xC0, 7200, 7200)));
    run_for(&mut s, &mut w, &mut now, 40 * SEC);
    let fresh = s.interface(IF).unwrap().v6.addrs.iter().find(|x| x.ip.same_prefix(a("2001:db8:2::"), 64)).unwrap().ip;
    assert_eq!(s.source_address(IpAddr::V6(a("2001:db8:1::99"))), Some(IpAddr::V6(fresh)), "the deprecated address is avoided even with the longer match");
    // A lifetime of zero takes the router away.
    s.receive(now, &mut w, IF, &ra(0, 0, 0, &[]));
    assert!(s.interface(IF).unwrap().v6.routers.is_empty());
    assert_eq!(s.source_address(IpAddr::V6(a("2001:db8:9::1"))), None);
    // Valid runs out: gone.
    run_for(&mut s, &mut w, &mut now, 3700 * SEC);
    assert!(events(&mut s).contains(&Event::Address6Gone { iface: IF, addr: g }));
    assert!(global(&s).is_none());
    // DNS servers expire too.
    s.receive(now, &mut w, IF, &ra(1800, 0, 0, &opt_rdnss(5, &[a("2001:db8::53")])));
    events(&mut s);
    run_for(&mut s, &mut w, &mut now, 6 * SEC);
    assert!(events(&mut s).contains(&Event::Dns6 { iface: IF, servers: vec![] }));
}

#[test]
fn an_advertisement_sets_the_neighbour_timers() {
    let (mut s, mut w, now, _) = advertised();
    s.receive(now, &mut w, IF, &ra(1800, 2000, 250, &[]));
    let v = &s.interface(IF).unwrap().v6;
    assert_eq!((v.base_reachable_us, v.retrans_us), (2_000_000, 250_000));
    assert!((1_000_000..3_000_000).contains(&v.reachable_us));
    // A hop limit of 255 only: one from a router further away (here
    // withdrawing itself) is dropped.
    let m = icmp6(router(), Ipv6::ALL_NODES, 134, 0, &[64, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    s.receive(now, &mut w, IF, &frame6(mcast_mac(Ipv6::ALL_NODES), ROUTER_MAC, &ip6(router(), Ipv6::ALL_NODES, 58, 64, &m)));
    assert_eq!(s.stats.dropped(Drop::NdInvalid), 1);
    assert!(!s.interface(IF).unwrap().v6.routers.is_empty());
    // An option of length zero refuses the whole advertisement.
    let before = s.stats.dropped(Drop::NdInvalid);
    s.receive(now, &mut w, IF, &ra(0, 0, 0, &[1, 0, 0, 0, 0, 0, 0, 0]));
    assert_eq!(s.stats.dropped(Drop::NdInvalid), before + 1);
    assert!(!s.interface(IF).unwrap().v6.routers.is_empty());
}

#[test]
fn destinations_are_sorted_as_rfc_6724_says() {
    let (s, _, _, g) = advertised();
    let ll = link_local(&s);
    let _ = (g, ll);
    // Reachable global IPv6 before the unreachable IPv4 (no IPv4 address
    // here); ::1 first of all.
    let mut l = vec![IpAddr::V4(Ipv4::new(198, 51, 100, 1)), IpAddr::V6(a("2001:db8:9::1")), IpAddr::V6(Ipv6::LOCALHOST)];
    s.sort_destinations(&mut l);
    assert_eq!(l, [IpAddr::V6(Ipv6::LOCALHOST), IpAddr::V6(a("2001:db8:9::1")), IpAddr::V4(Ipv4::new(198, 51, 100, 1))]);
    // With both families reachable, IPv6 (precedence 40) before IPv4
    // (35); loopback IPv4 after ::1.
    let (mut s4, mut w4) = stack(false);
    s4.enable_ipv6(0, &mut w4, IF, SECRET);
    let mut l = vec![IpAddr::V4(Ipv4::LOCALHOST), IpAddr::V6(Ipv6::LOCALHOST)];
    s4.sort_destinations(&mut l);
    assert_eq!(l, [IpAddr::V6(Ipv6::LOCALHOST), IpAddr::V4(Ipv4::LOCALHOST)]);
}

// ---------------------------------------------------- dual-stack sockets ----

fn settle(s: &mut Stack, w: &mut Wire, now: &mut u64) {
    for _ in 0..64 {
        *now += 10;
        s.poll(*now, w);
        if s.next_deadline() != Some(0) {
            return;
        }
    }
}

#[test]
fn dual_stack_udp_sockets() {
    let mut s = Stack::new([1; 32], Timing::default());
    let mut w = Wire::default();
    let mut now = 0;
    let only = s.udp_open_in(Family::V6 { only: true }).unwrap();
    let port = s.udp_bind(only, SockAddr::v6(Ipv6::UNSPECIFIED, 0)).unwrap().port;
    // An IPv4 socket on the same port beside a v6-only one: allowed.
    let v4 = s.udp_open().unwrap();
    s.udp_bind(v4, SockAddr::v4(Ipv4::UNSPECIFIED, port)).unwrap();
    // A dual-stack socket overlaps both: refused.
    let dual = s.udp_open_in(Family::V6 { only: true }).unwrap();
    s.set_v6only(dual, false).unwrap();
    assert_eq!(s.udp_bind(dual, SockAddr::v6(Ipv6::UNSPECIFIED, port)), Err(Error::AddrInUse));
    let dport = s.udp_bind(dual, SockAddr::v6(Ipv6::UNSPECIFIED, 0)).unwrap().port;
    assert_eq!(s.set_v6only(dual, true), Err(Error::Invalid), "after the bind");
    // IPv4 to the dual-stack socket's port reaches it, from an IPv4
    // address; to the v6-only socket's port it reaches the IPv4 socket.
    let c = s.udp_open().unwrap();
    s.udp_send_to(now, &mut w, c, SockAddr::v4(Ipv4::LOCALHOST, dport), b"four").unwrap();
    s.udp_send_to(now, &mut w, c, SockAddr::v4(Ipv4::LOCALHOST, port), b"four too").unwrap();
    settle(&mut s, &mut w, &mut now);
    let d = s.udp_recv(dual).unwrap();
    assert_eq!((d.from, d.data.as_slice()), (IpAddr::V4(Ipv4::LOCALHOST), &b"four"[..]));
    assert_eq!(s.udp_recv(v4).unwrap().data, b"four too");
    assert_eq!(s.udp_recv(only), Err(Error::WouldBlock));
    // IPv6 over ::1 to both IPv6 sockets.
    let c6 = s.udp_open_in(Family::V6 { only: true }).unwrap();
    s.udp_send_to(now, &mut w, c6, SockAddr::v6(Ipv6::LOCALHOST, port), b"six").unwrap();
    s.udp_send_to(now, &mut w, c6, SockAddr::v6(Ipv6::LOCALHOST, dport), b"six too").unwrap();
    settle(&mut s, &mut w, &mut now);
    let d = s.udp_recv(only).unwrap();
    assert_eq!((d.from, d.to, d.data.as_slice()), (IpAddr::V6(Ipv6::LOCALHOST), IpAddr::V6(Ipv6::LOCALHOST), &b"six"[..]));
    assert_eq!(s.udp_recv(dual).unwrap().data, b"six too");
    // The dual-stack socket answers both families; a v6-only one may not
    // send to IPv4.
    let cport = s.udp_local(c).unwrap().unwrap().port;
    s.udp_send_to(now, &mut w, dual, SockAddr::v4(Ipv4::LOCALHOST, cport), b"back").unwrap();
    assert_eq!(s.udp_send_to(now, &mut w, only, SockAddr::v4(Ipv4::LOCALHOST, 9), b"no"), Err(Error::AddrNotAvailable));
    settle(&mut s, &mut w, &mut now);
    assert_eq!(s.udp_recv(c).unwrap().data, b"back");
    // A closed port over ::1: port unreachable comes back as a reset.
    s.udp_send_to(now, &mut w, c6, SockAddr::v6(Ipv6::LOCALHOST, 1), b"x").unwrap();
    settle(&mut s, &mut w, &mut now);
    assert_eq!(s.udp_recv(c6), Err(Error::ConnectionReset { from: IpAddr::V6(Ipv6::LOCALHOST) }));
    // An IPv4 socket may not bind or send to IPv6; binding to an address
    // that is not ours fails.
    let x = s.udp_open().unwrap();
    assert_eq!(s.udp_bind(x, SockAddr::v6(Ipv6::LOCALHOST, 0)), Err(Error::AddrNotAvailable));
    let y = s.udp_open_in(Family::V6 { only: true }).unwrap();
    assert_eq!(s.udp_bind(y, SockAddr::v6(a("2001:db8::1"), 0)), Err(Error::AddrNotAvailable));
}

#[test]
fn tcp_over_ipv6_loopback_and_a_dual_stack_listener() {
    let mut s = Stack::new([1; 32], Timing::default());
    let mut w = Wire::default();
    let mut now = 0;
    let l = s.tcp_open_in(Family::V6 { only: false }).unwrap();
    let port = s.tcp_bind(l, SockAddr::v6(Ipv6::UNSPECIFIED, 0)).unwrap().port;
    s.tcp_listen(l, 4).unwrap();
    // An IPv4 listener on the same port overlaps the dual-stack one.
    let l4 = s.tcp_open().unwrap();
    assert_eq!(s.tcp_bind(l4, SockAddr::v4(Ipv4::UNSPECIFIED, port)), Err(Error::AddrInUse));
    // Over ::1.
    let c6 = s.tcp_open_in(Family::V6 { only: true }).unwrap();
    s.tcp_connect(now, &mut w, c6, SockAddr::v6(Ipv6::LOCALHOST, port)).unwrap();
    settle(&mut s, &mut w, &mut now);
    let (a6, from) = s.tcp_accept(l).unwrap();
    assert_eq!(from.addr, IpAddr::V6(Ipv6::LOCALHOST));
    assert_eq!(s.tcp_state(c6), Ok(State::Established));
    assert_eq!(s.tcp_info(c6).unwrap().mss, 65_535 - 60);
    s.tcp_send(now, &mut w, c6, b"over ::1").unwrap();
    settle(&mut s, &mut w, &mut now);
    let mut b = [0u8; 64];
    assert_eq!(s.tcp_recv(now, &mut w, a6, &mut b), Ok(8));
    // Over 127.0.0.1 to the same listener: an IPv4 connection.
    let c4 = s.tcp_open().unwrap();
    s.tcp_connect(now, &mut w, c4, SockAddr::v4(Ipv4::LOCALHOST, port)).unwrap();
    settle(&mut s, &mut w, &mut now);
    let (a4, from) = s.tcp_accept(l).unwrap();
    assert_eq!(from.addr, IpAddr::V4(Ipv4::LOCALHOST));
    assert_eq!(s.tcp_info(a4).unwrap().local.unwrap().addr, IpAddr::V4(Ipv4::LOCALHOST));
    // A v6-only listener does not take IPv4.
    let lo = s.tcp_open_in(Family::V6 { only: true }).unwrap();
    let p2 = s.tcp_bind(lo, SockAddr::v6(Ipv6::UNSPECIFIED, 0)).unwrap().port;
    s.tcp_listen(lo, 4).unwrap();
    let c = s.tcp_open().unwrap();
    s.tcp_connect(now, &mut w, c, SockAddr::v4(Ipv4::LOCALHOST, p2)).unwrap();
    settle(&mut s, &mut w, &mut now);
    // Refused three times, half a second apart, as on Windows.
    assert_eq!(s.tcp_state(c), Ok(State::SynSent));
    for _ in 0..2 {
        now += 500_000;
        s.poll(now, &mut w);
        settle(&mut s, &mut w, &mut now);
    }
    assert_eq!(s.tcp_info(c).unwrap().error, Some(Error::Refused));
    // A v6-only socket may not connect to IPv4.
    let c = s.tcp_open_in(Family::V6 { only: true }).unwrap();
    assert_eq!(s.tcp_connect(now, &mut w, c, SockAddr::v4(Ipv4::LOCALHOST, port)), Err(Error::AddrNotAvailable));
}

#[test]
fn a_default_router_is_chosen_where_the_source_lives() {
    // Two interfaces, each with a router and a prefix of its own (as the
    // network step has the peer and slirp): an off-link destination goes
    // out of the interface whose address is nearer to it.
    let mut s = Stack::new([7; 32], timing6(0));
    let mut w = Wire::default();
    let other = IF + 1;
    s.add_ethernet(other, [0x52, 0x54, 0, 0x12, 0x34, 0x57], true);
    s.add_ethernet(IF, OUR_MAC, true);
    s.enable_ipv6(0, &mut w, other, SECRET);
    s.enable_ipv6(0, &mut w, IF, SECRET);
    let mut now = 0;
    run(&mut s, &mut w, &mut now, 2 * SEC);
    let ra_on = |s: &mut Stack, w: &mut Wire, now: u64, iface: u32, p: Ipv6| s.receive(now, w, iface, &ra(1800, 0, 0, &[opt_ll(1, ROUTER_MAC), opt_prefix(p, 64, 0xC0, 3600, 1800)].concat()));
    ra_on(&mut s, &mut w, now, other, a("fec0::"));
    ra_on(&mut s, &mut w, now, IF, prefix());
    run(&mut s, &mut w, &mut now, 3 * SEC);
    let e = s.echo_open().unwrap();
    s.echo_send(now, &mut w, e, IpAddr::V6(a("2001:db8:9::5")), 1, b"x", false).unwrap();
    let (iface, f) = w.frames.pop().unwrap();
    assert_eq!(iface, IF);
    assert!(seen6(&f).unwrap().src.same_prefix(prefix(), 64));
    s.echo_send(now, &mut w, e, IpAddr::V6(a("fec0:1::5")), 2, b"x", false).unwrap();
    assert_eq!(w.frames.pop().unwrap().0, other);
}

#[test]
fn echo_requests_carry_the_hop_limit_asked_for() {
    use crate::stack::EchoOptions;
    let (mut s, mut w, now, g) = advertised();
    let peer = a("2001:db8:1::1");
    s.add_neighbour6(IF, peer, PEER_MAC);
    let e = s.echo_open().unwrap();
    s.echo_send_with(now, &mut w, e, IpAddr::V6(peer), 1, b"hop", EchoOptions { ttl: Some(3), ..EchoOptions::default() }).unwrap();
    let x = icmps(&w.take()).into_iter().find(|x| x.1 == 128).expect("an echo request");
    assert_eq!((x.0.hop, x.0.src, x.0.dst), (3, g, peer));
    s.echo_send_with(now, &mut w, e, IpAddr::V6(peer), 2, b"hop", EchoOptions::default()).unwrap();
    let x = icmps(&w.take()).into_iter().find(|x| x.1 == 128).expect("an echo request");
    assert_eq!(x.0.hop, s.interface(IF).unwrap().v6.hop_limit);
    // A source that is not ours is refused.
    let r = s.echo_send_with(now, &mut w, e, IpAddr::V6(peer), 3, b"", EchoOptions { src: Some(IpAddr::V6(a("2001:db8:1::77"))), ..EchoOptions::default() });
    assert_eq!(r, Err(Error::AddrNotAvailable));
}

// ------------------------------------------------------ review fixes ----

fn redirect(ll: Ipv6, target: Ipv6, dest: Ipv6, tlla: Option<Mac>) -> Vec<u8> {
    let mut b = vec![0, 0, 0, 0];
    b.extend_from_slice(&target.0);
    b.extend_from_slice(&dest.0);
    if let Some(m) = tlla {
        b.extend(opt_ll(2, m));
    }
    let m = icmp6(router(), ll, 137, 0, &b);
    frame6(OUR_MAC, ROUTER_MAC, &ip6(router(), ll, 58, 255, &m))
}

/// A router that fails unreachability detection stays on the default
/// router list, ranked below the others (RFC 4861 6.3.6): with no other,
/// off-link destinations still have a route.
#[test]
fn a_router_failing_nud_stays_on_the_list() {
    let (mut s, mut w, mut now, _g) = advertised();
    let e = s.echo_open().unwrap();
    let dest = a("2001:db8:9::5");
    // The entry learnt from the RA goes stale; a send probes it, unanswered.
    s.echo_send(now, &mut w, e, IpAddr::V6(dest), 1, b"x", false).unwrap();
    run_for(&mut s, &mut w, &mut now, 10 * SEC);
    assert_eq!(s.interface(IF).unwrap().v6.routers.len(), 1);
    assert!(s.source_address(IpAddr::V6(dest)).is_some());
    // A second router, reachable: preferred to the failed one.
    let r2 = a("fe80::2");
    let mut b = vec![64, 0];
    b.extend_from_slice(&1800u16.to_be_bytes());
    b.extend_from_slice(&[0; 8]);
    b.extend(opt_ll(1, OTHER_MAC));
    let m = icmp6(r2, Ipv6::ALL_NODES, 134, 0, &b);
    s.receive(now, &mut w, IF, &frame6(mcast_mac(Ipv6::ALL_NODES), OTHER_MAC, &ip6(r2, Ipv6::ALL_NODES, 58, 255, &m)));
    w.take();
    s.echo_send(now, &mut w, e, IpAddr::V6(dest), 2, b"x", false).unwrap();
    let f = w.take();
    assert_eq!(seen6(&f[0]).unwrap().dst_mac, OTHER_MAC);
}

/// A redirect whose target fails unreachability detection is forgotten:
/// the destination goes back to the router.
#[test]
fn a_redirect_to_a_dead_target_is_forgotten() {
    let (mut s, mut w, mut now, _g) = advertised();
    let e = s.echo_open().unwrap();
    let dest = a("2001:db8:9::5");
    let better = a("fe80::5:5");
    let ll = link_local(&s);
    s.receive(now, &mut w, IF, &redirect(ll, better, dest, Some(OTHER_MAC)));
    assert_eq!(s.stats.redirects_in, 1);
    s.echo_send(now, &mut w, e, IpAddr::V6(dest), 1, b"x", false).unwrap();
    w.take();
    run_for(&mut s, &mut w, &mut now, 10 * SEC);
    assert!(s.interface(IF).unwrap().v6.nd.get(better).is_none());
    assert!(s.interface(IF).unwrap().v6.redirects.is_empty());
    s.receive(now, &mut w, IF, &ra(1800, 0, 0, &opt_ll(1, ROUTER_MAC)));
    w.take();
    s.echo_send(now, &mut w, e, IpAddr::V6(dest), 2, b"x", false).unwrap();
    let f = w.take();
    assert_eq!(seen6(&f[0]).unwrap().dst_mac, ROUTER_MAC);
}

/// Neighbour discovery in fragments is refused (RFC 6980).
#[test]
fn a_fragmented_router_advertisement_is_refused() {
    let (mut s, mut w) = stack6(0);
    let mut now = 0;
    run(&mut s, &mut w, &mut now, 2 * SEC);
    let mut b = vec![64, 0];
    b.extend_from_slice(&1800u16.to_be_bytes());
    b.extend_from_slice(&[0; 8]);
    b.extend(opt_prefix(a("2001:db8:7::"), 64, 0xC0, 3600, 1800));
    let m = icmp6(router(), Ipv6::ALL_NODES, 134, 0, &b);
    let cut = 24;
    let f1 = [vec![58, 0, 0, 1], 77u32.to_be_bytes().to_vec(), m[..cut].to_vec()].concat();
    let f2 = [vec![58, 0, 0, cut as u8], 77u32.to_be_bytes().to_vec(), m[cut..].to_vec()].concat();
    for f in [f1, f2] {
        s.receive(now, &mut w, IF, &frame6(mcast_mac(Ipv6::ALL_NODES), ROUTER_MAC, &ip6(router(), Ipv6::ALL_NODES, 44, 255, &f)));
    }
    assert_eq!(s.stats.reassembled6, 1);
    assert!(s.interface(IF).unwrap().v6.routers.is_empty());
    assert!(s.interface(IF).unwrap().v6.prefixes.is_empty());
}

/// The upper layer is found behind as many extension headers as the
/// walk allows (eight).
#[test]
fn the_upper_layer_is_found_after_eight_headers() {
    let mut p = Vec::new();
    for k in 0..8 {
        p.extend_from_slice(&[if k == 7 { 58 } else { 60 }, 0, 1, 4, 0, 0, 0, 0]);
    }
    p.extend_from_slice(&[1, 4, 0, 0, 0, 0, 0, 0]);
    assert!(crate::ip6::walk(60, &p, false).is_ok());
    assert_eq!(crate::ip6::upper(60, &p), Some((58, 64)));
}

/// A query for one group is answered after a random delay, with the
/// group's current state (MODE_IS_EXCLUDE, RFC 3810 6.3).
#[test]
fn a_group_query_is_answered_later_with_the_current_state() {
    let (mut s, mut w, mut now, g) = advertised();
    run_for(&mut s, &mut w, &mut now, 10 * SEC);
    let grp = solicited(g);
    let m = icmp6(router(), grp, 130, 0, &[vec![0x27, 0x10, 0, 0], grp.0.to_vec(), vec![0, 0, 0, 0]].concat());
    let p = ip6(router(), grp, 0, 1, &[vec![58, 0, 5, 2, 0, 0, 1, 0], m].concat());
    s.receive(now, &mut w, IF, &frame6(mcast_mac(grp), ROUTER_MAC, &p));
    s.poll(now, &mut w);
    assert!(icmps(&w.take()).iter().all(|x| x.1 != 143), "answered at once");
    let f = run_for(&mut s, &mut w, &mut now, 11 * SEC);
    let r: Vec<_> = icmps(&f).into_iter().filter(|x| x.1 == 143).collect();
    assert_eq!(r.len(), 1);
    // One record: MODE_IS_EXCLUDE for the group.
    assert_eq!((r[0].3[2..4].to_vec(), r[0].3[4]), (vec![0, 1], 2));
    assert_eq!(&r[0].3[8..24], &grp.0);
}

/// A packet too big that quotes nothing a socket of ours sent does not
/// lower the path MTU.
#[test]
fn a_packet_too_big_about_no_socket_is_ignored() {
    let (mut s, mut w, now, g) = advertised();
    let dest = a("2001:db8:9::5");
    let quote = ip6(g, dest, 17, 64, &udp6(g, 1111, dest, 2222, &[0; 1300]));
    let mut body = 1280u32.to_be_bytes().to_vec();
    body.extend_from_slice(&quote[..1232]);
    let m = icmp6(router(), g, 2, 0, &body);
    s.receive(now, &mut w, IF, &frame6(OUR_MAC, ROUTER_MAC, &ip6(router(), g, 58, 64, &m)));
    let e = s.echo_open().unwrap();
    s.echo_send(now, &mut w, e, IpAddr::V6(dest), 1, &[0; 1400], false).unwrap();
    assert_eq!(w.take().len(), 1, "the path MTU was lowered");
    // The same about a socket that sent it: learnt.
    let u = s.udp_open_in(crate::stack::Family::V6 { only: true }).unwrap();
    s.udp_bind(u, crate::addr::SockAddr::v6(g, 1111)).unwrap();
    s.receive(now, &mut w, IF, &frame6(OUR_MAC, ROUTER_MAC, &ip6(router(), g, 58, 64, &m)));
    s.echo_send(now, &mut w, e, IpAddr::V6(dest), 2, &[0; 1400], false).unwrap();
    assert_eq!(w.take().len(), 2);
}

/// An advertisement cannot take away the on-link prefix of an address
/// set by hand.
#[test]
fn an_advertisement_leaves_a_manual_addresss_prefix() {
    let (mut s, mut w, mut now, _g) = advertised();
    let p7 = a("2001:db8:7::");
    s.add_address6(now, IF, a("2001:db8:7::7"), 64).unwrap();
    run_for(&mut s, &mut w, &mut now, 2 * SEC);
    let held = |s: &Stack| s.interface(IF).unwrap().v6.prefixes.iter().any(|p| p.prefix == p7 && p.len == 64 && p.until == u64::MAX);
    assert!(held(&s));
    s.receive(now, &mut w, IF, &ra(1800, 0, 0, &opt_prefix(p7, 64, 0x80, 0, 0)));
    assert!(held(&s), "valid 0 removed it");
    s.receive(now, &mut w, IF, &ra(1800, 0, 0, &opt_prefix(p7, 64, 0x80, 10, 0)));
    assert!(held(&s), "a short lifetime replaced it");
}

/// A preferred lifetime above the valid one voids the option's address
/// part only (RFC 4862 5.5.3 c); its on-link part still counts (RFC 4861
/// 6.3.4).
#[test]
fn preferred_above_valid_still_teaches_the_prefix_on_link() {
    let (mut s, mut w) = stack6(0);
    let mut now = 0;
    run(&mut s, &mut w, &mut now, 2 * SEC);
    s.receive(now, &mut w, IF, &ra(1800, 0, 0, &opt_prefix(prefix(), 64, 0xC0, 600, 1800)));
    let v6 = &s.interface(IF).unwrap().v6;
    assert!(v6.prefixes.iter().any(|p| p.prefix == prefix() && p.len == 64));
    assert!(global(&s).is_none());
}

/// A full list of DNS servers: a new one replaces the one that would
/// expire first.
#[test]
fn a_new_dns_server_replaces_the_soonest_to_expire() {
    let (mut s, mut w, now, _g) = advertised();
    let old: Vec<Ipv6> = (1..=8).map(|k| a(&format!("2001:db8::{k}"))).collect();
    for (k, d) in old.iter().enumerate() {
        s.receive(now, &mut w, IF, &ra(1800, 0, 0, &opt_rdnss(600 + k as u32, &[*d])));
    }
    assert_eq!(s.interface(IF).unwrap().v6.rdnss.len(), 8);
    let new = a("2001:db8::99");
    s.receive(now, &mut w, IF, &ra(1800, 0, 0, &opt_rdnss(3600, &[new])));
    let v6 = &s.interface(IF).unwrap().v6;
    let servers = v6.dns_servers();
    assert_eq!(servers.len(), 8);
    assert!(servers.contains(&new));
    assert!(!servers.contains(&old[0]), "the soonest to expire stays");
}

/// An ICMPv6 error behind eight extension headers (one with an option
/// that would draw a parameter problem) is not answered with an error.
#[test]
fn no_error_answers_an_error_behind_eight_headers() {
    let (mut s, mut w, now, g) = advertised();
    let src = a("2001:db8:1::1");
    s.add_neighbour6(IF, src, OTHER_MAC);
    let mut p = Vec::new();
    for k in 0..8 {
        // The last header's option is unknown, its high bits 10.
        let opt = if k == 7 { 0x9E } else { 0x1E };
        p.extend_from_slice(&[if k == 7 { 58 } else { 60 }, 0, opt, 2, 0, 0, 1, 0]);
    }
    p.extend(icmp6(src, g, 1, 4, &[vec![0; 4], vec![0x60; 48]].concat()));
    s.receive(now, &mut w, IF, &frame6(OUR_MAC, OTHER_MAC, &ip6(src, g, 60, 64, &p)));
    assert!(icmps(&w.take()).is_empty());
}
