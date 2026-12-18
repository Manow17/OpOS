//! TCP's throughput and recovery (piece 4) segment by segment: the options
//! of RFC 7323 and RFC 2018 as they are offered and answered, window
//! scaling, timestamps with PAWS, SACK blocks with D-SACK, loss detection
//! by RACK and its timer, recovery with PRR step by step, the tail-loss
//! probe, path MTU discovery with RFC 5927's checks, and checksums left
//! to the device. The peer is 192.0.2.1 as in `tcp_scripted`.

use super::tcp_scripted::{C, H, MS, PEER_PORT, mss_opt};
use super::*;
use crate::addr::SockAddr;
use crate::stack::Driver;
use crate::tcp::State;

fn ws(shift: u8) -> [u8; 4] {
    [1, 3, 3, shift]
}

const SACK_OK: [u8; 4] = [1, 1, 4, 2];

fn ts(val: u32, ecr: u32) -> Vec<u8> {
    let mut o = vec![1, 1, 8, 10];
    o.extend_from_slice(&val.to_be_bytes());
    o.extend_from_slice(&ecr.to_be_bytes());
    o
}

fn sack(blocks: &[(u32, u32)]) -> Vec<u8> {
    let mut o = vec![1, 1, 5, (2 + 8 * blocks.len()) as u8];
    for &(l, r) in blocks {
        o.extend_from_slice(&l.to_be_bytes());
        o.extend_from_slice(&r.to_be_bytes());
    }
    o
}

/// An active open whose SYN-ACK (from `iss`, window `win`) comes `rtt`
/// after the SYN, with the MSS option and `opts`.
fn open_with(h: &mut H, iss: u32, win: u16, rtt: u64, opts: &[u8]) -> C {
    let (id, syn) = h.connect();
    h.after(rtt);
    let o = [&mss_opt(1460)[..], opts].concat();
    h.seg(PEER_PORT, syn.sport, iss, syn.seq.wrapping_add(1), F_SYN | F_ACK, win, &o, &[]);
    let a = h.one();
    assert_eq!((a.flags, a.ack), (F_ACK, iss.wrapping_add(1)));
    C { id, port: syn.sport, us: syn.seq.wrapping_add(1) }
}

fn data_lens(v: &[TcpSeen]) -> Vec<usize> {
    v.iter().map(|s| s.data.len()).collect()
}

// ------------------------------------------------------------ options ----

#[test]
fn our_syn_offers_the_window_scale_and_sack_as_windows_does() {
    let mut h = H::new();
    let (_, syn) = h.connect();
    // MSS, NOP, window scale 8, NOP, NOP, SACK-permitted; no timestamps.
    assert_eq!(syn.opts, vec![2, 4, 5, 0xB4, 1, 3, 3, 8, 1, 1, 4, 2]);
    assert_eq!((syn.win, syn.ts), (65_535, None));
}

#[test]
fn a_listener_answers_only_the_options_it_is_offered() {
    let mut h = H::new();
    let l = h.s.tcp_open().unwrap();
    h.s.tcp_bind(l, SockAddr::v4(Ipv4::UNSPECIFIED, 7)).unwrap();
    h.s.tcp_listen(l, 5).unwrap();
    // Everything offered: everything answered, the timestamp echoed.
    let o = [&mss_opt(1460)[..], &ws(7), &SACK_OK, &ts(1000, 0)].concat();
    h.seg(PEER_PORT, 7, 100, 0, F_SYN, 65_535, &o, &[]);
    let sa = h.one();
    assert_eq!((sa.mss, sa.wscale, sa.sack_ok, sa.win), (Some(1460), Some(8), true, 65_535));
    assert_eq!(sa.ts.map(|t| t.1), Some(1000));
    assert_eq!(&sa.opts[..10], &[2, 4, 5, 0xB4, 1, 3, 3, 8, 4, 2]);
    // Nothing offered: the MSS alone.
    h.seg(PEER_PORT + 1, 7, 100, 0, F_SYN, 65_535, &mss_opt(1460), &[]);
    let sa = h.one();
    assert_eq!(sa.opts, mss_opt(1460).to_vec());
}

#[test]
fn windows_are_scaled_both_ways_but_never_on_a_syn() {
    let mut h = H::new();
    let o = [&ws(2)[..], &SACK_OK].concat();
    let c = open_with(&mut h, 1000, 1000, 10 * MS, &o);
    let info = h.s.tcp_info(c.id).unwrap();
    assert_eq!((info.wscale, info.sack), (Some((8, 2)), true));
    // The SYN-ACK's window of 1000 is not scaled: one segment of 1000.
    h.send(&c, &[1u8; 10_000]);
    assert_eq!(data_lens(&h.out()), vec![1000]);
    // An ACK's window of 1000 is 4000 bytes: two full segments (the rest
    // is too small to send by the SWS rules).
    h.to(&c, 1001, c.us + 1000, F_ACK, 1000, &[]);
    let v = h.out();
    assert_eq!(data_lens(&v), vec![1460, 1460]);
    // Our window: 65,535 bytes free, shifted by 8.
    assert_eq!(v[0].win, 255);
}

#[test]
fn without_the_peers_window_scale_nothing_is_scaled_or_grown() {
    let mut h = H::new();
    let c = open_with(&mut h, 1000, 65_535, 10 * MS, &SACK_OK);
    let info = h.s.tcp_info(c.id).unwrap();
    assert_eq!((info.wscale, info.sack), (None, true));
    // 200 KB from the peer, read as it comes: the window stays 65,535 at
    // most and the buffer never grows past it.
    let mut seq = 1001u32;
    for _ in 0..140 {
        h.to(&c, seq, c.us, F_ACK, 65_535, &[3u8; 1460]);
        seq += 1460;
        h.after(MS);
        let _ = h.recv(&c);
    }
    // The window field is in bytes, never shifted.
    assert!(h.out().iter().all(|a| a.win > 255));
    assert_eq!(h.s.tcp_info(c.id).unwrap().rcvbuf, 65_535);
}

// --------------------------------------------------------- timestamps ----

#[test]
fn timestamps_are_echoed_paws_drops_old_ones_and_they_time_the_rtt() {
    let mut h = H::new();
    let l = h.s.tcp_open().unwrap();
    h.s.tcp_bind(l, SockAddr::v4(Ipv4::UNSPECIFIED, 7)).unwrap();
    h.s.tcp_listen(l, 5).unwrap();
    let o = [&mss_opt(1460)[..], &SACK_OK, &ts(5000, 0)].concat();
    h.seg(PEER_PORT, 7, 100, 0, F_SYN, 65_535, &o, &[]);
    let sa = h.one();
    let (our0, echo) = sa.ts.unwrap();
    assert_eq!(echo, 5000);
    h.after(5 * MS);
    h.seg(PEER_PORT, 7, 101, sa.seq + 1, F_ACK, 65_535, &ts(5005, our0), &[]);
    h.none();
    let (id, _) = h.s.tcp_accept(l).unwrap();
    let c = C { id, port: 7, us: sa.seq + 1 };
    assert!(h.s.tcp_info(id).unwrap().timestamps);
    // Two segments: an ACK at once, its own clock 5 ms on (1 ms ticks),
    // echoing the TSval of the first segment it acknowledges (RFC 7323
    // 4.3: TS.Recent moves only with a segment at Last.ACK.sent).
    h.seg(PEER_PORT, 7, 101, c.us, F_ACK, 65_535, &ts(5006, our0), &[1; 100]);
    h.seg(PEER_PORT, 7, 201, c.us, F_ACK, 65_535, &ts(5007, our0), &[2; 100]);
    let a = h.one();
    assert_eq!((a.ack, a.ts), (301, Some((our0 + 5, 5006))));
    // PAWS: an older TSval is a segment from an earlier wrap: dropped,
    // with an ACK.
    h.seg(PEER_PORT, 7, 301, c.us, F_ACK, 65_535, &ts(4000, our0), &[3; 100]);
    let a = h.one();
    assert_eq!(a.ack, 301);
    assert_eq!(h.s.stats.tcp.paws_drops, 1);
    // A segment without timestamps on a connection that uses them is
    // dropped silently (RFC 7323 3.2).
    h.seg(PEER_PORT, 7, 301, c.us, F_ACK, 65_535, &[], &[4; 100]);
    h.none();
    assert_eq!(h.s.stats.tcp.no_timestamp, 1);
    assert_eq!(h.recv(&c).unwrap().len(), 200);
    // Our data, acknowledged 80 ms later with our TSval echoed: the RTT.
    h.send(&c, b"ping");
    let d = h.one();
    let (val, _) = d.ts.unwrap();
    h.after(80 * MS);
    h.seg(PEER_PORT, 7, 301, c.us + 4, F_ACK, 65_535, &ts(5090, val), &[]);
    // The handshake's 5 ms, then the echo's 80 ms (RFC 6298's gains).
    assert_eq!(h.s.tcp_info(c.id).unwrap().srtt_us, Some((7 * 5000 + 80_000) / 8));
    // A RST needs no timestamp.
    h.seg(PEER_PORT, 7, 301, 0, F_RST, 0, &[], &[]);
    assert_eq!(h.state(&c), State::Closed);
}

// ---------------------------------------------------------- SACK sent ----

#[test]
fn sack_blocks_report_what_is_held_most_recent_first() {
    let mut h = H::new();
    let c = open_with(&mut h, 1000, 65_535, 0, &SACK_OK);
    let send = |h: &mut H, from: u32, len: usize| {
        h.to(&c, from, c.us, F_ACK, 65_535, &vec![from as u8; len]);
        let a = h.one();
        (a.ack, a.sack)
    };
    assert_eq!(send(&mut h, 1101, 100), (1001, vec![(1101, 1201)]));
    assert_eq!(send(&mut h, 1301, 100), (1001, vec![(1301, 1401), (1101, 1201)]));
    // The hole between them filled: one range.
    assert_eq!(send(&mut h, 1201, 100), (1001, vec![(1101, 1401)]));
    for k in 0..3 {
        send(&mut h, 1501 + 200 * k, 100);
    }
    // Five ranges, four blocks fit: the newest four.
    assert_eq!(send(&mut h, 2101, 100).1, vec![(2101, 2201), (1901, 2001), (1701, 1801), (1501, 1601)]);
    // A duplicate of held data: a D-SACK first, then the range that holds
    // it (RFC 2883 4).
    assert_eq!(send(&mut h, 1101, 100).1, vec![(1101, 1201), (1101, 1401), (2101, 2201), (1901, 2001)]);
    // The first hole filled: the ACK moves, the rest is still reported.
    let (ack, blocks) = send(&mut h, 1001, 100);
    assert_eq!((ack, blocks), (1401, vec![(2101, 2201), (1901, 2001), (1701, 1801), (1501, 1601)]));
    // A duplicate below the ACK: a D-SACK of it.
    assert_eq!(send(&mut h, 1001, 100).1[0], (1001, 1101));
}

#[test]
fn beside_timestamps_three_sack_blocks_fit() {
    let mut h = H::new();
    let l = h.s.tcp_open().unwrap();
    h.s.tcp_bind(l, SockAddr::v4(Ipv4::UNSPECIFIED, 7)).unwrap();
    h.s.tcp_listen(l, 5).unwrap();
    let o = [&mss_opt(1460)[..], &SACK_OK, &ts(5000, 0)].concat();
    h.seg(PEER_PORT, 7, 100, 0, F_SYN, 65_535, &o, &[]);
    let sa = h.one();
    h.seg(PEER_PORT, 7, 101, sa.seq + 1, F_ACK, 65_535, &ts(5001, 0), &[]);
    for k in 0..4u32 {
        h.seg(PEER_PORT, 7, 201 + 200 * k, sa.seq + 1, F_ACK, 65_535, &ts(5002, 0), &[1; 100]);
    }
    let v = h.out();
    let last = v.last().unwrap();
    assert_eq!(last.sack.len(), 3);
    assert_eq!(last.opts.len(), 40);
}

// --------------------------------------------------- recovery, by SACK ----

/// A connection with SACK (no timestamps) whose handshake took 10 ms, and
/// `n` segments queued: the first ten go at 10 ms.
fn sack_conn(h: &mut H, n: usize) -> C {
    let c = open_with(h, 1000, 65_535, 10 * MS, &SACK_OK);
    h.send(&c, &vec![9u8; 1460 * n]);
    c
}

/// Segment `k`'s first sequence number.
fn sq(c: &C, k: u32) -> u32 {
    c.us + 1460 * k
}

#[test]
fn sack_recovery_sends_only_the_hole_step_by_step_under_prr() {
    let mut h = H::new();
    let c = sack_conn(&mut h, 30);
    assert_eq!(h.out().len(), 10);
    h.after(10 * MS);
    // s0 is lost; the ACKs of s1, s2, ... come 10 ms after they went.
    let ack = |h: &mut H, upto: u32| {
        h.seg(PEER_PORT, c.port, 1001, c.us, F_ACK, 65_535, &sack(&[(sq(&c, 1), sq(&c, upto))]), &[]);
        h.out().iter().map(|s| (s.seq.wrapping_sub(c.us) / 1460, s.data.len())).collect::<Vec<_>>()
    };
    // Slow start on what SACK delivers: two new segments each.
    assert_eq!(ack(&mut h, 2), vec![(10, 1460), (11, 1460)]);
    assert_eq!(ack(&mut h, 3), vec![(12, 1460), (13, 1460)]);
    // Three segments held above s0: RACK's reordering window is 0, s0 is
    // lost. Recovery: ssthresh 0.7 x 17,520; PRR lets the hole go now.
    assert_eq!(ack(&mut h, 4), vec![(0, 1460)]);
    let i = h.s.tcp_info(c.id).unwrap();
    assert_eq!((i.ssthresh, i.phase), (12_264, "recovery"));
    assert_eq!((h.s.stats.tcp.fast_retransmits, h.s.stats.tcp.sack_recoveries), (1, 1));
    // The pipe above ssthresh: new data in proportion, ssthresh / RecoverFS
    // (12,264 / 20,440) of what is delivered (292, then 1,168 bytes: less
    // than a segment).
    assert_eq!(ack(&mut h, 5), vec![]);
    assert_eq!(ack(&mut h, 6), vec![]);
    // The pipe at or below ssthresh: up to it, by slow start's bound
    // (SSRB): 584 bytes, then a segment each.
    assert_eq!(ack(&mut h, 7), vec![]);
    assert_eq!(ack(&mut h, 8), vec![(14, 1460)]);
    assert_eq!(ack(&mut h, 9), vec![(15, 1460)]);
    assert_eq!(ack(&mut h, 10), vec![(16, 1460)]);
    // Everything up to s14 acknowledged: recovery is over, the window is
    // ssthresh.
    h.after(10 * MS);
    h.seg(PEER_PORT, c.port, 1001, sq(&c, 14), F_ACK, 65_535, &[], &[]);
    let i = h.s.tcp_info(c.id).unwrap();
    assert_eq!((i.cwnd, i.phase), (12_264, "avoidance"));
    // Only the hole was sent again.
    assert_eq!(i.retransmitted, 1460);
}

#[test]
fn racks_timer_finds_a_loss_that_too_few_sacks_show() {
    let mut h = H::new();
    let c = sack_conn(&mut h, 3);
    assert_eq!(h.out().len(), 3);
    h.after(10 * MS);
    // s0 lost, s1 and s2 held: two SACKed segments are not enough at once;
    // the reordering window (a quarter of the minimum RTT) must pass.
    h.seg(PEER_PORT, c.port, 1001, c.us, F_ACK, 65_535, &sack(&[(sq(&c, 1), sq(&c, 2))]), &[]);
    h.seg(PEER_PORT, c.port, 1001, c.us, F_ACK, 65_535, &sack(&[(sq(&c, 1), sq(&c, 3))]), &[]);
    h.none();
    h.after(2_500 - 1);
    h.none();
    h.after(1);
    let r = h.one();
    assert_eq!((r.seq, r.data.len()), (c.us, 1460));
    assert_eq!(h.s.tcp_info(c.id).unwrap().phase, "recovery");
}

#[test]
fn reordering_widens_racks_window_instead_of_resending() {
    let mut h = H::new();
    let c = sack_conn(&mut h, 6);
    let _ = h.out();
    h.after(10 * MS);
    // s1 is SACKed before s0 comes: reordering, once s0 is acknowledged
    // after it.
    h.seg(PEER_PORT, c.port, 1001, c.us, F_ACK, 65_535, &sack(&[(sq(&c, 1), sq(&c, 2))]), &[]);
    h.after(MS);
    h.seg(PEER_PORT, c.port, 1001, sq(&c, 2), F_ACK, 65_535, &[], &[]);
    h.none();
    // Now three SACKed segments above s2 do not make it lost at once: the
    // reordering window (2.5 ms past its 11 ms RTT) must pass first.
    h.seg(PEER_PORT, c.port, 1001, sq(&c, 2), F_ACK, 65_535, &sack(&[(sq(&c, 3), sq(&c, 6))]), &[]);
    h.none();
    assert_eq!(h.s.stats.tcp.fast_retransmits, 0);
    h.after(2_500 - 1);
    h.none();
    h.after(1);
    let r = h.one();
    assert_eq!(r.seq, sq(&c, 2));
}

#[test]
fn a_tail_loss_probe_sends_the_last_segment_again() {
    let mut h = H::new();
    let c = sack_conn(&mut h, 4);
    assert_eq!(h.out().len(), 4);
    h.after(10 * MS);
    // s0 and s1 arrive; s2 and s3 are lost: nothing would tell the sender
    // until the RTO (300 ms).
    h.seg(PEER_PORT, c.port, 1001, sq(&c, 2), F_ACK, 65_535, &[], &[]);
    h.none();
    // Two SRTTs later (10 ms each): the probe, the last segment again.
    h.after(20 * MS - 1);
    h.none();
    h.after(1);
    let p = h.one();
    assert_eq!((p.seq, p.data.len()), (sq(&c, 3), 1460));
    assert_eq!(h.s.stats.tcp.tlp_probes, 1);
    // Its SACK shows s2 missing: RACK marks it lost at once.
    h.after(10 * MS);
    h.seg(PEER_PORT, c.port, 1001, sq(&c, 2), F_ACK, 65_535, &sack(&[(sq(&c, 3), sq(&c, 4))]), &[]);
    let r = h.one();
    assert_eq!((r.seq, r.data.len()), (sq(&c, 2), 1460));
    assert_eq!(h.s.stats.tcp.timeouts, 0);
}

#[test]
fn a_timeout_forgets_the_sacks_and_starts_from_one_segment() {
    let mut h = H::new();
    let c = sack_conn(&mut h, 4);
    let _ = h.out();
    h.after(10 * MS);
    // s2 held, s0, s1 and s3 lost, then silence: the probe goes (s3) and
    // then the RTO.
    h.seg(PEER_PORT, c.port, 1001, c.us, F_ACK, 65_535, &sack(&[(sq(&c, 2), sq(&c, 3))]), &[]);
    let _ = h.out();
    h.after(1000 * MS);
    let v = h.out();
    assert!(v.iter().any(|s| s.seq == c.us), "{v:?}");
    assert!(h.s.stats.tcp.timeouts >= 1);
    let i = h.s.tcp_info(c.id).unwrap();
    assert_eq!(i.phase, "timeout recovery");
    // The first segment comes back acknowledged with s2's SACK again; s1
    // goes, s2 does not.
    let start = h.s.stats.tcp.retransmits;
    h.seg(PEER_PORT, c.port, 1001, sq(&c, 1), F_ACK, 65_535, &sack(&[(sq(&c, 2), sq(&c, 3))]), &[]);
    let v = h.out();
    let seqs: Vec<u32> = v.iter().map(|s| (s.seq.wrapping_sub(c.us)) / 1460).collect();
    assert!(seqs.contains(&1) && !seqs.contains(&2), "{seqs:?}");
    assert!(h.s.stats.tcp.retransmits > start);
}

// ------------------------------------------------- recovery, no SACK ----

#[test]
fn without_sack_newreno_and_prr_repair_two_holes() {
    let mut h = H::new();
    let c = open_with(&mut h, 1000, 65_535, 10 * MS, &[]);
    h.send(&c, &[1u8; 1460 * 10]);
    assert_eq!(h.out().len(), 10);
    h.after(10 * MS);
    // s0 and s4 lost: three duplicate ACKs send s0.
    for k in 0..3 {
        h.seg(PEER_PORT, c.port, 1001, c.us, F_ACK, 65_535, &[], &[]);
        if k < 2 {
            h.none();
        }
    }
    let r = h.one();
    assert_eq!(r.seq, c.us);
    // The partial ACK (up to s4) sends s4.
    h.after(10 * MS);
    h.seg(PEER_PORT, c.port, 1001, sq(&c, 4), F_ACK, 65_535, &[], &[]);
    let v = h.out();
    assert_eq!(v[0].seq, sq(&c, 4));
    h.seg(PEER_PORT, c.port, 1001, sq(&c, 10), F_ACK, 65_535, &[], &[]);
    let i = h.s.tcp_info(c.id).unwrap();
    assert_eq!((i.retransmitted, i.phase), (2920, "avoidance"));
}

// ------------------------------------------------------- path MTU ----

/// ICMP "fragmentation needed" from a router, quoting `quoted` (a
/// datagram we sent) and naming `mtu`.
fn frag_needed(h: &mut H, quoted: &TcpSeen, mtu: u16, df: bool) {
    let router = Ipv4::new(192, 0, 2, 254);
    let tcp = tcp(ME, quoted.sport, PEER, quoted.dport, quoted.seq, quoted.ack, quoted.flags, quoted.win, &[], &[]);
    let mut q = ip(ME, PEER, 6, 7, if df { 0x4000 } else { 0 }, 64, &tcp[..8]);
    // The quote names the whole datagram's length.
    q[2..4].copy_from_slice(&(quoted.ip_len as u16).to_be_bytes());
    let rest = [0, 0, (mtu >> 8) as u8, mtu as u8];
    let m = icmp(3, 4, rest, &q);
    let f = ip_frame(OUR_MAC, router, ME, 1, &m);
    h.s.receive(h.now, &mut h.w, IF, &f);
}

#[test]
fn a_path_mtu_of_1280_shrinks_segments_without_slowing_down() {
    let mut h = H::new();
    let c = sack_conn(&mut h, 10);
    let v = h.out();
    assert!(v.iter().all(|s| s.df && s.ip_len == 1500), "DF on every segment");
    h.after(10 * MS);
    // Refused: not DF, an MTU under 576, a sequence number not in flight.
    frag_needed(&mut h, &v[3], 1280, false);
    frag_needed(&mut h, &v[3], 500, true);
    let mut old = v[3].clone();
    old.seq = c.us.wrapping_sub(5000);
    frag_needed(&mut h, &old, 1280, true);
    h.none();
    assert_eq!(h.s.stats.tcp.pmtu_refused, 2);
    let cwnd = h.s.tcp_info(c.id).unwrap().cwnd;
    // Taken: every segment goes again in pieces of 1240 bytes and the
    // rest, none larger than 1280, and the window is what it was.
    frag_needed(&mut h, &v[3], 1280, true);
    let r = h.out();
    assert_eq!(r.len(), 20);
    assert!(r.iter().all(|s| s.ip_len <= 1280 && s.df));
    assert_eq!(data_lens(&r[..2]), vec![1240, 220]);
    let i = h.s.tcp_info(c.id).unwrap();
    assert_eq!((i.mss, i.cwnd, h.s.stats.tcp.fast_retransmits), (1240, cwnd, 0));
    assert_eq!(h.s.stats.tcp.pmtu_updates, 1);
    // A new connection to the peer starts with the path's MSS; ours in
    // the SYN is still the interface's.
    let (id2, syn2) = h.connect();
    assert_eq!(syn2.mss, Some(1460));
    h.seg(PEER_PORT, syn2.sport, 50, syn2.seq + 1, F_SYN | F_ACK, 65_535, &mss_opt(1460), &[]);
    let _ = h.one();
    assert_eq!(h.s.tcp_info(id2).unwrap().mss, 1240);
}

// ---------------------------------------------- checksum offload ----

/// A driver that leaves TCP checksums for its device (and checks what it
/// is handed: the pseudo-header's sum in the field).
#[derive(Default)]
struct Offload {
    frames: Vec<Vec<u8>>,
    partial: usize,
}

impl Driver for Offload {
    fn transmit(&mut self, _iface: u32, len: usize, fill: &mut dyn FnMut(&mut [u8])) -> bool {
        let mut b = vec![0u8; len];
        fill(&mut b);
        self.frames.push(b);
        true
    }

    fn transmit_l4(&mut self, _iface: u32, len: usize, start: usize, offset: usize, fill: &mut dyn FnMut(&mut [u8])) -> bool {
        let mut b = vec![0u8; len];
        fill(&mut b);
        // The field holds the pseudo-header's sum, folded.
        let s = Ipv4(b[26..30].try_into().unwrap());
        let d = Ipv4(b[30..34].try_into().unwrap());
        let field = u16::from_be_bytes([b[start + offset], b[start + offset + 1]]);
        let p = [&s.0[..], &d.0[..], &[0, 6], &((len - start) as u16).to_be_bytes()].concat();
        assert_eq!(field, !csum(&p), "the pseudo-header's sum");
        // The device's work.
        b[start + offset..start + offset + 2].fill(0);
        let mut whole = p.clone();
        whole.extend_from_slice(&b[start..]);
        let c = csum(&whole);
        b[start + offset..start + offset + 2].copy_from_slice(&c.to_be_bytes());
        self.partial += 1;
        self.frames.push(b);
        true
    }
}

#[test]
fn tcp_checksums_are_left_to_the_device_and_trusted_when_it_checked() {
    let (mut s, _) = stack(false);
    let mut d = Offload::default();
    let id = s.tcp_open().unwrap();
    s.tcp_connect(0, &mut d, id, SockAddr::v4(PEER, 80)).unwrap();
    let syn = seen_tcp(&d.frames[0]);
    assert_eq!(d.partial, 1);
    let sa = tcp(PEER, 80, ME, syn.sport, 7, syn.seq + 1, F_SYN | F_ACK, 65_535, &mss_opt(1460), &[]);
    s.receive(0, &mut d, IF, &ip_frame(OUR_MAC, PEER, ME, 6, &sa));
    assert_eq!(s.tcp_state(id).unwrap(), State::Established);
    // A segment whose checksum is wrong: dropped, unless the device says
    // it checked it (then it is not summed again).
    let mut bad = tcp(PEER, 80, ME, syn.sport, 8, syn.seq + 1, F_ACK, 65_535, &[], b"abc");
    bad[16] ^= 0xFF;
    let f = ip_frame(OUR_MAC, PEER, ME, 6, &bad);
    s.receive(0, &mut d, IF, &f);
    assert_eq!(s.stats.dropped(crate::stack::Drop::TcpChecksum), 1);
    s.receive_checked(0, &mut d, IF, &f, true);
    let mut buf = [0u8; 8];
    assert_eq!(s.tcp_recv(0, &mut d, id, &mut buf), Ok(3));
    // Every TCP segment went with its checksum left to the device.
    assert_eq!(d.partial, d.frames.len());
}

// ------------------------------------------------------ review fixes ----

/// A path MTU learned from one connection applies to a connection a
/// listener makes later with the same peer: from its first segment.
#[test]
fn a_passive_connection_takes_the_path_mtu_already_learned() {
    let mut h = H::new();
    let _c = sack_conn(&mut h, 10);
    let v = h.out();
    h.after(10 * MS);
    frag_needed(&mut h, &v[3], 1280, true);
    let _ = h.out();
    assert_eq!(h.s.stats.tcp.pmtu_updates, 1);
    let (_l, p) = h.passive(5000, 65535);
    assert_eq!(h.s.tcp_info(p.id).unwrap().mss, 1240);
    h.send(&p, &vec![1u8; 3000]);
    let segs = h.out();
    assert!(!segs.is_empty() && segs.iter().all(|s| s.ip_len <= 1280), "{:?}", segs.iter().map(|s| s.ip_len).collect::<Vec<_>>());
}

/// A closed socket that gets old data again with a new FIN closes
/// gracefully: the old bytes are not new data.
#[test]
fn a_closed_socket_takes_old_data_with_a_fin_gracefully() {
    let mut h = H::new();
    let c = h.active(1000, 65535);
    h.to(&c, 1001, c.us, F_ACK, 65535, b"abc");
    let _ = h.out();
    assert_eq!(h.recv(&c).unwrap(), b"abc");
    h.s.tcp_close(h.now, &mut h.w, c.id).unwrap();
    let fin = h.one();
    assert_eq!(fin.flags, F_ACK | F_FIN);
    h.to(&c, 1001, c.us + 1, F_ACK | F_FIN, 65535, b"abc");
    let r = h.one();
    assert_eq!((r.flags, r.ack), (F_ACK, 1005));
}

/// A window probe the peer SACKs, then takes, leaves nothing on the
/// scoreboard.
#[test]
fn a_sacked_window_probe_leaves_the_scoreboard_clean() {
    let mut h = H::new();
    let c = open_with(&mut h, 1000, 1460, 10 * MS, &SACK_OK);
    h.send(&c, &[7u8; 3000]);
    let _ = h.out();
    h.to(&c, 1001, c.us + 1460, F_ACK, 0, &[]);
    h.after(300 * MS);
    let p = h.one();
    assert_eq!(p.data.len(), 1);
    h.seg(PEER_PORT, c.port, 1001, c.us + 1460, F_ACK, 0, &sack(&[(c.us + 1460, c.us + 1461)]), &[]);
    h.to(&c, 1001, c.us + 1460, F_ACK, 4000, &[]);
    let _ = h.out();
    h.to(&c, 1001, c.us + 2920, F_ACK, 4000, &[]);
    let _ = h.out();
    h.to(&c, 1001, c.us + 3000, F_ACK, 4000, &[]);
    let conn = h.s.tcp_conn(c.id).unwrap();
    assert_eq!((conn.scoreboard(), conn.pipe()), ((0, 0), 0));
}

/// Flights of two segments over a 200 µs path; the peer echoes timestamps
/// or not. Returns the tail-loss probes sent and the smoothed RTT.
fn sub_ms_flights(with_ts: bool) -> (u64, Option<u64>) {
    let mut h = H::new();
    let l = h.s.tcp_open().unwrap();
    h.s.tcp_bind(l, SockAddr::v4(Ipv4::UNSPECIFIED, 7)).unwrap();
    h.s.tcp_listen(l, 5).unwrap();
    let mut o = [&mss_opt(1460)[..], &SACK_OK].concat();
    if with_ts {
        o.extend(ts(5000, 0));
    }
    h.seg(PEER_PORT, 7, 100, 0, F_SYN, 65_535, &o, &[]);
    let sa = h.one();
    h.after(200);
    let our0 = sa.ts.map(|t| t.0).unwrap_or(0);
    let ack_opts = |val: u32| if with_ts { ts(5001, val) } else { vec![] };
    h.seg(PEER_PORT, 7, 101, sa.seq + 1, F_ACK, 65_535, &ack_opts(our0), &[]);
    let (id, _) = h.s.tcp_accept(l).unwrap();
    let c = C { id, port: 7, us: sa.seq + 1 };
    // Two full segments (the timestamps option takes 12 bytes of each).
    let flight = if with_ts { 2 * 1448 } else { 2 * 1460 };
    for _ in 0..200 {
        h.send(&c, &vec![1u8; flight]);
        let v = h.out();
        assert!(!v.is_empty());
        let first = v[0].ts.map(|t| t.0).unwrap_or(0);
        h.after(200);
        let last = v.last().unwrap();
        let end = last.seq.wrapping_add(last.data.len() as u32);
        h.seg(PEER_PORT, 7, 101, end, F_ACK, 65_535, &ack_opts(first), &[]);
        let _ = h.out();
        h.after(300);
    }
    (h.s.stats.tcp.tlp_probes, h.s.tcp_info(id).unwrap().srtt_us)
}

/// RTTs under a millisecond are measured in microseconds whether the
/// peer uses timestamps or not, so the probe timeout is not zero.
#[test]
fn sub_millisecond_rtts_with_timestamps_draw_no_tail_loss_probes() {
    for with_ts in [false, true] {
        let (probes, srtt) = sub_ms_flights(with_ts);
        assert_eq!(probes, 0, "timestamps {with_ts}");
        assert!(srtt.is_some_and(|s| (150..=300).contains(&s)), "timestamps {with_ts}: srtt {srtt:?}");
    }
}

/// A scaled window the peer fills to its edge (the field says 0) reopens
/// with a window update as the program reads, even in small reads.
#[test]
fn small_reads_of_a_full_scaled_window_send_a_window_update() {
    let mut h = H::new();
    let c = open_with(&mut h, 1000, 65535, 10 * MS, &ws(0));
    let mut seq = 1001u32;
    let total = 65_280usize;
    let mut sent = 0;
    while sent < total {
        let n = (total - sent).min(1460);
        h.to(&c, seq, c.us, F_ACK, 65535, &vec![5u8; n]);
        seq += n as u32;
        sent += n;
    }
    h.after(50 * MS);
    let acks = h.out();
    assert_eq!(acks.last().map(|a| (a.ack, a.win)), Some((seq, 0)));
    let mut buf = [0u8; 1000];
    let mut updates = Vec::new();
    let mut got = 0;
    while let Ok(n @ 1..) = h.s.tcp_recv(h.now, &mut h.w, c.id, &mut buf) {
        got += n;
        updates.extend(h.out().into_iter().map(|s| (got, s.win)));
    }
    assert_eq!(got, total);
    assert!(updates.first().is_some_and(|u| u.0 <= 3000 && u.1 > 0), "window updates {updates:?}");
}
