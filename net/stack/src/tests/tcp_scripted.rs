//! TCP segment by segment: every state of RFC 9293 and the rules for RSTs,
//! SYNs and ACKs (RFC 5961), the timers (RFC 6298, delayed ACKs, persist,
//! keep-alive, TIME-WAIT) and the windows, with the segments sent and
//! expected written out. The peer is 192.0.2.1 (these tests), we are
//! 192.0.2.15; our initial sequence number is random and read from our
//! SYN or SYN-ACK.

use super::*;
use crate::addr::SockAddr;
use crate::stack::{Drop, Error, SocketId};
use crate::tcp::{self, State};

pub(super) const PEER_PORT: u16 = 80;
pub(super) const MS: u64 = 1000;

pub(super) fn mss_opt(m: u16) -> [u8; 4] {
    let b = m.to_be_bytes();
    [2, 4, b[0], b[1]]
}

pub(super) struct H {
    pub(super) s: Stack,
    pub(super) w: Wire,
    pub(super) now: u64,
}

/// A connection the tests hold: its socket, our port, and the next
/// sequence numbers each way.
#[derive(Clone, Copy, Debug)]
pub(super) struct C {
    pub(super) id: SocketId,
    pub(super) port: u16,
    /// Our next sequence number (what the peer acknowledges).
    pub(super) us: u32,
}

impl H {
    pub(super) fn new() -> H {
        H::with(|_| {})
    }

    pub(super) fn with(f: impl FnOnce(&mut tcp::Timing)) -> H {
        let (mut s, w) = stack(false);
        f(&mut s.timing.tcp);
        H { s, w, now: 0 }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn seg(&mut self, sport: u16, dport: u16, seq: u32, ack: u32, flags: u8, win: u16, opts: &[u8], data: &[u8]) {
        let p = tcp(PEER, sport, ME, dport, seq, ack, flags, win, opts, data);
        let f = ip_frame(OUR_MAC, PEER, ME, 6, &p);
        self.s.receive(self.now, &mut self.w, IF, &f);
    }

    /// A segment from the peer on connection `c`.
    pub(super) fn to(&mut self, c: &C, seq: u32, ack: u32, flags: u8, win: u16, data: &[u8]) {
        self.seg(PEER_PORT, c.port, seq, ack, flags, win, &[], data);
    }

    pub(super) fn out(&mut self) -> Vec<TcpSeen> {
        self.w.take().iter().map(|f| seen_tcp(f)).collect()
    }

    pub(super) fn one(&mut self) -> TcpSeen {
        let v = self.out();
        assert_eq!(v.len(), 1, "expected one segment: {v:#?}");
        v.into_iter().next().unwrap()
    }

    pub(super) fn none(&mut self) {
        let v = self.out();
        assert!(v.is_empty(), "expected nothing: {v:#?}");
    }

    /// Runs the stack's timers up to `t`.
    pub(super) fn run_to(&mut self, t: u64) {
        while let Some(d) = self.s.next_deadline() {
            if d > t {
                break;
            }
            self.now = self.now.max(d);
            self.s.poll(self.now, &mut self.w);
        }
        self.now = t;
        self.s.poll(t, &mut self.w);
    }

    pub(super) fn after(&mut self, us: u64) {
        let t = self.now + us;
        self.run_to(t);
    }

    pub(super) fn state(&mut self, c: &C) -> State {
        self.s.tcp_state(c.id).unwrap()
    }

    /// Connects to the peer's port 80; returns the socket and our SYN.
    pub(super) fn connect(&mut self) -> (SocketId, TcpSeen) {
        let id = self.s.tcp_open().unwrap();
        self.s.tcp_connect(self.now, &mut self.w, id, SockAddr::v4(PEER, PEER_PORT)).unwrap();
        let syn = self.one();
        (id, syn)
    }

    /// An active open answered by a SYN-ACK from `iss` with `win` and an
    /// MSS option of 1460.
    pub(super) fn active(&mut self, iss: u32, win: u16) -> C {
        let (id, syn) = self.connect();
        self.seg(PEER_PORT, syn.sport, iss, syn.seq.wrapping_add(1), F_SYN | F_ACK, win, &mss_opt(1460), &[]);
        let ack = self.one();
        assert_eq!((ack.flags, ack.seq, ack.ack), (F_ACK, syn.seq.wrapping_add(1), iss.wrapping_add(1)));
        let c = C { id, port: syn.sport, us: syn.seq.wrapping_add(1) };
        assert_eq!(self.state(&c), State::Established);
        c
    }

    /// A listener on port 7 that accepts a connection from the peer's
    /// port 80, whose SYN starts at `iss`.
    pub(super) fn passive(&mut self, iss: u32, win: u16) -> (SocketId, C) {
        let l = self.s.tcp_open().unwrap();
        self.s.tcp_bind(l, SockAddr::v4(Ipv4::UNSPECIFIED, 7)).unwrap();
        self.s.tcp_listen(l, 5).unwrap();
        self.seg(PEER_PORT, 7, iss, 0, F_SYN, win, &mss_opt(1460), &[]);
        let sa = self.one();
        assert_eq!((sa.flags, sa.ack, sa.mss), (F_SYN | F_ACK, iss.wrapping_add(1), Some(1460)));
        self.seg(PEER_PORT, 7, iss.wrapping_add(1), sa.seq.wrapping_add(1), F_ACK, win, &[], &[]);
        self.none();
        let (id, from) = self.s.tcp_accept(l).unwrap();
        assert_eq!(from, SockAddr::v4(PEER, PEER_PORT));
        let c = C { id, port: 7, us: sa.seq.wrapping_add(1) };
        assert_eq!(self.state(&c), State::Established);
        (l, c)
    }

    pub(super) fn send(&mut self, c: &C, data: &[u8]) -> usize {
        self.s.tcp_send(self.now, &mut self.w, c.id, data).unwrap()
    }

    pub(super) fn recv(&mut self, c: &C) -> Result<Vec<u8>, Error> {
        let mut b = vec![0u8; 70_000];
        let n = self.s.tcp_recv(self.now, &mut self.w, c.id, &mut b)?;
        b.truncate(n);
        Ok(b)
    }

    /// TCP connections the stack still has (closed sockets finishing too).
    pub(super) fn listed(&self) -> usize {
        self.s.tcp_sockets().len()
    }
}

// ------------------------------------------------------------ opening ----

#[test]
fn active_open_sends_a_syn_with_the_mss_and_a_dynamic_port() {
    let mut h = H::new();
    let (id, syn) = h.connect();
    assert_eq!((syn.src, syn.dst, syn.dport, syn.flags, syn.ack, syn.win, syn.mss), (ME, PEER, 80, F_SYN, 0, 65_535, Some(1460)));
    assert!((49152..=65535).contains(&syn.sport), "port {}", syn.sport);
    assert!(syn.data.is_empty());
    assert_eq!(h.s.tcp_state(id).unwrap(), State::SynSent);
    // A second connection gets another port and another ISN.
    let (_, syn2) = h.connect();
    assert_ne!(syn.sport, syn2.sport);
    assert_ne!(syn.seq, syn2.seq);
}

#[test]
fn active_open_then_active_close_through_time_wait() {
    let mut h = H::new();
    let c = h.active(1000, 8192);
    assert_eq!(h.send(&c, b"hello"), 5);
    let d = h.one();
    assert_eq!((d.seq, d.ack, d.flags, d.data.as_slice()), (c.us, 1001, F_ACK | F_PSH, &b"hello"[..]));
    h.to(&c, 1001, c.us + 5, F_ACK, 8192, &[]);
    h.none();
    h.s.tcp_close(h.now, &mut h.w, c.id).unwrap();
    let fin = h.one();
    assert_eq!((fin.seq, fin.ack, fin.flags), (c.us + 5, 1001, F_FIN | F_ACK));
    // The handle is gone; the connection goes on.
    assert_eq!(h.s.tcp_state(c.id), Err(Error::BadSocket));
    assert_eq!(h.s.tcp_sockets()[0].state, State::FinWait1);
    h.to(&c, 1001, c.us + 6, F_ACK, 8192, &[]);
    h.none();
    assert_eq!(h.s.tcp_sockets()[0].state, State::FinWait2);
    h.to(&c, 1001, c.us + 6, F_FIN | F_ACK, 8192, &[]);
    let a = h.one();
    assert_eq!((a.seq, a.ack, a.flags), (c.us + 6, 1002, F_ACK));
    assert_eq!(h.s.tcp_sockets()[0].state, State::TimeWait);
    // 2 MSL: Windows's 120 s.
    h.after(120_000 * MS - 1);
    assert_eq!(h.listed(), 1);
    h.after(1);
    assert_eq!(h.listed(), 0);
    h.none();
}

#[test]
fn passive_open_then_passive_close() {
    let mut h = H::new();
    let (l, c) = h.passive(5000, 4096);
    assert_eq!(h.s.tcp_accept(l), Err(Error::WouldBlock));
    // One segment: the ACK is delayed 40 ms.
    h.to(&c, 5001, c.us, F_ACK | F_PSH, 4096, b"abc");
    h.none();
    h.after(40 * MS - 1);
    h.none();
    h.after(1);
    let a = h.one();
    assert_eq!((a.seq, a.ack, a.flags, a.win), (c.us, 5004, F_ACK, 65_535 - 3));
    // The FIN is acknowledged at once.
    h.to(&c, 5004, c.us, F_FIN | F_ACK, 4096, &[]);
    let a = h.one();
    assert_eq!((a.ack, a.flags), (5005, F_ACK));
    assert_eq!(h.state(&c), State::CloseWait);
    assert_eq!(h.recv(&c).unwrap(), b"abc");
    assert_eq!(h.recv(&c).unwrap(), b"");
    h.s.tcp_shutdown(h.now, &mut h.w, c.id).unwrap();
    let fin = h.one();
    assert_eq!((fin.seq, fin.ack, fin.flags), (c.us, 5005, F_FIN | F_ACK));
    assert_eq!(h.state(&c), State::LastAck);
    h.to(&c, 5005, c.us + 1, F_ACK, 4096, &[]);
    assert_eq!(h.state(&c), State::Closed);
    h.none();
    h.s.tcp_close(h.now, &mut h.w, c.id).unwrap();
    assert_eq!(h.listed(), 1, "only the listener is left");
}

#[test]
fn a_closed_port_answers_with_resets() {
    let mut h = H::new();
    h.seg(4000, 81, 777, 0, F_SYN, 1000, &[], &[]);
    let r = h.one();
    assert_eq!((r.sport, r.dport, r.seq, r.ack, r.flags, r.win), (81, 4000, 0, 778, F_RST | F_ACK, 0));
    // With data and a FIN the ACK covers them.
    h.seg(4000, 81, 777, 0, F_FIN, 1000, &[], b"xyz");
    assert_eq!(h.one().ack, 777 + 4);
    // An ACK draws <SEQ=SEG.ACK><CTL=RST>.
    h.seg(4000, 81, 777, 0xDEAD_BEEF, F_ACK, 1000, &[], &[]);
    let r = h.one();
    assert_eq!((r.seq, r.ack, r.flags), (0xDEAD_BEEF, 0, F_RST));
    // A RST draws nothing.
    h.seg(4000, 81, 777, 0, F_RST, 0, &[], &[]);
    h.none();
    assert_eq!(h.s.stats.dropped(Drop::TcpNoSocket), 4);
}

#[test]
fn simultaneous_open() {
    let mut h = H::new();
    let (id, syn) = h.connect();
    // Their SYN crosses ours: SYN-RECEIVED, our SYN again with an ACK.
    h.seg(PEER_PORT, syn.sport, 7000, 0, F_SYN, 2000, &mss_opt(1000), &[]);
    let sa = h.one();
    assert_eq!((sa.seq, sa.ack, sa.flags, sa.mss), (syn.seq, 7001, F_SYN | F_ACK, Some(1460)));
    assert_eq!(h.s.tcp_state(id).unwrap(), State::SynReceived);
    // Their SYN-ACK: established, nothing more to say.
    h.seg(PEER_PORT, syn.sport, 7000, syn.seq + 1, F_SYN | F_ACK, 2000, &mss_opt(1000), &[]);
    h.none();
    assert_eq!(h.s.tcp_state(id).unwrap(), State::Established);
    assert_eq!(h.s.tcp_info(id).unwrap().mss, 1000);
}

#[test]
fn a_retransmitted_syn_in_syn_received_gets_the_syn_ack_again() {
    let mut h = H::new();
    let l = h.s.tcp_open().unwrap();
    h.s.tcp_bind(l, SockAddr::v4(ME, 7)).unwrap();
    h.s.tcp_listen(l, 1).unwrap();
    h.seg(PEER_PORT, 7, 100, 0, F_SYN, 1000, &[], &[]);
    let sa = h.one();
    h.seg(PEER_PORT, 7, 100, 0, F_SYN, 1000, &[], &[]);
    assert_eq!(h.one(), sa);
    // No MSS option: 536 (RFC 9293 3.7.1).
    h.seg(PEER_PORT, 7, 101, sa.seq + 1, F_ACK, 1000, &[], &[]);
    let (id, _) = h.s.tcp_accept(l).unwrap();
    assert_eq!(h.s.tcp_info(id).unwrap().mss, 536);
}

#[test]
fn simultaneous_close() {
    let mut h = H::new();
    let c = h.active(1000, 8192);
    h.s.tcp_shutdown(h.now, &mut h.w, c.id).unwrap();
    let fin = h.one();
    assert_eq!((fin.seq, fin.flags), (c.us, F_FIN | F_ACK));
    // Their FIN crosses ours (it does not acknowledge ours).
    h.to(&c, 1001, c.us, F_FIN | F_ACK, 8192, &[]);
    let a = h.one();
    assert_eq!((a.seq, a.ack, a.flags), (c.us + 1, 1002, F_ACK));
    assert_eq!(h.state(&c), State::Closing);
    h.to(&c, 1002, c.us + 1, F_ACK, 8192, &[]);
    h.none();
    assert_eq!(h.state(&c), State::TimeWait);
    // A retransmitted FIN in TIME-WAIT is acknowledged and restarts 2 MSL.
    h.after(100_000 * MS);
    h.to(&c, 1001, c.us + 1, F_FIN | F_ACK, 8192, &[]);
    let a = h.one();
    assert_eq!((a.ack, a.flags), (1002, F_ACK));
    h.after(119_000 * MS);
    assert_eq!(h.state(&c), State::TimeWait);
    h.after(1_000 * MS);
    assert_eq!(h.state(&c), State::Closed);
    assert_eq!(h.recv(&c).unwrap(), b"", "the stream ended normally");
}

// -------------------------------------------------- RSTs, SYNs, ACKs ----

#[test]
fn rsts_out_of_window_in_window_and_exact() {
    let mut h = H::new();
    let c = h.active(1000, 8192);
    // Outside the window: dropped silently.
    h.to(&c, 1001 + 70_000, 0, F_RST, 0, &[]);
    h.to(&c, 1000, 0, F_RST, 0, &[]);
    h.none();
    assert_eq!(h.state(&c), State::Established);
    // In the window but not exact: a challenge ACK.
    h.to(&c, 1001 + 10, 0, F_RST, 0, &[]);
    let a = h.one();
    assert_eq!((a.seq, a.ack, a.flags), (c.us, 1001, F_ACK));
    assert_eq!(h.state(&c), State::Established);
    // Exact: reset.
    h.to(&c, 1001, 0, F_RST, 0, &[]);
    h.none();
    assert_eq!(h.state(&c), State::Closed);
    assert_eq!(h.recv(&c), Err(Error::Reset));
    assert_eq!(h.s.tcp_send(h.now, &mut h.w, c.id, b"x"), Err(Error::Reset));
    assert_eq!(h.s.stats.tcp.resets_in, 1);
}

#[test]
fn a_syn_in_a_synchronized_state_draws_challenge_acks_within_the_limit() {
    let mut h = H::new();
    let c = h.active(1000, 8192);
    // In the window or not (RFC 5961 4.2): a challenge ACK, never a reset.
    for k in 0..12u32 {
        h.to(&c, 1001 + k * 100, 0, F_SYN, 8192, &[]);
    }
    let acks = h.out();
    assert_eq!(acks.len(), 10, "ten in five seconds");
    assert!(acks.iter().all(|a| (a.seq, a.ack, a.flags) == (c.us, 1001, F_ACK)));
    assert_eq!(h.s.stats.tcp.challenge_limited, 2);
    assert_eq!(h.state(&c), State::Established);
    h.after(500 * MS);
    h.to(&c, 1001, 0, F_SYN, 8192, &[]);
    assert_eq!(h.out().len(), 1);
}

#[test]
fn acks_of_unsent_data_and_very_old_acks_are_challenged_and_dropped() {
    let mut h = H::new();
    let c = h.active(1000, 8192);
    // An ACK of data never sent: an ACK back, and the data in it is not
    // taken.
    h.to(&c, 1001, c.us + 5, F_ACK, 8192, b"zzz");
    let a = h.one();
    assert_eq!((a.seq, a.ack), (c.us, 1001));
    assert_eq!(h.recv(&c), Err(Error::WouldBlock));
    // Older than SND.UNA - MAX.SND.WND: the same.
    h.to(&c, 1001, c.us.wrapping_sub(9000), F_ACK, 8192, b"zzz");
    assert_eq!(h.one().ack, 1001);
    assert_eq!(h.recv(&c), Err(Error::WouldBlock));
    // Old, but within the window: the data is taken.
    h.to(&c, 1001, c.us.wrapping_sub(100), F_ACK | F_PSH, 8192, b"ok");
    h.after(40 * MS);
    assert_eq!(h.one().ack, 1003);
    assert_eq!(h.recv(&c).unwrap(), b"ok");
}

#[test]
fn a_segment_without_ack_is_dropped() {
    let mut h = H::new();
    let c = h.active(1000, 8192);
    h.to(&c, 1001, 0, F_PSH, 8192, b"no ack");
    h.none();
    assert_eq!(h.recv(&c), Err(Error::WouldBlock));
}

#[test]
fn unacceptable_sequence_numbers_draw_an_ack() {
    let mut h = H::new();
    let c = h.active(1000, 8192);
    // Old data (already received) and data far beyond the window.
    h.to(&c, 900, c.us, F_ACK, 8192, b"old");
    assert_eq!(h.one().ack, 1001);
    h.to(&c, 1001 + 100_000, c.us, F_ACK, 8192, b"far");
    assert_eq!(h.one().ack, 1001);
    assert_eq!(h.recv(&c), Err(Error::WouldBlock));
}

#[test]
fn syn_sent_takes_only_an_acceptable_ack() {
    let mut h = H::new();
    let (id, syn) = h.connect();
    // A RST without an ACK, and a RST with a wrong ACK: ignored.
    h.seg(PEER_PORT, syn.sport, 5, 0, F_RST, 0, &[], &[]);
    h.seg(PEER_PORT, syn.sport, 5, syn.seq + 7, F_RST | F_ACK, 0, &[], &[]);
    h.none();
    // An unacceptable ACK: <SEQ=SEG.ACK><CTL=RST>.
    h.seg(PEER_PORT, syn.sport, 5, syn.seq, F_SYN | F_ACK, 1000, &[], &[]);
    let r = h.one();
    assert_eq!((r.seq, r.flags), (syn.seq, F_RST));
    assert_eq!(h.s.tcp_state(id).unwrap(), State::SynSent);
    // Neither SYN nor RST: dropped.
    h.seg(PEER_PORT, syn.sport, 5, syn.seq + 1, F_ACK, 1000, &[], &[]);
    h.none();
    // A RST with the right ACK: refused (after two more tries).
    for _ in 0..3 {
        h.seg(PEER_PORT, syn.sport, 0, syn.seq + 1, F_RST | F_ACK, 0, &[], &[]);
        h.after(500 * MS);
    }
    assert_eq!(h.s.tcp_state(id).unwrap(), State::Closed);
    let mut b = [0u8; 4];
    assert_eq!(h.s.tcp_recv(h.now, &mut h.w, id, &mut b), Err(Error::Refused));
}

#[test]
fn a_rst_in_passive_syn_received_just_ends_the_half_open_connection() {
    let mut h = H::new();
    let l = h.s.tcp_open().unwrap();
    h.s.tcp_bind(l, SockAddr::v4(ME, 7)).unwrap();
    h.s.tcp_listen(l, 1).unwrap();
    h.seg(PEER_PORT, 7, 100, 0, F_SYN, 1000, &[], &[]);
    let _ = h.one();
    assert_eq!(h.listed(), 2);
    h.seg(PEER_PORT, 7, 101, 0, F_RST, 0, &[], &[]);
    h.none();
    assert_eq!(h.listed(), 1);
    assert_eq!(h.s.tcp_accept(l), Err(Error::WouldBlock));
    // And the backlog is free again.
    h.seg(PEER_PORT, 7, 500, 0, F_SYN, 1000, &[], &[]);
    assert_eq!(h.one().flags, F_SYN | F_ACK);
}

#[test]
fn an_unacceptable_ack_in_syn_received_draws_a_reset() {
    let mut h = H::new();
    let l = h.s.tcp_open().unwrap();
    h.s.tcp_bind(l, SockAddr::v4(ME, 7)).unwrap();
    h.s.tcp_listen(l, 1).unwrap();
    h.seg(PEER_PORT, 7, 100, 0, F_SYN, 1000, &[], &[]);
    let sa = h.one();
    h.seg(PEER_PORT, 7, 101, sa.seq + 9, F_ACK, 1000, &[], &[]);
    let r = h.one();
    assert_eq!((r.seq, r.flags), (sa.seq + 9, F_RST));
    // An ACK to a listener (no connection): a RST too.
    h.seg(PEER_PORT + 1, 7, 101, 42, F_ACK, 1000, &[], &[]);
    let r = h.one();
    assert_eq!((r.seq, r.flags, r.dport), (42, F_RST, PEER_PORT + 1));
}

// ---------------------------------------------------------- timers ----

#[test]
fn syns_are_sent_five_times_then_the_connect_times_out() {
    let mut h = H::new();
    let (id, syn) = h.connect();
    let mut at = vec![0u64];
    for _ in 0..400 {
        h.after(100 * MS);
        for s in h.out() {
            assert_eq!(s, syn, "the same SYN again");
            at.push(h.now);
        }
    }
    // Initial RTO 1 s, doubled each time: 0, 1, 3, 7, 15 s; gives up at 31.
    assert_eq!(at, vec![0, 1_000_000, 3_000_000, 7_000_000, 15_000_000]);
    assert_eq!(h.s.tcp_state(id).unwrap(), State::Closed);
    let mut b = [0u8; 1];
    assert_eq!(h.s.tcp_recv(h.now, &mut h.w, id, &mut b), Err(Error::TimedOut));
}

#[test]
fn syn_acks_are_retried_twice_then_the_half_open_connection_goes() {
    let mut h = H::new();
    let l = h.s.tcp_open().unwrap();
    h.s.tcp_bind(l, SockAddr::v4(ME, 7)).unwrap();
    h.s.tcp_listen(l, 1).unwrap();
    h.seg(PEER_PORT, 7, 100, 0, F_SYN, 1000, &[], &[]);
    let sa = h.one();
    h.run_to(999 * MS);
    h.none();
    h.run_to(1000 * MS);
    assert_eq!(h.one(), sa);
    h.run_to(3000 * MS);
    assert_eq!(h.one(), sa);
    h.run_to(6999 * MS);
    h.none();
    assert_eq!(h.listed(), 2);
    h.run_to(7000 * MS);
    h.none();
    assert_eq!(h.listed(), 1);
}

#[test]
fn data_is_retransmitted_with_the_timer_backed_off_then_the_connection_times_out() {
    let mut h = H::new();
    let c = h.active(1000, 8192);
    // The handshake's sample was 0 µs: the RTO is Windows's minimum.
    assert_eq!(h.s.tcp_info(c.id).unwrap().rto_us, 300_000);
    h.send(&c, b"data");
    let d = h.one();
    let mut at = Vec::new();
    for _ in 0..300 {
        h.after(100 * MS);
        for s in h.out() {
            assert_eq!((s.seq, s.data.as_slice()), (d.seq, &b"data"[..]));
            at.push(h.now / MS);
        }
    }
    // 0.3, 0.6, 1.2, 2.4, 4.8 s apart: five retransmissions (Windows's
    // TcpMaxDataRetransmissions), then the end 9.6 s later.
    assert_eq!(at, vec![300, 900, 2100, 4500, 9300]);
    assert_eq!(h.state(&c), State::Closed);
    assert_eq!(h.recv(&c), Err(Error::TimedOut));
    assert_eq!(h.s.stats.tcp.timed_out, 1);
}

#[test]
fn an_ack_restarts_the_timer_and_a_sample_sets_the_rto() {
    let mut h = H::new();
    let c = h.active(1000, 8192);
    h.send(&c, b"one");
    let _ = h.one();
    h.after(200 * MS);
    h.to(&c, 1001, c.us + 3, F_ACK, 8192, &[]);
    // The handshake's sample was 0; then 200 ms: SRTT 25 ms, RTTVAR
    // 50 ms, RTO 25 + 4 * 50 = 225 ms, raised to the 300 ms floor.
    let i = h.s.tcp_info(c.id).unwrap();
    assert_eq!((i.srtt_us, i.rto_us), (Some(25_000), 300_000));
    h.send(&c, b"two");
    let _ = h.one();
    h.after(299 * MS);
    h.none();
    h.after(MS);
    assert_eq!(h.one().data, b"two");
}

#[test]
fn delayed_acks_every_second_segment_or_after_40_ms() {
    let mut h = H::new();
    let c = h.active(1000, 8192);
    h.to(&c, 1001, c.us, F_ACK, 8192, &[b'a'; 100]);
    h.none();
    h.to(&c, 1101, c.us, F_ACK, 8192, &[b'b'; 100]);
    assert_eq!(h.one().ack, 1201);
    h.to(&c, 1201, c.us, F_ACK, 8192, &[b'c'; 100]);
    h.after(39 * MS);
    h.none();
    h.after(MS);
    assert_eq!(h.one().ack, 1301);
    // Data going out carries the ACK.
    h.to(&c, 1301, c.us, F_ACK, 8192, &[b'd'; 10]);
    h.send(&c, b"reply");
    let r = h.one();
    assert_eq!((r.ack, r.data.as_slice()), (1311, &b"reply"[..]));
    h.after(100 * MS);
    let v = h.out();
    assert!(v.iter().all(|s| !s.data.is_empty()), "no ACK of its own: {v:?}");
}

#[test]
fn nagle_holds_small_segments_while_data_is_unacknowledged() {
    let mut h = H::new();
    let c = h.active(1000, 8192);
    h.send(&c, b"a");
    assert_eq!(h.one().data, b"a");
    h.send(&c, b"b");
    h.send(&c, b"c");
    h.none();
    h.to(&c, 1001, c.us + 1, F_ACK, 8192, &[]);
    let s = h.one();
    assert_eq!((s.seq, s.data.as_slice()), (c.us + 1, &b"bc"[..]));
    // With TCP_NODELAY each goes at once.
    h.s.tcp_set_nodelay(c.id, true).unwrap();
    h.send(&c, b"d");
    h.send(&c, b"e");
    let v = h.out();
    assert_eq!(v.iter().map(|s| s.data.clone()).collect::<Vec<_>>(), vec![b"d".to_vec(), b"e".to_vec()]);
}

#[test]
fn full_segments_go_at_once_and_the_window_limits_what_is_in_flight() {
    let mut h = H::new();
    let c = h.active(1000, 3000);
    let data: Vec<u8> = (0..5000u32).map(|k| k as u8).collect();
    assert_eq!(h.send(&c, &data), 5000);
    let v = h.out();
    // A window of 3000: two full segments; the 80-byte rest of the window
    // waits (sender SWS avoidance).
    assert_eq!(v.iter().map(|s| (s.seq.wrapping_sub(c.us), s.data.len())).collect::<Vec<_>>(), vec![(0, 1460), (1460, 1460)]);
    // Acknowledged: another full segment; the 620-byte tail waits for
    // the ACK of it (Nagle).
    h.to(&c, 1001, c.us + 2920, F_ACK, 3000, &[]);
    let s = h.one();
    assert_eq!((s.seq.wrapping_sub(c.us), s.data.len(), s.flags), (2920, 1460, F_ACK));
    h.to(&c, 1001, c.us + 4380, F_ACK, 3000, &[]);
    let s = h.one();
    assert_eq!((s.seq.wrapping_sub(c.us), s.flags), (4380, F_ACK | F_PSH));
    assert_eq!(s.data, &data[4380..]);
}

#[test]
fn a_zero_window_is_probed_until_it_opens() {
    let mut h = H::new();
    let c = h.active(1000, 1460);
    h.send(&c, &[7u8; 3000]);
    assert_eq!(h.one().data.len(), 1460);
    // Acknowledged, but the window is closed.
    h.to(&c, 1001, c.us + 1460, F_ACK, 0, &[]);
    h.none();
    let mut probes = Vec::new();
    for _ in 0..50 {
        h.after(100 * MS);
        for s in h.out() {
            assert_eq!((s.seq, s.data.len()), (c.us + 1460, 1), "a probe of one byte");
            probes.push(h.now / MS);
            // Answered, the window still closed.
            h.to(&c, 1001, c.us + 1460, F_ACK, 0, &[]);
        }
    }
    // The RTO (300 ms) backed off: 0.3, 0.6, 1.2, 2.4 s apart.
    assert_eq!(probes, vec![300, 900, 2100, 4500]);
    assert_eq!(h.state(&c), State::Established);
    // It opens: a full segment at once, the tail after its ACK.
    h.to(&c, 1001, c.us + 1460, F_ACK, 4000, &[]);
    let s = h.one();
    assert_eq!((s.seq, s.data.len()), (c.us + 1460, 1460));
    h.to(&c, 1001, c.us + 2920, F_ACK, 4000, &[]);
    assert_eq!(h.one().data.len(), 80);
    assert_eq!(h.s.stats.tcp.persist_probes, 4);
}

#[test]
fn a_probe_the_peer_takes_moves_the_stream_on() {
    let mut h = H::new();
    let c = h.active(1000, 1460);
    h.send(&c, &[7u8; 2000]);
    let _ = h.one();
    h.to(&c, 1001, c.us + 1460, F_ACK, 0, &[]);
    h.after(300 * MS);
    let p = h.one();
    assert_eq!(p.data.len(), 1);
    // The peer took the byte and opened its window.
    h.to(&c, 1001, c.us + 1461, F_ACK, 2000, &[]);
    let v = h.out();
    assert_eq!((v[0].seq, v.iter().map(|s| s.data.len()).sum::<usize>()), (c.us + 1461, 539));
}

#[test]
fn keep_alives_probe_an_idle_connection_and_end_a_dead_one() {
    let mut h = H::with(|t| {
        t.keepalive_idle_us = 10_000 * MS;
        t.keepalive_probes = 3;
    });
    let c = h.active(1000, 8192);
    h.s.tcp_set_keepalive(h.now, c.id, true).unwrap();
    h.after(10_000 * MS - 1);
    h.none();
    h.after(1);
    let k = h.one();
    assert_eq!((k.seq, k.ack, k.flags, k.data.len()), (c.us - 1, 1001, F_ACK, 0));
    // Answered: idle again for 10 s.
    h.to(&c, 1001, c.us, F_ACK, 8192, &[]);
    h.after(9_999 * MS);
    h.none();
    h.after(MS);
    let _ = h.one();
    // Unanswered: three probes a second apart, then the end.
    h.after(1000 * MS);
    let _ = h.one();
    h.after(1000 * MS);
    let _ = h.one();
    assert_eq!(h.state(&c), State::Established);
    h.after(1000 * MS);
    h.none();
    assert_eq!(h.state(&c), State::Closed);
    assert_eq!(h.recv(&c), Err(Error::TimedOut));
}

#[test]
fn keep_alive_times_set_for_one_connection() {
    // SIO_KEEPALIVE_VALS: 2 s idle, probes 500 ms apart, on this
    // connection only.
    let mut h = H::with(|t| t.keepalive_probes = 2);
    let c = h.active(1000, 8192);
    h.s.tcp_set_keepalive_times(h.now, c.id, true, 2000 * MS, 500 * MS).unwrap();
    h.after(2000 * MS - 1);
    h.none();
    h.after(1);
    let k = h.one();
    assert_eq!((k.seq, k.flags, k.data.len()), (c.us - 1, F_ACK, 0));
    h.after(500 * MS);
    let _ = h.one();
    h.after(500 * MS);
    h.none();
    assert_eq!(h.recv(&c), Err(Error::TimedOut));
    // Off: no probes at all.
    let d = h.active(2000, 8192);
    h.s.tcp_set_keepalive_times(h.now, d.id, false, 2000 * MS, 500 * MS).unwrap();
    h.after(10_000 * MS);
    h.none();
}

// ------------------------------------------------------------ data ----

#[test]
fn the_peers_mss_sizes_our_segments() {
    let mut h = H::new();
    let (id, syn) = h.connect();
    h.seg(PEER_PORT, syn.sport, 50, syn.seq + 1, F_SYN | F_ACK, 60_000, &mss_opt(100), &[]);
    let _ = h.one();
    let c = C { id, port: syn.sport, us: syn.seq + 1 };
    h.s.tcp_set_nodelay(c.id, true).unwrap();
    h.send(&c, &[1u8; 450]);
    let v = h.out();
    // RFC 6928's initial window for an MSS of 100 is ten segments: all
    // of it goes.
    assert_eq!(v.iter().map(|s| s.data.len()).collect::<Vec<_>>(), vec![100, 100, 100, 100, 50]);
    // A silly MSS is raised to 64.
    let (id2, syn2) = h.connect();
    h.seg(PEER_PORT, syn2.sport, 50, syn2.seq + 1, F_SYN | F_ACK, 60_000, &mss_opt(1), &[]);
    let _ = h.one();
    assert_eq!(h.s.tcp_info(id2).unwrap().mss, 64);
}

#[test]
fn out_of_order_data_waits_and_is_acknowledged_at_once() {
    let mut h = H::new();
    let c = h.active(1000, 8192);
    // Segments 2 and 3 before 1: a duplicate ACK at once for each.
    h.to(&c, 1101, c.us, F_ACK, 8192, &[b'2'; 100]);
    assert_eq!(h.one().ack, 1001);
    h.to(&c, 1201, c.us, F_ACK | F_FIN, 8192, &[b'3'; 100]);
    assert_eq!(h.one().ack, 1001);
    // An overlapping repeat changes nothing.
    h.to(&c, 1150, c.us, F_ACK, 8192, &[b'2'; 50]);
    assert_eq!(h.one().ack, 1001);
    assert_eq!(h.recv(&c), Err(Error::WouldBlock));
    // Segment 1 fills the gap: everything, and the FIN, at once.
    h.to(&c, 1001, c.us, F_ACK, 8192, &[b'1'; 100]);
    let a = h.one();
    assert_eq!(a.ack, 1302);
    assert_eq!(h.state(&c), State::CloseWait);
    let got = h.recv(&c).unwrap();
    assert_eq!(got, [[b'1'; 100], [b'2'; 100], [b'3'; 100]].concat());
    assert_eq!(h.recv(&c).unwrap(), b"");
}

#[test]
fn out_of_order_ranges_are_limited() {
    let mut h = H::with(|t| t.ooo_ranges = 3);
    let c = h.active(1000, 8192);
    for k in 1..=5u32 {
        h.to(&c, 1001 + k * 200, c.us, F_ACK, 8192, &[k as u8; 100]);
    }
    let _ = h.out();
    assert_eq!(h.s.tcp_conn(c.id).unwrap().out_of_order_ranges(), 3);
    // Touching ranges merge.
    h.to(&c, 1001 + 300, c.us, F_ACK, 8192, &[9; 100]);
    let _ = h.out();
    assert_eq!(h.s.tcp_conn(c.id).unwrap().out_of_order_ranges(), 2);
    // The gap at the start filled: up to the gap at 500.
    h.to(&c, 1001, c.us, F_ACK, 8192, &[0; 200]);
    assert_eq!(h.one().ack, 1001 + 500);
    assert_eq!(h.recv(&c).unwrap().len(), 500);
}

#[test]
fn three_duplicate_acks_retransmit_at_once() {
    let mut h = H::new();
    let c = h.active(1000, 60_000);
    h.send(&c, &[5u8; 4380]);
    assert_eq!(h.out().len(), 3);
    // The first segment arrives; the next two are duplicated ACKs of it
    // once more data has gone (the second segment was lost).
    h.to(&c, 1001, c.us + 1460, F_ACK, 60_000, &[]);
    h.send(&c, &[6u8; 2920]);
    let sent = h.out();
    assert!(!sent.is_empty());
    for _ in 0..2 {
        h.to(&c, 1001, c.us + 1460, F_ACK, 60_000, &[]);
        h.none();
    }
    h.to(&c, 1001, c.us + 1460, F_ACK, 60_000, &[]);
    let r = h.one();
    assert_eq!((r.seq, r.data.len()), (c.us + 1460, 1460));
    assert_eq!(h.s.stats.tcp.fast_retransmits, 1);
    // A partial ACK sends the next hole; the full ACK ends recovery.
    h.to(&c, 1001, c.us + 2920, F_ACK, 60_000, &[]);
    let r = h.one();
    assert_eq!(r.seq, c.us + 2920);
    h.to(&c, 1001, c.us + 7300, F_ACK, 60_000, &[]);
    assert_eq!(h.s.tcp_conn(c.id).unwrap().snd_una, c.us + 7300);
}

#[test]
fn the_receive_window_never_shrinks_and_reopens_by_whole_segments() {
    let mut h = H::new();
    let l = h.s.tcp_open().unwrap();
    h.s.tcp_bind(l, SockAddr::v4(ME, 7)).unwrap();
    h.s.tcp_set_buffers(l, 4000, 4000).unwrap();
    h.s.tcp_listen(l, 1).unwrap();
    h.seg(PEER_PORT, 7, 100, 0, F_SYN, 9000, &mss_opt(1000), &[]);
    let sa = h.one();
    assert_eq!(sa.win, 4000);
    h.seg(PEER_PORT, 7, 101, sa.seq + 1, F_ACK, 9000, &[], &[]);
    let (id, _) = h.s.tcp_accept(l).unwrap();
    let c = C { id, port: 7, us: sa.seq + 1 };
    for k in 0..4u32 {
        h.to(&c, 101 + k * 1000, c.us, F_ACK, 9000, &[k as u8; 1000]);
    }
    let v = h.out();
    assert_eq!((v.last().unwrap().ack, v.last().unwrap().win), (4101, 0));
    // More data beyond the window is not taken; the ACK says so.
    h.to(&c, 4101, c.us, F_ACK, 9000, &[9; 100]);
    assert_eq!((h.one().ack, h.s.tcp_info(id).unwrap().unread), (4101, 4000));
    // Reading 500 bytes opens less than a segment (1000): no update.
    let mut b = [0u8; 500];
    h.s.tcp_recv(h.now, &mut h.w, id, &mut b).unwrap();
    h.none();
    // Reading 1000 more: an update of 1500.
    let mut b = [0u8; 1000];
    h.s.tcp_recv(h.now, &mut h.w, id, &mut b).unwrap();
    let u = h.one();
    assert_eq!((u.ack, u.win), (4101, 1500));
}

// ----------------------------------------------------------- closing ----

#[test]
fn closing_with_unread_data_resets() {
    let mut h = H::new();
    let c = h.active(1000, 8192);
    h.to(&c, 1001, c.us, F_ACK | F_PSH, 8192, b"unread");
    h.s.tcp_close(h.now, &mut h.w, c.id).unwrap();
    let r = h.one();
    assert_eq!((r.seq, r.ack, r.flags), (c.us, 1007, F_RST | F_ACK));
    assert_eq!(h.listed(), 0);
}

#[test]
fn data_for_a_closed_socket_resets() {
    let mut h = H::new();
    let c = h.active(1000, 8192);
    h.s.tcp_close(h.now, &mut h.w, c.id).unwrap();
    let _ = h.one();
    h.to(&c, 1001, c.us + 1, F_ACK, 8192, &[]);
    assert_eq!(h.s.tcp_sockets()[0].state, State::FinWait2);
    h.to(&c, 1001, c.us + 1, F_ACK | F_PSH, 8192, b"late");
    let r = h.one();
    assert_eq!(r.flags, F_RST | F_ACK);
    assert_eq!(h.listed(), 0);
}

#[test]
fn a_closed_socket_does_not_wait_in_fin_wait_2_for_ever() {
    let mut h = H::new();
    let c = h.active(1000, 8192);
    h.s.tcp_close(h.now, &mut h.w, c.id).unwrap();
    let _ = h.one();
    h.to(&c, 1001, c.us + 1, F_ACK, 8192, &[]);
    h.after(120_000 * MS - 1);
    assert_eq!(h.listed(), 1);
    h.after(1);
    assert_eq!(h.listed(), 0);
}

#[test]
fn close_without_a_driver_finishes_on_the_next_poll() {
    let mut h = H::new();
    let c = h.active(1000, 8192);
    h.s.close(c.id);
    h.none();
    assert_eq!(h.s.next_deadline(), Some(0));
    h.after(0);
    assert_eq!(h.one().flags, F_FIN | F_ACK);
}

#[test]
fn an_abort_resets() {
    let mut h = H::new();
    let c = h.active(1000, 8192);
    h.send(&c, b"pending");
    let _ = h.one();
    h.s.tcp_abort(h.now, &mut h.w, c.id).unwrap();
    let r = h.one();
    assert_eq!((r.seq, r.flags), (c.us + 7, F_RST | F_ACK));
    assert_eq!(h.recv(&c), Err(Error::Aborted));
}

#[test]
fn a_closed_listener_resets_the_connections_it_did_not_hand_out() {
    let mut h = H::new();
    let l = h.s.tcp_open().unwrap();
    h.s.tcp_bind(l, SockAddr::v4(ME, 7)).unwrap();
    h.s.tcp_listen(l, 5).unwrap();
    h.seg(PEER_PORT, 7, 100, 0, F_SYN, 1000, &[], &[]);
    let sa = h.one();
    h.seg(PEER_PORT, 7, 101, sa.seq + 1, F_ACK, 1000, &[], &[]);
    h.seg(PEER_PORT + 1, 7, 900, 0, F_SYN, 1000, &[], &[]);
    let _ = h.one();
    h.s.tcp_close(h.now, &mut h.w, l).unwrap();
    let v = h.out();
    assert_eq!(v.len(), 2);
    assert!(v.iter().all(|r| r.flags == F_RST | F_ACK));
    assert_eq!(h.listed(), 0);
    // The port is free again.
    h.seg(PEER_PORT, 7, 100, 0, F_SYN, 1000, &[], &[]);
    assert_eq!(h.one().flags, F_RST | F_ACK);
}

// ------------------------------------------------- listeners, limits ----

#[test]
fn a_full_backlog_refuses_with_a_reset() {
    let mut h = H::new();
    let l = h.s.tcp_open().unwrap();
    h.s.tcp_bind(l, SockAddr::v4(Ipv4::UNSPECIFIED, 7)).unwrap();
    h.s.tcp_listen(l, 2).unwrap();
    for p in 0..2 {
        h.seg(1000 + p, 7, 100, 0, F_SYN, 1000, &[], &[]);
        assert_eq!(h.one().flags, F_SYN | F_ACK);
    }
    h.seg(1002, 7, 100, 0, F_SYN, 1000, &[], &[]);
    assert_eq!(h.one().flags, F_RST | F_ACK);
    assert_eq!(h.s.stats.dropped(Drop::TcpBacklogFull), 1);
}

#[test]
fn the_oldest_half_open_connection_makes_way() {
    let mut h = H::with(|t| t.half_open_max = 2);
    let l = h.s.tcp_open().unwrap();
    h.s.tcp_bind(l, SockAddr::v4(Ipv4::UNSPECIFIED, 7)).unwrap();
    h.s.tcp_listen(l, 10).unwrap();
    let mut sas = Vec::new();
    for p in 0..3u16 {
        h.seg(1000 + p, 7, 100, 0, F_SYN, 1000, &[], &[]);
        sas.push(h.one());
    }
    assert_eq!(h.s.stats.dropped(Drop::TcpHalfOpenDropped), 1);
    // The first one is gone: its ACK finds no connection.
    h.seg(1000, 7, 101, sas[0].seq + 1, F_ACK, 1000, &[], &[]);
    assert_eq!(h.one().flags, F_RST);
    h.seg(1002, 7, 101, sas[2].seq + 1, F_ACK, 1000, &[], &[]);
    h.none();
    assert_eq!(h.s.tcp_accept(l).unwrap().1.port, 1002);
}

#[test]
fn ports_are_not_shared() {
    let mut h = H::new();
    let a = h.s.tcp_open().unwrap();
    let b = h.s.tcp_open().unwrap();
    h.s.tcp_bind(a, SockAddr::v4(ME, 7)).unwrap();
    assert_eq!(h.s.tcp_bind(b, SockAddr::v4(Ipv4::UNSPECIFIED, 7)), Err(Error::AddrInUse));
    assert_eq!(h.s.tcp_bind(b, SockAddr::v4(Ipv4::new(192, 0, 2, 99), 8)), Err(Error::AddrNotAvailable));
    let got = h.s.tcp_bind(b, SockAddr::v4(Ipv4::UNSPECIFIED, 0)).unwrap();
    assert!((49152..=65535).contains(&got.port));
    // TCP's ports are not UDP's.
    let u = h.s.udp_open().unwrap();
    h.s.udp_bind(u, SockAddr::v4(ME, 7)).unwrap();
}

#[test]
fn icmp_port_unreachable_ends_a_connect() {
    let mut h = H::new();
    let (id, syn) = h.connect();
    // The router quotes our SYN.
    let quoted = ip(ME, PEER, 6, 1, 0, 64, &tcp(ME, syn.sport, PEER, 80, syn.seq, 0, F_SYN, 65_535, &mss_opt(1460), &[]));
    let err = icmp(3, 3, [0; 4], &quoted[..28]);
    h.s.receive(h.now, &mut h.w, IF, &ip_frame(OUR_MAC, PEER, ME, 1, &err));
    assert_eq!(h.s.tcp_state(id).unwrap(), State::Closed);
    let mut b = [0u8; 1];
    assert_eq!(h.s.tcp_recv(h.now, &mut h.w, id, &mut b), Err(Error::Unreachable { from: IpAddr::V4(PEER), kind: 3, code: 3 }));
    // A quote with a sequence number not in flight is ignored.
    let (id2, syn2) = h.connect();
    let quoted = ip(ME, PEER, 6, 1, 0, 64, &tcp(ME, syn2.sport, PEER, 80, syn2.seq.wrapping_add(5), 0, F_SYN, 0, &[], &[]));
    h.s.receive(h.now, &mut h.w, IF, &ip_frame(OUR_MAC, PEER, ME, 1, &icmp(3, 3, [0; 4], &quoted[..28])));
    assert_eq!(h.s.tcp_state(id2).unwrap(), State::SynSent);
}

#[test]
fn loopback_connections() {
    let (mut s, mut w) = stack(false);
    let l = s.tcp_open().unwrap();
    s.tcp_bind(l, SockAddr::v4(Ipv4::LOCALHOST, 5000)).unwrap();
    s.tcp_listen(l, 4).unwrap();
    let a = s.tcp_open().unwrap();
    s.tcp_connect(0, &mut w, a, SockAddr::v4(Ipv4::LOCALHOST, 5000)).unwrap();
    for _ in 0..10 {
        s.poll(0, &mut w);
    }
    assert!(w.frames.is_empty(), "nothing on the wire");
    let (b, from) = s.tcp_accept(l).unwrap();
    assert_eq!(from.addr, crate::addr::IpAddr::V4(Ipv4::LOCALHOST));
    assert_eq!(s.tcp_state(a).unwrap(), State::Established);
    assert_eq!(s.tcp_info(a).unwrap().mss, 65_495);
    let data: Vec<u8> = (0..200_000u32).map(|k| (k % 251) as u8).collect();
    let (mut sent, mut got) = (0, Vec::new());
    let mut buf = vec![0u8; 10_000];
    for _ in 0..10_000 {
        if sent < data.len() {
            sent += s.tcp_send(0, &mut w, a, &data[sent..]).unwrap_or(0);
        }
        s.poll(0, &mut w);
        if let Ok(n) = s.tcp_recv(0, &mut w, b, &mut buf) {
            got.extend_from_slice(&buf[..n]);
        }
        if got.len() == data.len() {
            break;
        }
    }
    assert_eq!(got.len(), data.len());
    assert!(got == data);
}

// ------------------------------------------------------ review fixes ----

/// Challenge ACKs are limited per connection (and by a global limit whose
/// size is random), so spending one connection's says nothing about
/// another's (CVE-2016-5696).
#[test]
fn challenge_acks_are_limited_per_connection() {
    let mut h = H::new();
    let a = h.active(1000, 8192);
    let b = h.active(5000, 8192);
    for k in 0..15u32 {
        h.to(&a, 1001 + k, 0, F_SYN, 8192, &[]);
    }
    assert_eq!(h.out().len(), 10);
    for k in 0..15u32 {
        h.to(&b, 5001 + k, 0, F_SYN, 8192, &[]);
    }
    let v = h.out();
    assert_eq!(v.len(), 10, "B's challenge ACKs depend on A's");
    assert!(v.iter().all(|s| s.dport == PEER_PORT && s.ack == 5001 && s.sport != a.port));
}

/// A SYN for a connection in TIME-WAIT whose sequence number is above the
/// old connection's opens a new one (RFC 9293 3.10.7.4, RFC 6191); an
/// older one draws the TIME-WAIT's ACK.
#[test]
fn a_newer_syn_in_time_wait_opens_a_new_connection() {
    let mut h = H::new();
    let (_l, c) = h.passive(5000, 65535);
    h.s.tcp_close(h.now, &mut h.w, c.id).unwrap();
    let fin = h.one();
    h.to(&c, 5001, fin.seq + 1, F_ACK | F_FIN, 65535, &[]);
    assert_eq!(h.one().flags, F_ACK);
    h.after(MS);
    // Older than the old connection's last byte: TIME-WAIT's ACK.
    h.seg(PEER_PORT, 7, 4000, 0, F_SYN, 65535, &mss_opt(1460), &[]);
    let r = h.one();
    assert_eq!((r.flags, r.ack), (F_ACK, 5002));
    // Newer: a new connection, its ISN above everything the old one sent.
    h.seg(PEER_PORT, 7, 900_000, 0, F_SYN, 65535, &mss_opt(1460), &[]);
    let sa = h.one();
    assert_eq!((sa.flags, sa.ack), (F_SYN | F_ACK, 900_001));
    assert!(tcp::seg::gt(sa.seq, fin.seq));
    h.seg(PEER_PORT, 7, 900_001, sa.seq + 1, F_ACK, 65535, &[], &[]);
    h.none();
    assert!(h.s.tcp_accept(_l).is_ok());
}

/// RFC 6298 5.7: after the SYN was sent again, data starts with an RTO of
/// 3 s, not the SYN's backed-off one.
#[test]
fn data_after_retransmitted_syns_starts_with_an_rto_of_3_s() {
    let mut h = H::new();
    let (id, syn) = h.connect();
    h.after(1000 * MS);
    assert_eq!(h.one().flags, F_SYN);
    h.after(2000 * MS);
    assert_eq!(h.one().flags, F_SYN);
    h.after(500 * MS);
    h.seg(PEER_PORT, syn.sport, 1000, syn.seq + 1, F_SYN | F_ACK, 8192, &mss_opt(1460), &[]);
    assert_eq!(h.one().flags, F_ACK);
    let c = C { id, port: syn.sport, us: syn.seq + 1 };
    h.send(&c, b"data");
    assert_eq!(h.one().data, b"data");
    h.after(2999 * MS);
    h.none();
    h.after(MS);
    assert_eq!(h.one().data, b"data");
}

/// A refused SYN is tried twice more, half a second apart, before the
/// connect fails (as Windows does).
#[test]
fn a_refused_connect_is_retried_twice() {
    let mut h = H::new();
    let (id, syn) = h.connect();
    let rst = |h: &mut H| h.seg(PEER_PORT, syn.sport, 0, syn.seq + 1, F_RST | F_ACK, 0, &[], &[]);
    for _ in 0..2 {
        rst(&mut h);
        h.none();
        assert_eq!(h.s.tcp_state(id).unwrap(), State::SynSent);
        h.after(499 * MS);
        h.none();
        h.after(MS);
        let again = h.one();
        assert_eq!((again.flags, again.seq), (F_SYN, syn.seq));
    }
    rst(&mut h);
    h.none();
    assert_eq!(h.s.tcp_state(id).unwrap(), State::Closed);
    let mut b = [0u8; 4];
    assert_eq!(h.s.tcp_recv(h.now, &mut h.w, id, &mut b), Err(Error::Refused));
}

/// A refused SYN whose retries go unanswered still fails as refused.
#[test]
fn a_refused_connect_whose_retries_go_unanswered_is_still_refused() {
    let mut h = H::new();
    let (id, syn) = h.connect();
    h.seg(PEER_PORT, syn.sport, 0, syn.seq + 1, F_RST | F_ACK, 0, &[], &[]);
    // The SYN goes again after 500 ms; unanswered for the RTO (1 s), the
    // refusal stands: no back-off as for a lost SYN.
    h.after(2_000 * MS);
    assert_eq!(h.s.tcp_state(id).unwrap(), State::Closed);
    let mut b = [0u8; 4];
    assert_eq!(h.s.tcp_recv(h.now, &mut h.w, id, &mut b), Err(Error::Refused));
}

/// Over loopback a small write after a small write is not held by Nagle
/// waiting on a delayed ACK: loopback ACKs at once.
#[test]
fn loopback_acks_at_once_so_nagle_does_not_wait() {
    let (mut s, mut w) = stack(false);
    let l = s.tcp_open().unwrap();
    s.tcp_bind(l, SockAddr::v4(Ipv4::LOCALHOST, 5000)).unwrap();
    s.tcp_listen(l, 4).unwrap();
    let a = s.tcp_open().unwrap();
    s.tcp_connect(0, &mut w, a, SockAddr::v4(Ipv4::LOCALHOST, 5000)).unwrap();
    for _ in 0..10 {
        s.poll(0, &mut w);
    }
    let (b, _) = s.tcp_accept(l).unwrap();
    let mut buf = [0u8; 16];
    for t in [1000, 2000] {
        s.tcp_send(t, &mut w, a, b"x").unwrap();
        for _ in 0..10 {
            s.poll(t, &mut w);
        }
        assert_eq!(s.tcp_recv(t, &mut w, b, &mut buf), Ok(1), "at {t} µs");
    }
}
