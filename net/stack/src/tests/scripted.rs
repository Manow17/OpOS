//! Scripted exchanges: the packets in, written out byte by byte, and the
//! packets expected out.

use super::*;
use crate::stack::{Drop, EchoEvent, Error, Event};

// ------------------------------------------------------------------ ARP ----

#[test]
fn arp_requests_for_us_are_answered_and_learnt() {
    let (mut s, mut w) = stack(true);
    let req = eth(BCAST, PEER_MAC, 0x0806, &arp(1, PEER_MAC, PEER, [0; 6], ME));
    s.receive(1, &mut w, IF, &req);
    let out = w.take();
    assert_eq!(out.len(), 1);
    assert_eq!(&out[0][..6], &PEER_MAC, "the reply goes to the asker");
    assert_eq!(seen_arp(&out[0]), (2, OUR_MAC, ME, PEER_MAC, PEER));
    // The asker is now known: a datagram to it goes out at once.
    let e = s.interface(IF).unwrap().arp.get(PEER).unwrap();
    assert_eq!(e.mac, PEER_MAC);
    let id = s.udp_open().unwrap();
    s.udp_send_to(2, &mut w, id, SockAddr::v4(PEER, 7), b"x").unwrap();
    assert_eq!(seen(&w.take()[0]).dst_mac, PEER_MAC);
    // Requests for other addresses get nothing, and teach nothing.
    let other = eth(BCAST, OTHER_MAC, 0x0806, &arp(1, OTHER_MAC, Ipv4::new(192, 0, 2, 9), [0; 6], Ipv4::new(192, 0, 2, 7)));
    s.receive(3, &mut w, IF, &other);
    assert!(w.take().is_empty());
    assert!(s.interface(IF).unwrap().arp.get(Ipv4::new(192, 0, 2, 9)).is_none());
}

#[test]
fn sending_resolves_holds_and_releases() {
    let (mut s, mut w) = stack(true);
    let id = s.udp_open().unwrap();
    for k in 0..5u8 {
        s.udp_send_to(10, &mut w, id, SockAddr::v4(PEER, 7), &[k]).unwrap();
    }
    // One request, broadcast, asking for the peer from our address.
    let out = w.take();
    assert_eq!(out.len(), 1);
    assert_eq!(&out[0][..6], &BCAST);
    assert_eq!(seen_arp(&out[0]), (1, OUR_MAC, ME, [0; 6], PEER));
    // The answer releases the three newest datagrams (RFC 1122 keeps the
    // latest when it must drop).
    s.receive(20, &mut w, IF, &eth(OUR_MAC, PEER_MAC, 0x0806, &arp(2, PEER_MAC, PEER, OUR_MAC, ME)));
    let out = w.take();
    let data: Vec<u8> = out.iter().map(|f| *seen(f).payload.last().unwrap()).collect();
    assert_eq!(data, [2, 3, 4]);
    assert!(out.iter().all(|f| seen(f).dst_mac == PEER_MAC));
    assert_eq!(s.stats.dropped(Drop::ArpHoldFull), 2);
}

#[test]
fn unanswered_requests_are_retried_three_times_then_fail() {
    let (mut s, mut w) = stack(true);
    let e = s.echo_open().unwrap();
    s.echo_send(0, &mut w, e, IpAddr::from(Ipv4::new(192, 0, 2, 99)), 1, b"abc", false).unwrap();
    assert_eq!(w.take().len(), 1);
    let mut times = Vec::new();
    for t in (0..=5_000_000).step_by(100_000) {
        if s.next_deadline().is_some_and(|d| d <= t) {
            s.poll(t, &mut w);
            for f in w.take() {
                assert_eq!(seen_arp(&f).4, Ipv4::new(192, 0, 2, 99));
                times.push(t);
            }
        }
    }
    assert_eq!(times, [1_000_000, 2_000_000], "two retransmissions a second apart");
    // Then ping hears "host unreachable" from this host.
    match s.echo_recv(e) {
        Ok(EchoEvent::Error { from, kind: 3, code: 1, seq: 1 }) => assert_eq!(from, IpAddr::V4(ME)),
        other => panic!("{other:?}"),
    }
    assert_eq!(s.stats.dropped(Drop::ArpUnresolved), 1);
}

#[test]
fn replies_nobody_asked_for_poison_nothing() {
    let (mut s, mut w) = stack(true);
    let liar = Ipv4::new(192, 0, 2, 50);
    s.receive(1, &mut w, IF, &eth(OUR_MAC, OTHER_MAC, 0x0806, &arp(2, OTHER_MAC, liar, OUR_MAC, ME)));
    s.receive(1, &mut w, IF, &eth(BCAST, OTHER_MAC, 0x0806, &arp(2, OTHER_MAC, PEER, BCAST, PEER)));
    assert_eq!(s.interface(IF).unwrap().arp.len(), 0);
    // But an entry that exists is updated by what its owner says.
    s.receive(2, &mut w, IF, &eth(BCAST, PEER_MAC, 0x0806, &arp(1, PEER_MAC, PEER, [0; 6], ME)));
    w.take();
    s.receive(3, &mut w, IF, &eth(BCAST, OTHER_MAC, 0x0806, &arp(1, OTHER_MAC, PEER, [0; 6], PEER)));
    assert_eq!(s.interface(IF).unwrap().arp.get(PEER).unwrap().mac, OTHER_MAC);
}

#[test]
fn bad_arp_packets_are_counted() {
    let (mut s, mut w) = stack(true);
    let good = arp(1, PEER_MAC, PEER, [0; 6], ME);
    s.receive(1, &mut w, IF, &eth(BCAST, PEER_MAC, 0x0806, &good[..27]));
    let mut ipx = good.clone();
    ipx[3] = 0x37;
    s.receive(1, &mut w, IF, &eth(BCAST, PEER_MAC, 0x0806, &ipx));
    s.receive(1, &mut w, IF, &eth(BCAST, PEER_MAC, 0x0806, &arp(1, BCAST, PEER, [0; 6], ME)));
    s.receive(1, &mut w, IF, &eth(BCAST, PEER_MAC, 0x0806, &arp(1, PEER_MAC, Ipv4::new(224, 0, 0, 1), [0; 6], ME)));
    assert_eq!(s.stats.dropped(Drop::ArpShort), 1);
    assert_eq!(s.stats.dropped(Drop::ArpUnsupported), 1);
    assert_eq!(s.stats.dropped(Drop::ArpBadSender), 2);
    assert!(w.take().is_empty());
}

#[test]
fn addresses_are_probed_announced_and_defended() {
    let mut s = Stack::new([1; 32], Timing::default());
    let mut w = Wire::default();
    s.add_ethernet(IF, OUR_MAC, true);
    s.add_address(0, IF, ME, 24, None).unwrap();
    let mut log = Vec::new();
    for t in (0..=8_000_000u64).step_by(50_000) {
        if s.next_deadline().is_some_and(|d| d <= t) {
            s.poll(t, &mut w);
        }
        for f in w.take() {
            let (op, sha, spa, tha, tpa) = seen_arp(&f);
            assert_eq!((op, sha, tha, tpa, &f[..6]), (1, OUR_MAC, [0; 6], ME, &BCAST[..]));
            log.push((t, spa == ME));
        }
    }
    // Three probes a second apart (sender 0.0.0.0), used a second after
    // the last, then two announcements two seconds apart.
    assert_eq!(log, [(0, false), (1_000_000, false), (2_000_000, false), (3_000_000, true), (5_000_000, true)]);
    assert_eq!(s.take_event(), Some(Event::AddressReady { iface: IF, addr: ME }));
    // Someone else claims it: one defence (an announcement), then none for
    // ten seconds.
    let claim = eth(BCAST, OTHER_MAC, 0x0806, &arp(1, OTHER_MAC, ME, [0; 6], ME));
    s.receive(9_000_000, &mut w, IF, &claim);
    assert_eq!(w.take().len(), 1);
    s.receive(9_500_000, &mut w, IF, &claim);
    assert!(w.take().is_empty());
    s.receive(19_000_000, &mut w, IF, &claim);
    assert_eq!(w.take().len(), 1);
    assert!(matches!(s.take_event(), Some(Event::Conflict { defended: true, .. })));
    assert!(matches!(s.take_event(), Some(Event::Conflict { defended: false, .. })));
}

#[test]
fn a_probe_answered_makes_the_address_a_duplicate() {
    let mut s = Stack::new([1; 32], Timing::default());
    let mut w = Wire::default();
    s.add_ethernet(IF, OUR_MAC, true);
    s.add_address(0, IF, ME, 24, None).unwrap();
    s.poll(0, &mut w);
    w.take();
    // Another host probing for the same address at the same time is a
    // conflict too (RFC 5227 2.1.1).
    s.receive(500_000, &mut w, IF, &eth(BCAST, OTHER_MAC, 0x0806, &arp(1, OTHER_MAC, Ipv4::UNSPECIFIED, [0; 6], ME)));
    assert_eq!(s.interface(IF).unwrap().addrs[0].state, crate::stack::AddrState::Duplicate);
    for t in (500_000..5_000_000).step_by(100_000) {
        s.poll(t, &mut w);
    }
    assert!(w.take().is_empty(), "a duplicate address is neither probed nor announced");
    // Nothing is sent from it.
    let id = s.udp_open().unwrap();
    assert_eq!(s.udp_send_to(5_000_000, &mut w, id, SockAddr::v4(PEER, 7), b"x"), Err(Error::NoRoute));
}

// ------------------------------------------------------------ IPv4 ----

#[test]
fn header_rules_are_counted() {
    let (mut s, mut w) = stack(false);
    let data = udp(PEER, 1000, ME, 7, b"x");
    let good = ip(PEER, ME, 17, 1, 0, 64, &data);
    let send = |s: &mut Stack, w: &mut Wire, p: &[u8]| s.receive(1, w, IF, &eth(OUR_MAC, PEER_MAC, 0x0800, p));
    let refix = |p: &mut Vec<u8>| {
        let hl = usize::from(p[0] & 15) * 4;
        p[10] = 0;
        p[11] = 0;
        let c = csum(&p[..hl]);
        p[10..12].copy_from_slice(&c.to_be_bytes());
    };
    let mut cases: Vec<(Vec<u8>, Drop)> = Vec::new();
    cases.push((good[..10].to_vec(), Drop::IpShort));
    let mut p = good.clone();
    p[0] = 0x65;
    refix(&mut p);
    cases.push((p, Drop::IpVersion));
    let mut p = good.clone();
    p[0] = 0x43;
    cases.push((p, Drop::IpHeaderLength));
    let mut p = good.clone();
    p[3] += 50;
    refix(&mut p);
    cases.push((p, Drop::IpTotalLength));
    let mut p = good.clone();
    p[8] = 1;
    cases.push((p, Drop::IpChecksum));
    let mut p = good.clone();
    p[6] = 0x80;
    refix(&mut p);
    cases.push((p, Drop::IpReservedFlag));
    let mut p = good.clone();
    p[6] = 0x3F;
    p[7] = 0xFF;
    refix(&mut p);
    cases.push((p, Drop::IpFragmentTooLong));
    // A loose source route.
    let mut p = vec![0x46];
    p.extend_from_slice(&good[1..20]);
    p.extend_from_slice(&[131, 3, 4, 0]);
    p.extend_from_slice(&data);
    p[3] += 4;
    refix(&mut p);
    cases.push((p, Drop::IpSourceRoute));
    let mut p = vec![0x46];
    p.extend_from_slice(&good[1..20]);
    p.extend_from_slice(&[68, 9, 0, 0]);
    p.extend_from_slice(&data);
    p[3] += 4;
    refix(&mut p);
    cases.push((p, Drop::IpBadOption));
    for src in [Ipv4::LOCALHOST, Ipv4::UNSPECIFIED, Ipv4::new(224, 0, 0, 5), Ipv4::BROADCAST, Ipv4::new(192, 0, 2, 255), Ipv4::new(250, 1, 1, 1)] {
        cases.push((ip(src, ME, 17, 1, 0, 64, &udp(src, 1000, ME, 7, b"x")), Drop::IpMartianSource));
    }
    for dst in [Ipv4::new(192, 0, 2, 16), Ipv4::LOCALHOST, Ipv4::new(224, 0, 0, 1)] {
        cases.push((ip(PEER, dst, 17, 1, 0, 64, &udp(PEER, 1000, dst, 7, b"x")), Drop::IpNotForUs));
    }
    for (p, why) in cases {
        let before = s.stats.dropped(why);
        send(&mut s, &mut w, &p);
        assert_eq!(s.stats.dropped(why), before + 1, "{why:?}");
    }
    // Only the bad option drew an answer: a parameter problem pointing at
    // its length byte.
    let out = w.take();
    assert_eq!(out.len(), 1);
    let e = seen(&out[0]);
    assert_eq!((e.proto, e.payload[0], e.payload[4]), (1, 12, 21));
    // Link padding after the datagram is fine.
    let mut padded = good.clone();
    padded.extend_from_slice(&[0; 20]);
    let id = s.udp_open().unwrap();
    s.udp_bind(id, SockAddr::v4(Ipv4::UNSPECIFIED, 7)).unwrap();
    send(&mut s, &mut w, &padded);
    assert_eq!(s.udp_recv(id).unwrap().data, b"x");
}

#[test]
fn frames_not_for_us() {
    let (mut s, mut w) = stack(false);
    let p = ip(PEER, ME, 17, 1, 0, 64, &udp(PEER, 1, ME, 7, b""));
    s.receive(1, &mut w, IF, &eth(OTHER_MAC, PEER_MAC, 0x0800, &p));
    s.receive(1, &mut w, IF, &eth([0x01, 0, 0x5e, 0, 0, 1], PEER_MAC, 0x0800, &p));
    s.receive(1, &mut w, IF, &eth(OUR_MAC, PEER_MAC, 0x86DD, &p));
    s.receive(1, &mut w, IF, &eth(OUR_MAC, OUR_MAC, 0x0800, &p));
    s.receive(1, &mut w, IF, &[0; 13]);
    assert_eq!(s.stats.dropped(Drop::EtherNotForUs), 2);
    assert_eq!(s.stats.dropped(Drop::EtherUnknownType), 1);
    assert_eq!(s.stats.dropped(Drop::EtherOwnSource), 1);
    assert_eq!(s.stats.dropped(Drop::EtherShort), 1);
}

#[test]
fn longest_prefix_wins() {
    let (mut s, mut w) = stack(false);
    let r2 = Ipv4::new(192, 0, 2, 2);
    s.add_neighbour(IF, r2, OTHER_MAC);
    s.add_route(Ipv4::new(198, 51, 100, 0), 24, Some(r2), IF, 10).unwrap();
    s.add_route(Ipv4::new(198, 51, 100, 7), 32, Some(PEER), IF, 10).unwrap();
    let id = s.udp_open().unwrap();
    for (dst, mac) in [(Ipv4::new(198, 51, 100, 1), OTHER_MAC), (Ipv4::new(198, 51, 100, 7), PEER_MAC), (Ipv4::new(203, 0, 113, 1), PEER_MAC), (r2, OTHER_MAC)] {
        s.udp_send_to(1, &mut w, id, SockAddr::v4(dst, 9), b"r").unwrap();
        let f = seen(&w.take()[0]);
        assert_eq!((f.dst, f.dst_mac, f.src, f.ttl), (dst, mac, ME, 128), "{dst}");
    }
    // No default route, no route.
    let mut s2 = Stack::new([2; 32], timing());
    s2.add_ethernet(IF, OUR_MAC, true);
    s2.add_address(0, IF, ME, 24, None).unwrap();
    s2.poll(0, &mut w);
    let id = s2.udp_open().unwrap();
    assert_eq!(s2.udp_send_to(1, &mut w, id, SockAddr::v4(Ipv4::new(203, 0, 113, 1), 9), b"r"), Err(Error::NoRoute));
}

#[test]
fn large_datagrams_go_in_fragments() {
    let (mut s, mut w) = stack(false);
    let id = s.udp_open().unwrap();
    let data: Vec<u8> = (0..4000u32).map(|i| (i * 13) as u8).collect();
    s.udp_send_to(1, &mut w, id, SockAddr::v4(PEER, 7), &data).unwrap();
    let frags: Vec<Seen> = w.take().iter().map(|f| seen(f)).collect();
    assert_eq!(frags.len(), 3);
    assert_eq!(frags.iter().map(|f| (f.offset, f.mf, f.payload.len())).collect::<Vec<_>>(), [(0, true, 1480), (1480, true, 1480), (2960, false, 1048)]);
    assert!(frags.iter().all(|f| f.id == frags[0].id && !f.df));
    let whole: Vec<u8> = frags.iter().flat_map(|f| f.payload.clone()).collect();
    assert_eq!(&whole[8..], &data[..]);
    // The checksum covers the whole datagram.
    let expect = udp(ME, u16::from_be_bytes([whole[0], whole[1]]), PEER, 7, &data);
    assert_eq!(whole, expect);
    // Echo with "don't fragment" that does not fit is refused.
    let e = s.echo_open().unwrap();
    assert_eq!(s.echo_send(1, &mut w, e, IpAddr::from(PEER), 1, &[0; 1473], true), Err(Error::MessageSize));
    s.echo_send(1, &mut w, e, IpAddr::from(PEER), 1, &[0; 1472], true).unwrap();
    assert_eq!(w.take()[0].len(), 1514);
}

#[test]
fn fragments_are_reassembled_in_any_order() {
    let (mut s, mut w) = stack(false);
    let id = s.udp_open().unwrap();
    s.udp_bind(id, SockAddr::v4(Ipv4::UNSPECIFIED, 4000)).unwrap();
    let data: Vec<u8> = (0..3000u32).map(|i| (i % 251) as u8).collect();
    let dgram = udp(PEER, 5, ME, 4000, &data);
    let pieces: Vec<(usize, &[u8])> = dgram.chunks(1000).enumerate().map(|(k, c)| (k * 1000, c)).collect();
    for (n, order) in [[0usize, 1, 2, 3], [3, 2, 1, 0], [2, 0, 3, 1], [1, 3, 0, 2]].iter().enumerate() {
        for &k in order {
            let (off, c) = pieces[k];
            let more = if k + 1 < pieces.len() { 0x2000 } else { 0 };
            let p = ip(PEER, ME, 17, 100 + n as u16, more | (off / 8) as u16, 64, c);
            s.receive(1, &mut w, IF, &eth(OUR_MAC, PEER_MAC, 0x0800, &p));
        }
        assert_eq!(s.udp_recv(id).unwrap().data, data, "order {order:?}");
    }
    // An overlap drops the datagram.
    let p1 = ip(PEER, ME, 17, 9, 0x2000, 64, &dgram[..1000]);
    let p2 = ip(PEER, ME, 17, 9, 0x2000 | (992 / 8), 64, &dgram[992..2000]);
    let p3 = ip(PEER, ME, 17, 9, 2000 / 8, 64, &dgram[2000..]);
    for p in [p1, p2, p3] {
        s.receive(2, &mut w, IF, &eth(OUR_MAC, PEER_MAC, 0x0800, &p));
    }
    assert_eq!(s.udp_recv(id), Err(Error::WouldBlock));
    assert_eq!(s.stats.dropped(Drop::ReassemblyOverlap), 1);
    assert_eq!(s.stats.dropped(Drop::ReassemblyDead), 1);
}

#[test]
fn reassembly_gives_up_after_sixty_seconds_with_time_exceeded() {
    let (mut s, mut w) = stack(false);
    let dgram = udp(PEER, 5, ME, 4000, &[1; 100]);
    let p = ip(PEER, ME, 17, 77, 0x2000, 64, &dgram[..64]);
    s.receive(SEC, &mut w, IF, &eth(OUR_MAC, PEER_MAC, 0x0800, &p));
    assert_eq!(s.next_deadline(), Some(61 * SEC));
    s.poll(61 * SEC - 1, &mut w);
    assert!(w.take().is_empty());
    s.poll(61 * SEC, &mut w);
    let out = w.take();
    assert_eq!(out.len(), 1);
    let e = seen(&out[0]);
    assert_eq!((e.dst, e.proto, e.payload[0], e.payload[1]), (PEER, 1, 11, 1));
    // It quotes the first fragment's header.
    assert_eq!(&e.payload[8..28], &p[..20]);
    // A datagram whose first fragment never came draws nothing.
    let p = ip(PEER, ME, 17, 78, 64 / 8, 64, &dgram[64..]);
    s.receive(70 * SEC, &mut w, IF, &eth(OUR_MAC, PEER_MAC, 0x0800, &p));
    s.poll(131 * SEC, &mut w);
    assert!(w.take().is_empty());
    assert_eq!(s.stats.dropped(Drop::ReassemblyTimeout), 2);
}

// ------------------------------------------------------------ ICMP ----

#[test]
fn echo_requests_are_answered() {
    let (mut s, mut w) = stack(false);
    let data: Vec<u8> = (0..32u8).map(|i| b'a' + i % 23).collect();
    s.receive(1, &mut w, IF, &ip_frame(OUR_MAC, PEER, ME, 1, &echo(8, 0x1234, 7, &data)));
    let out = w.take();
    assert_eq!(out.len(), 1);
    let r = seen(&out[0]);
    assert_eq!((r.dst_mac, r.src_mac, r.src, r.dst, r.proto, r.ttl), (PEER_MAC, OUR_MAC, ME, PEER, 1, 128));
    assert_eq!(r.payload, echo(0, 0x1234, 7, &data));
    // Large ones come in fragments and go back in fragments.
    let big: Vec<u8> = (0..5000u32).map(|i| i as u8).collect();
    let msg = echo(8, 1, 2, &big);
    for (k, c) in msg.chunks(1480).enumerate() {
        let more = if (k + 1) * 1480 < msg.len() { 0x2000 } else { 0 };
        s.receive(2, &mut w, IF, &eth(OUR_MAC, PEER_MAC, 0x0800, &ip(PEER, ME, 1, 5, more | (k * 1480 / 8) as u16, 64, c)));
    }
    let back: Vec<u8> = w.take().iter().flat_map(|f| seen(f).payload).collect();
    assert_eq!(back, echo(0, 1, 2, &big));
    // Broadcast echoes are not answered (as Windows).
    s.receive(3, &mut w, IF, &ip_frame(BCAST, PEER, Ipv4::BROADCAST, 1, &echo(8, 1, 1, b"x")));
    s.receive(3, &mut w, IF, &ip_frame(BCAST, PEER, Ipv4::new(192, 0, 2, 255), 1, &echo(8, 1, 1, b"x")));
    assert!(w.take().is_empty());
    assert_eq!(s.stats.dropped(Drop::IcmpBroadcastEcho), 2);
    // A bad checksum is dropped.
    let mut bad = echo(8, 1, 1, b"x");
    bad[8] ^= 1;
    s.receive(4, &mut w, IF, &ip_frame(OUR_MAC, PEER, ME, 1, &bad));
    assert_eq!(s.stats.dropped(Drop::IcmpChecksum), 1);
}

#[test]
fn closed_ports_and_unknown_protocols_draw_errors_rate_limited() {
    let (mut s, mut w) = stack(false);
    let d = udp(PEER, 3333, ME, 9, b"knock");
    let frame = ip_frame(OUR_MAC, PEER, ME, 17, &d);
    s.receive(0, &mut w, IF, &frame);
    let out = w.take();
    assert_eq!(out.len(), 1);
    let e = seen(&out[0]);
    assert_eq!((e.src, e.dst, e.proto), (ME, PEER, 1));
    assert_eq!(&e.payload[..2], &[3, 3]);
    assert_eq!(&e.payload[8..], &frame[14..], "the whole small datagram is quoted");
    s.receive(0, &mut w, IF, &ip_frame(OUR_MAC, PEER, ME, 200, b"????????"));
    let e = seen(&w.take()[0]);
    assert_eq!(&e.payload[..2], &[3, 2]);
    // Not about broadcasts, ICMP errors or later fragments.
    s.receive(0, &mut w, IF, &ip_frame(BCAST, PEER, Ipv4::BROADCAST, 17, &udp(PEER, 1, Ipv4::BROADCAST, 9, b"")));
    s.receive(0, &mut w, IF, &ip_frame(OUR_MAC, PEER, ME, 1, &icmp(3, 3, [0; 4], &frame[14..42])));
    s.receive(0, &mut w, IF, &eth(OUR_MAC, PEER_MAC, 0x0800, &ip(PEER, ME, 200, 3, 1, 64, b"later fr")));
    assert!(w.take().is_empty());
    // A burst: the bucket's ten (less the two above), then one per 100 ms.
    for k in 0..50 {
        s.receive(1000 + k, &mut w, IF, &frame);
    }
    assert_eq!(w.take().len(), 8);
    assert_eq!(s.stats.dropped(Drop::IcmpRateLimited), 42);
    s.receive(301_000, &mut w, IF, &frame);
    s.receive(301_001, &mut w, IF, &frame);
    s.receive(301_002, &mut w, IF, &frame);
    s.receive(301_003, &mut w, IF, &frame);
    assert_eq!(w.take().len(), 3);
}

#[test]
fn icmp_errors_reach_the_socket_they_quote() {
    let (mut s, mut w) = stack(false);
    let id = s.udp_open().unwrap();
    s.udp_send_to(1, &mut w, id, SockAddr::v4(PEER, 9), b"hello").unwrap();
    let sent = seen(&w.take()[0]);
    let mut quote = ip(ME, PEER, 17, sent.id, 0, 128, &sent.payload);
    quote.truncate(28);
    s.receive(2, &mut w, IF, &ip_frame(OUR_MAC, PEER, ME, 1, &icmp(3, 3, [0; 4], &quote)));
    assert_eq!(s.udp_recv(id), Err(Error::ConnectionReset { from: IpAddr::V4(PEER) }));
    assert_eq!(s.udp_recv(id), Err(Error::WouldBlock));
    // One that quotes another port, or a source not ours, is not matched.
    let mut other = quote.clone();
    other[20] ^= 1;
    s.receive(3, &mut w, IF, &ip_frame(OUR_MAC, PEER, ME, 1, &icmp(3, 3, [0; 4], &other)));
    let mut spoof = quote.clone();
    spoof[15] = 77;
    s.receive(3, &mut w, IF, &ip_frame(OUR_MAC, PEER, ME, 1, &icmp(3, 3, [0; 4], &spoof)));
    assert_eq!(s.stats.dropped(Drop::IcmpUnmatched), 2);
    // Echo sockets hear errors about their requests.
    let e = s.echo_open().unwrap();
    s.echo_send(4, &mut w, e, IpAddr::from(Ipv4::new(203, 0, 113, 9)), 5, b"q", false).unwrap();
    let req = seen(&w.take()[0]);
    let mut q = ip(ME, req.dst, 1, req.id, 0, 1, &req.payload);
    q.truncate(28);
    s.receive(5, &mut w, IF, &ip_frame(OUR_MAC, PEER, ME, 1, &icmp(11, 0, [0; 4], &q)));
    assert_eq!(s.echo_recv(e), Ok(EchoEvent::Error { from: IpAddr::V4(PEER), kind: 11, code: 0, seq: 5 }));
}

// ------------------------------------------------------------- UDP ----

#[test]
fn datagrams_reach_the_most_specific_socket() {
    let (mut s, mut w) = stack(false);
    let any = s.udp_open().unwrap();
    s.udp_bind(any, SockAddr::v4(Ipv4::UNSPECIFIED, 53)).unwrap();
    let conn = s.udp_open().unwrap();
    assert_eq!(s.udp_bind(conn, SockAddr::v4(ME, 53)), Err(Error::AddrInUse));
    s.udp_bind(conn, SockAddr::v4(Ipv4::UNSPECIFIED, 54)).unwrap();
    s.udp_connect(conn, SockAddr::v4(PEER, 1000)).unwrap();
    s.receive(1, &mut w, IF, &ip_frame(OUR_MAC, PEER, ME, 17, &udp(PEER, 1000, ME, 53, b"to any")));
    s.receive(1, &mut w, IF, &ip_frame(OUR_MAC, PEER, ME, 17, &udp(PEER, 1000, ME, 54, b"to conn")));
    s.receive(1, &mut w, IF, &ip_frame(OUR_MAC, PEER, ME, 17, &udp(PEER, 1001, ME, 54, b"other peer")));
    assert_eq!(s.udp_recv(any).unwrap().data, b"to any");
    let d = s.udp_recv(conn).unwrap();
    assert_eq!((d.from, d.port, d.to, d.iface, d.data.as_slice()), (IpAddr::V4(PEER), 1000, IpAddr::V4(ME), IF, &b"to conn"[..]));
    assert_eq!(s.udp_recv(conn), Err(Error::WouldBlock));
    // Broadcasts reach sockets bound to the wildcard address.
    s.receive(2, &mut w, IF, &ip_frame(BCAST, PEER, Ipv4::BROADCAST, 17, &udp(PEER, 1, Ipv4::BROADCAST, 53, b"all")));
    assert_eq!(s.udp_recv(any).unwrap().to, IpAddr::V4(Ipv4::BROADCAST));
    // Bad lengths and checksums are dropped; a zero checksum is fine.
    let mut u = udp(PEER, 1, ME, 53, b"zero");
    u[6..8].fill(0);
    s.receive(3, &mut w, IF, &ip_frame(OUR_MAC, PEER, ME, 17, &u));
    assert_eq!(s.udp_recv(any).unwrap().data, b"zero");
    let mut u = udp(PEER, 1, ME, 53, b"bad");
    u[8] ^= 0x40;
    s.receive(3, &mut w, IF, &ip_frame(OUR_MAC, PEER, ME, 17, &u));
    let mut u = udp(PEER, 1, ME, 53, b"long");
    u[5] += 1;
    s.receive(3, &mut w, IF, &ip_frame(OUR_MAC, PEER, ME, 17, &u));
    s.receive(3, &mut w, IF, &ip_frame(OUR_MAC, PEER, ME, 17, &u[..7]));
    assert_eq!((s.stats.dropped(Drop::UdpChecksum), s.stats.dropped(Drop::UdpLength), s.stats.dropped(Drop::UdpShort)), (1, 1, 1));
}

#[test]
fn receive_buffers_are_bounded() {
    let (mut s, mut w) = stack(false);
    let id = s.udp_open().unwrap();
    s.udp_bind(id, SockAddr::v4(Ipv4::UNSPECIFIED, 9)).unwrap();
    let data = [0u8; 1000];
    for _ in 0..100 {
        s.receive(1, &mut w, IF, &ip_frame(OUR_MAC, PEER, ME, 17, &udp(PEER, 1, ME, 9, &data)));
    }
    // Windows's count: one is taken while less than the buffer is held.
    let fit = 65_536usize.div_ceil(1000);
    assert_eq!(s.stats.dropped(Drop::UdpBufferFull), 100 - fit as u64);
    let mut n = 0;
    while s.udp_recv(id).is_ok() {
        n += 1;
    }
    assert_eq!(n, fit);
}

#[test]
fn ports_and_broadcasts() {
    let (mut s, mut w) = stack(false);
    let mut seen_ports = std::collections::BTreeSet::new();
    for _ in 0..200 {
        let id = s.udp_open().unwrap();
        let p = s.udp_bind(id, SockAddr::v4(Ipv4::UNSPECIFIED, 0)).unwrap().port;
        assert!(crate::stack::EPHEMERAL.contains(&p));
        assert!(seen_ports.insert(p), "port {p} twice");
    }
    let id = s.udp_open().unwrap();
    assert_eq!(s.udp_bind(id, SockAddr::v4(Ipv4::new(192, 0, 2, 99), 5)), Err(Error::AddrNotAvailable));
    assert_eq!(s.udp_send_to(1, &mut w, id, SockAddr::v4(Ipv4::BROADCAST, 9), b"b"), Err(Error::Access));
    assert_eq!(s.udp_send_to(1, &mut w, id, SockAddr::v4(Ipv4::new(192, 0, 2, 255), 9), b"b"), Err(Error::Access));
    s.udp_set_broadcast(id, true).unwrap();
    s.udp_send_to(1, &mut w, id, SockAddr::v4(Ipv4::BROADCAST, 9), b"b").unwrap();
    s.udp_send_to(1, &mut w, id, SockAddr::v4(Ipv4::new(192, 0, 2, 255), 9), b"b").unwrap();
    for f in w.take() {
        assert_eq!((seen(&f).dst_mac, seen(&f).src), (BCAST, ME));
    }
    // Port 0 may be sent to, as on Windows (the peer answers it with
    // ICMP port unreachable).
    assert_eq!(s.udp_send_to(1, &mut w, id, SockAddr::v4(PEER, 0), b"b"), Ok(1));
    assert_eq!(w.take().len(), 1);
    assert_eq!(s.udp_send_to(1, &mut w, id, SockAddr::v4(Ipv4::UNSPECIFIED, 9), b"b"), Err(Error::Invalid));
    assert_eq!(s.udp_send_to(1, &mut w, id, SockAddr::v4(PEER, 9), &vec![0; 65_508]), Err(Error::MessageSize));
    s.close(id);
    assert_eq!(s.udp_send_to(1, &mut w, id, SockAddr::v4(PEER, 9), b"b"), Err(Error::BadSocket));
    // A new socket in the same slot is not the old one.
    let id2 = s.udp_open().unwrap();
    assert_ne!(id, id2);
    assert_eq!(s.udp_recv(id), Err(Error::BadSocket));
}

// -------------------------------------------------------- loopback ----

#[test]
fn loopback_carries_datagrams_and_echoes() {
    let (mut s, mut w) = stack(false);
    let a = s.udp_open().unwrap();
    let b = s.udp_open().unwrap();
    s.udp_bind(a, SockAddr::v4(Ipv4::LOCALHOST, 7000)).unwrap();
    let bp = s.udp_bind(b, SockAddr::v4(Ipv4::UNSPECIFIED, 0)).unwrap().port;
    let big = vec![0x5A; 60_000];
    s.udp_send_to(1, &mut w, b, SockAddr::v4(Ipv4::LOCALHOST, 7000), &big).unwrap();
    // Nothing happens until the stack is polled (the net thread's job):
    // a send never re-enters the stack.
    assert_eq!(s.udp_recv(a), Err(Error::WouldBlock));
    assert_eq!(s.next_deadline(), Some(0));
    s.poll(1, &mut w);
    let d = s.udp_recv(a).unwrap();
    assert_eq!((d.from, d.port, d.data.len()), (IpAddr::V4(Ipv4::LOCALHOST), bp, 60_000));
    assert!(w.take().is_empty(), "nothing on the wire");
    // Our own Ethernet address is reached through loopback too.
    let c = s.udp_open().unwrap();
    s.udp_bind(c, SockAddr::v4(ME, 7001)).unwrap();
    s.udp_send_to(2, &mut w, b, SockAddr::v4(ME, 7001), b"self").unwrap();
    s.poll(2, &mut w);
    assert_eq!(s.udp_recv(c).unwrap().from, IpAddr::V4(ME));
    // Ping 127.0.0.1 and ourselves.
    let e = s.echo_open().unwrap();
    for (dst, seq) in [(Ipv4::LOCALHOST, 1), (Ipv4::new(127, 9, 9, 9), 2), (ME, 3)] {
        s.echo_send(3, &mut w, e, IpAddr::from(dst), seq, b"ping", false).unwrap();
        s.poll(3, &mut w);
        s.poll(3, &mut w);
        assert_eq!(s.echo_recv(e), Ok(EchoEvent::Reply { from: IpAddr::V4(dst), seq, ttl: 128, data: b"ping".to_vec() }));
    }
    // A closed port on loopback: port unreachable back to the sender.
    s.udp_send_to(4, &mut w, b, SockAddr::v4(Ipv4::LOCALHOST, 9999), b"?").unwrap();
    s.poll(4, &mut w);
    s.poll(4, &mut w);
    assert_eq!(s.udp_recv(b), Err(Error::ConnectionReset { from: IpAddr::V4(Ipv4::LOCALHOST) }));
    assert!(w.take().is_empty());
}

#[test]
fn a_full_ring_drops_the_frame() {
    let (mut s, mut w) = stack(false);
    w.refuse = true;
    let id = s.udp_open().unwrap();
    s.udp_send_to(1, &mut w, id, SockAddr::v4(PEER, 9), b"x").unwrap();
    assert_eq!(s.stats.dropped(Drop::TxRefused), 1);
}

#[test]
fn link_down_takes_addresses_and_neighbours_away() {
    let (mut s, mut w) = stack(true);
    let id = s.udp_open().unwrap();
    s.udp_send_to(1, &mut w, id, SockAddr::v4(PEER, 9), b"held").unwrap();
    s.set_link(2, &mut w, IF, false);
    assert_eq!(s.stats.dropped(Drop::LinkDown), 1);
    assert_eq!(s.udp_send_to(3, &mut w, id, SockAddr::v4(PEER, 9), b"x"), Err(Error::NoRoute));
    s.receive(3, &mut w, IF, &ip_frame(OUR_MAC, PEER, ME, 1, &echo(8, 1, 1, b"")));
    w.take();
    // Up again: the static address is probed (none here) and comes back.
    s.set_link(4, &mut w, IF, true);
    s.poll(4, &mut w);
    s.add_neighbour(IF, PEER, PEER_MAC);
    s.udp_send_to(5, &mut w, id, SockAddr::v4(PEER, 9), b"x").unwrap();
    assert_eq!(seen(&w.take().pop().unwrap()).src, ME);
    assert!(s.routes().iter().any(|r| r.prefix == 0 && r.gateway == Some(PEER)));
}

#[test]
fn echo_requests_carry_the_ttl_and_source_asked_for() {
    use crate::stack::EchoOptions;
    let (mut s, mut w) = stack(false);
    let e = s.echo_open().unwrap();
    s.echo_send_with(1, &mut w, e, IpAddr::from(PEER), 3, b"ttl", EchoOptions { ttl: Some(5), df: true, src: None }).unwrap();
    let f = seen(&w.take()[0]);
    assert_eq!((f.ttl, f.df, f.src, f.dst), (5, true, ME, PEER));
    assert_eq!(f.payload[8..], *b"ttl");
    // Without options: the stack's TTL (Windows's 128).
    s.echo_send_with(2, &mut w, e, IpAddr::from(PEER), 4, b"", EchoOptions::default()).unwrap();
    let f = seen(&w.take()[0]);
    assert_eq!((f.ttl, f.df), (128, false));
    // A source that is ours is used; one that is not is refused.
    s.echo_send_with(3, &mut w, e, IpAddr::from(PEER), 5, b"", EchoOptions { src: Some(IpAddr::from(ME)), ..EchoOptions::default() }).unwrap();
    assert_eq!(seen(&w.take()[0]).src, ME);
    assert_eq!(s.echo_send_with(4, &mut w, e, IpAddr::from(PEER), 6, b"", EchoOptions { src: Some(IpAddr::from(Ipv4::new(192, 0, 2, 77))), ..EchoOptions::default() }), Err(Error::AddrNotAvailable));
    assert!(w.take().is_empty());
    // TTL 0 is not sent.
    assert_eq!(s.echo_send_with(5, &mut w, e, IpAddr::from(PEER), 7, b"", EchoOptions { ttl: Some(0), ..EchoOptions::default() }), Err(Error::Invalid));
}

// ------------------------------------------------------ review fixes ----

/// Empty datagrams cost buffer too: a flood of them cannot queue without
/// bound.
#[test]
fn empty_datagrams_are_charged_against_the_receive_buffer() {
    let (mut s, mut w) = stack(false);
    let id = s.udp_open().unwrap();
    s.udp_bind(id, SockAddr::v4(Ipv4::UNSPECIFIED, 9)).unwrap();
    let f = ip_frame(OUR_MAC, PEER, ME, 17, &udp(PEER, 1, ME, 9, &[]));
    for _ in 0..10_000 {
        s.receive(1, &mut w, IF, &f);
    }
    assert!(s.stats.dropped(Drop::UdpBufferFull) > 0);
    assert_eq!(s.udp_queued(id), Ok(0));
    let mut n = 0;
    while s.udp_recv(id).is_ok() {
        n += 1;
    }
    // Each counts as its record.
    assert_eq!(n, 65_536 / crate::stack::DATAGRAM_COST);
    // The largest datagram fits an empty buffer, and a second one behind
    // it, which is just below the limit; a third does not (as on Windows,
    // whose default buffer is 64 KiB too).
    let data = vec![5u8; 65_507];
    let mut w2 = w;
    for _ in 0..3 {
        let _ = s.udp_send_to(2, &mut w2, id, SockAddr::v4(Ipv4::LOCALHOST, 9), &data);
        s.poll(3, &mut w2);
    }
    assert_eq!(s.udp_recv(id).map(|d| d.data.len()), Ok(65_507));
    assert_eq!(s.udp_recv(id).map(|d| d.data.len()), Ok(65_507));
    assert!(s.udp_recv(id).is_err());
}

/// An ARP probe (sender 0.0.0.0, RFC 5227) for an address we hold is
/// answered, so the prober finds it taken.
#[test]
fn an_arp_probe_for_our_address_is_answered() {
    let (mut s, mut w) = stack(true);
    s.receive(1, &mut w, IF, &eth(BCAST, OTHER_MAC, 0x0806, &arp(1, OTHER_MAC, Ipv4::UNSPECIFIED, [0; 6], ME)));
    let out = w.take();
    assert_eq!(out.len(), 1);
    assert_eq!(seen_arp(&out[0]), (2, OUR_MAC, ME, OTHER_MAC, Ipv4::UNSPECIFIED));
    assert!(s.interface(IF).unwrap().arp.get(Ipv4::UNSPECIFIED).is_none());
    // A probe for another address: nothing.
    s.receive(2, &mut w, IF, &eth(BCAST, OTHER_MAC, 0x0806, &arp(1, OTHER_MAC, Ipv4::UNSPECIFIED, [0; 6], Ipv4::new(192, 0, 2, 77))));
    assert!(w.take().is_empty());
}

/// A second address added by hand without a gateway keeps the default
/// route the first one brought.
#[test]
fn a_second_address_keeps_the_gateway() {
    let mut s = Stack::new([7; 32], timing());
    let mut w = Wire::default();
    s.add_ethernet(IF, OUR_MAC, true);
    s.add_address(0, IF, ME, 24, Some(PEER)).unwrap();
    s.add_address(0, IF, Ipv4::new(198, 51, 100, 7), 24, None).unwrap();
    for t in 0..20 {
        s.poll(t * 1_000_000, &mut w);
    }
    assert!(s.routes().iter().any(|r| r.prefix == 0 && r.iface == IF && r.gateway == Some(PEER)), "routes: {:?}", s.routes());
}

/// Multicast goes to the group's MAC (01:00:5e and its low 23 bits, RFC
/// 1112 6.4), not to the gateway, with a TTL of 1, and needs no
/// SO_BROADCAST.
#[test]
fn multicast_goes_to_the_groups_mac_without_so_broadcast() {
    let (mut s, mut w) = stack(false);
    let id = s.udp_open().unwrap();
    let ssdp = SockAddr::v4(Ipv4::new(239, 255, 255, 250), 1900);
    assert_eq!(s.udp_send_to(1, &mut w, id, ssdp, b"M-SEARCH"), Ok(8));
    let f = w.take();
    assert_eq!(f.len(), 1);
    let x = seen(&f[0]);
    assert_eq!((x.dst_mac, x.dst), ([0x01, 0x00, 0x5e, 0x7f, 0xff, 0xfa], ssdp.addr.v4().unwrap()));
    // A multicast TTL of 1 (RFC 1112 6.1; IP_MULTICAST_TTL's default).
    assert_eq!(x.ttl, 1);
    // The limited broadcast still needs it.
    assert_eq!(s.udp_send_to(1, &mut w, id, SockAddr::v4(Ipv4::BROADCAST, 9), b"x"), Err(Error::Access));
}

/// No ICMP error about a datagram from a subnet's broadcast address (RFC
/// 1122 3.2.2).
#[test]
fn no_icmp_error_to_a_subnet_broadcast_source() {
    let (mut s, mut w) = stack(false);
    // A header with a bad option (length 0) from 192.0.2.255.
    let src = Ipv4::new(192, 0, 2, 255);
    let mut p = vec![0x46, 0, 0, 32, 0, 1, 0, 0, 64, 17, 0, 0];
    p.extend_from_slice(&src.0);
    p.extend_from_slice(&ME.0);
    p.extend_from_slice(&[7, 0, 0, 0]);
    p.extend_from_slice(&[0; 8]);
    let c = csum(&p[..24]);
    p[10..12].copy_from_slice(&c.to_be_bytes());
    s.receive(1, &mut w, IF, &eth(OUR_MAC, PEER_MAC, 0x0800, &p));
    assert!(w.take().is_empty());
}

/// Two listeners sharing a port (SO_REUSEADDR): closing one leaves the
/// other listening.
#[test]
fn closing_one_of_two_shared_listeners_leaves_the_other() {
    let (mut s, mut w) = stack(false);
    let a = s.tcp_open().unwrap();
    let b = s.tcp_open().unwrap();
    for id in [a, b] {
        s.set_share(id, crate::stack::Share { reuse: true, exclusive: false }).unwrap();
        s.tcp_bind(id, SockAddr::v4(Ipv4::UNSPECIFIED, 80)).unwrap();
        s.tcp_listen(id, 5).unwrap();
    }
    s.close(b);
    s.poll(1, &mut w);
    w.take();
    s.receive(2, &mut w, IF, &ip_frame(OUR_MAC, PEER, ME, 6, &tcp(PEER, 4000, ME, 80, 1000, 0, F_SYN, 65535, &[], &[])));
    let out = w.take();
    assert_eq!(out.len(), 1);
    assert_eq!(seen_tcp(&out[0]).flags, F_SYN | F_ACK);
    assert_eq!(s.stats.dropped(Drop::TcpNoSocket), 0);
}

/// Echo replies kept for an echo socket are bounded in bytes too, as a
/// UDP socket's datagrams are.
#[test]
fn echo_replies_kept_are_bounded_in_bytes() {
    let (mut s, mut w) = stack(false);
    let e = s.echo_open().unwrap();
    let ident = s.echo_ident(e).unwrap();
    let data = [7u8; 1400];
    for k in 0..64 {
        s.receive(1, &mut w, IF, &ip_frame(OUR_MAC, PEER, ME, 1, &echo(0, ident, k, &data)));
    }
    let mut n = 0;
    while s.echo_recv(e).is_ok() {
        n += 1;
    }
    assert_eq!(n, 65_536 / (1400 + crate::stack::DATAGRAM_COST));
}
