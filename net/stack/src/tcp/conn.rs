//! One TCP connection: RFC 9293's state machine and its event processing
//! (3.10), with RFC 5961's checks of RSTs, SYNs and ACKs, RFC 6298's
//! retransmission timer, the flow-control window with the silly window
//! syndrome avoided on both sides (RFC 9293 3.8.6.2), persist probes,
//! delayed ACKs, Nagle (3.7.4), out-of-order data kept within the window,
//! keep-alives (3.8.4) and TIME-WAIT; and what makes it fast and keeps it
//! fast when segments are lost (piece 4):
//!
//! * window scaling and timestamps (RFC 7323): the scale offered on every
//!   SYN, timestamps answered when the peer offers them but never offered
//!   (Windows's "allowed"), PAWS, RTT samples from them;
//! * SACK (RFC 2018) both ways, with D-SACK (RFC 2883) for duplicates, and
//!   a scoreboard of every segment in flight: which the peer holds, which
//!   are lost, when each was last sent;
//! * loss detection by RACK and tail-loss probes (RFC 8985), recovery by
//!   RFC 6675's rules (lost segments first, then new data, the pipe
//!   counted) with the window brought down by proportional rate reduction
//!   (RFC 6937); NewReno (RFC 6582) for a peer without SACK;
//! * congestion control through [`Congestion`]: CUBIC (RFC 9438) with
//!   HyStart++ (RFC 9406), an initial window of ten (RFC 6928);
//! * path MTU discovery (RFC 1191): segments too big for the path are sent
//!   again smaller, without a congestion response;
//! * receive and send buffers that grow with the connection (auto-tuning),
//!   within a budget for the whole stack, unless the program set them.
//!
//! A connection is driven by its owner (the stack): [`Conn::input`] for a
//! segment that belongs to it, [`Conn::timer`] when [`Conn::deadline`]
//! comes, and the calls of its socket. Segments to send go into the
//! [`Ctx`]; nothing here does I/O or reads a clock.
//!
//! Sequence space: the SYN takes `iss`; data byte `k` of the send buffer is
//! `snd_una + k`; the FIN, once queued, follows the last byte. `snd_max` is
//! RFC 9293's SND.NXT, the highest number sent; the scoreboard (`sent`)
//! holds one entry per segment from `snd_una` to `snd_max`.

use super::cc::{Ack, Congestion, Cubic, Reno};
use super::seg::{ACK, FIN, Header, MAX_SACK, PSH, RST, SYN, Segment, ge, gt, le, lt, within};
use super::{Cc, Ctx, Limiter, Seg, Timing};
use crate::addr::SockAddr;
use crate::stack::Error;
use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::vec::Vec;

/// RFC 9293's default send MSS when the peer sends no option (IPv4).
pub const DEFAULT_MSS: u32 = 536;
pub const DEFAULT_MSS_V6: u32 = 1220;
/// The smallest MSS taken from a peer (a smaller one is raised to this).
pub const MIN_MSS: u32 = 64;
/// The largest window field.
pub const MAX_WINDOW: u32 = 65_535;
/// The largest window shift (RFC 7323 2.3).
pub const MAX_WSCALE: u8 = 14;
/// Bytes of the timestamps option in a segment (with its two NOPs).
const TS_LEN: u32 = 12;
/// How long TS.Recent stays valid for PAWS (RFC 7323 5.5: 24 days).
const PAWS_IDLE_US: u64 = 24 * 24 * 3600 * 1_000_000;
/// RACK's minimum RTT is the smallest seen in this long.
const MIN_RTT_WINDOW_US: u64 = 10_000_000;
/// RFC 6675's DupThresh.
const DUP_THRESH: u32 = 3;
/// The RTO data starts with after the SYN was lost (RFC 6298 5.7).
const SYN_LOST_RTO_US: u64 = 3_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Closed,
    Listen,
    SynSent,
    SynReceived,
    Established,
    FinWait1,
    FinWait2,
    CloseWait,
    Closing,
    LastAck,
    TimeWait,
}

impl State {
    /// The name `netstat` prints.
    pub fn name(self) -> &'static str {
        match self {
            State::Closed => "CLOSED",
            State::Listen => "LISTENING",
            State::SynSent => "SYN_SENT",
            State::SynReceived => "SYN_RECEIVED",
            State::Established => "ESTABLISHED",
            State::FinWait1 => "FIN_WAIT_1",
            State::FinWait2 => "FIN_WAIT_2",
            State::CloseWait => "CLOSE_WAIT",
            State::Closing => "CLOSING",
            State::LastAck => "LAST_ACK",
            State::TimeWait => "TIME_WAIT",
        }
    }

    /// States in which data and a FIN may still be sent.
    fn sends(self) -> bool {
        matches!(self, State::Established | State::CloseWait | State::FinWait1 | State::Closing | State::LastAck)
    }
}

/// One segment in flight: the scoreboard's entry.
#[derive(Clone, Copy, Debug)]
struct Sent {
    seq: u32,
    /// Data bytes (the FIN, if it carries one, is one more).
    len: u32,
    fin: bool,
    /// A zero-window probe (one byte beyond the window).
    probe: bool,
    /// When it was last sent (µs).
    xmit: u64,
    /// Times it was sent again.
    retrans: u16,
    /// The peer holds it (a SACK block covered it).
    sacked: bool,
    /// Deemed lost and not yet sent again.
    lost: bool,
}

impl Sent {
    fn space(&self) -> u32 {
        self.len + u32::from(self.fin)
    }

    fn end(&self) -> u32 {
        self.seq.wrapping_add(self.space())
    }
}

/// `(t1, s1)` was sent after `(t2, s2)` (RFC 8985's RACK_sent_after).
fn sent_after(t1: u64, s1: u32, t2: u64, s2: u32) -> bool {
    t1 > t2 || (t1 == t2 && gt(s1, s2))
}

/// RACK's state (RFC 8985 6.1).
#[derive(Clone, Copy, Debug)]
struct Rack {
    /// The most recently sent segment the peer has (time, end).
    xmit: u64,
    end: u32,
    has: bool,
    /// The RTT of that delivery.
    rtt: u64,
    /// The highest end delivered.
    fack: u32,
    min_rtt: u64,
    min_rtt_at: u64,
    reordering_seen: bool,
    reo_wnd_mult: u64,
    reo_wnd_persist: u32,
    dsack_round: Option<u32>,
}

impl Rack {
    fn new() -> Rack {
        Rack { xmit: 0, end: 0, has: false, rtt: 0, fack: 0, min_rtt: u64::MAX, min_rtt_at: 0, reordering_seen: false, reo_wnd_mult: 1, reo_wnd_persist: 0, dsack_round: None }
    }

    /// Steps 1 and 2 for one segment just delivered; returns an RTT sample
    /// when the segment was sent once (or its retransmission is the one
    /// acknowledged, as far as can be told).
    fn delivered(&mut self, e: &Sent, now: u64, ambiguous: bool) -> Option<u64> {
        // Step 2: reordering is a segment sent once and delivered below
        // the highest delivered.
        if !self.has || gt(e.end(), self.fack) {
            self.fack = e.end();
        } else if lt(e.end(), self.fack) && e.retrans == 0 {
            self.reordering_seen = true;
        }
        // Step 1: the ACK may be for the original of a retransmitted
        // segment (its timestamp says so, or it came too soon).
        let rtt = now.saturating_sub(e.xmit);
        if e.retrans > 0 && (ambiguous || rtt < self.min_rtt) {
            return None;
        }
        self.rtt = rtt;
        if rtt <= self.min_rtt || now.saturating_sub(self.min_rtt_at) > MIN_RTT_WINDOW_US {
            self.min_rtt = rtt;
            self.min_rtt_at = now;
        }
        if !self.has || sent_after(e.xmit, e.end(), self.xmit, self.end) {
            self.xmit = e.xmit;
            self.end = e.end();
            self.has = true;
        }
        (e.retrans == 0).then_some(rtt)
    }
}

pub struct Conn {
    pub state: State,
    pub local: SockAddr,
    pub remote: SockAddr,
    /// Made by a listener: a RST in SYN-RECEIVED just ends it (RFC 9293:
    /// "return to LISTEN"), and its SYN-ACK is retried fewer times.
    pub passive: bool,
    /// The socket was closed: the connection finishes on its own, then
    /// goes; data that still arrives draws a RST (RFC 1122 4.2.2.13).
    pub orphan: bool,
    pub nodelay: bool,
    pub keepalive: bool,
    /// Over the loopback interface: the delayed ACK of a short segment
    /// goes as soon as the program has read all there is (Nagle holds the
    /// sender's next short segment until it), not 40 ms later.
    pub loopback: bool,
    /// Something a waiting caller may care about changed (data, space,
    /// the state, an error).
    pub notify: bool,
    /// Why the connection ended; every call reports it after that.
    pub error: Option<Error>,
    /// The last soft ICMP error (kept, not acted on: RFC 1122 4.2.3.9).
    pub soft_error: Option<Error>,
    pub iss: u32,
    pub snd_una: u32,
    /// RFC 9293's SND.NXT: the highest sequence number sent.
    pub snd_max: u32,
    /// The peer's window (scaled).
    pub snd_wnd: u32,
    snd_wl1: u32,
    snd_wl2: u32,
    max_snd_wnd: u32,
    sndbuf: VecDeque<u8>,
    pub sndbuf_cap: usize,
    sndbuf_max: usize,
    /// A FIN follows the send buffer (shutdown or close).
    fin_queued: bool,
    fin_acked: bool,
    pub irs: u32,
    pub rcv_nxt: u32,
    /// The right edge of the window last advertised (never moved left).
    rcv_adv: u32,
    /// The right edge the last ACK sent actually said: below `rcv_adv` by
    /// what the window field's scale drops.
    rcv_edge_sent: u32,
    rcvbuf: VecDeque<u8>,
    pub rcvbuf_cap: usize,
    rcvbuf_max: usize,
    /// Out-of-order data: separate ranges, sorted, none touching another.
    ooo: Vec<(u32, Vec<u8>)>,
    /// The sequence number of a FIN that came out of order.
    ooo_fin: Option<u32>,
    fin_rcvd: bool,
    /// Sequence numbers of the segments that most recently made or
    /// changed an out-of-order range, newest first (SACK's order, RFC 2018
    /// 4).
    sack_recent: Vec<u32>,
    /// A duplicate to report in the next ACK's first block (RFC 2883).
    dsack: Option<(u32, u32)>,
    /// The send MSS (the peer's, within the path's), and ours (sent in
    /// the SYN, from the interface's MTU).
    pub mss: u32,
    peer_mss: u32,
    /// The path MTU's MSS (u32::MAX until ICMP says otherwise).
    path_mss: u32,
    pub our_mss: u16,
    /// The window shift we offer, and (ours, theirs) once both sent one.
    our_shift: u8,
    pub wscale: Option<(u8, u8)>,
    /// SACK-permitted was sent both ways.
    pub sack_ok: bool,
    /// The peer offered timestamps and we answered.
    pub ts_ok: bool,
    ts_recent: u32,
    ts_recent_at: u64,
    ts_offset: u32,
    last_ack_sent: u32,
    rto_at: Option<u64>,
    persist_at: Option<u64>,
    delack_at: Option<u64>,
    keepalive_at: Option<u64>,
    /// SIO_KEEPALIVE_VALS: this connection's idle time and probe interval
    /// (microseconds), in place of the stack's.
    keepalive_times: Option<(u64, u64)>,
    /// TIME-WAIT's end, or a closed socket's FIN-WAIT-2 limit.
    wait_at: Option<u64>,
    /// The tail-loss probe's timer, and RACK's reordering timer.
    pto_at: Option<u64>,
    reo_at: Option<u64>,
    pub srtt: Option<u64>,
    pub rttvar: u64,
    pub rto: u64,
    /// The segment being timed (Karn: never a retransmitted one).
    rtt_probe: Option<(u32, u64)>,
    /// Retransmission timeouts in a row.
    retries: u32,
    /// RSTs that refused our SYN, and whether the timer now sends it
    /// again for one.
    refusals: u32,
    refused_retry: bool,
    syn_retransmitted: bool,
    persist_shift: u32,
    probes_unanswered: u32,
    cc: Box<dyn Congestion>,
    /// The scoreboard: the segments from `snd_una` to `snd_max`.
    sent: VecDeque<Sent>,
    sacked_bytes: u32,
    sacked_segs: u32,
    lost_bytes: u32,
    /// Without SACK: a segment's worth for each duplicate ACK, as if each
    /// were a SACK of a segment we cannot name (until SND.UNA moves past
    /// them).
    dup_bytes: u32,
    pub dupacks: u32,
    recover: u32,
    pub in_recovery: bool,
    /// Sending again after a timeout, until `recover` is acknowledged.
    rto_recovery: bool,
    recovery_at: u64,
    /// Proportional rate reduction (RFC 6937).
    prr_delivered: u64,
    prr_out: u64,
    recover_fs: u64,
    rack: Rack,
    /// A tail-loss probe's episode: the sequence number it must see
    /// acknowledged, and whether it was a retransmission.
    tlp_end: Option<u32>,
    tlp_retrans: bool,
    /// Receive-side auto-tuning: the receiver's estimate of the RTT, the
    /// window being timed, and what the program read in this RTT.
    rcv_rtt: Option<u64>,
    rcv_rtt_mark: Option<(u32, u64)>,
    copied: usize,
    space_at: u64,
    /// Bytes of buffer growth charged to the stack's budget.
    pub tuned: u64,
    /// Data segments received since the last ACK sent.
    unacked_segs: u32,
    /// The last segment the delayed ACK waits on was shorter than the
    /// MSS (one Nagle may be holding the next behind).
    short_unacked: bool,
    /// An ACK must go out now (if no data segment carries it).
    ack_now: bool,
    ka_sent: u32,
    /// This connection's challenge ACKs (RFC 5961 7).
    challenge: Limiter,
    pub last_heard: u64,
    /// Bytes sent again, for this connection's figures.
    pub retransmitted: u64,
}

/// The smallest shift with which `max` bytes fit in the window field.
fn shift_for(max: usize) -> u8 {
    let mut s = 0;
    while s < MAX_WSCALE && (max >> s) > MAX_WINDOW as usize {
        s += 1;
    }
    s
}

impl Conn {
    fn new(local: SockAddr, remote: SockAddr, iss: u32, our_mss: u16, t: &Timing, now: u64) -> Conn {
        let rcvbuf_max = t.rcvbuf_max.max(t.rcvbuf);
        Conn {
            state: State::Closed,
            local,
            remote,
            passive: false,
            orphan: false,
            nodelay: false,
            keepalive: false,
            loopback: false,
            notify: false,
            error: None,
            soft_error: None,
            iss,
            snd_una: iss,
            snd_max: iss,
            snd_wnd: 0,
            snd_wl1: 0,
            snd_wl2: 0,
            max_snd_wnd: 0,
            sndbuf: VecDeque::new(),
            sndbuf_cap: t.sndbuf,
            sndbuf_max: t.sndbuf_max.max(t.sndbuf),
            fin_queued: false,
            fin_acked: false,
            irs: 0,
            rcv_nxt: 0,
            rcv_adv: 0,
            rcv_edge_sent: 0,
            rcvbuf: VecDeque::new(),
            rcvbuf_cap: t.rcvbuf,
            rcvbuf_max,
            ooo: Vec::new(),
            ooo_fin: None,
            fin_rcvd: false,
            sack_recent: Vec::new(),
            dsack: None,
            mss: DEFAULT_MSS.min(u32::from(our_mss)),
            peer_mss: DEFAULT_MSS,
            path_mss: u32::MAX,
            our_mss,
            our_shift: shift_for(rcvbuf_max),
            wscale: None,
            sack_ok: false,
            ts_ok: false,
            ts_recent: 0,
            ts_recent_at: 0,
            // RFC 7323 5.4: a clock with a random offset per connection
            // (from the keyed hash behind the ISN).
            ts_offset: iss.rotate_left(11) ^ 0x6A09_E667,
            last_ack_sent: 0,
            rto_at: None,
            persist_at: None,
            delack_at: None,
            keepalive_at: None,
            keepalive_times: None,
            wait_at: None,
            pto_at: None,
            reo_at: None,
            srtt: None,
            rttvar: 0,
            rto: t.rto_initial_us,
            rtt_probe: None,
            retries: 0,
            refusals: 0,
            refused_retry: false,
            syn_retransmitted: false,
            persist_shift: 0,
            probes_unanswered: 0,
            cc: Box::new(Reno::new(DEFAULT_MSS)),
            sent: VecDeque::new(),
            sacked_bytes: 0,
            sacked_segs: 0,
            lost_bytes: 0,
            dup_bytes: 0,
            dupacks: 0,
            recover: iss,
            in_recovery: false,
            rto_recovery: false,
            recovery_at: 0,
            prr_delivered: 0,
            prr_out: 0,
            recover_fs: 1,
            rack: Rack::new(),
            tlp_end: None,
            tlp_retrans: false,
            rcv_rtt: None,
            rcv_rtt_mark: None,
            copied: 0,
            space_at: now,
            tuned: 0,
            unacked_segs: 0,
            short_unacked: false,
            ack_now: false,
            ka_sent: 0,
            challenge: Limiter::new(t.challenge_burst),
            last_heard: now,
            retransmitted: 0,
        }
    }

    /// An active open: sends the SYN (RFC 9293 3.10.1) with the MSS, the
    /// window scale and SACK-permitted (as Windows's SYN; no timestamps).
    pub fn connect(local: SockAddr, remote: SockAddr, iss: u32, our_mss: u16, ctx: &mut Ctx) -> Conn {
        let mut c = Conn::new(local, remote, iss, our_mss, ctx.t, ctx.now);
        c.state = State::SynSent;
        c.snd_max = iss.wrapping_add(1);
        c.rtt_probe = Some((iss, ctx.now));
        c.rto_at = Some(ctx.now + c.rto);
        ctx.stats.active_opens += 1;
        c.emit(ctx, iss, SYN, Vec::new());
        c
    }

    /// A passive open: a listener's SYN came; sends the SYN-ACK with the
    /// options the SYN offered (RFC 7323 2.2 and 3.2, RFC 2018 2).
    pub fn accept(local: SockAddr, remote: SockAddr, syn: &Segment, iss: u32, our_mss: u16, ctx: &mut Ctx) -> Conn {
        let mut c = Conn::new(local, remote, iss, our_mss, ctx.t, ctx.now);
        c.state = State::SynReceived;
        c.passive = true;
        c.irs = syn.seq;
        c.rcv_nxt = syn.seq.wrapping_add(1);
        c.rcv_adv = c.rcv_nxt;
        c.syn_options(syn, ctx.now);
        c.snd_wnd = u32::from(syn.window);
        c.max_snd_wnd = c.snd_wnd;
        c.snd_wl1 = syn.seq;
        c.snd_max = iss.wrapping_add(1);
        c.rtt_probe = Some((iss, ctx.now));
        c.rto_at = Some(ctx.now + c.rto);
        ctx.stats.passive_opens += 1;
        c.emit(ctx, iss, SYN | ACK, Vec::new());
        c
    }

    /// What the peer's SYN (or SYN-ACK) offered: its MSS, window scale,
    /// SACK and timestamps. Timestamps are taken only from a listener's
    /// SYN (we never offer them, so no other SYN can agree on them).
    fn syn_options(&mut self, s: &Segment, now: u64) {
        // Without the option: 536 over IPv4, 1220 over IPv6 (RFC 9293
        // 3.7.1, RFC 8200 8.3).
        let default = if self.remote.addr.is_v6() { DEFAULT_MSS_V6 } else { DEFAULT_MSS };
        self.peer_mss = s.opts.mss.map_or(default, u32::from).max(MIN_MSS);
        self.mss = self.peer_mss.min(u32::from(self.our_mss)).min(self.path_mss);
        self.wscale = s.opts.wscale.map(|w| (self.our_shift, w.min(MAX_WSCALE)));
        self.sack_ok = s.opts.sack_ok;
        if self.passive {
            if let Some((v, _)) = s.opts.timestamp {
                self.ts_ok = true;
                self.ts_recent = v;
                self.ts_recent_at = now;
            }
        }
        if self.wscale.is_none() {
            // Without scaling the window cannot pass 65,535 bytes.
            self.rcvbuf_max = self.rcvbuf_cap;
        }
    }

    // ------------------------------------------------------- queries ----

    /// Bytes received and not yet read.
    pub fn unread(&self) -> usize {
        self.rcvbuf.len()
    }

    /// Bytes in the send buffer (sent and not acknowledged, or not sent).
    pub fn unsent(&self) -> usize {
        self.sndbuf.len()
    }

    /// Bytes in the send buffer: not yet sent or not yet acknowledged.
    pub fn send_buffered(&self) -> usize {
        self.sndbuf.len()
    }

    pub fn send_space(&self) -> usize {
        self.sndbuf_cap.saturating_sub(self.sndbuf.len())
    }

    /// The peer has closed its side and everything before its FIN was read.
    pub fn at_eof(&self) -> bool {
        self.fin_rcvd && self.rcvbuf.is_empty()
    }

    /// The peer's FIN has come (data before it may still be unread).
    pub fn fin_received(&self) -> bool {
        self.fin_rcvd
    }

    /// The write side is shut down.
    pub fn write_shut(&self) -> bool {
        self.fin_queued
    }

    pub fn out_of_order_ranges(&self) -> usize {
        self.ooo.len()
    }

    /// Bytes kept out of order.
    pub fn out_of_order_bytes(&self) -> usize {
        self.ooo.iter().map(|(_, d)| d.len()).sum()
    }

    pub fn cwnd(&self) -> u32 {
        self.cc.cwnd()
    }

    pub fn ssthresh(&self) -> u32 {
        self.cc.ssthresh()
    }

    pub fn congestion(&self) -> &'static str {
        self.cc.name()
    }

    /// Slow start, conservative slow start, avoidance or recovery.
    pub fn phase(&self) -> &'static str {
        if self.in_recovery {
            "recovery"
        } else if self.rto_recovery {
            "timeout recovery"
        } else {
            self.cc.phase()
        }
    }

    /// The window this connection advertises now (bytes).
    pub fn rcv_wnd(&self) -> u32 {
        self.rcv_adv.wrapping_sub(self.rcv_nxt)
    }

    /// Bytes in flight by RFC 6675's count: sent, neither acknowledged,
    /// held by the peer nor deemed lost.
    pub fn pipe(&self) -> u32 {
        self.snd_max.wrapping_sub(self.snd_una).saturating_sub(self.sacked_bytes).saturating_sub(self.lost_bytes).saturating_sub(self.dup_bytes)
    }

    /// Segments in flight, and those the peer holds by SACK.
    pub fn scoreboard(&self) -> (usize, u32) {
        (self.sent.len(), self.sacked_segs)
    }

    /// When [`timer`](Self::timer) must run next.
    pub fn deadline(&self) -> Option<u64> {
        [self.rto_at, self.persist_at, self.delack_at, self.keepalive_at, self.wait_at, self.pto_at, self.reo_at].into_iter().flatten().min()
    }

    fn rcv_shift(&self) -> u8 {
        self.wscale.map_or(0, |w| w.0)
    }

    fn snd_shift(&self) -> u8 {
        self.wscale.map_or(0, |w| w.1)
    }

    fn tsval(&self, now: u64) -> u32 {
        ((now / 1000) as u32).wrapping_add(self.ts_offset)
    }

    // -------------------------------------------------------- output ----

    fn free_space(&self) -> u32 {
        self.rcvbuf_cap.saturating_sub(self.rcvbuf.len()).min(u32::MAX as usize) as u32
    }

    /// The window to advertise (bytes). The right edge moves only by at
    /// least min(half the buffer, one MSS) (the receiver's SWS avoidance,
    /// RFC 9293 3.8.6.2.2) and never to the left.
    fn advertise(&mut self) -> u32 {
        let max = MAX_WINDOW << self.rcv_shift();
        let free = self.free_space().min(max);
        let right = self.rcv_nxt.wrapping_add(free);
        let step = ((self.rcvbuf_cap / 2) as u32).min(self.mss).max(1);
        if lt(self.rcv_adv, self.rcv_nxt) {
            self.rcv_adv = self.rcv_nxt;
        }
        if gt(right, self.rcv_adv) && right.wrapping_sub(self.rcv_adv) >= step {
            self.rcv_adv = right;
        }
        self.rcv_adv.wrapping_sub(self.rcv_nxt).min(max)
    }

    /// The SACK blocks for an ACK: a D-SACK first, then the range the last
    /// segment went into, then the others most recent first, as many as fit
    /// beside the other options (RFC 2018 4, RFC 2883 4).
    fn sack_blocks(&self, out: &mut [(u32, u32); MAX_SACK]) -> u8 {
        let max = if self.ts_ok { 3 } else { MAX_SACK };
        let mut n = 0;
        if let Some(d) = self.dsack {
            out[0] = d;
            n = 1;
        }
        let range = |s: &(u32, Vec<u8>)| (s.0, s.0.wrapping_add(s.1.len() as u32));
        for &seq in &self.sack_recent {
            if n >= max {
                break;
            }
            if let Some(r) = self.ooo.iter().find(|r| within(r.0, seq, r.0.wrapping_add(r.1.len() as u32))).map(range) {
                if !out[..n].contains(&r) {
                    out[n] = r;
                    n += 1;
                }
            }
        }
        for r in self.ooo.iter().rev().map(range) {
            if n >= max {
                break;
            }
            if !out[..n].contains(&r) {
                out[n] = r;
                n += 1;
            }
        }
        n as u8
    }

    /// The bytes of options a segment with data carries now.
    fn options_len(&self) -> u32 {
        let mut n = if self.ts_ok { TS_LEN } else { 0 };
        if self.sack_ok && (!self.ooo.is_empty() || self.dsack.is_some()) {
            let max = if self.ts_ok { 3 } else { MAX_SACK };
            let blocks = (self.ooo.len() + usize::from(self.dsack.is_some())).min(max) as u32;
            n += 4 + 8 * blocks;
        }
        n
    }

    /// The most data a segment may carry now: the MSS less the options
    /// (RFC 6691).
    fn payload_max(&self) -> u32 {
        self.mss.saturating_sub(self.options_len()).max(1)
    }

    fn emit(&mut self, ctx: &mut Ctx, seq: u32, flags: u8, data: Vec<u8>) {
        let has_ack = flags & ACK != 0;
        let syn = flags & SYN != 0;
        let rst = flags & RST != 0;
        let ack = if has_ack { self.rcv_nxt } else { 0 };
        let wnd = if rst { 0 } else { self.advertise() };
        // The window of a SYN is never scaled (RFC 7323 2.2).
        let window = if syn { wnd.min(MAX_WINDOW) } else { (wnd >> self.rcv_shift()).min(MAX_WINDOW) } as u16;
        if has_ack {
            self.unacked_segs = 0;
            self.delack_at = None;
            self.ack_now = false;
            self.last_ack_sent = self.rcv_nxt;
            let sent = if syn { u32::from(window) } else { u32::from(window) << self.rcv_shift() };
            self.rcv_edge_sent = self.rcv_nxt.wrapping_add(sent);
        }
        if rst {
            ctx.stats.resets_out += 1;
        }
        ctx.stats.segs_out += 1;
        let mut head = Header { src_port: self.local.port, dst_port: self.remote.port, seq, ack, flags, window, ..Header::default() };
        if syn {
            head.mss = Some(self.our_mss);
            if self.state == State::SynSent {
                head.wscale = Some(self.our_shift);
                head.sack_ok = true;
            } else {
                head.wscale = self.wscale.map(|w| w.0);
                head.sack_ok = self.sack_ok;
            }
        }
        if self.ts_ok && !rst {
            head.ts = Some((self.tsval(ctx.now), self.ts_recent));
        }
        if self.sack_ok && has_ack && !syn && !rst {
            head.sack_n = self.sack_blocks(&mut head.sack);
            self.dsack = None;
        }
        ctx.out.push(Seg { src: self.local, dst: self.remote, head, data });
    }

    /// A segment without data carries SND.NXT (`snd_max`).
    fn send_ack(&mut self, ctx: &mut Ctx) {
        let seq = self.snd_max;
        self.emit(ctx, seq, ACK, Vec::new());
    }

    /// `<SEQ=SEG.ACK><CTL=RST>`: the answer to an unacceptable ACK.
    fn rst_reply(&mut self, ctx: &mut Ctx, seq: u32) {
        self.emit(ctx, seq, RST, Vec::new());
    }

    /// An ACK in answer to a segment RFC 5961 doubts, within the
    /// connection's limit and then the stack's.
    fn challenge_ack(&mut self, ctx: &mut Ctx) {
        let t = ctx.t;
        if self.challenge.take(ctx.now, t.challenge_burst, t.challenge_interval_us) && ctx.challenge.take(ctx.now, t.challenge_global, t.challenge_global_us) {
            ctx.stats.challenge_acks += 1;
            self.send_ack(ctx);
        } else {
            ctx.stats.challenge_limited += 1;
        }
    }

    fn syn_segment(&mut self, ctx: &mut Ctx) {
        let flags = if self.state == State::SynReceived { SYN | ACK } else { SYN };
        let iss = self.iss;
        self.emit(ctx, iss, flags, Vec::new());
    }

    fn arm_rto(&mut self, now: u64) {
        if self.rto_at.is_none() {
            self.rto_at = Some(now + self.rto);
        }
    }

    /// The first segment deemed lost, if any.
    fn next_lost(&self) -> Option<usize> {
        if self.lost_bytes == 0 {
            return None;
        }
        self.sent.iter().position(|e| e.lost && !e.sacked)
    }

    /// Splits entry `i` after `len` bytes (a segment sent again smaller).
    fn split(&mut self, i: usize, len: u32) {
        let e = self.sent[i];
        if e.len <= len {
            return;
        }
        let first = Sent { len, fin: false, ..e };
        let rest = Sent { seq: e.seq.wrapping_add(len), len: e.len - len, ..e };
        self.sent[i] = first;
        self.sent.insert(i + 1, rest);
    }

    /// Sends entry `i` of the scoreboard again.
    fn resend(&mut self, ctx: &mut Ctx, i: usize) {
        let pmax = self.payload_max();
        self.split(i, pmax);
        let e = self.sent[i];
        let off = e.seq.wrapping_sub(self.snd_una) as usize;
        let data: Vec<u8> = self.sndbuf.range(off..off + e.len as usize).copied().collect();
        let mut flags = ACK;
        if e.len > 0 && off + e.len as usize == self.sndbuf.len() {
            flags |= PSH;
        }
        if e.fin {
            flags |= FIN;
        }
        {
            let s = &mut self.sent[i];
            if s.lost {
                s.lost = false;
                self.lost_bytes = self.lost_bytes.saturating_sub(s.space());
            }
            s.retrans = s.retrans.saturating_add(1);
            s.xmit = ctx.now;
        }
        ctx.stats.retransmits += 1;
        ctx.stats.bytes_retransmitted += u64::from(e.len);
        self.retransmitted += u64::from(e.len);
        if self.rtt_probe.is_some_and(|(p, _)| within(e.seq, p, e.end()) || le(e.seq, p)) {
            self.rtt_probe = None;
        }
        if self.in_recovery {
            self.prr_out += u64::from(e.space());
        }
        self.arm_rto(ctx.now);
        self.emit(ctx, e.seq, flags, data);
    }

    /// Sends one segment of new data of at most `max` bytes (and the FIN
    /// when it is due); false if there was nothing to send.
    fn send_new(&mut self, ctx: &mut Ctx, max: u32, check_sws: bool) -> bool {
        let buffered = self.sndbuf.len() as u32;
        let off = self.snd_max.wrapping_sub(self.snd_una);
        let fin_sent = self.fin_queued && off > buffered;
        let avail = buffered.saturating_sub(off);
        let len = avail.min(max).min(self.payload_max());
        let fin_now = self.fin_queued && !fin_sent && !self.fin_acked && off + len == buffered;
        if len == 0 && !fin_now {
            return false;
        }
        if check_sws && len > 0 && !fin_now {
            // Sender SWS avoidance with Nagle deciding what counts as
            // pushed: a full segment, or all that is queued when nothing
            // is outstanding (or Nagle is off), or half the largest window
            // the peer offered.
            let pushed = self.nodelay || off == 0;
            let ok = len == self.payload_max() || (len == avail && pushed) || (self.max_snd_wnd > 0 && 2 * len >= self.max_snd_wnd);
            if !ok {
                return false;
            }
        }
        let seq = self.snd_max;
        let data: Vec<u8> = self.sndbuf.range(off as usize..(off + len) as usize).copied().collect();
        let mut flags = ACK;
        if len > 0 && off + len == buffered {
            flags |= PSH;
        }
        if fin_now {
            flags |= FIN;
        }
        ctx.stats.bytes_out += u64::from(len);
        if self.rtt_probe.is_none() && len > 0 {
            self.rtt_probe = Some((seq, ctx.now));
        }
        let e = Sent { seq, len, fin: fin_now, probe: false, xmit: ctx.now, retrans: 0, sacked: false, lost: false };
        self.snd_max = e.end();
        self.sent.push_back(e);
        if self.in_recovery {
            self.prr_out += u64::from(e.space());
        }
        self.arm_rto(ctx.now);
        self.persist_at = None;
        self.emit(ctx, seq, flags, data);
        true
    }

    /// Sends what the windows allow: segments deemed lost first, then new
    /// data (RFC 6675's NextSeg, rules 1 and 2), the pipe within the
    /// congestion window; then the FIN if it is due. `force` sends one
    /// segment the sender's SWS rules would hold back (the persist timer's
    /// override, RFC 9293 3.8.6.2.1).
    fn output_inner(&mut self, ctx: &mut Ctx, mut force: bool) {
        if !self.state.sends() {
            return;
        }
        loop {
            let cwnd = self.cc.cwnd();
            if let Some(i) = self.next_lost() {
                let len = self.sent[i].space().min(self.payload_max());
                if self.pipe().saturating_add(len) > cwnd {
                    break;
                }
                self.resend(ctx, i);
                continue;
            }
            let off = self.snd_max.wrapping_sub(self.snd_una);
            let room = self.snd_wnd.saturating_sub(off).min(cwnd.saturating_sub(self.pipe()));
            if !self.send_new(ctx, room, !force) {
                break;
            }
            force = false;
            if self.fin_queued && self.snd_max.wrapping_sub(self.snd_una) > self.sndbuf.len() as u32 {
                break;
            }
        }
        // Data waits with nothing in flight: the persist timer probes a
        // closed window and overrides the SWS rules for a small one.
        let off = self.snd_max.wrapping_sub(self.snd_una);
        let waiting = (off as usize) < self.sndbuf.len();
        let idle = self.sent.iter().all(|e| e.probe);
        if waiting && idle && self.rto_at.is_none() && self.persist_at.is_none() {
            self.persist_at = Some(ctx.now + self.persist_interval(ctx.t));
        }
    }

    /// Sends what may be sent, and an ACK that is due if nothing carried it.
    pub fn output(&mut self, ctx: &mut Ctx) {
        self.output_inner(ctx, false);
        if self.ack_now {
            self.send_ack(ctx);
        }
    }

    fn persist_interval(&self, t: &Timing) -> u64 {
        let base = self.rto.max(t.rto_min_us);
        base.checked_shl(self.persist_shift).unwrap_or(u64::MAX).min(t.rto_max_us)
    }

    // ---------------------------------------------------------- input ----

    /// A segment for this connection (its addresses and ports match).
    pub fn input(&mut self, s: &Segment, ctx: &mut Ctx) {
        self.last_heard = ctx.now;
        self.ka_sent = 0;
        if self.keepalive && self.keepalive_at.is_some() {
            self.keepalive_at = Some(ctx.now + self.ka_idle(ctx.t));
        }
        match self.state {
            State::Closed | State::Listen => {}
            State::SynSent => self.syn_sent(s, ctx),
            _ => {
                if self.ts_ok && !s.has(RST) {
                    match s.opts.timestamp {
                        // RFC 7323 3.2: a segment without timestamps on a
                        // connection that uses them is dropped.
                        None => {
                            ctx.stats.no_timestamp += 1;
                            return;
                        }
                        // PAWS (5.3): an old timestamp is a segment from an
                        // earlier wrap of the sequence space.
                        Some((v, _)) if lt(v, self.ts_recent) && ctx.now.saturating_sub(self.ts_recent_at) < PAWS_IDLE_US => {
                            ctx.stats.paws_drops += 1;
                            self.send_ack(ctx);
                            return;
                        }
                        _ => {}
                    }
                }
                self.synchronized(s, ctx)
            }
        }
    }

    /// RFC 9293 3.10.7.3, SYN-SENT.
    fn syn_sent(&mut self, s: &Segment, ctx: &mut Ctx) {
        let ack_ok = s.has(ACK) && gt(s.ack, self.iss) && le(s.ack, self.snd_max);
        if s.has(ACK) && !ack_ok {
            if !s.has(RST) {
                self.rst_reply(ctx, s.ack);
            }
            return;
        }
        if s.has(RST) {
            if ack_ok {
                ctx.stats.resets_in += 1;
                if self.refusals < ctx.t.refused_retries {
                    // Refused: the SYN goes again a little later, as
                    // Windows sends it, before the connect fails.
                    self.refusals += 1;
                    self.refused_retry = true;
                    self.rtt_probe = None;
                    self.rto_at = Some(ctx.now + ctx.t.refused_retry_us);
                } else {
                    self.die(Some(Error::Refused));
                }
            }
            return;
        }
        if !s.has(SYN) {
            return;
        }
        self.irs = s.seq;
        self.rcv_nxt = s.seq.wrapping_add(1);
        self.rcv_adv = self.rcv_nxt;
        self.syn_options(s, ctx.now);
        self.snd_wnd = u32::from(s.window);
        self.max_snd_wnd = self.snd_wnd;
        self.snd_wl1 = s.seq;
        self.snd_wl2 = s.ack;
        if ack_ok {
            self.snd_una = s.ack;
            self.established(ctx);
            self.ack_now = true;
            if !s.data.is_empty() || s.has(FIN) {
                self.text(s.seq.wrapping_add(1), s.data, s.has(FIN), ctx);
            }
            self.output(ctx);
        } else {
            // A simultaneous open: our SYN again, with the ACK of theirs.
            self.state = State::SynReceived;
            self.notify = true;
            self.rtt_probe = None;
            self.syn_segment(ctx);
            self.rto_at = Some(ctx.now + self.rto);
        }
    }

    /// SYN-RECEIVED (or SYN-SENT after a SYN-ACK) becomes ESTABLISHED.
    fn established(&mut self, ctx: &mut Ctx) {
        self.state = if self.fin_queued { State::FinWait1 } else { State::Established };
        self.retries = 0;
        if let Some((p, t)) = self.rtt_probe.take() {
            if gt(self.snd_una, p) {
                self.rtt_sample(ctx.now.saturating_sub(t), ctx.t);
            }
        }
        // RFC 6298 5.7: after a SYN was retransmitted (and never timed)
        // the data starts with an RTO of 3 s, not the SYN's backed-off one.
        if self.syn_retransmitted && self.srtt.is_none() {
            self.rto = SYN_LOST_RTO_US.clamp(ctx.t.rto_min_us, ctx.t.rto_max_us);
        }
        self.rto_at = None;
        self.cc = match ctx.t.congestion {
            Cc::Cubic => Box::new(Cubic::new(self.mss)),
            Cc::Reno => Box::new(Reno::new(self.mss)),
        };
        self.recover = self.snd_una;
        self.rack.fack = self.snd_una;
        self.notify = true;
        if self.keepalive {
            self.keepalive_at = Some(ctx.now + self.ka_idle(ctx.t));
        }
    }

    fn acceptable(&self, seq: u32, len: u32, wnd: u32) -> bool {
        let end = self.rcv_nxt.wrapping_add(wnd);
        match (len, wnd) {
            (0, 0) => seq == self.rcv_nxt,
            (0, _) => within(self.rcv_nxt, seq, end),
            // A zero window takes no data, but the ACK (of a probe) counts.
            (_, 0) => seq == self.rcv_nxt,
            _ => within(self.rcv_nxt, seq, end) || within(self.rcv_nxt, seq.wrapping_add(len - 1), end),
        }
    }

    /// RFC 9293 3.10.7.4: every state after SYN-SENT.
    fn synchronized(&mut self, s: &Segment, ctx: &mut Ctx) {
        let mut seq = s.seq;
        let mut syn = s.has(SYN);
        // Their SYN again in SYN-RECEIVED: retransmitted (answer it with
        // our SYN-ACK again), or the SYN-ACK of a simultaneous open (take
        // the SYN off and go on with the ACK).
        if self.state == State::SynReceived && syn && seq == self.irs && !s.has(RST) {
            if !s.has(ACK) {
                self.syn_segment(ctx);
                return;
            }
            seq = seq.wrapping_add(1);
            syn = false;
        }
        let fin = s.has(FIN);
        let len = s.data.len() as u32 + u32::from(syn) + u32::from(fin);
        // Step 2 first for a RST (RFC 5961 3.2): exact resets, in-window
        // ones draw a challenge ACK, the rest are dropped silently.
        if s.has(RST) {
            let wnd = self.rcv_wnd().max(1);
            if seq == self.rcv_nxt {
                ctx.stats.resets_in += 1;
                self.reset_by_peer();
            } else if within(self.rcv_nxt, seq, self.rcv_nxt.wrapping_add(wnd)) {
                self.challenge_ack(ctx);
            }
            return;
        }
        // Step 1: the sequence number.
        if !self.acceptable(seq, len, self.free_space()) {
            if self.state == State::TimeWait && fin {
                self.wait_at = Some(ctx.now + ctx.t.time_wait_us);
            }
            // A duplicate of data already taken: report it (RFC 2883).
            if self.sack_ok && !s.data.is_empty() && le(seq.wrapping_add(s.data.len() as u32), self.rcv_nxt) {
                self.dsack = Some((seq, seq.wrapping_add(s.data.len() as u32)));
            }
            self.send_ack(ctx);
            return;
        }
        // RFC 7323 4.3: TS.Recent from a segment that covers the last ACK
        // sent.
        if let Some((v, _)) = s.opts.timestamp {
            if self.ts_ok && ge(v, self.ts_recent) && le(seq, self.last_ack_sent) {
                self.ts_recent = v;
                self.ts_recent_at = ctx.now;
            }
        }
        // Step 4: a SYN in a synchronized state (RFC 5961 4.2).
        if syn {
            self.challenge_ack(ctx);
            return;
        }
        // Step 5: the ACK.
        if !s.has(ACK) {
            return;
        }
        if self.state == State::SynReceived {
            if lt(self.snd_una, s.ack) && le(s.ack, self.snd_max) {
                self.snd_una = s.ack;
                self.snd_wnd = u32::from(s.window) << self.snd_shift();
                self.max_snd_wnd = self.max_snd_wnd.max(self.snd_wnd);
                self.snd_wl1 = seq;
                self.snd_wl2 = s.ack;
                self.established(ctx);
            } else {
                self.rst_reply(ctx, s.ack);
                return;
            }
        }
        if !self.ack(s, seq, ctx) {
            return;
        }
        // Steps 7 and 8: the data and the FIN.
        if matches!(self.state, State::Established | State::FinWait1 | State::FinWait2) {
            self.text(seq, s.data, fin, ctx);
        }
        if self.state != State::Closed {
            self.output(ctx);
            self.arm_pto(ctx);
        }
    }

    fn reset_by_peer(&mut self) {
        match self.state {
            State::SynReceived if self.passive => self.die(None),
            State::SynReceived => self.die(Some(Error::Refused)),
            State::Established | State::FinWait1 | State::FinWait2 | State::CloseWait => self.die(Some(Error::Reset)),
            _ => self.die(None),
        }
    }

    /// Step 5 in the synchronized states. False when the segment goes no
    /// further (an unacceptable ACK, or the connection ended).
    fn ack(&mut self, s: &Segment, seq: u32, ctx: &mut Ctx) -> bool {
        let a = s.ack;
        // RFC 5961 5.2: SND.UNA - MAX.SND.WND <= SEG.ACK <= SND.NXT.
        if gt(a, self.snd_max) || lt(a, self.snd_una.wrapping_sub(self.max_snd_wnd)) {
            self.challenge_ack(ctx);
            return false;
        }
        let window = u32::from(s.window) << self.snd_shift();
        let una_before = self.snd_una;
        let sacked_before = self.sacked_bytes;
        let mut rtt = None;
        let mut new_loss = false;
        if gt(a, self.snd_una) {
            rtt = self.new_ack(s, ctx);
        }
        let mut dsack = false;
        if self.sack_ok && s.opts.sack_n > 0 {
            let (r, d) = self.take_sack(s, ctx);
            rtt = rtt.or(r);
            dsack = d;
        }
        let advanced = a.wrapping_sub(una_before);
        let is_dup = a == una_before && s.data.is_empty() && !s.has(FIN) && window == self.snd_wnd && self.snd_max != self.snd_una && self.snd_wnd != 0;
        if advanced > 0 {
            self.dupacks = 0;
            self.dup_bytes = self.dup_bytes.saturating_sub(advanced);
        } else if is_dup {
            // A duplicate ACK as RFC 5681 2 defines it.
            self.dupacks += 1;
            if !self.sack_ok {
                let flight = self.snd_max.wrapping_sub(self.snd_una).saturating_sub(self.lost_bytes);
                self.dup_bytes = (self.dup_bytes + self.mss).min(flight);
            }
        }
        // Delivered data (RFC 6937): what SND.UNA moved plus what SACK
        // added (a peer without SACK: a segment per duplicate ACK).
        let mut delivered = (i64::from(advanced) + i64::from(self.sacked_bytes) - i64::from(sacked_before)).max(0) as u64;
        if dsack {
            self.on_dsack(ctx);
        }
        if self.sack_ok {
            new_loss |= self.detect_loss(ctx.now);
        } else if !self.in_recovery && self.dupacks == DUP_THRESH && ge(self.snd_una, self.recover) && !self.rto_recovery {
            // Fast retransmit (RFC 5681 3.2; RFC 6582 3.2 step 2).
            new_loss |= self.mark_front_lost();
        } else if self.in_recovery && advanced > 0 && lt(self.snd_una, self.recover) {
            // A partial ACK: the next hole goes now (RFC 6582 3.2 step 3),
            // unless it went again in this recovery already.
            if self.sent.front().is_some_and(|e| e.retrans == 0 || e.xmit < self.recovery_at) {
                self.mark_front_lost();
            }
        }
        if !self.sack_ok && is_dup && (self.in_recovery || new_loss) {
            // Without SACK each duplicate ACK stands for a segment
            // delivered (RFC 6937 3).
            delivered += u64::from(self.mss);
        }
        // The window update.
        if lt(self.snd_wl1, seq) || (self.snd_wl1 == seq && le(self.snd_wl2, a)) {
            if window > self.snd_wnd {
                self.notify = true;
            }
            self.snd_wnd = window;
            self.snd_wl1 = seq;
            self.snd_wl2 = a;
            self.max_snd_wnd = self.max_snd_wnd.max(window);
            if window > 0 && self.persist_at.is_some() {
                self.persist_at = None;
                self.persist_shift = 0;
                // A probe the peer did not take goes again as the start of
                // the next segment.
                if self.sent.len() == 1 && self.sent[0].probe {
                    let e = self.sent.pop_front().unwrap();
                    if e.lost {
                        self.lost_bytes -= e.space();
                    }
                    if e.sacked {
                        self.sacked_bytes -= e.space();
                        self.sacked_segs -= 1;
                    }
                    self.snd_max = self.snd_una;
                }
            }
        }
        self.probes_unanswered = 0;
        self.recovery_step(ctx, delivered, new_loss, rtt);
        self.tlp_ack(ctx, dsack);
        if self.snd_auto() {
            self.grow_sndbuf(ctx);
        }
        if self.fin_acked {
            match self.state {
                State::FinWait1 => {
                    self.state = State::FinWait2;
                    self.notify = true;
                    if self.orphan {
                        self.wait_at = Some(ctx.now + ctx.t.fin_wait2_us);
                    }
                }
                State::Closing => self.enter_time_wait(ctx),
                State::LastAck => {
                    self.die(None);
                    return false;
                }
                _ => {}
            }
        }
        true
    }

    /// Recovery's state after an ACK (or RACK's timer): it starts on a new
    /// loss, ends when everything sent before it began is acknowledged;
    /// in between PRR sets the window, outside it the controller grows it.
    fn recovery_step(&mut self, ctx: &mut Ctx, delivered: u64, new_loss: bool, rtt: Option<u64>) {
        let mss = self.mss;
        if self.rto_recovery && ge(self.snd_una, self.recover) {
            self.rto_recovery = false;
        }
        let mut ended = false;
        if self.in_recovery && ge(self.snd_una, self.recover) {
            self.in_recovery = false;
            ended = true;
            self.dup_bytes = 0;
            self.cc.on_recovery_end(ctx.now, mss);
            if self.rack.reo_wnd_persist > 0 {
                self.rack.reo_wnd_persist -= 1;
                if self.rack.reo_wnd_persist == 0 {
                    self.rack.reo_wnd_mult = 1;
                }
            }
        }
        if new_loss && !self.in_recovery && !self.rto_recovery {
            // A congestion event: the threshold falls, PRR starts.
            self.in_recovery = true;
            self.recover = self.snd_max;
            self.recovery_at = ctx.now;
            self.tlp_end = None;
            self.pto_at = None;
            let flight = self.snd_max.wrapping_sub(self.snd_una);
            self.cc.on_congestion(ctx.now, flight, mss);
            self.prr_delivered = 0;
            self.prr_out = 0;
            self.recover_fs = u64::from(flight).max(1);
            ctx.stats.fast_retransmits += 1;
            if self.sack_ok {
                ctx.stats.sack_recoveries += 1;
            }
        }
        if self.in_recovery {
            self.prr(delivered, ctx.now);
        } else if delivered > 0 && !ended {
            // (The ACK that ends recovery leaves the window at ssthresh.)
            let a = Ack { now: ctx.now, acked: delivered.min(u64::from(u32::MAX)) as u32, mss, rtt, srtt: self.srtt, snd_una: self.snd_una, snd_max: self.snd_max };
            self.cc.on_ack(&a);
        }
    }

    /// PRR (RFC 6937 3): the window during recovery is the pipe plus what
    /// may go for the data delivered: in proportion to ssthresh over the
    /// flight at the start while the pipe is above ssthresh, then slow
    /// start back up to it (the SSRB bound).
    fn prr(&mut self, delivered: u64, _now: u64) {
        self.prr_delivered += delivered;
        let pipe = u64::from(self.pipe());
        let ssthresh = u64::from(self.cc.ssthresh());
        let mss = u64::from(self.mss);
        let mut sndcnt = if pipe > ssthresh {
            (self.prr_delivered * ssthresh).div_ceil(self.recover_fs) as i64 - self.prr_out as i64
        } else {
            let limit = (self.prr_delivered as i64 - self.prr_out as i64).max(delivered as i64) + mss as i64;
            (ssthresh as i64 - pipe as i64).min(limit)
        }
        .max(0) as u64;
        // The first segment of recovery goes at once (fast retransmit).
        if self.prr_out == 0 {
            if let Some(i) = self.next_lost() {
                sndcnt = sndcnt.max(u64::from(self.sent[i].space().min(self.payload_max())));
            }
        }
        self.cc.set_cwnd((pipe + sndcnt).min(u64::from(u32::MAX)) as u32);
    }

    /// The segment at `snd_una` is deemed lost (a peer without SACK);
    /// true if it was not already.
    fn mark_front_lost(&mut self) -> bool {
        match self.sent.front_mut() {
            Some(e) if !e.lost && !e.sacked => {
                e.lost = true;
                self.lost_bytes += e.space();
                true
            }
            _ => false,
        }
    }

    /// The ACK moved SND.UNA: drops what it covers from the send buffer
    /// and the scoreboard; returns an RTT sample (RACK's, for HyStart++).
    fn new_ack(&mut self, s: &Segment, ctx: &mut Ctx) -> Option<u64> {
        let a = s.ack;
        let acked = a.wrapping_sub(self.snd_una);
        let buffered = self.sndbuf.len() as u32;
        if self.fin_queued && acked > buffered {
            self.fin_acked = true;
        }
        let data = acked.min(buffered) as usize;
        self.sndbuf.drain(..data);
        let tsecr = s.opts.timestamp.filter(|_| self.ts_ok).map(|t| t.1);
        let mut sample = None;
        while let Some(e) = self.sent.front().copied() {
            if le(e.end(), a) {
                self.sent.pop_front();
                if e.sacked {
                    self.sacked_bytes -= e.space();
                    self.sacked_segs -= 1;
                } else {
                    if e.lost {
                        self.lost_bytes -= e.space();
                    }
                    let ambiguous = tsecr.is_some_and(|t| lt(t, self.tsval(e.xmit)));
                    if let Some(r) = self.rack.delivered(&e, ctx.now, ambiguous) {
                        sample = Some(r);
                    }
                }
            } else {
                if lt(e.seq, a) {
                    // Partly acknowledged: the rest stays.
                    let k = a.wrapping_sub(e.seq);
                    let f = self.sent.front_mut().unwrap();
                    f.seq = a;
                    f.len -= k;
                    if f.lost {
                        self.lost_bytes -= k;
                    }
                    if f.sacked {
                        self.sacked_bytes -= k;
                    }
                }
                break;
            }
        }
        self.snd_una = a;
        if let Some((p, t)) = self.rtt_probe {
            if gt(a, p) {
                self.rtt_probe = None;
                // Timed by the microsecond clock: timestamps tick in whole
                // milliseconds, too coarse for a fast path (Karn's rule
                // already keeps retransmitted segments out).
                self.rtt_sample(ctx.now.saturating_sub(t), ctx.t);
            }
        }
        self.retries = 0;
        self.rto_at = if self.snd_una == self.snd_max { None } else { Some(ctx.now + self.rto) };
        if data > 0 {
            self.notify = true;
        }
        sample
    }

    /// SACK blocks (RFC 2018): marks what they cover as held by the peer.
    /// Returns an RTT sample and whether the first block was a D-SACK
    /// (RFC 2883: below the ACK, or inside the second block).
    fn take_sack(&mut self, s: &Segment, ctx: &mut Ctx) -> (Option<u64>, bool) {
        let blocks = s.opts.sack_blocks();
        let tsecr = s.opts.timestamp.filter(|_| self.ts_ok).map(|t| t.1);
        let mut sample = None;
        let mut dsack = false;
        for (k, &(l, r)) in blocks.iter().enumerate() {
            if !lt(l, r) {
                continue;
            }
            if k == 0 && (le(r, s.ack) || blocks.get(1).is_some_and(|&(l2, r2)| le(l2, l) && le(r, r2))) {
                dsack = true;
                ctx.stats.dsacks_in += 1;
                continue;
            }
            // Blocks outside what is in flight are ignored.
            if le(r, self.snd_una) || gt(r, self.snd_max) || lt(l, self.snd_una) {
                continue;
            }
            let start = self.sent.partition_point(|e| lt(e.seq, l));
            for i in start..self.sent.len() {
                let e = self.sent[i];
                if gt(e.end(), r) {
                    break;
                }
                if e.sacked {
                    continue;
                }
                let m = &mut self.sent[i];
                m.sacked = true;
                if m.lost {
                    m.lost = false;
                    self.lost_bytes -= e.space();
                }
                self.sacked_bytes += e.space();
                self.sacked_segs += 1;
                let ambiguous = tsecr.is_some_and(|t| lt(t, self.tsval(e.xmit)));
                if let Some(x) = self.rack.delivered(&e, ctx.now, ambiguous) {
                    sample = Some(x);
                }
            }
        }
        (sample, dsack)
    }

    /// A D-SACK: something was sent again needlessly; RACK widens its
    /// reordering window (RFC 8985 6.2 step 3).
    fn on_dsack(&mut self, _ctx: &mut Ctx) {
        if self.rack.dsack_round.is_none_or(|r| ge(self.snd_una, r)) {
            self.rack.dsack_round = Some(self.snd_max);
            self.rack.reo_wnd_mult += 1;
            self.rack.reo_wnd_persist = 16;
        }
    }

    /// RACK's reordering window (RFC 8985 6.2 step 4).
    fn reo_wnd(&self) -> u64 {
        if !self.rack.reordering_seen && (self.in_recovery || self.rto_recovery || self.sacked_segs >= DUP_THRESH) {
            return 0;
        }
        let srtt = self.srtt.unwrap_or(self.rack.rtt);
        let base = if self.rack.min_rtt == u64::MAX { srtt / 4 } else { self.rack.reo_wnd_mult * self.rack.min_rtt / 4 };
        base.min(srtt)
    }

    /// RACK's loss detection (RFC 8985 6.2 step 5): a segment sent before
    /// the most recently delivered one, by more than the reordering window,
    /// is lost; one within it arms the reordering timer. True if it marked
    /// any.
    fn detect_loss(&mut self, now: u64) -> bool {
        self.reo_at = None;
        if !self.rack.has {
            return false;
        }
        let reo = self.reo_wnd();
        let mut wait = 0u64;
        let mut marked = false;
        let (rx, re, rtt) = (self.rack.xmit, self.rack.end, self.rack.rtt);
        for e in self.sent.iter_mut() {
            if e.sacked || e.lost {
                continue;
            }
            if !sent_after(rx, re, e.xmit, e.end()) {
                if e.retrans == 0 {
                    break;
                }
                continue;
            }
            let due = e.xmit + rtt + reo;
            if due <= now {
                e.lost = true;
                self.lost_bytes += e.space();
                marked = true;
            } else {
                wait = wait.max(due - now);
            }
        }
        if wait > 0 {
            self.reo_at = Some(now + wait);
        }
        marked
    }

    // ------------------------------------------------------ tail loss ----

    /// Arms the probe timeout (RFC 8985 7.2) when the last of the data in
    /// flight might be lost with nothing left to tell.
    fn arm_pto(&mut self, ctx: &mut Ctx) {
        self.pto_at = None;
        if !self.sack_ok || !ctx.t.tlp || self.in_recovery || self.rto_recovery || self.tlp_end.is_some() || self.snd_una == self.snd_max || !self.state.sends() || self.persist_at.is_some() {
            return;
        }
        if self.sent.iter().all(|e| e.probe) {
            return;
        }
        let Some(srtt) = self.srtt else { return };
        let mut pto = 2 * srtt;
        if self.snd_max.wrapping_sub(self.snd_una) <= self.mss {
            pto += ctx.t.tlp_delack_us;
        }
        let at = ctx.now + pto.max(1);
        if self.rto_at.is_some_and(|r| at >= r) {
            return;
        }
        self.pto_at = Some(at);
    }

    /// The probe (RFC 8985 7.3): new data if the window allows, else the
    /// last segment again, whatever the congestion window says.
    fn tlp(&mut self, ctx: &mut Ctx) {
        if !self.state.sends() || self.snd_una == self.snd_max || self.in_recovery || self.tlp_end.is_some() {
            return;
        }
        let off = self.snd_max.wrapping_sub(self.snd_una);
        let room = self.snd_wnd.saturating_sub(off);
        ctx.stats.tlp_probes += 1;
        if room > 0 && self.send_new(ctx, room, false) {
            self.tlp_retrans = false;
        } else {
            let Some(i) = self.sent.iter().rposition(|e| !e.sacked) else { return };
            self.tlp_retrans = true;
            self.resend(ctx, i);
        }
        self.tlp_end = Some(self.snd_max);
        self.rto_at = Some(ctx.now + self.rto);
    }

    /// The end of a probe's episode (RFC 8985 7.4): a retransmission that
    /// repaired a loss (no D-SACK says it was needless) is a congestion
    /// event.
    fn tlp_ack(&mut self, ctx: &mut Ctx, dsack: bool) {
        let Some(end) = self.tlp_end else { return };
        if self.in_recovery {
            self.tlp_end = None;
            return;
        }
        if dsack && self.tlp_retrans {
            self.tlp_end = None;
            return;
        }
        if ge(self.snd_una, end) {
            self.tlp_end = None;
            if self.tlp_retrans {
                let flight = self.snd_max.wrapping_sub(self.snd_una).max(self.cc.cwnd());
                self.cc.on_congestion(ctx.now, flight, self.mss);
                self.cc.on_recovery_end(ctx.now, self.mss);
                ctx.stats.tlp_recoveries += 1;
            }
        }
    }

    fn rtt_sample(&mut self, r: u64, t: &Timing) {
        // RFC 6298 2.2 and 2.3 (alpha 1/8, beta 1/4, K 4).
        match self.srtt {
            None => {
                self.srtt = Some(r);
                self.rttvar = r / 2;
            }
            Some(s) => {
                self.rttvar = (3 * self.rttvar + s.abs_diff(r)) / 4;
                self.srtt = Some((7 * s + r) / 8);
            }
        }
        self.rto = (self.srtt.unwrap_or(r) + (4 * self.rttvar).max(1)).clamp(t.rto_min_us, t.rto_max_us);
    }

    /// Steps 7 and 8: data in order goes to the receive buffer (out of
    /// order, within the window, it waits), then the FIN.
    fn text(&mut self, seq: u32, data: &[u8], fin: bool, ctx: &mut Ctx) {
        let (mut seq, mut data, mut fin) = (seq, data, fin);
        if lt(seq, self.rcv_nxt) {
            let skip = self.rcv_nxt.wrapping_sub(seq) as usize;
            if self.sack_ok && skip > 0 && !data.is_empty() {
                // Partly a duplicate: report the part already taken.
                let end = seq.wrapping_add(skip.min(data.len()) as u32);
                self.dsack = Some((seq, end));
            }
            if skip <= data.len() {
                data = &data[skip..];
            } else {
                // Only an old FIN (already taken) or nothing is left.
                data = &[];
                fin = false;
            }
            seq = self.rcv_nxt;
        }
        // New data for a closed socket ends the connection (old data sent
        // again does not).
        if self.orphan && !data.is_empty() {
            self.abort(ctx);
            return;
        }
        // Only what fits in the buffer is kept; a FIN beyond it waits for
        // its retransmission.
        let room = self.free_space() as usize;
        let start = seq.wrapping_sub(self.rcv_nxt) as usize;
        let mut trimmed = false;
        if start + data.len() > room {
            data = &data[..room.saturating_sub(start).min(data.len())];
            fin = false;
            trimmed = true;
        }
        if trimmed {
            self.ack_now = true;
        }
        if data.is_empty() && !fin {
            return;
        }
        if seq != self.rcv_nxt {
            // Out of order: kept, and a duplicate ACK at once (RFC 5681 4.2).
            ctx.stats.out_of_order += 1;
            if !data.is_empty() {
                let end = seq.wrapping_add(data.len() as u32);
                if self.sack_ok && self.ooo.iter().any(|(s, d)| le(*s, seq) && le(end, s.wrapping_add(d.len() as u32))) {
                    self.dsack = Some((seq, end));
                }
                self.ooo_insert(seq, data, ctx.t.ooo_ranges);
                self.sack_recent.retain(|&x| x != seq);
                self.sack_recent.insert(0, seq);
                self.sack_recent.truncate(MAX_SACK);
            }
            if fin {
                self.ooo_fin = Some(seq.wrapping_add(data.len() as u32));
            }
            self.ack_now = true;
            return;
        }
        let had_gap = !self.ooo.is_empty();
        if !data.is_empty() {
            self.rcvbuf.extend(data);
            self.rcv_nxt = self.rcv_nxt.wrapping_add(data.len() as u32);
            self.notify = true;
        }
        self.pull_ooo();
        if had_gap {
            // It filled (some of) a gap: ACK at once.
            self.ack_now = true;
            let next = self.rcv_nxt;
            self.sack_recent.retain(|&x| gt(x, next));
        }
        self.rcv_rtt_measure(ctx.now);
        let fin_now = fin || self.ooo_fin == Some(self.rcv_nxt);
        if fin_now {
            self.ooo_fin = None;
            self.fin_rcvd = true;
            self.rcv_nxt = self.rcv_nxt.wrapping_add(1);
            self.ack_now = true;
            self.notify = true;
            match self.state {
                State::Established => self.state = State::CloseWait,
                State::FinWait1 if self.fin_acked => self.enter_time_wait(ctx),
                State::FinWait1 => self.state = State::Closing,
                State::FinWait2 => self.enter_time_wait(ctx),
                _ => {}
            }
        } else if !data.is_empty() && !self.ack_now {
            // Delayed ACKs: every second segment, else after 40 ms (over
            // loopback, once the program has read it all: see `recv`).
            self.unacked_segs += 1;
            self.short_unacked = (data.len() as u32) < self.mss;
            if self.unacked_segs >= ctx.t.delack_segments {
                self.ack_now = true;
            } else if self.delack_at.is_none() {
                self.delack_at = Some(ctx.now + ctx.t.delack_us);
            }
        }
    }

    fn pull_ooo(&mut self) {
        while let Some((s, _)) = self.ooo.first() {
            if gt(*s, self.rcv_nxt) {
                break;
            }
            let (s, d) = self.ooo.remove(0);
            let skip = self.rcv_nxt.wrapping_sub(s) as usize;
            if skip < d.len() {
                self.rcvbuf.extend(&d[skip..]);
                self.rcv_nxt = self.rcv_nxt.wrapping_add((d.len() - skip) as u32);
            }
        }
    }

    /// Keeps `data` at `seq` (beyond `rcv_nxt`, within the window), merged
    /// with the ranges it overlaps or touches; a new range beyond the limit
    /// is dropped (the sender sends it again).
    fn ooo_insert(&mut self, seq: u32, data: &[u8], max_ranges: usize) {
        let base = self.rcv_nxt;
        let rel = |x: u32| x.wrapping_sub(base);
        let (ns, ne) = (rel(seq), rel(seq) + data.len() as u32);
        let (mut lo, mut hi) = (ns, ne);
        let mut span: Option<(usize, usize)> = None;
        for (k, (s, d)) in self.ooo.iter().enumerate() {
            let (rs, re) = (rel(*s), rel(*s) + d.len() as u32);
            if rs <= ns && ne <= re {
                return; // already held
            }
            if rs <= hi && re >= lo {
                lo = lo.min(rs);
                hi = hi.max(re);
                span = Some((span.map_or(k, |x| x.0), k));
            }
        }
        match span {
            None => {
                if self.ooo.len() >= max_ranges {
                    return;
                }
                let pos = self.ooo.iter().position(|(s, _)| rel(*s) > ns).unwrap_or(self.ooo.len());
                self.ooo.insert(pos, (seq, data.to_vec()));
            }
            Some((f, l)) if f == l && rel(self.ooo[f].0) == lo && ns >= lo => {
                // One range that this extends at its end.
                let d = &mut self.ooo[f].1;
                let have = rel(seq) - lo;
                let from = d.len() as u32 - have;
                d.extend_from_slice(&data[from as usize..]);
            }
            Some((f, l)) => {
                let mut buf = alloc::vec![0u8; (hi - lo) as usize];
                buf[(ns - lo) as usize..(ne - lo) as usize].copy_from_slice(data);
                for (s, d) in &self.ooo[f..=l] {
                    let at = (rel(*s) - lo) as usize;
                    buf[at..at + d.len()].copy_from_slice(d);
                }
                self.ooo.splice(f..=l, core::iter::once((base.wrapping_add(lo), buf)));
            }
        }
    }

    // ---------------------------------------------------- auto-tuning ----

    fn rcv_auto(&self) -> bool {
        self.rcvbuf_max > self.rcvbuf_cap
    }

    fn snd_auto(&self) -> bool {
        self.sndbuf_max > self.sndbuf_cap
    }

    /// The receiver's RTT: how long a window's worth of data takes to
    /// arrive after it was offered.
    fn rcv_rtt_measure(&mut self, now: u64) {
        match self.rcv_rtt_mark {
            Some((seq, t)) if ge(self.rcv_nxt, seq) => {
                let r = now.saturating_sub(t).max(1);
                self.rcv_rtt = Some(match self.rcv_rtt {
                    Some(old) if r >= old => (7 * old + r) / 8,
                    _ => r,
                });
                self.rcv_rtt_mark = None;
            }
            Some(_) => {}
            None => {
                let w = self.rcv_wnd();
                if w >= self.mss {
                    self.rcv_rtt_mark = Some((self.rcv_nxt.wrapping_add(w), now));
                }
            }
        }
    }

    /// Takes `want` more bytes of buffer from the stack's budget; returns
    /// what it may have.
    fn charge(&mut self, ctx: &mut Ctx, want: u64) -> u64 {
        let room = ctx.t.autotune_total.saturating_sub(*ctx.tuned);
        let got = want.min(room);
        *ctx.tuned += got;
        self.tuned += got;
        got
    }

    /// After a read: once per receiver RTT, a buffer the program empties
    /// faster than half of it a round trip doubles towards what it read
    /// (Dynamic Right-Sizing's rule), within the maximum and the budget.
    fn grow_rcvbuf(&mut self, ctx: &mut Ctx) {
        let Some(rtt) = self.rcv_rtt else { return };
        if ctx.now.saturating_sub(self.space_at) < rtt {
            return;
        }
        let copied = core::mem::take(&mut self.copied);
        self.space_at = ctx.now;
        if copied * 2 <= self.rcvbuf_cap {
            return;
        }
        let want = (2 * copied).min(self.rcvbuf_max).max(self.rcvbuf_cap);
        let got = self.charge(ctx, (want - self.rcvbuf_cap) as u64);
        if got > 0 {
            self.rcvbuf_cap += got as usize;
            ctx.stats.rcvbuf_grown += 1;
        }
    }

    /// After an ACK: a send buffer of at least twice the congestion window
    /// (so the pipe never empties while the program writes), within the
    /// maximum and the budget.
    fn grow_sndbuf(&mut self, ctx: &mut Ctx) {
        let want = (2 * self.cc.cwnd() as usize).min(self.sndbuf_max);
        if want <= self.sndbuf_cap {
            return;
        }
        let got = self.charge(ctx, (want - self.sndbuf_cap) as u64);
        if got > 0 {
            self.sndbuf_cap += got as usize;
            self.notify = true;
        }
    }

    // ------------------------------------------------------------ PMTU ----

    /// A path MTU for this connection (RFC 1191 6.4, after the stack's
    /// checks of RFC 5927): a smaller MSS, and segments in flight that are
    /// now too big sent again, smaller, with no congestion response.
    /// True if the MSS fell.
    pub fn path_mtu(&mut self, mtu: u32, ctx: &mut Ctx) -> bool {
        // The IP and TCP headers: 40 bytes over IPv4, 60 over IPv6.
        let headers = if self.remote.addr.is_v6() { 60 } else { 40 };
        let path = mtu.saturating_sub(headers).max(MIN_MSS);
        if path >= self.path_mss {
            return false;
        }
        self.path_mss = path;
        if self.state == State::SynSent {
            // The peer's MSS is not known yet: its SYN-ACK applies the
            // path's.
            return true;
        }
        let mss = path.min(self.peer_mss).min(u32::from(self.our_mss));
        if mss >= self.mss {
            return false;
        }
        self.mss = mss;
        let pmax = self.payload_max();
        let mut marked = false;
        for e in self.sent.iter_mut() {
            if !e.sacked && !e.lost && e.len > pmax {
                e.lost = true;
                self.lost_bytes += e.space();
                marked = true;
            }
        }
        if marked {
            self.rtt_probe = None;
        }
        self.output_inner(ctx, false);
        true
    }

    fn enter_time_wait(&mut self, ctx: &mut Ctx) {
        self.state = State::TimeWait;
        self.notify = true;
        self.rto_at = None;
        self.persist_at = None;
        self.keepalive_at = None;
        self.pto_at = None;
        self.reo_at = None;
        self.wait_at = Some(ctx.now + ctx.t.time_wait_us);
    }

    /// The connection ends (CLOSED); its owner frees it.
    fn die(&mut self, err: Option<Error>) {
        self.state = State::Closed;
        if err.is_some() {
            self.error = self.error.or(err);
            self.rcvbuf.clear();
        }
        self.rto_at = None;
        self.persist_at = None;
        self.delack_at = None;
        self.keepalive_at = None;
        self.wait_at = None;
        self.pto_at = None;
        self.reo_at = None;
        self.sndbuf.clear();
        self.sent.clear();
        self.sacked_bytes = 0;
        self.sacked_segs = 0;
        self.lost_bytes = 0;
        self.dup_bytes = 0;
        self.ooo.clear();
        self.ack_now = false;
        self.notify = true;
    }

    // --------------------------------------------------------- timers ----

    pub fn timer(&mut self, ctx: &mut Ctx) {
        let now = ctx.now;
        let due = |t: Option<u64>| t.is_some_and(|t| t <= now);
        if due(self.wait_at) {
            self.wait_at = None;
            if matches!(self.state, State::TimeWait | State::FinWait2) {
                self.die(None);
                return;
            }
        }
        if due(self.delack_at) {
            self.delack_at = None;
            ctx.stats.delayed_acks += 1;
            self.send_ack(ctx);
        }
        if due(self.rto_at) {
            self.rto_at = None;
            self.pto_at = None;
            self.retransmit_timeout(ctx);
            if self.state == State::Closed {
                return;
            }
        }
        if due(self.reo_at) {
            self.reo_at = None;
            if self.state.sends() {
                let lost = self.detect_loss(now);
                self.recovery_step(ctx, 0, lost, None);
                self.output_inner(ctx, false);
            }
        }
        if due(self.pto_at) {
            self.pto_at = None;
            self.tlp(ctx);
        }
        if due(self.persist_at) {
            self.persist_at = None;
            self.persist(ctx);
            if self.state == State::Closed {
                return;
            }
        }
        if due(self.keepalive_at) {
            self.keepalive_at = None;
            self.keepalive_probe(ctx);
        }
    }

    fn back_off(&mut self, t: &Timing) {
        self.rto = (self.rto * 2).min(t.rto_max_us);
    }

    /// RFC 6298 5.4-5.6: the timer backed off; RFC 5681's loss window;
    /// everything in flight deemed lost, the SACK marks forgotten (RFC 2018
    /// 8: the peer may have dropped what it held), sent again in order as
    /// slow start allows.
    fn retransmit_timeout(&mut self, ctx: &mut Ctx) {
        let t = *ctx.t;
        match self.state {
            State::SynSent | State::SynReceived => {
                if core::mem::take(&mut self.refused_retry) {
                    // A refused SYN again (not a loss: no back-off).
                    ctx.stats.retransmits += 1;
                    self.syn_segment(ctx);
                    self.rto_at = Some(ctx.now + self.rto);
                    return;
                }
                if self.refusals > 0 {
                    // The SYN sent again after a refusal went unanswered:
                    // the refusal stands (no back-off of a lost SYN).
                    ctx.stats.timed_out += 1;
                    self.die((!self.passive).then_some(Error::Refused));
                    return;
                }
                let limit = if self.passive { t.synack_retries } else { t.syn_retries };
                if self.retries >= limit {
                    ctx.stats.timed_out += 1;
                    // A connect that was refused before stays refused.
                    let err = if self.refusals > 0 { Error::Refused } else { Error::TimedOut };
                    self.die((!self.passive).then_some(err));
                    return;
                }
                self.retries += 1;
                self.syn_retransmitted = true;
                self.rtt_probe = None;
                ctx.stats.retransmits += 1;
                self.back_off(&t);
                self.syn_segment(ctx);
                self.rto_at = Some(ctx.now + self.rto);
            }
            s if s.sends() => {
                if self.snd_una == self.snd_max {
                    return;
                }
                if self.sent.iter().all(|e| e.probe) {
                    // Only a window probe is out: the persist timer's job.
                    return;
                }
                if self.retries >= t.data_retries {
                    ctx.stats.timed_out += 1;
                    self.die(Some(Error::TimedOut));
                    return;
                }
                self.retries += 1;
                ctx.stats.timeouts += 1;
                let flight = self.snd_max.wrapping_sub(self.snd_una);
                self.cc.on_timeout(ctx.now, flight, self.mss);
                self.in_recovery = false;
                self.rto_recovery = true;
                self.recover = self.snd_max;
                self.dupacks = 0;
                self.tlp_end = None;
                self.reo_at = None;
                self.rtt_probe = None;
                self.sacked_bytes = 0;
                self.sacked_segs = 0;
                self.lost_bytes = 0;
                self.dup_bytes = 0;
                for e in self.sent.iter_mut() {
                    e.sacked = false;
                    e.lost = true;
                    self.lost_bytes += e.space();
                }
                self.back_off(&t);
                self.output_inner(ctx, false);
                if self.rto_at.is_none() && self.snd_una != self.snd_max && self.persist_at.is_none() {
                    self.rto_at = Some(ctx.now + self.rto);
                }
            }
            _ => {}
        }
    }

    /// A probe of a closed window (one byte beyond it), or the override of
    /// the sender's SWS rules for a small one.
    fn persist(&mut self, ctx: &mut Ctx) {
        if !self.state.sends() || !self.sent.iter().all(|e| e.probe) {
            return;
        }
        let off = self.snd_max.wrapping_sub(self.snd_una) as usize;
        if self.sent.is_empty() && off >= self.sndbuf.len() {
            return;
        }
        if self.snd_wnd == 0 {
            // Keep probing while the peer answers (RFC 1122 4.2.2.17);
            // give up when it says nothing at all for as long as data
            // would be retried.
            if self.probes_unanswered >= ctx.t.data_retries {
                ctx.stats.timed_out += 1;
                self.die(Some(Error::TimedOut));
                return;
            }
            self.probes_unanswered += 1;
            ctx.stats.persist_probes += 1;
            let seq = self.snd_una;
            let byte = alloc::vec![self.sndbuf[0]];
            match self.sent.front_mut() {
                Some(e) => {
                    e.xmit = ctx.now;
                    e.retrans = e.retrans.saturating_add(1);
                }
                None => {
                    let e = Sent { seq, len: 1, fin: false, probe: true, xmit: ctx.now, retrans: 0, sacked: false, lost: false };
                    self.snd_max = e.end();
                    self.sent.push_back(e);
                }
            }
            self.emit(ctx, seq, ACK, byte);
            self.persist_shift = (self.persist_shift + 1).min(16);
            self.persist_at = Some(ctx.now + self.persist_interval(ctx.t));
        } else {
            self.output_inner(ctx, true);
        }
    }

    fn keepalive_probe(&mut self, ctx: &mut Ctx) {
        if !self.keepalive || !matches!(self.state, State::Established | State::CloseWait) {
            return;
        }
        if self.snd_una != self.snd_max {
            // Data is outstanding: its retransmissions do the job.
            self.keepalive_at = Some(ctx.now + self.ka_idle(ctx.t));
            return;
        }
        if self.ka_sent >= ctx.t.keepalive_probes {
            ctx.stats.timed_out += 1;
            self.die(Some(Error::TimedOut));
            return;
        }
        self.ka_sent += 1;
        ctx.stats.keepalive_probes += 1;
        // <SEQ=SND.NXT-1><ACK=RCV.NXT> with no data (RFC 9293 3.8.4).
        let seq = self.snd_max.wrapping_sub(1);
        self.emit(ctx, seq, ACK, Vec::new());
        self.keepalive_at = Some(ctx.now + self.keepalive_times.map_or(ctx.t.keepalive_interval_us, |t| t.1));
    }

    fn ka_idle(&self, t: &Timing) -> u64 {
        self.keepalive_times.map_or(t.keepalive_idle_us, |k| k.0)
    }

    // ---------------------------------------------------------- calls ----

    /// Copies received data into `buf` without taking it (MSG_PEEK).
    pub fn peek(&self, buf: &mut [u8]) -> usize {
        let n = buf.len().min(self.rcvbuf.len());
        let (a, b) = self.rcvbuf.as_slices();
        let na = n.min(a.len());
        buf[..na].copy_from_slice(&a[..na]);
        buf[na..n].copy_from_slice(&b[..n - na]);
        n
    }

    /// Copies received data into `buf`. Ok(0) at the end of the stream.
    pub fn recv(&mut self, buf: &mut [u8], ctx: &mut Ctx) -> Result<usize, Error> {
        if !self.rcvbuf.is_empty() {
            let n = buf.len().min(self.rcvbuf.len());
            let (a, b) = self.rcvbuf.as_slices();
            let na = n.min(a.len());
            buf[..na].copy_from_slice(&a[..na]);
            buf[na..n].copy_from_slice(&b[..n - na]);
            self.rcvbuf.drain(..n);
            self.copied += n;
            if self.rcv_auto() {
                self.grow_rcvbuf(ctx);
            }
            self.window_update(ctx);
            if self.loopback && self.short_unacked && self.rcvbuf.is_empty() && self.delack_at.is_some() {
                // A short segment, all read: the sender's next may wait on
                // this ACK. (An ACK at once for every segment would let each
                // short write go alone, nothing ever outstanding for Nagle
                // to merge behind: bulk loopback sent 2.5 times the
                // segments.)
                self.send_ack(ctx);
            }
            return Ok(n);
        }
        if let Some(e) = self.error {
            return Err(e);
        }
        if self.fin_rcvd {
            return Ok(0);
        }
        match self.state {
            State::SynSent | State::SynReceived | State::Established | State::FinWait1 | State::FinWait2 => Err(Error::WouldBlock),
            _ => Err(Error::NotConnected),
        }
    }

    /// After a read: an ACK when the window opened enough to matter (two
    /// segments or half the buffer), or opened at all from zero. Both are
    /// measured from the right edge the peer was last told (with a scaled
    /// window that is what the field said, not `rcv_adv`).
    fn window_update(&mut self, ctx: &mut Ctx) {
        if !matches!(self.state, State::Established | State::FinWait1 | State::FinWait2) {
            return;
        }
        let was_zero = le(self.rcv_edge_sent, self.rcv_nxt);
        let shift = self.rcv_shift();
        let wnd = (self.advertise() >> shift) << shift;
        let edge = self.rcv_nxt.wrapping_add(wnd);
        if !gt(edge, self.rcv_edge_sent) {
            return;
        }
        let grew = edge.wrapping_sub(self.rcv_edge_sent);
        let enough = ((self.rcvbuf_cap / 2) as u32).min(2 * self.mss);
        if was_zero || grew >= enough {
            self.send_ack(ctx);
        }
    }

    /// Queues data; returns how much was taken.
    pub fn send(&mut self, data: &[u8], ctx: &mut Ctx) -> Result<usize, Error> {
        if let Some(e) = self.error {
            return Err(e);
        }
        if self.fin_queued {
            return Err(Error::Shutdown);
        }
        if !matches!(self.state, State::Established | State::CloseWait) {
            return Err(Error::NotConnected);
        }
        let n = data.len().min(self.send_space());
        if n == 0 {
            return if data.is_empty() { Ok(0) } else { Err(Error::WouldBlock) };
        }
        self.sndbuf.extend(&data[..n]);
        self.output(ctx);
        self.arm_pto(ctx);
        Ok(n)
    }

    /// Shuts the write side: a FIN after the data (RFC 9293 3.10.4).
    pub fn shutdown(&mut self, ctx: &mut Ctx) -> Result<(), Error> {
        if let Some(e) = self.error {
            return Err(e);
        }
        match self.state {
            State::Established => {
                self.fin_queued = true;
                self.state = State::FinWait1;
            }
            State::CloseWait => {
                self.fin_queued = true;
                self.state = State::LastAck;
            }
            // The FIN goes once the connection is established.
            State::SynReceived => self.fin_queued = true,
            State::SynSent => {
                self.die(None);
                return Ok(());
            }
            State::FinWait1 | State::FinWait2 | State::Closing | State::LastAck | State::TimeWait => return Ok(()),
            State::Closed | State::Listen => return Err(Error::NotConnected),
        }
        self.notify = true;
        self.output(ctx);
        self.arm_pto(ctx);
        Ok(())
    }

    /// The socket is closed. With data unread the connection is reset
    /// (RFC 1122 4.2.2.13, as Windows does); otherwise it closes
    /// gracefully on its own.
    pub fn close(&mut self, ctx: &mut Ctx) {
        self.orphan = true;
        match self.state {
            State::Closed | State::Listen | State::SynSent => self.die(None),
            _ if !self.rcvbuf.is_empty() || (self.state == State::SynReceived && !self.passive) => self.abort(ctx),
            State::SynReceived | State::Established | State::CloseWait => {
                let _ = self.shutdown(ctx);
            }
            State::FinWait2 => self.wait_at = Some(ctx.now + ctx.t.fin_wait2_us),
            _ => {}
        }
    }

    /// Drops a half-open connection silently (the listener's limit).
    pub fn forget(&mut self) {
        self.die(None);
    }

    /// Ends the connection with a RST (SO_LINGER of zero, or a closed
    /// socket that still receives data).
    pub fn abort(&mut self, ctx: &mut Ctx) {
        if !matches!(self.state, State::Closed | State::Listen | State::SynSent | State::TimeWait) {
            let seq = self.snd_max;
            self.emit(ctx, seq, RST | ACK, Vec::new());
        }
        self.die(Some(Error::Aborted));
    }

    /// An ICMP error that quotes one of our segments with `seq`: a hard
    /// error (protocol or port unreachable) ends a connection that is
    /// still opening; anything else is kept as a soft error (RFC 1122
    /// 4.2.3.9, RFC 5461). Only a sequence number in flight counts (RFC
    /// 5927 4.1).
    pub fn icmp_error(&mut self, seq: u32, err: Error, hard: bool) -> bool {
        if !self.in_flight(seq) {
            return false;
        }
        if hard && self.state == State::SynSent {
            self.die(Some(err));
        } else {
            self.soft_error = Some(err);
        }
        self.notify = true;
        true
    }

    /// A SYN that may open a new connection in place of this one in
    /// TIME-WAIT (RFC 9293 3.10.7.4, RFC 6191): newer by its timestamp
    /// when this connection used them, else by its sequence number.
    pub fn reopens(&self, s: &Segment) -> bool {
        if self.state != State::TimeWait || !s.has(SYN) || s.has(ACK) || s.has(RST) {
            return false;
        }
        match s.opts.timestamp {
            Some((v, _)) if self.ts_ok => gt(v, self.ts_recent),
            _ => ge(s.seq, self.rcv_nxt),
        }
    }

    /// `seq` is a sequence number sent and not yet acknowledged.
    pub fn in_flight(&self, seq: u32) -> bool {
        within(self.snd_una, seq, self.snd_max)
    }

    /// Turns keep-alives on or off.
    pub fn set_keepalive(&mut self, on: bool, now: u64, t: &Timing) {
        self.keepalive = on;
        self.ka_sent = 0;
        self.keepalive_at = (on && matches!(self.state, State::Established | State::CloseWait)).then_some(now + self.ka_idle(t));
    }

    /// SIO_KEEPALIVE_VALS: the idle time and interval of this connection's
    /// keep-alives (microseconds, at least a millisecond each).
    pub fn set_keepalive_times(&mut self, idle_us: u64, interval_us: u64) {
        self.keepalive_times = Some((idle_us.max(1000), interval_us.max(1000)));
    }
}
