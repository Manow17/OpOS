//! The DHCP client's states on simulated time, against a server written
//! here (its own encoder of RFC 2131 messages).

use super::*;
use crate::dhcp::State;
use crate::stack::{Drop, Event};
use std::collections::BTreeMap;

const MASK: [u8; 4] = [255, 255, 255, 0];
const DNS: Ipv4 = Ipv4::new(192, 0, 2, 53);

/// A client message as the test sees it.
#[derive(Debug, Clone)]
struct Msg {
    src: Ipv4,
    dst: Ipv4,
    dst_mac: Mac,
    xid: u32,
    secs: u16,
    broadcast: bool,
    ciaddr: Ipv4,
    opts: BTreeMap<u8, Vec<u8>>,
}

impl Msg {
    fn kind(&self) -> u8 {
        self.opts[&53][0]
    }
}

/// The client's DHCP message in a frame, if it is one.
fn client_msg(f: &[u8]) -> Option<Msg> {
    let s = seen(f);
    if s.ty != 0x0800 || s.proto != 17 {
        return None;
    }
    let u = &s.payload;
    assert_eq!((u16::from_be_bytes([u[0], u[1]]), u16::from_be_bytes([u[2], u[3]])), (68, 67));
    let m = &u[8..];
    assert!(m.len() >= 300, "BOOTP's minimum");
    assert_eq!(&m[..4], &[1, 1, 6, 0]);
    assert_eq!(&m[28..34], &OUR_MAC);
    assert_eq!(&m[236..240], &[99, 130, 83, 99]);
    let mut opts = BTreeMap::new();
    let mut at = 240;
    while m[at] != 255 {
        if m[at] == 0 {
            at += 1;
            continue;
        }
        let len = usize::from(m[at + 1]);
        opts.insert(m[at], m[at + 2..at + 2 + len].to_vec());
        at += 2 + len;
    }
    Some(Msg {
        src: s.src,
        dst: s.dst,
        dst_mac: s.dst_mac,
        xid: u32::from_be_bytes(m[4..8].try_into().unwrap()),
        secs: u16::from_be_bytes([m[8], m[9]]),
        broadcast: m[10] & 0x80 != 0,
        ciaddr: Ipv4(m[12..16].try_into().unwrap()),
        opts,
    })
}

struct Server {
    lease: u32,
    t1: Option<u32>,
    t2: Option<u32>,
    addr: Ipv4,
    chaddr: Mac,
    mask: [u8; 4],
}

impl Server {
    fn new(lease: u32) -> Server {
        Server { lease, t1: None, t2: None, addr: ME, chaddr: OUR_MAC, mask: MASK }
    }

    /// A reply to `m`: a whole frame, broadcast.
    fn reply(&self, m: &Msg, kind: u8) -> Vec<u8> {
        let mut b = vec![0u8; 240];
        b[0] = 2;
        b[1] = 1;
        b[2] = 6;
        b[4..8].copy_from_slice(&m.xid.to_be_bytes());
        b[10] = 0x80;
        if kind != 6 {
            b[16..20].copy_from_slice(&self.addr.0);
        }
        b[28..34].copy_from_slice(&self.chaddr);
        b[236..240].copy_from_slice(&[99, 130, 83, 99]);
        let mut opt = |c: u8, v: &[u8]| {
            b.push(c);
            b.push(v.len() as u8);
            b.extend_from_slice(v);
        };
        opt(53, &[kind]);
        opt(54, &PEER.0);
        if kind != 6 {
            opt(51, &self.lease.to_be_bytes());
            opt(1, &self.mask);
            opt(3, &PEER.0);
            opt(6, &DNS.0);
            if let Some(t) = self.t1 {
                opt(58, &t.to_be_bytes());
            }
            if let Some(t) = self.t2 {
                opt(59, &t.to_be_bytes());
            }
        }
        b.push(255);
        let u = udp(PEER, 67, Ipv4::BROADCAST, 68, &b);
        eth(BCAST, PEER_MAC, 0x0800, &ip(PEER, Ipv4::BROADCAST, 17, 1, 0, 64, &u))
    }
}

/// Runs the stack from `t` to `end`, handing every DHCP message to `f`
/// (which may answer with frames); returns the time reached and the
/// messages seen with their times.
fn run(s: &mut Stack, w: &mut Wire, mut t: u64, end: u64, f: &mut dyn FnMut(u64, &Msg) -> Vec<Vec<u8>>) -> (u64, Vec<(u64, Msg)>) {
    let mut log = Vec::new();
    loop {
        for fr in w.take() {
            // The server answers ARP for its address.
            if fr[12..14] == [8, 6] {
                let (op, sha, spa, _, tpa) = seen_arp(&fr);
                if op == 1 && tpa == PEER {
                    s.receive(t, w, IF, &eth(sha, PEER_MAC, 0x0806, &arp(2, PEER_MAC, PEER, sha, spa)));
                }
                continue;
            }
            if let Some(m) = client_msg(&fr) {
                log.push((t, m.clone()));
                for answer in f(t, &m) {
                    s.receive(t, w, IF, &answer);
                }
            }
        }
        if !w.frames.is_empty() {
            continue;
        }
        match s.next_deadline() {
            Some(d) if d <= end => {
                t = t.max(d);
                s.poll(t, w);
            }
            _ => return (end, log),
        }
    }
}

fn client() -> (Stack, Wire) {
    let mut s = Stack::new([3; 32], Timing::default());
    let w = Wire::default();
    s.add_ethernet(IF, OUR_MAC, true);
    (s, w)
}

fn state(s: &Stack) -> State {
    s.interface(IF).unwrap().dhcp.as_ref().unwrap().state
}

fn leased(s: &mut Stack, w: &mut Wire, server: &Server) -> u64 {
    s.enable_dhcp(0, w, IF, b"OPOS-TEST", None);
    let (_, log) = run(s, w, 0, 5 * SEC, &mut |_, m| match m.kind() {
        1 => vec![server.reply(m, 2)],
        3 => vec![server.reply(m, 5)],
        _ => vec![],
    });
    assert_eq!(state(s), State::Bound, "{log:?}");
    let mut bound = None;
    while let Some(e) = s.take_event() {
        if let Event::Leased { lease, .. } = e {
            bound = Some(lease.obtained);
        }
    }
    bound.unwrap()
}

#[test]
fn discover_offer_request_ack_then_probes() {
    let (mut s, mut w) = client();
    let server = Server::new(3600);
    s.enable_dhcp(0, &mut w, IF, b"OPOS-TEST", None);
    let mut arp_log = Vec::new();
    let mut t = 0;
    let mut msgs = Vec::new();
    while t <= 6 * SEC {
        for fr in w.take() {
            if u16::from_be_bytes([fr[12], fr[13]]) == 0x0806 {
                arp_log.push((t, seen_arp(&fr)));
                continue;
            }
            let m = client_msg(&fr).unwrap();
            msgs.push(m.clone());
            let answer = match m.kind() {
                1 => server.reply(&m, 2),
                3 => server.reply(&m, 5),
                k => panic!("message type {k}"),
            };
            s.receive(t, &mut w, IF, &answer);
        }
        t += 10_000;
        s.poll(t, &mut w);
    }
    // DISCOVER: broadcast from 0.0.0.0 with the broadcast flag, our client
    // id and host name, asking for mask, router, DNS and domain.
    let d = &msgs[0];
    assert_eq!((d.kind(), d.src, d.dst, d.dst_mac, d.broadcast, d.ciaddr), (1, Ipv4::UNSPECIFIED, Ipv4::BROADCAST, BCAST, true, Ipv4::UNSPECIFIED));
    assert_eq!(d.opts[&61], [1, 0x52, 0x54, 0x00, 0x12, 0x34, 0x56]);
    assert_eq!(d.opts[&12], b"OPOS-TEST");
    assert_eq!(d.opts[&55], [1, 3, 6, 15]);
    // REQUEST: the same transaction, the offered address and the server.
    let r = &msgs[1];
    assert_eq!((r.kind(), r.xid, r.src, r.dst), (3, d.xid, Ipv4::UNSPECIFIED, Ipv4::BROADCAST));
    assert_eq!((r.opts[&50].as_slice(), r.opts[&54].as_slice()), (&ME.0[..], &PEER.0[..]));
    assert_eq!(msgs.len(), 2);
    // Then three probes for the address, a second apart, and two
    // announcements once it is ours.
    let probes: Vec<_> = arp_log.iter().filter(|(_, a)| a.2 == Ipv4::UNSPECIFIED).map(|(t, a)| (*t, a.4)).collect();
    assert_eq!(probes.len(), 3);
    assert!(probes.iter().all(|p| p.1 == ME));
    assert_eq!(probes[1].0 - probes[0].0, SEC);
    let ann: Vec<_> = arp_log.iter().filter(|(_, a)| a.2 == ME).collect();
    assert_eq!(ann.len(), 2);
    assert_eq!(state(&s), State::Bound);
    let i = s.interface(IF).unwrap();
    assert_eq!((i.addrs[0].ip, i.addrs[0].prefix, i.addrs[0].usable()), (ME, 24, true));
    let l = i.lease.as_ref().unwrap();
    assert_eq!((l.server, l.dns.as_slice(), l.gateway(), l.t1_s, l.t2_s), (PEER, &[DNS][..], Some(PEER), 1800, 3150));
    assert!(s.routes().iter().any(|r| r.prefix == 0 && r.gateway == Some(PEER) && r.iface == IF));
    assert!(matches!(s.take_event(), Some(Event::Leased { renewed: false, .. })));
}

#[test]
fn discovers_back_off() {
    let (mut s, mut w) = client();
    s.enable_dhcp(0, &mut w, IF, b"", None);
    let (_, log) = run(&mut s, &mut w, 0, 200 * SEC, &mut |_, _| vec![]);
    let times: Vec<u64> = log.iter().map(|(t, _)| *t).collect();
    let gaps: Vec<u64> = times.windows(2).map(|w| w[1] - w[0]).collect();
    for (k, (g, base)) in gaps.iter().zip([4u64, 8, 16, 32, 64, 64]).enumerate() {
        assert!(g.abs_diff(base * SEC) <= SEC, "retransmission {k}: {g} us, expected {base} s ± 1 s");
    }
    assert!(log.iter().all(|(_, m)| m.kind() == 1 && m.xid == log[0].1.xid));
    // secs counts from the first.
    assert_eq!(log[2].1.secs as u64, times[2] / SEC);
}

#[test]
fn renewing_at_t1() {
    let (mut s, mut w) = client();
    let server = Server { t1: Some(10), t2: Some(15), ..Server::new(20) };
    let got = leased(&mut s, &mut w, &server);
    let (_, log) = run(&mut s, &mut w, 5 * SEC, got + 11 * SEC, &mut |_, m| vec![server.reply(m, 5)]);
    // At T1, a REQUEST to the server from our address, ciaddr set, no
    // requested address or server identifier.
    let (t, m) = &log[0];
    assert_eq!(*t, got + 10 * SEC);
    assert_eq!((m.kind(), m.src, m.dst, m.dst_mac, m.ciaddr, m.broadcast), (3, ME, PEER, PEER_MAC, ME, false));
    assert!(!m.opts.contains_key(&50) && !m.opts.contains_key(&54));
    assert_eq!(log.len(), 1);
    assert_eq!(state(&s), State::Bound);
    assert!(matches!(s.take_event(), Some(Event::Leased { renewed: true, .. })));
    // The lease counts from the renewal's REQUEST: next T1 ten seconds on.
    assert_eq!(s.interface(IF).unwrap().lease.as_ref().unwrap().obtained, got + 10 * SEC);
}

#[test]
fn rebinding_at_t2_when_the_server_is_silent() {
    let (mut s, mut w) = client();
    let server = Server { t1: Some(10), t2: Some(15), ..Server::new(20) };
    let got = leased(&mut s, &mut w, &server);
    let (_, log) = run(&mut s, &mut w, 5 * SEC, got + 16 * SEC, &mut |_, m| if m.dst.is_broadcast() { vec![server.reply(m, 5)] } else { vec![] });
    let kinds: Vec<(u64, Ipv4)> = log.iter().map(|(t, m)| (*t - got, m.dst)).collect();
    // One renewal at T1 (the next would be after T2: RFC 2131's minimum
    // of 60 s), then a broadcast at T2, answered.
    assert_eq!(kinds, [(10 * SEC, PEER), (15 * SEC, Ipv4::BROADCAST)]);
    assert_eq!((log[1].1.ciaddr, log[1].1.src), (ME, ME));
    assert_eq!(state(&s), State::Bound);
}

#[test]
fn the_address_goes_when_the_lease_expires() {
    let (mut s, mut w) = client();
    let server = Server { t1: Some(10), t2: Some(15), ..Server::new(20) };
    let got = leased(&mut s, &mut w, &server);
    let (_, log) = run(&mut s, &mut w, 5 * SEC, got + 21 * SEC, &mut |_, _| vec![]);
    assert_eq!(s.take_event(), Some(Event::Unbound { iface: IF, addr: ME }));
    assert!(s.interface(IF).unwrap().addrs.is_empty());
    assert!(!s.routes().iter().any(|r| r.iface == IF));
    // Back to DISCOVER, asking for nothing in particular.
    let last = &log.last().unwrap().1;
    assert_eq!((last.kind(), log.last().unwrap().0), (1, got + 20 * SEC));
    assert!(!last.opts.contains_key(&50));
    assert_eq!(state(&s), State::Selecting);
}

#[test]
fn a_nak_while_renewing_starts_again() {
    let (mut s, mut w) = client();
    let server = Server { t1: Some(10), t2: Some(15), ..Server::new(20) };
    let got = leased(&mut s, &mut w, &server);
    let (_, log) = run(&mut s, &mut w, 5 * SEC, got + 10 * SEC, &mut |_, m| if m.kind() == 3 { vec![server.reply(m, 6)] } else { vec![] });
    assert_eq!(log.iter().map(|(_, m)| m.kind()).collect::<Vec<_>>(), [3, 1]);
    assert_eq!(s.take_event(), Some(Event::Unbound { iface: IF, addr: ME }));
    assert_eq!(state(&s), State::Selecting);
}

#[test]
fn a_conflict_declines_the_address() {
    let (mut s, mut w) = client();
    let server = Server::new(3600);
    s.enable_dhcp(0, &mut w, IF, b"", None);
    let mut t = 0;
    let mut msgs = Vec::new();
    let mut claimed = false;
    while t < 15 * SEC {
        for fr in w.take() {
            if u16::from_be_bytes([fr[12], fr[13]]) == 0x0806 {
                // Someone answers the first probe: the address is theirs.
                if !claimed && seen_arp(&fr).2 == Ipv4::UNSPECIFIED {
                    claimed = true;
                    s.receive(t, &mut w, IF, &eth(OUR_MAC, OTHER_MAC, 0x0806, &arp(2, OTHER_MAC, ME, OUR_MAC, Ipv4::UNSPECIFIED)));
                }
                continue;
            }
            let m = client_msg(&fr).unwrap();
            msgs.push((t, m.clone()));
            match m.kind() {
                1 if msgs.len() == 1 => s.receive(t, &mut w, IF, &server.reply(&m, 2)),
                3 => s.receive(t, &mut w, IF, &server.reply(&m, 5)),
                _ => {}
            }
        }
        t += 10_000;
        s.poll(t, &mut w);
    }
    let kinds: Vec<u8> = msgs.iter().map(|(_, m)| m.kind()).collect();
    assert_eq!(kinds[..3], [1, 3, 4]);
    let decline = &msgs[2].1;
    assert_eq!((decline.opts[&50].as_slice(), decline.opts[&54].as_slice(), decline.ciaddr), (&ME.0[..], &PEER.0[..], Ipv4::UNSPECIFIED));
    // Ten seconds later, DISCOVER again.
    assert_eq!(kinds[3], 1);
    assert!((msgs[3].0 - msgs[2].0).abs_diff(10 * SEC) <= 20_000, "{} us after the DECLINE", msgs[3].0 - msgs[2].0);
    let ev: Vec<Event> = std::iter::from_fn(|| s.take_event()).collect();
    assert!(ev.contains(&Event::Declined { iface: IF, addr: ME }));
    assert!(s.interface(IF).unwrap().addrs.is_empty());
}

#[test]
fn init_reboot_asks_for_the_last_address() {
    let (mut s, mut w) = client();
    let server = Server::new(3600);
    leased(&mut s, &mut w, &server);
    s.set_link(5 * SEC, &mut w, IF, false);
    assert_eq!(s.take_event(), Some(Event::Unbound { iface: IF, addr: ME }));
    w.take();
    s.set_link(6 * SEC, &mut w, IF, true);
    let (_, log) = run(&mut s, &mut w, 6 * SEC, 12 * SEC, &mut |_, m| vec![server.reply(m, 5)]);
    let m = &log[0].1;
    assert_eq!((m.kind(), m.ciaddr, m.dst, m.opts[&50].as_slice()), (3, Ipv4::UNSPECIFIED, Ipv4::BROADCAST, &ME.0[..]));
    assert!(!m.opts.contains_key(&54));
    assert_eq!(log.len(), 1);
    assert_eq!(state(&s), State::Bound);
    // A NAK to it: DISCOVER, the old address forgotten.
    s.set_link(20 * SEC, &mut w, IF, false);
    s.set_link(21 * SEC, &mut w, IF, true);
    let (_, log) = run(&mut s, &mut w, 21 * SEC, 22 * SEC, &mut |_, m| if m.kind() == 3 { vec![server.reply(m, 6)] } else { vec![] });
    assert_eq!(log.iter().map(|(_, m)| m.kind()).collect::<Vec<_>>(), [3, 1]);
    assert!(!log[1].1.opts.contains_key(&50));
}

#[test]
fn replies_not_for_us_are_ignored() {
    let (mut s, mut w) = client();
    s.enable_dhcp(0, &mut w, IF, b"", None);
    let m = client_msg(&w.take()[0]).unwrap();
    let mut wrong_xid = m.clone();
    wrong_xid.xid ^= 1;
    let other = Server { chaddr: OTHER_MAC, ..Server::new(60) };
    let bad_addr = Server { addr: Ipv4::new(224, 0, 0, 1), ..Server::new(60) };
    for f in [Server::new(60).reply(&wrong_xid, 2), other.reply(&m, 2), bad_addr.reply(&m, 2)] {
        s.receive(1, &mut w, IF, &f);
    }
    assert_eq!(state(&s), State::Selecting);
    assert_eq!(s.stats.dropped(Drop::DhcpIgnored), 3);
    assert!(w.take().is_empty());
    // An offer unicast to the address being offered is taken too.
    let mut f = Server::new(60).reply(&m, 2);
    f[..6].copy_from_slice(&OUR_MAC);
    let u = udp(PEER, 67, ME, 68, &seen(&f).payload[8..]);
    let f = eth(OUR_MAC, PEER_MAC, 0x0800, &ip(PEER, ME, 17, 1, 0, 64, &u));
    s.receive(2, &mut w, IF, &f);
    assert_eq!(state(&s), State::Requesting);
}

#[test]
fn a_forgotten_address_is_not_asked_for_again() {
    let (mut s, mut w) = client();
    let server = Server::new(3600);
    leased(&mut s, &mut w, &server);
    // Restarted, the bound client asks for its address again...
    s.restart_dhcp(6 * SEC, &mut w, IF);
    let m = client_msg(&w.take().into_iter().find(|f| f[12..14] == [8, 0]).unwrap()).unwrap();
    assert_eq!((m.kind(), m.opts.get(&50).map(Vec::as_slice)), (3, Some(&ME.0[..])));
    // ...unless told to forget it first.
    s.forget_dhcp_address(IF);
    s.restart_dhcp(7 * SEC, &mut w, IF);
    let m = client_msg(&w.take().into_iter().find(|f| f[12..14] == [8, 0]).unwrap()).unwrap();
    assert_eq!(m.kind(), 1);
}

#[test]
fn turning_dhcp_off_takes_its_address_and_route_away() {
    let (mut s, mut w) = client();
    let server = Server::new(3600);
    leased(&mut s, &mut w, &server);
    assert!(s.routes().iter().any(|r| r.iface == IF && r.prefix == 0));
    // A static address replaces it (Settings' Manual): the client stops,
    // the lease's address and routes go, and nothing is sent any more.
    s.disable_dhcp(6 * SEC, &mut w, IF);
    w.take();
    let i = s.interface(IF).unwrap();
    assert!(i.dhcp.is_none() && i.lease.is_none());
    assert!(i.addrs.is_empty(), "{:?}", i.addrs);
    assert!(!s.routes().iter().any(|r| r.iface == IF), "{:?}", s.routes());
    assert!(matches!(s.take_event(), Some(Event::Unbound { addr, .. }) if addr == ME));
    let static_ip = Ipv4::new(192, 0, 2, 50);
    s.add_address(6 * SEC, IF, static_ip, 24, Some(PEER)).unwrap();
    let (_, log) = run(&mut s, &mut w, 6 * SEC, 600 * SEC, &mut |_, _| vec![]);
    assert!(log.is_empty(), "DHCP messages after it was turned off: {log:?}");
    let i = s.interface(IF).unwrap();
    assert_eq!((i.addrs.len(), i.addrs[0].ip, i.addrs[0].usable()), (1, static_ip, true));
    assert!(s.routes().iter().any(|r| r.iface == IF && r.prefix == 0 && r.gateway == Some(PEER)));
    // Turned off twice, or on an interface without it: nothing happens.
    s.disable_dhcp(601 * SEC, &mut w, IF);
    s.disable_dhcp(601 * SEC, &mut w, 99);
    assert_eq!(s.interface(IF).unwrap().addrs.len(), 1);
}

#[test]
fn turning_dhcp_off_while_it_probes_drops_the_tentative_address() {
    let (mut s, mut w) = client();
    let server = Server::new(3600);
    s.enable_dhcp(0, &mut w, IF, b"OPOS-TEST", None);
    // Offer and ACK, but stop while the address is still being checked.
    let (_, _) = run(&mut s, &mut w, 0, SEC / 2, &mut |_, m| match m.kind() {
        1 => vec![server.reply(m, 2)],
        3 => vec![server.reply(m, 5)],
        _ => vec![],
    });
    assert!(s.interface(IF).unwrap().addrs.iter().any(|a| !a.usable()));
    s.disable_dhcp(SEC, &mut w, IF);
    assert!(s.interface(IF).unwrap().addrs.is_empty());
    let (_, log) = run(&mut s, &mut w, SEC, 100 * SEC, &mut |_, _| vec![]);
    assert!(log.is_empty());
    assert!(s.interface(IF).unwrap().addrs.is_empty());
}

// ------------------------------------------------------ review fixes ----

/// A server's reply, from 192.0.2.1, offering ME for an hour, with these
/// options besides.
fn reply(kind: u8, xid: u32, extra: &[(u8, &[u8])]) -> Vec<u8> {
    let mut opts: Vec<(u8, &[u8])> = vec![(crate::dhcp::OPT_LEASE, &[0, 0, 0x0e, 0x10]), (crate::dhcp::OPT_MASK, &MASK)];
    opts.extend_from_slice(extra);
    let mut m = crate::dhcp::build(kind, xid, 0, false, Ipv4::UNSPECIFIED, OUR_MAC, &opts);
    m[0] = 2;
    m[16..20].copy_from_slice(&ME.0);
    m
}

/// A client bound by an ACK with `ack_opts` (after an offer from
/// 192.0.2.1 with its server identifier); the lease.
fn bound_by(ack_opts: &[(u8, &[u8])]) -> (crate::dhcp::Client, opos_crypto::rng::Generator) {
    use crate::dhcp::{ACK, Action, Client, OFFER, OPT_SERVER};
    let mut rng = opos_crypto::rng::Generator::new(&[5; 32]);
    let mut c = Client::new(OUR_MAC, b"X", crate::dhcp::Timing::default());
    c.start(0, &mut rng);
    let xid = c.xid();
    c.receive(1, &reply(OFFER, xid, &[(OPT_SERVER, &[192, 0, 2, 1])]), &mut rng);
    let acts = c.receive(2, &reply(ACK, xid, ack_opts), &mut rng);
    assert!(matches!(acts[..], [Action::Check(_)]), "{acts:?}");
    let acts = c.checked(3, true, &mut rng);
    assert!(acts.iter().any(|a| matches!(a, Action::Bind(_))), "{acts:?}");
    (c, rng)
}

/// An ACK without a server identifier: renewing goes to the server that
/// made the offer, not to 0.0.0.0.
#[test]
fn an_ack_without_a_server_identifier_renews_with_the_offers_server() {
    let (mut c, mut rng) = bound_by(&[]);
    assert_eq!(c.lease.as_ref().unwrap().server, Ipv4::new(192, 0, 2, 1));
    let acts = c.timer(1800 * SEC + 10, &mut rng);
    let to: Vec<Ipv4> = acts.iter().filter_map(|a| if let crate::dhcp::Action::Send { to, .. } = a { Some(*to) } else { None }).collect();
    assert_eq!(to, vec![Ipv4::new(192, 0, 2, 1)]);
}

/// A T1 of zero would renew at once, and again after every ACK: RFC
/// 2131's default (half the lease) is used instead.
#[test]
fn a_t1_of_zero_takes_the_default() {
    let (c, _) = bound_by(&[(crate::dhcp::OPT_T1, &[0, 0, 0, 0])]);
    let l = c.lease.as_ref().unwrap();
    assert_eq!((l.t1_s, l.t2_s), (1800, 3150));
}

/// A renewal that brings a new mask changes the address's prefix and its
/// connected route.
#[test]
fn a_renewal_with_a_new_mask_changes_the_prefix() {
    let (mut s, mut w) = client();
    let mut server = Server::new(3600);
    let t = leased(&mut s, &mut w, &server);
    server.mask = [255, 255, 0, 0];
    run(&mut s, &mut w, t, t + 1801 * SEC, &mut |_, m| if m.kind() == 3 { vec![server.reply(m, 5)] } else { vec![] });
    assert_eq!(state(&s), State::Bound);
    let f = s.interface(IF).unwrap();
    assert_eq!(f.addrs.iter().find(|a| a.ip == ME).map(|a| a.prefix), Some(16));
    let connected: Vec<_> = s.routes().iter().filter(|r| r.iface == IF && r.connected).map(|r| (r.dest, r.prefix)).collect();
    assert_eq!(connected, vec![(Ipv4::new(192, 0, 0, 0), 16)]);
}
