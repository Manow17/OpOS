//! What the kernel's AFD endpoints (Phase 6 piece 5) need of the stack's
//! sockets, on the loopback interface: Windows's rules for sharing an
//! address and port (SO_REUSEADDR, SO_EXCLUSIVEADDRUSE, measured by
//! `win/tests/c/sockopt.c`), the list of sockets whose state changed,
//! MSG_PEEK on TCP and UDP, one ICMP error reported for each message, and
//! datagrams sent to port 0.

use super::Wire;
use crate::addr::{Ipv4, SockAddr};
use crate::stack::{Error, Share, SocketId, Stack, Timing};
use crate::tcp::State;

const LO: Ipv4 = Ipv4::LOCALHOST;

/// Runs the loopback queue until it is empty.
fn settle(s: &mut Stack, w: &mut Wire, now: &mut u64) {
    for _ in 0..64 {
        *now += 10;
        s.poll(*now, w);
        if s.next_deadline() != Some(0) {
            return;
        }
    }
}

fn share(m: usize) -> Share {
    Share { reuse: m == 1, exclusive: m == 2 }
}

/// Windows's answers (sockopt.c): a second bind to an address and port in
/// use, for each pair of settings (none, SO_REUSEADDR, SO_EXCLUSIVEADDRUSE).
const MATRIX: [[Option<Error>; 3]; 3] = [
    [Some(Error::AddrInUse), Some(Error::Access), Some(Error::AddrInUse)],
    [Some(Error::AddrInUse), None, Some(Error::AddrInUse)],
    [Some(Error::AddrInUse), Some(Error::Access), Some(Error::AddrInUse)],
];

#[test]
fn a_second_bind_follows_windowss_sharing_rules() {
    let mut s = Stack::new([7; 32], Timing::default());
    for (m1, row) in MATRIX.iter().enumerate() {
        for (m2, want) in row.iter().enumerate() {
            for listening in [false, true] {
                let (a, b) = (s.tcp_open().unwrap(), s.tcp_open().unwrap());
                s.set_share(a, share(m1)).unwrap();
                s.set_share(b, share(m2)).unwrap();
                let bound = s.tcp_bind(a, SockAddr::v4(LO, 0)).unwrap();
                if listening {
                    s.tcp_listen(a, 5).unwrap();
                }
                let got = s.tcp_bind(b, bound).err();
                assert_eq!(got, *want, "TCP {m1} then {m2}, listening {listening}");
                s.close(a);
                s.close(b);
                let mut w = Wire::default();
                s.poll(1, &mut w);
            }
            let (a, b) = (s.udp_open().unwrap(), s.udp_open().unwrap());
            s.set_share(a, share(m1)).unwrap();
            s.set_share(b, share(m2)).unwrap();
            let (_, port) = s.udp_bind(a, LO, 0).unwrap();
            assert_eq!(s.udp_bind(b, LO, port).err(), *want, "UDP {m1} then {m2}");
            s.close(a);
            s.close(b);
        }
    }
    // A socket's own binding is not a conflict, and another port is free.
    let a = s.udp_open().unwrap();
    let (_, port) = s.udp_bind(a, LO, 0).unwrap();
    let b = s.udp_open().unwrap();
    assert!(s.udp_bind(b, LO, if port == 65_535 { 65_534 } else { port + 1 }).is_ok());
}

#[test]
fn the_ready_list_names_the_sockets_that_changed() {
    let (mut s, mut w, mut now) = (Stack::new([1; 32], Timing::default()), Wire::default(), 1);
    let l = s.tcp_open().unwrap();
    let at = s.tcp_bind(l, SockAddr::v4(LO, 0)).unwrap();
    s.tcp_listen(l, 5).unwrap();
    let c = s.tcp_open().unwrap();
    s.take_ready();
    s.tcp_connect(now, &mut w, c, at).unwrap();
    settle(&mut s, &mut w, &mut now);
    let (ready, overflow) = s.take_ready();
    assert!(!overflow);
    assert!(ready.contains(&c), "the client is connected");
    assert!(ready.contains(&l), "the listener has one to accept");
    assert_eq!(s.tcp_state(c), Ok(State::Established));
    let (d, _) = s.tcp_accept(l).unwrap();
    assert_eq!(s.take_ready(), (Vec::new(), false), "nothing changed since");
    s.tcp_send(now, &mut w, c, b"hello").unwrap();
    settle(&mut s, &mut w, &mut now);
    let (ready, _) = s.take_ready();
    assert!(ready.contains(&d), "data came");
    assert_eq!(ready.iter().filter(|&&r| r == d).count(), 1, "listed once");

    let u = s.udp_open().unwrap();
    let (_, port) = s.udp_bind(u, LO, 0).unwrap();
    let v = s.udp_open().unwrap();
    s.udp_send_to(now, &mut w, v, LO, port, b"dgram").unwrap();
    settle(&mut s, &mut w, &mut now);
    assert!(s.has_ready());
    // Added to what the caller already holds, without repeats; the stack's
    // list is left empty.
    let mut out = vec![d, u];
    assert!(!s.take_ready_into(&mut out));
    assert_eq!(out, vec![d, u]);
    assert!(!s.has_ready());
    assert_eq!(s.take_ready(), (Vec::new(), false));
}

#[test]
fn a_thousand_sockets_that_changed_are_each_listed() {
    let (mut s, mut w, mut now) = (Stack::new([2; 32], Timing::default()), Wire::default(), 1);
    let mut socks: Vec<(SocketId, u16)> = Vec::new();
    for _ in 0..crate::stack::READY_MAX + 5 {
        let u = s.udp_open().unwrap_or_else(|_| panic!("socket {}", socks.len()));
        let (_, p) = s.udp_bind(u, LO, 0).unwrap();
        socks.push((u, p));
        if socks.len() == 1000 {
            break;
        }
    }
    let tx = s.udp_open().unwrap();
    // Fewer than the limit (the socket table holds 1,024): each is listed.
    for (_, p) in &socks {
        s.udp_send_to(now, &mut w, tx, LO, *p, b"x").unwrap();
        settle(&mut s, &mut w, &mut now);
    }
    let (ready, overflow) = s.take_ready();
    assert_eq!((ready.len(), overflow), (socks.len(), false));
}

#[test]
fn peeking_leaves_the_data() {
    let (mut s, mut w, mut now) = (Stack::new([3; 32], Timing::default()), Wire::default(), 1);
    let l = s.tcp_open().unwrap();
    let at = s.tcp_bind(l, SockAddr::v4(LO, 0)).unwrap();
    s.tcp_listen(l, 5).unwrap();
    let c = s.tcp_open().unwrap();
    s.tcp_connect(now, &mut w, c, at).unwrap();
    settle(&mut s, &mut w, &mut now);
    let (d, _) = s.tcp_accept(l).unwrap();
    s.tcp_send(now, &mut w, c, b"hello world").unwrap();
    settle(&mut s, &mut w, &mut now);
    let mut b = [0u8; 4];
    assert_eq!(s.tcp_peek(d, &mut b), Ok(4));
    assert_eq!(&b, b"hell");
    let mut b = [0u8; 64];
    assert_eq!(s.tcp_peek(d, &mut b), Ok(11));
    assert_eq!(s.tcp_recv(now, &mut w, d, &mut b), Ok(11));
    assert_eq!(&b[..11], b"hello world");
    assert_eq!(s.tcp_peek(d, &mut b), Ok(0));
    assert_eq!(s.tcp_peek(l, &mut b), Err(Error::NotConnected));

    let u = s.udp_open().unwrap();
    let (_, port) = s.udp_bind(u, LO, 0).unwrap();
    assert_eq!(s.udp_peek(u), Err(Error::WouldBlock));
    s.udp_send_to(now, &mut w, c, LO, 9, b"").unwrap_err();
    let v = s.udp_open().unwrap();
    s.udp_send_to(now, &mut w, v, LO, port, b"one").unwrap();
    s.udp_send_to(now, &mut w, v, LO, port, b"three").unwrap();
    settle(&mut s, &mut w, &mut now);
    assert_eq!(s.udp_queued(u), Ok(8));
    assert_eq!(s.udp_peek(u).unwrap().data, b"one");
    assert_eq!(s.udp_peek(u).unwrap().data, b"one");
    assert_eq!(s.udp_recv(u).unwrap().data, b"one");
    assert_eq!(s.udp_queued(u), Ok(5));
}

#[test]
fn each_icmp_error_is_reported_once_and_port_zero_can_be_sent_to() {
    let (mut s, mut w, mut now) = (Stack::new([4; 32], Timing::default()), Wire::default(), 1);
    let u = s.udp_open().unwrap();
    s.udp_bind(u, LO, 0).unwrap();
    let gone = s.udp_open().unwrap();
    let (_, closed) = s.udp_bind(gone, LO, 0).unwrap();
    s.close(gone);
    s.udp_send_to(now, &mut w, u, LO, closed, b"lost").unwrap();
    s.udp_send_to(now, &mut w, u, LO, closed, b"lost").unwrap();
    settle(&mut s, &mut w, &mut now);
    assert!(matches!(s.udp_recv(u), Err(Error::ConnectionReset { .. })));
    assert!(matches!(s.udp_recv(u), Err(Error::ConnectionReset { .. })));
    assert_eq!(s.udp_recv(u), Err(Error::WouldBlock));
    // Port 0: sent, and nobody has it.
    assert_eq!(s.udp_send_to(now, &mut w, u, LO, 0, b"zero"), Ok(4));
    settle(&mut s, &mut w, &mut now);
    assert!(matches!(s.udp_recv(u), Err(Error::ConnectionReset { .. })));
    // A connected socket forgets its peer.
    s.udp_connect(u, LO, 9).unwrap();
    assert_eq!(s.udp_remote(u), Ok(Some((LO, 9))));
    s.udp_disconnect(u).unwrap();
    assert_eq!(s.udp_remote(u), Ok(None));
}
