//! What the kernel's AFD endpoints (Phase 6 piece 5) need of the stack's
//! sockets, on the loopback interface: Windows's rules for sharing an
//! address and port (SO_REUSEADDR, SO_EXCLUSIVEADDRUSE, measured by
//! `win/tests/c/sockopt.c`), the list of sockets whose state changed,
//! MSG_PEEK on TCP and UDP, one ICMP error reported for each message,
//! datagrams sent to port 0, and SO_RCVBUF on UDP sockets (measured by
//! `win/tests/c/sockudp.c`).

use super::Wire;
use crate::addr::{IpAddr, Ipv4, Ipv6, SockAddr};
use crate::stack::{DATAGRAM_COST, Error, Family, Share, SocketId, Stack, Timing, UDP_RCVBUF_MAX, udp_memory};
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
            let port = s.udp_bind(a, SockAddr::v4(LO, 0)).unwrap().port;
            assert_eq!(s.udp_bind(b, SockAddr::v4(LO, port)).err(), *want, "UDP {m1} then {m2}");
            s.close(a);
            s.close(b);
        }
    }
    // A socket's own binding is not a conflict, and another port is free.
    let a = s.udp_open().unwrap();
    let port = s.udp_bind(a, SockAddr::v4(LO, 0)).unwrap().port;
    let b = s.udp_open().unwrap();
    assert!(s.udp_bind(b, SockAddr::v4(LO, if port == 65_535 { 65_534 } else { port + 1 })).is_ok());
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
    let port = s.udp_bind(u, SockAddr::v4(LO, 0)).unwrap().port;
    let v = s.udp_open().unwrap();
    s.udp_send_to(now, &mut w, v, SockAddr::v4(LO, port), b"dgram").unwrap();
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
        let p = s.udp_bind(u, SockAddr::v4(LO, 0)).unwrap().port;
        socks.push((u, p));
        if socks.len() == 1000 {
            break;
        }
    }
    let tx = s.udp_open().unwrap();
    // Fewer than the limit (the socket table holds 1,024): each is listed.
    for (_, p) in &socks {
        s.udp_send_to(now, &mut w, tx, SockAddr::v4(LO, *p), b"x").unwrap();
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
    let port = s.udp_bind(u, SockAddr::v4(LO, 0)).unwrap().port;
    assert_eq!(s.udp_peek(u), Err(Error::WouldBlock));
    s.udp_send_to(now, &mut w, c, SockAddr::v4(LO, 9), b"").unwrap_err();
    let v = s.udp_open().unwrap();
    s.udp_send_to(now, &mut w, v, SockAddr::v4(LO, port), b"one").unwrap();
    s.udp_send_to(now, &mut w, v, SockAddr::v4(LO, port), b"three").unwrap();
    settle(&mut s, &mut w, &mut now);
    assert_eq!(s.udp_queued(u), Ok(8));
    assert_eq!(s.udp_peek(u).unwrap().data, b"one");
    assert_eq!(s.udp_peek(u).unwrap().data, b"one");
    assert_eq!(s.udp_recv(u).unwrap().data, b"one");
    assert_eq!(s.udp_queued(u), Ok(5));
}

/// Sends `n` datagrams of `size` bytes to `to` and lets them arrive.
fn burst(s: &mut Stack, w: &mut Wire, now: &mut u64, tx: SocketId, to: SockAddr, n: usize, size: usize) {
    let data = vec![1u8; size];
    for _ in 0..n {
        assert_eq!(s.udp_send_to(*now, w, tx, to, &data), Ok(size));
        settle(s, w, now);
    }
}

/// Receives all there is: how many, and whether each was `size` bytes.
fn drain(s: &mut Stack, id: SocketId, size: usize) -> usize {
    let mut n = 0;
    while let Ok(d) = s.udp_recv(id) {
        assert_eq!(d.data.len(), size);
        n += 1;
    }
    n
}

#[test]
fn each_udp_socket_has_its_own_receive_buffer() {
    for (family, lo) in [(Family::V4, IpAddr::V4(LO)), (Family::V6 { only: true }, IpAddr::V6(Ipv6::LOCALHOST))] {
        let (mut s, mut w, mut now) = (Stack::new([5; 32], Timing::default()), Wire::default(), 1);
        let tx = s.udp_open_in(family).unwrap();
        // The buffer, datagrams sent and their size, and how many Windows
        // keeps; set before the bind and after it.
        for (buf, sent, size, kept) in [(65_536, 100, 1000, 66), (0, 5, 1000, 1), (0, 3, 65_507, 1), (1, 5, 100, 1), (1000, 40, 100, 10), (1023, 40, 100, 11), (4096, 20, 1000, 5), (4096, 3, 65_507, 1), (200_000, 250, 1000, 200), (65_536, 3000, 32, 2048), (1 << 20, 12_000, 100, 10_486)] {
            for before in [true, false] {
                let u = s.udp_open_in(family).unwrap();
                if before {
                    s.udp_set_rcvbuf(u, buf).unwrap();
                }
                let to = s.udp_bind(u, SockAddr { addr: lo, port: 0 }).unwrap();
                if !before {
                    s.udp_set_rcvbuf(u, buf).unwrap();
                }
                burst(&mut s, &mut w, &mut now, tx, to, sent, size);
                assert!(s.udp_held(u).unwrap() <= udp_memory(buf));
                assert_eq!(drain(&mut s, u, size), kept, "{family:?}: SO_RCVBUF {buf}, {sent} of {size}, before the bind {before}");
                s.close(u);
            }
        }
        // Another socket's is what it was.
        let u = s.udp_open_in(family).unwrap();
        let to = s.udp_bind(u, SockAddr { addr: lo, port: 0 }).unwrap();
        burst(&mut s, &mut w, &mut now, tx, to, 100, 1000);
        assert_eq!(drain(&mut s, u, 1000), 66);
    }
}

#[test]
fn a_smaller_receive_buffer_drops_nothing_queued() {
    let (mut s, mut w, mut now) = (Stack::new([6; 32], Timing::default()), Wire::default(), 1);
    let (u, tx) = (s.udp_open().unwrap(), s.udp_open().unwrap());
    let to = s.udp_bind(u, SockAddr::v4(LO, 0)).unwrap();
    burst(&mut s, &mut w, &mut now, tx, to, 20, 1000);
    s.udp_set_rcvbuf(u, 2000).unwrap();
    // Too much is held for another, until enough was received.
    burst(&mut s, &mut w, &mut now, tx, to, 1, 1000);
    assert_eq!(s.udp_held(u), Ok(20 * (1000 + DATAGRAM_COST)));
    for _ in 0..19 {
        s.udp_recv(u).unwrap();
    }
    burst(&mut s, &mut w, &mut now, tx, to, 5, 1000);
    assert_eq!(drain(&mut s, u, 1000), 2);
}

#[test]
fn a_hostile_receive_buffer_is_bounded() {
    let (mut s, mut w, mut now) = (Stack::new([8; 32], Timing::default()), Wire::default(), 1);
    let (u, tx) = (s.udp_open().unwrap(), s.udp_open().unwrap());
    let to = s.udp_bind(u, SockAddr::v4(LO, 0)).unwrap();
    s.udp_set_rcvbuf(u, usize::MAX).unwrap();
    s.udp_set_waiting(u, usize::MAX).unwrap();
    assert_eq!(udp_memory(usize::MAX), udp_memory(UDP_RCVBUF_MAX));
    burst(&mut s, &mut w, &mut now, tx, to, 140, 65_507);
    assert!(s.udp_held(u).unwrap() <= udp_memory(UDP_RCVBUF_MAX));
    assert_eq!(drain(&mut s, u, 65_507), udp_memory(UDP_RCVBUF_MAX) / (65_507 + DATAGRAM_COST));
    // The smallest datagrams cost their records.
    burst(&mut s, &mut w, &mut now, tx, to, 140_000, 1);
    assert_eq!(drain(&mut s, u, 1), udp_memory(UDP_RCVBUF_MAX) / (1 + DATAGRAM_COST));
}

#[test]
fn datagrams_for_waiting_receives_do_not_fill_the_buffer() {
    let (mut s, mut w, mut now) = (Stack::new([9; 32], Timing::default()), Wire::default(), 1);
    let (u, tx) = (s.udp_open().unwrap(), s.udp_open().unwrap());
    let to = s.udp_bind(u, SockAddr::v4(LO, 0)).unwrap();
    s.udp_set_rcvbuf(u, 0).unwrap();
    s.udp_set_waiting(u, 4).unwrap();
    // Four for the receives that wait, one more into the empty buffer;
    // however large they are, and however many wait.
    for (waiting, sent, size, kept) in [(4, 7, 1000, 5), (4, 7, 60_000, 5), (128, 64, 1400, 64), (64, 70, 60_000, 65)] {
        s.udp_set_waiting(u, waiting).unwrap();
        burst(&mut s, &mut w, &mut now, tx, to, sent, size);
        assert_eq!(drain(&mut s, u, size), kept, "{waiting} receives wait, {sent} of {size}");
    }
    s.udp_set_waiting(u, 0).unwrap();
    burst(&mut s, &mut w, &mut now, tx, to, 7, 1000);
    assert_eq!(drain(&mut s, u, 1000), 1);
}

#[test]
fn receives_that_leave_their_datagrams_do_not_fill_the_queue() {
    let (mut s, mut w, mut now) = (Stack::new([10; 32], Timing::default()), Wire::default(), 1);
    let (u, tx) = (s.udp_open().unwrap(), s.udp_open().unwrap());
    let to = s.udp_bind(u, SockAddr::v4(LO, 0)).unwrap();
    s.udp_set_rcvbuf(u, 0).unwrap();
    s.udp_set_waiting(u, 64).unwrap();
    burst(&mut s, &mut w, &mut now, tx, to, 70, 60_000);
    // Sixty take theirs: the last four's and the one held stay.
    for _ in 0..60 {
        s.udp_recv(u).unwrap();
    }
    s.udp_set_waiting(u, 4).unwrap();
    assert_eq!(s.udp_queued(u), Ok(5 * 60_000));
    // The last four are cancelled: a buffer of 0 holds one.
    s.udp_set_waiting(u, 0).unwrap();
    assert_eq!(s.udp_held(u), Ok(60_000 + DATAGRAM_COST));
    assert_eq!(drain(&mut s, u, 60_000), 1);
}

#[test]
fn each_icmp_error_is_reported_once_and_port_zero_can_be_sent_to() {
    let (mut s, mut w, mut now) = (Stack::new([4; 32], Timing::default()), Wire::default(), 1);
    let u = s.udp_open().unwrap();
    s.udp_bind(u, SockAddr::v4(LO, 0)).unwrap();
    let gone = s.udp_open().unwrap();
    let closed = s.udp_bind(gone, SockAddr::v4(LO, 0)).unwrap().port;
    s.close(gone);
    s.udp_send_to(now, &mut w, u, SockAddr::v4(LO, closed), b"lost").unwrap();
    s.udp_send_to(now, &mut w, u, SockAddr::v4(LO, closed), b"lost").unwrap();
    settle(&mut s, &mut w, &mut now);
    assert!(matches!(s.udp_recv(u), Err(Error::ConnectionReset { .. })));
    assert!(matches!(s.udp_recv(u), Err(Error::ConnectionReset { .. })));
    assert_eq!(s.udp_recv(u), Err(Error::WouldBlock));
    // Port 0: sent, and nobody has it.
    assert_eq!(s.udp_send_to(now, &mut w, u, SockAddr::v4(LO, 0), b"zero"), Ok(4));
    settle(&mut s, &mut w, &mut now);
    assert!(matches!(s.udp_recv(u), Err(Error::ConnectionReset { .. })));
    // A connected socket forgets its peer.
    s.udp_connect(u, SockAddr::v4(LO, 9)).unwrap();
    assert_eq!(s.udp_remote(u), Ok(Some(SockAddr::v4(LO, 9))));
    s.udp_disconnect(u).unwrap();
    assert_eq!(s.udp_remote(u), Ok(None));
}

/// Piece 7 found it: a listener closed after its server closed a
/// connection first (that connection now in TIME-WAIT) can be opened again
/// on the same port, as on Windows; a connection still open keeps the port,
/// one in TIME-WAIT does not, closed or not.
#[test]
fn a_listener_binds_beside_a_connection_in_time_wait() {
    let (mut s, mut w, mut now) = (Stack::new([5; 32], Timing::default()), Wire::default(), 1);
    let l = s.tcp_open().unwrap();
    let at = s.tcp_bind(l, SockAddr::v4(LO, 0)).unwrap();
    s.tcp_listen(l, 5).unwrap();
    let c = s.tcp_open().unwrap();
    s.tcp_connect(now, &mut w, c, at).unwrap();
    settle(&mut s, &mut w, &mut now);
    let (d, _) = s.tcp_accept(l).unwrap();
    s.close(l);
    // The accepted connection, open, still holds the port.
    let again = s.tcp_open().unwrap();
    assert_eq!(s.tcp_bind(again, at), Err(Error::AddrInUse));
    s.close(again);
    // The server closes first, then the client: the server's side waits
    // in TIME-WAIT, closed by its program.
    s.tcp_close(now, &mut w, d).unwrap();
    settle(&mut s, &mut w, &mut now);
    s.tcp_close(now, &mut w, c).unwrap();
    settle(&mut s, &mut w, &mut now);
    let waiting = s.tcp_sockets().into_iter().filter(|t| t.local == Some(at)).collect::<Vec<_>>();
    assert_eq!(waiting.len(), 1);
    assert!(waiting[0].orphan && waiting[0].state == State::TimeWait);
    // A new listener on the same port works.
    let l2 = s.tcp_open().unwrap();
    assert_eq!(s.tcp_bind(l2, at), Ok(at));
    s.tcp_listen(l2, 5).unwrap();
    let c2 = s.tcp_open().unwrap();
    s.tcp_connect(now, &mut w, c2, at).unwrap();
    settle(&mut s, &mut w, &mut now);
    assert!(s.tcp_accept(l2).is_ok());
    // A connection in TIME-WAIT that its program has not closed does not
    // hold its port either (measured on Windows 11: bind succeeds).
    let c3 = s.tcp_open().unwrap();
    let from = s.tcp_bind(c3, SockAddr::v4(LO, 0)).unwrap();
    s.tcp_connect(now, &mut w, c3, at).unwrap();
    settle(&mut s, &mut w, &mut now);
    let (d3, _) = s.tcp_accept(l2).unwrap();
    s.tcp_shutdown(now, &mut w, c3).unwrap();
    settle(&mut s, &mut w, &mut now);
    s.tcp_shutdown(now, &mut w, d3).unwrap();
    settle(&mut s, &mut w, &mut now);
    assert_eq!(s.tcp_sockets().into_iter().find(|t| t.id == c3).unwrap().state, State::TimeWait);
    let other = s.tcp_open().unwrap();
    assert_eq!(s.tcp_bind(other, from), Ok(from));
}

/// Piece 11: a connection its program closed keeps being listed while it
/// finishes (FIN-WAIT, TIME-WAIT) under an id the old one recognises,
/// so the connection tables can still name its process; a socket made
/// later in the same slot is not mistaken for it.
#[test]
fn a_closed_connection_is_recognised_by_its_old_id() {
    let (mut s, mut w, mut now) = (Stack::new([5; 32], Timing::default()), Wire::default(), 1);
    let l = s.tcp_open().unwrap();
    let at = s.tcp_bind(l, SockAddr::v4(LO, 0)).unwrap();
    s.tcp_listen(l, 5).unwrap();
    let c = s.tcp_open().unwrap();
    s.tcp_connect(now, &mut w, c, at).unwrap();
    settle(&mut s, &mut w, &mut now);
    let (d, _) = s.tcp_accept(l).unwrap();
    s.tcp_close(now, &mut w, d).unwrap();
    settle(&mut s, &mut w, &mut now);
    let finishing: Vec<_> = s.tcp_sockets().into_iter().filter(|t| t.local == Some(at) && t.remote.is_some()).collect();
    assert_eq!(finishing.len(), 1);
    assert_eq!(finishing[0].state, State::FinWait2);
    assert_ne!(finishing[0].id, d);
    assert!(d.is_or_closed(finishing[0].id));
    assert!(!c.is_or_closed(finishing[0].id));
    // Both closed: the slot freed, then used again.
    s.tcp_close(now, &mut w, c).unwrap();
    settle(&mut s, &mut w, &mut now);
    s.close(l);
    for _ in 0..200 {
        now += 1_000_000;
        s.poll(now, &mut w);
    }
    let fresh: Vec<SocketId> = (0..8).map(|_| s.tcp_open().unwrap()).collect();
    assert!(fresh.iter().all(|f| !d.is_or_closed(*f)));
}

/// A connect to a port of the dynamic range at our own address must not take
/// that port for its own end: it would reach itself (TCP's simultaneous open)
/// where nobody listens. The ports are drawn at random: so often it happens.
#[test]
fn a_connect_does_not_reach_itself() {
    let mut s = Stack::new([7; 32], Timing::default());
    let (mut w, mut now) = (Wire::default(), 0);
    let to = SockAddr::v4(LO, 50_000);
    for _ in 0..100_000 {
        let c = s.tcp_open().unwrap();
        s.tcp_connect(now, &mut w, c, to).unwrap();
        assert!(s.tcp_sockets().iter().all(|t| t.local != t.remote));
        s.close(c);
        settle(&mut s, &mut w, &mut now);
    }
}
