//! One TCP connection: RFC 9293's state machine and its event processing
//! (3.10), with RFC 5961's checks of RSTs, SYNs and ACKs, RFC 6298's
//! retransmission timer, RFC 5681's congestion control (through
//! [`Congestion`]) and NewReno's recovery (RFC 6582), the flow-control
//! window with the silly window syndrome avoided on both sides (RFC 9293
//! 3.8.6.2), persist probes, delayed ACKs, Nagle (3.7.4), out-of-order
//! data kept within the window, keep-alives (3.8.4) and TIME-WAIT.
//!
//! A connection is driven by its owner (the stack): [`Conn::input`] for a
//! segment that belongs to it, [`Conn::timer`] when [`Conn::deadline`]
//! comes, and the calls of its socket. Segments to send go into the
//! [`Ctx`]; nothing here does I/O or reads a clock.
//!
//! Sequence space: the SYN takes `iss`; data byte `k` of the send buffer is
//! `snd_una + k`; the FIN, once queued, follows the last byte. `snd_nxt`
//! goes back to `snd_una` when the retransmission timer expires (go-back-N
//! without SACK); `snd_max` keeps the highest number sent, so an ACK of
//! anything sent is still acceptable.

use super::cc::{Congestion, Reno};
use super::seg::{ACK, FIN, Header, PSH, RST, SYN, Segment, ge, gt, le, lt, within};
use super::{Ctx, Seg, Timing};
use crate::addr::SockAddr;
use crate::stack::Error;
use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::vec::Vec;

/// RFC 9293's default send MSS when the peer sends no option (IPv4).
pub const DEFAULT_MSS: u32 = 536;
/// The smallest MSS taken from a peer (a smaller one is raised to this).
pub const MIN_MSS: u32 = 64;
/// The largest window without window scaling.
pub const MAX_WINDOW: u32 = 65_535;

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
    /// Something a waiting caller may care about changed (data, space,
    /// the state, an error).
    pub notify: bool,
    /// Why the connection ended; every call reports it after that.
    pub error: Option<Error>,
    /// The last soft ICMP error (kept, not acted on: RFC 1122 4.2.3.9).
    pub soft_error: Option<Error>,
    pub iss: u32,
    pub snd_una: u32,
    pub snd_nxt: u32,
    pub snd_max: u32,
    pub snd_wnd: u32,
    snd_wl1: u32,
    snd_wl2: u32,
    max_snd_wnd: u32,
    sndbuf: VecDeque<u8>,
    pub sndbuf_cap: usize,
    /// A FIN follows the send buffer (shutdown or close).
    fin_queued: bool,
    fin_acked: bool,
    pub irs: u32,
    pub rcv_nxt: u32,
    /// The right edge of the window last advertised (never moved left).
    rcv_adv: u32,
    rcvbuf: VecDeque<u8>,
    pub rcvbuf_cap: usize,
    /// Out-of-order data: separate ranges, sorted, none touching another.
    ooo: Vec<(u32, Vec<u8>)>,
    /// The sequence number of a FIN that came out of order.
    ooo_fin: Option<u32>,
    fin_rcvd: bool,
    /// The send MSS, and ours (sent in the SYN).
    pub mss: u32,
    pub our_mss: u16,
    rto_at: Option<u64>,
    persist_at: Option<u64>,
    delack_at: Option<u64>,
    keepalive_at: Option<u64>,
    /// TIME-WAIT's end, or a closed socket's FIN-WAIT-2 limit.
    wait_at: Option<u64>,
    pub srtt: Option<u64>,
    pub rttvar: u64,
    pub rto: u64,
    /// The segment being timed (Karn: never a retransmitted one).
    rtt_probe: Option<(u32, u64)>,
    /// Retransmissions of what is outstanding now.
    retries: u32,
    syn_retransmitted: bool,
    persist_shift: u32,
    probes_unanswered: u32,
    cc: Box<dyn Congestion>,
    pub dupacks: u32,
    recover: u32,
    in_recovery: bool,
    /// Data segments received since the last ACK sent.
    unacked_segs: u32,
    /// An ACK must go out now (if no data segment carries it).
    ack_now: bool,
    ka_sent: u32,
    pub last_heard: u64,
    /// Bytes sent again, for this connection's figures.
    pub retransmitted: u64,
}

impl Conn {
    fn new(local: SockAddr, remote: SockAddr, iss: u32, our_mss: u16, t: &Timing, now: u64) -> Conn {
        Conn {
            state: State::Closed,
            local,
            remote,
            passive: false,
            orphan: false,
            nodelay: false,
            keepalive: false,
            notify: false,
            error: None,
            soft_error: None,
            iss,
            snd_una: iss,
            snd_nxt: iss,
            snd_max: iss,
            snd_wnd: 0,
            snd_wl1: 0,
            snd_wl2: 0,
            max_snd_wnd: 0,
            sndbuf: VecDeque::new(),
            sndbuf_cap: t.sndbuf,
            fin_queued: false,
            fin_acked: false,
            irs: 0,
            rcv_nxt: 0,
            rcv_adv: 0,
            rcvbuf: VecDeque::new(),
            rcvbuf_cap: t.rcvbuf,
            ooo: Vec::new(),
            ooo_fin: None,
            fin_rcvd: false,
            mss: DEFAULT_MSS.min(u32::from(our_mss)),
            our_mss,
            rto_at: None,
            persist_at: None,
            delack_at: None,
            keepalive_at: None,
            wait_at: None,
            srtt: None,
            rttvar: 0,
            rto: t.rto_initial_us,
            rtt_probe: None,
            retries: 0,
            syn_retransmitted: false,
            persist_shift: 0,
            probes_unanswered: 0,
            cc: Box::new(Reno::new(DEFAULT_MSS)),
            dupacks: 0,
            recover: iss,
            in_recovery: false,
            unacked_segs: 0,
            ack_now: false,
            ka_sent: 0,
            last_heard: now,
            retransmitted: 0,
        }
    }

    /// An active open: sends the SYN (RFC 9293 3.10.1).
    pub fn connect(local: SockAddr, remote: SockAddr, iss: u32, our_mss: u16, ctx: &mut Ctx) -> Conn {
        let mut c = Conn::new(local, remote, iss, our_mss, ctx.t, ctx.now);
        c.state = State::SynSent;
        c.snd_nxt = iss.wrapping_add(1);
        c.snd_max = c.snd_nxt;
        c.rtt_probe = Some((iss, ctx.now));
        c.rto_at = Some(ctx.now + c.rto);
        ctx.stats.active_opens += 1;
        c.emit(ctx, iss, SYN, Vec::new());
        c
    }

    /// A passive open: a listener's SYN came; sends the SYN-ACK.
    pub fn accept(local: SockAddr, remote: SockAddr, syn: &Segment, iss: u32, our_mss: u16, ctx: &mut Ctx) -> Conn {
        let mut c = Conn::new(local, remote, iss, our_mss, ctx.t, ctx.now);
        c.state = State::SynReceived;
        c.passive = true;
        c.irs = syn.seq;
        c.rcv_nxt = syn.seq.wrapping_add(1);
        c.rcv_adv = c.rcv_nxt;
        c.peer_mss(syn.opts.mss);
        c.snd_wnd = u32::from(syn.window);
        c.max_snd_wnd = c.snd_wnd;
        c.snd_wl1 = syn.seq;
        c.snd_nxt = iss.wrapping_add(1);
        c.snd_max = c.snd_nxt;
        c.rtt_probe = Some((iss, ctx.now));
        c.rto_at = Some(ctx.now + c.rto);
        ctx.stats.passive_opens += 1;
        c.emit(ctx, iss, SYN | ACK, Vec::new());
        c
    }

    fn peer_mss(&mut self, opt: Option<u16>) {
        self.mss = opt.map_or(DEFAULT_MSS, u32::from).max(MIN_MSS).min(u32::from(self.our_mss));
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

    pub fn send_space(&self) -> usize {
        self.sndbuf_cap.saturating_sub(self.sndbuf.len())
    }

    /// The peer has closed its side and everything before its FIN was read.
    pub fn at_eof(&self) -> bool {
        self.fin_rcvd && self.rcvbuf.is_empty()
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

    /// The window this connection advertises now.
    pub fn rcv_wnd(&self) -> u32 {
        self.rcv_adv.wrapping_sub(self.rcv_nxt)
    }

    /// When [`timer`](Self::timer) must run next.
    pub fn deadline(&self) -> Option<u64> {
        [self.rto_at, self.persist_at, self.delack_at, self.keepalive_at, self.wait_at].into_iter().flatten().min()
    }

    // -------------------------------------------------------- output ----

    fn free_space(&self) -> u32 {
        self.rcvbuf_cap.saturating_sub(self.rcvbuf.len()) as u32
    }

    /// The window to advertise. The right edge moves only by at least
    /// min(half the buffer, one MSS) (the receiver's SWS avoidance, RFC
    /// 9293 3.8.6.2.2) and never to the left.
    fn advertise(&mut self) -> u16 {
        let free = self.free_space().min(MAX_WINDOW);
        let right = self.rcv_nxt.wrapping_add(free);
        let step = ((self.rcvbuf_cap / 2) as u32).min(self.mss).max(1);
        if lt(self.rcv_adv, self.rcv_nxt) {
            self.rcv_adv = self.rcv_nxt;
        }
        if gt(right, self.rcv_adv) && right.wrapping_sub(self.rcv_adv) >= step {
            self.rcv_adv = right;
        }
        self.rcv_adv.wrapping_sub(self.rcv_nxt).min(MAX_WINDOW) as u16
    }

    fn emit(&mut self, ctx: &mut Ctx, seq: u32, flags: u8, data: Vec<u8>) {
        let has_ack = flags & ACK != 0;
        let ack = if has_ack { self.rcv_nxt } else { 0 };
        let window = if flags & RST != 0 { 0 } else { self.advertise() };
        if has_ack {
            self.unacked_segs = 0;
            self.delack_at = None;
            self.ack_now = false;
        }
        if flags & RST != 0 {
            ctx.stats.resets_out += 1;
        }
        ctx.stats.segs_out += 1;
        let mss = (flags & SYN != 0).then_some(self.our_mss);
        let head = Header { src_port: self.local.port, dst_port: self.remote.port, seq, ack, flags, window, mss };
        ctx.out.push(Seg { src: self.local, dst: self.remote, head, data });
    }

    /// A segment without data carries RFC 9293's SND.NXT, which is
    /// `snd_max` here: after a timeout `snd_nxt` has gone back to what is
    /// being sent again, which the peer may already have, and an ACK below
    /// its RCV.NXT would be unacceptable to it (two such peers would only
    /// trade ACKs).
    fn send_ack(&mut self, ctx: &mut Ctx) {
        let seq = self.snd_max;
        self.emit(ctx, seq, ACK, Vec::new());
    }

    /// `<SEQ=SEG.ACK><CTL=RST>`: the answer to an unacceptable ACK.
    fn rst_reply(&mut self, ctx: &mut Ctx, seq: u32) {
        self.emit(ctx, seq, RST, Vec::new());
    }

    /// An ACK in answer to a segment RFC 5961 doubts, within the stack's
    /// limit.
    fn challenge_ack(&mut self, ctx: &mut Ctx) {
        if ctx.challenge.take(ctx.now, ctx.t.challenge_burst, ctx.t.challenge_interval_us) {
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

    /// Sends what the windows and Nagle allow, then the FIN if it is due.
    /// `force` sends one segment the sender's SWS rules would hold back
    /// (the persist timer's override, RFC 9293 3.8.6.2.1).
    fn output_inner(&mut self, ctx: &mut Ctx, mut force: bool) {
        if !self.state.sends() {
            return;
        }
        loop {
            let buffered = self.sndbuf.len() as u32;
            let off = self.snd_nxt.wrapping_sub(self.snd_una);
            let avail = buffered.saturating_sub(off);
            let wnd = self.snd_wnd.min(self.cc.cwnd());
            let room = wnd.saturating_sub(off);
            let len = avail.min(room).min(self.mss);
            let fin_now = self.fin_queued && !self.fin_acked && off <= buffered && off + len == buffered;
            if len == 0 && !fin_now {
                break;
            }
            if len > 0 && !fin_now && !force {
                // Sender SWS avoidance with Nagle deciding what counts as
                // pushed: a full segment, or all that is queued when
                // nothing is outstanding (or Nagle is off), or half the
                // largest window the peer offered.
                let pushed = self.nodelay || off == 0;
                let ok = len == self.mss || (len == avail && pushed) || (self.max_snd_wnd > 0 && 2 * len >= self.max_snd_wnd);
                if !ok {
                    break;
                }
            }
            force = false;
            let seq = self.snd_nxt;
            let data: Vec<u8> = self.sndbuf.range(off as usize..(off + len) as usize).copied().collect();
            let mut flags = ACK;
            if len > 0 && off + len == buffered {
                flags |= PSH;
            }
            if fin_now {
                flags |= FIN;
            }
            let again = lt(seq, self.snd_max);
            if again {
                ctx.stats.retransmits += 1;
                ctx.stats.bytes_retransmitted += u64::from(len);
                self.retransmitted += u64::from(len);
            } else {
                ctx.stats.bytes_out += u64::from(len);
                if self.rtt_probe.is_none() && len > 0 {
                    self.rtt_probe = Some((seq, ctx.now));
                }
            }
            self.snd_nxt = seq.wrapping_add(len + u32::from(fin_now));
            if gt(self.snd_nxt, self.snd_max) {
                self.snd_max = self.snd_nxt;
            }
            if self.rto_at.is_none() {
                self.rto_at = Some(ctx.now + self.rto);
            }
            self.persist_at = None;
            self.emit(ctx, seq, flags, data);
            if fin_now {
                break;
            }
        }
        // Data waits with nothing in flight: the persist timer probes a
        // closed window and overrides the SWS rules for a small one.
        let off = self.snd_nxt.wrapping_sub(self.snd_una);
        if (off as usize) < self.sndbuf.len() && self.snd_nxt == self.snd_una && self.rto_at.is_none() && self.persist_at.is_none() {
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

    /// One segment from `snd_una` again (fast retransmit, a partial ACK):
    /// only what was sent before, never past `snd_max`.
    fn retransmit_first(&mut self, ctx: &mut Ctx) {
        let in_flight = self.snd_max.wrapping_sub(self.snd_una);
        let len = (self.sndbuf.len() as u32).min(self.mss).min(in_flight);
        let fin = self.fin_queued && !self.fin_acked && len as usize == self.sndbuf.len() && gt(self.snd_max, self.snd_una.wrapping_add(len));
        if len == 0 && !fin {
            return;
        }
        let data: Vec<u8> = self.sndbuf.range(..len as usize).copied().collect();
        let mut flags = ACK | if fin { FIN } else { 0 };
        if len as usize == self.sndbuf.len() && len > 0 {
            flags |= PSH;
        }
        ctx.stats.retransmits += 1;
        ctx.stats.bytes_retransmitted += u64::from(len);
        self.retransmitted += u64::from(len);
        self.rtt_probe = None;
        if self.rto_at.is_none() {
            self.rto_at = Some(ctx.now + self.rto);
        }
        let seq = self.snd_una;
        self.emit(ctx, seq, flags, data);
    }

    // ---------------------------------------------------------- input ----

    /// A segment for this connection (its addresses and ports match).
    pub fn input(&mut self, s: &Segment, ctx: &mut Ctx) {
        self.last_heard = ctx.now;
        self.ka_sent = 0;
        if self.keepalive && self.keepalive_at.is_some() {
            self.keepalive_at = Some(ctx.now + ctx.t.keepalive_idle_us);
        }
        match self.state {
            State::Closed | State::Listen => {}
            State::SynSent => self.syn_sent(s, ctx),
            _ => self.synchronized(s, ctx),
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
                self.die(Some(Error::Refused));
            }
            return;
        }
        if !s.has(SYN) {
            return;
        }
        self.irs = s.seq;
        self.rcv_nxt = s.seq.wrapping_add(1);
        self.rcv_adv = self.rcv_nxt;
        self.peer_mss(s.opts.mss);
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
        // RFC 6298 5.7: a SYN that was retransmitted and never timed
        // leaves an RTO of at least 3 s for the data.
        if self.syn_retransmitted && self.srtt.is_none() {
            self.rto = self.rto.max(3_000_000).min(ctx.t.rto_max_us);
        }
        self.rto_at = None;
        self.snd_nxt = self.snd_una;
        self.cc = Box::new(Reno::new(self.mss));
        self.recover = self.snd_una;
        self.notify = true;
        if self.keepalive {
            self.keepalive_at = Some(ctx.now + ctx.t.keepalive_idle_us);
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
            self.send_ack(ctx);
            return;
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
                self.snd_wnd = u32::from(s.window);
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
        // RFC 5961 5.2: SND.UNA - MAX.SND.WND <= SEG.ACK <= SND.NXT
        // (SND.MAX here: everything sent may be acknowledged).
        if gt(a, self.snd_max) || lt(a, self.snd_una.wrapping_sub(self.max_snd_wnd)) {
            self.challenge_ack(ctx);
            return false;
        }
        let window = u32::from(s.window);
        if gt(a, self.snd_una) {
            self.new_ack(a, ctx);
        } else if a == self.snd_una && s.data.is_empty() && !s.has(FIN) && window == self.snd_wnd && self.snd_max != self.snd_una && self.snd_wnd != 0 {
            // A duplicate ACK as RFC 5681 2 defines it.
            self.dupack(ctx);
        }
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
            }
        }
        self.probes_unanswered = 0;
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

    fn new_ack(&mut self, a: u32, ctx: &mut Ctx) {
        let acked = a.wrapping_sub(self.snd_una);
        let buffered = self.sndbuf.len() as u32;
        if self.fin_queued && acked > buffered {
            self.fin_acked = true;
        }
        let data = acked.min(buffered) as usize;
        self.sndbuf.drain(..data);
        self.snd_una = a;
        if lt(self.snd_nxt, a) {
            self.snd_nxt = a;
        }
        if let Some((p, t)) = self.rtt_probe {
            if gt(a, p) {
                self.rtt_probe = None;
                self.rtt_sample(ctx.now.saturating_sub(t), ctx.t);
            }
        }
        self.retries = 0;
        self.rto_at = if self.snd_una == self.snd_max { None } else { Some(ctx.now + self.rto) };
        let mss = self.mss;
        if self.in_recovery {
            if ge(a, self.recover) {
                self.in_recovery = false;
                self.cc.on_exit_recovery(self.snd_max.wrapping_sub(self.snd_una), mss);
            } else {
                self.cc.on_partial_ack(acked, mss);
                self.retransmit_first(ctx);
            }
        } else {
            self.cc.on_ack(acked, mss);
        }
        self.dupacks = 0;
        if data > 0 {
            self.notify = true;
        }
    }

    fn dupack(&mut self, ctx: &mut Ctx) {
        self.dupacks += 1;
        let mss = self.mss;
        if self.in_recovery {
            self.cc.on_recovery_dupack(mss);
        } else if self.dupacks == 3 && ge(self.snd_una, self.recover) {
            // Fast retransmit (RFC 5681 3.2; RFC 6582 3.2 step 2).
            self.recover = self.snd_max;
            self.in_recovery = true;
            self.cc.on_enter_recovery(self.snd_max.wrapping_sub(self.snd_una), mss);
            ctx.stats.fast_retransmits += 1;
            self.retransmit_first(ctx);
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
        if self.orphan && !data.is_empty() {
            self.abort(ctx);
            return;
        }
        let (mut seq, mut data, mut fin) = (seq, data, fin);
        if lt(seq, self.rcv_nxt) {
            let skip = self.rcv_nxt.wrapping_sub(seq) as usize;
            if skip <= data.len() {
                data = &data[skip..];
            } else {
                // Only an old FIN (already taken) or nothing is left.
                data = &[];
                fin = false;
            }
            seq = self.rcv_nxt;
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
                self.ooo_insert(seq, data, ctx.t.ooo_ranges);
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
        }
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
            // Delayed ACKs: every second segment, else after 40 ms.
            self.unacked_segs += 1;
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

    fn enter_time_wait(&mut self, ctx: &mut Ctx) {
        self.state = State::TimeWait;
        self.notify = true;
        self.rto_at = None;
        self.persist_at = None;
        self.keepalive_at = None;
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
        self.sndbuf.clear();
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
            self.retransmit_timeout(ctx);
            if self.state == State::Closed {
                return;
            }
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

    /// RFC 6298 5.4-5.6: the oldest outstanding segment again, the timer
    /// backed off; RFC 5681's loss window; go-back-N.
    fn retransmit_timeout(&mut self, ctx: &mut Ctx) {
        let t = *ctx.t;
        match self.state {
            State::SynSent | State::SynReceived => {
                let limit = if self.passive { t.synack_retries } else { t.syn_retries };
                if self.retries >= limit {
                    ctx.stats.timed_out += 1;
                    self.die(if self.passive { None } else { Some(Error::TimedOut) });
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
                if self.retries >= t.data_retries {
                    ctx.stats.timed_out += 1;
                    self.die(Some(Error::TimedOut));
                    return;
                }
                self.retries += 1;
                ctx.stats.timeouts += 1;
                let flight = self.snd_max.wrapping_sub(self.snd_una);
                self.cc.on_timeout(flight, self.mss);
                self.in_recovery = false;
                self.recover = self.snd_max;
                self.dupacks = 0;
                self.rtt_probe = None;
                self.back_off(&t);
                self.snd_nxt = self.snd_una;
                self.output_inner(ctx, true);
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
        if !self.state.sends() || self.snd_nxt != self.snd_una {
            return;
        }
        let off = self.snd_nxt.wrapping_sub(self.snd_una) as usize;
        if off >= self.sndbuf.len() {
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
            let seq = self.snd_nxt;
            let byte = alloc::vec![self.sndbuf[off]];
            if gt(seq.wrapping_add(1), self.snd_max) {
                self.snd_max = seq.wrapping_add(1);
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
            self.keepalive_at = Some(ctx.now + ctx.t.keepalive_idle_us);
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
        self.keepalive_at = Some(ctx.now + ctx.t.keepalive_interval_us);
    }

    // ---------------------------------------------------------- calls ----

    /// Copies received data into `buf`. Ok(0) at the end of the stream.
    pub fn recv(&mut self, buf: &mut [u8], ctx: &mut Ctx) -> Result<usize, Error> {
        if !self.rcvbuf.is_empty() {
            let n = buf.len().min(self.rcvbuf.len());
            let (a, b) = self.rcvbuf.as_slices();
            let na = n.min(a.len());
            buf[..na].copy_from_slice(&a[..na]);
            buf[na..n].copy_from_slice(&b[..n - na]);
            self.rcvbuf.drain(..n);
            self.window_update(ctx);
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
    /// segments or half the buffer), or opened at all from zero.
    fn window_update(&mut self, ctx: &mut Ctx) {
        if !matches!(self.state, State::Established | State::FinWait1 | State::FinWait2) {
            return;
        }
        let before = self.rcv_adv;
        let was_zero = before == self.rcv_nxt;
        self.advertise();
        let grew = self.rcv_adv.wrapping_sub(before);
        let enough = ((self.rcvbuf_cap / 2) as u32).min(2 * self.mss);
        if grew > 0 && (was_zero || grew >= enough) {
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
        if !within(self.snd_una, seq, self.snd_max) {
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

    /// Turns keep-alives on or off.
    pub fn set_keepalive(&mut self, on: bool, now: u64, t: &Timing) {
        self.keepalive = on;
        self.ka_sent = 0;
        self.keepalive_at = (on && matches!(self.state, State::Established | State::CloseWait)).then_some(now + t.keepalive_idle_us);
    }
}
