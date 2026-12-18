//! TCP (RFC 9293): connections and reliable transfer.
//!
//! * [`seg`]: the segment format, its options and sequence arithmetic.
//! * [`conn`]: one connection's state machine: opening (simultaneous
//!   opens too), the sequence and acknowledgment checks with RFC 5961's
//!   challenge ACKs, data in both directions with the flow-control window,
//!   persist probes, delayed ACKs, Nagle, out-of-order data, closing
//!   (simultaneous closes too) and TIME-WAIT, the retransmission timer of
//!   RFC 6298, keep-alives; window scaling and timestamps (RFC 7323), SACK
//!   (RFC 2018, 2883), RACK-TLP (RFC 8985), RFC 6675's recovery with PRR
//!   (RFC 6937), path MTU discovery (RFC 1191) and buffer auto-tuning.
//! * [`cc`]: congestion control behind an interface: CUBIC (RFC 9438) with
//!   HyStart++ (RFC 9406), and RFC 5681's Reno.
//!
//! A connection does no I/O: calls carry the time, segments to send are
//! collected in a [`Ctx`] and the stack (`stack.rs`) puts them in
//! datagrams. The stack owns the sockets, the demultiplexing by address
//! and port, listeners with their queues, and initial sequence numbers
//! ([`isn`], RFC 6528).

pub mod cc;
pub mod conn;
pub mod seg;

use crate::addr::{IpAddr, SockAddr};
use alloc::vec::Vec;

pub use conn::{Conn, State};

/// TCP's timing and limits. The defaults are Windows 11's where it has one:
/// `netsh interface tcp show global` and `show supplemental` on the build
/// PC (initial RTO 1000 ms, minimum RTO 300 ms, four SYN retransmissions,
/// delayed ACKs every second segment or after 40 ms, congestion window
/// restart disabled) and the documented defaults of the `Tcpip\Parameters`
/// values (TcpMaxDataRetransmissions 5, TcpMaxConnectResponseRetransmissions
/// 2, TcpTimedWaitDelay 120 s, KeepAliveTime 2 hours, KeepAliveInterval
/// 1 s, ten keep-alive probes, TcpFinWait2Delay 120 s).
#[derive(Clone, Copy, Debug)]
pub struct Timing {
    pub rto_initial_us: u64,
    pub rto_min_us: u64,
    pub rto_max_us: u64,
    /// Retransmissions of a SYN, of a SYN-ACK and of data before giving up.
    pub syn_retries: u32,
    pub synack_retries: u32,
    pub data_retries: u32,
    /// A SYN refused by a RST is sent again this many times, this far
    /// apart, before the connect fails (measured: Windows 11 retries a
    /// refused connect, about two seconds in all to 127.0.0.1).
    pub refused_retries: u32,
    pub refused_retry_us: u64,
    /// Delayed ACKs: at most this long, and every this many segments.
    pub delack_us: u64,
    pub delack_segments: u32,
    /// TIME-WAIT (2 MSL).
    pub time_wait_us: u64,
    /// How long a closed socket's connection waits in FIN-WAIT-2 for the
    /// peer's FIN.
    pub fin_wait2_us: u64,
    pub keepalive_idle_us: u64,
    pub keepalive_interval_us: u64,
    pub keepalive_probes: u32,
    /// Socket buffers (SO_RCVBUF and SO_SNDBUF; Windows's are measured by
    /// piece 5): where they start. The receive window is the free part of
    /// the receive buffer.
    pub rcvbuf: usize,
    pub sndbuf: usize,
    /// How far auto-tuning may grow them (a program that sets a buffer
    /// fixes it, as on Windows), and the growth allowed for all
    /// connections together.
    pub rcvbuf_max: usize,
    pub sndbuf_max: usize,
    pub autotune_total: u64,
    /// The congestion controller.
    pub congestion: Cc,
    /// Tail-loss probes (RFC 8985 7; on in Windows 11), and the worst
    /// delayed-ACK time they allow for (WCDelAckT).
    pub tlp: bool,
    pub tlp_delack_us: u64,
    /// The largest listen backlog (SOMAXCONN's 200, as Windows caps it).
    pub backlog_max: usize,
    /// Half-open connections in all; beyond this the oldest is dropped.
    pub half_open_max: usize,
    /// Separate ranges of out-of-order data a connection keeps.
    pub ooo_ranges: usize,
    /// Challenge ACKs (RFC 5961 7): a bucket of this many for each
    /// connection, one more each interval; and for the whole stack at most
    /// `challenge_global` an interval of `challenge_global_us`, the exact
    /// number drawn at random each time (so one connection's count says
    /// nothing about another's: CVE-2016-5696).
    pub challenge_burst: u32,
    pub challenge_interval_us: u64,
    pub challenge_global: u32,
    pub challenge_global_us: u64,
}

impl Default for Timing {
    fn default() -> Timing {
        Timing {
            rto_initial_us: 1_000_000,
            rto_min_us: 300_000,
            rto_max_us: 60_000_000,
            syn_retries: 4,
            synack_retries: 2,
            data_retries: 5,
            refused_retries: 2,
            refused_retry_us: 500_000,
            delack_us: 40_000,
            delack_segments: 2,
            time_wait_us: 120_000_000,
            fin_wait2_us: 120_000_000,
            keepalive_idle_us: 7_200_000_000,
            keepalive_interval_us: 1_000_000,
            keepalive_probes: 10,
            rcvbuf: 65_535,
            sndbuf: 65_536,
            // Windows's "normal" auto-tuning: up to a window field of
            // 65,535 at a shift of 8 (16 MiB less 256 bytes).
            rcvbuf_max: 65_535 << 8,
            sndbuf_max: 16 << 20,
            autotune_total: 64 << 20,
            congestion: Cc::Cubic,
            tlp: true,
            tlp_delack_us: 200_000,
            backlog_max: 200,
            half_open_max: 1024,
            ooo_ranges: 256,
            // RFC 5961 7's example: ten in five seconds.
            challenge_burst: 10,
            challenge_interval_us: 500_000,
            challenge_global: 1000,
            challenge_global_us: 1_000_000,
        }
    }
}

/// The congestion controllers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cc {
    Cubic,
    Reno,
}

/// A segment to send.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seg {
    pub src: SockAddr,
    pub dst: SockAddr,
    pub head: seg::Header,
    pub data: Vec<u8>,
}

/// A token bucket (a connection's challenge-ACK limit).
#[derive(Clone, Copy, Debug)]
pub struct Limiter {
    tokens: u32,
    at: u64,
}

impl Limiter {
    pub fn new(burst: u32) -> Limiter {
        Limiter { tokens: burst, at: 0 }
    }

    pub fn take(&mut self, now: u64, burst: u32, every: u64) -> bool {
        let every = every.max(1);
        let refill = now.saturating_sub(self.at) / every;
        if refill > 0 {
            self.tokens = (u64::from(self.tokens) + refill).min(u64::from(burst)) as u32;
            self.at += refill * every;
        }
        if self.tokens == 0 {
            return false;
        }
        self.tokens -= 1;
        true
    }
}

/// The stack's challenge-ACK limit: each interval a budget drawn at random
/// between half the maximum and all of it.
#[derive(Clone, Copy, Debug)]
pub struct GlobalLimiter {
    left: u32,
    /// When the current interval ends (None: none started yet).
    until: Option<u64>,
    /// The draws: ChaCha20 blocks under the stack's key, counted.
    key: [u8; 32],
    draws: u32,
}

impl GlobalLimiter {
    pub fn new(key: [u8; 32]) -> GlobalLimiter {
        GlobalLimiter { left: 0, until: None, key, draws: 0 }
    }

    fn next(&mut self) -> u64 {
        self.draws = self.draws.wrapping_add(1);
        let b = opos_crypto::chacha20::block(&self.key, self.draws, &[0; 12]);
        u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]])
    }

    pub fn take(&mut self, now: u64, max: u32, every: u64) -> bool {
        if self.until.is_none_or(|u| now >= u) {
            self.until = Some(now + every.max(1));
            let half = max / 2;
            self.left = half + (self.next() % u64::from(max - half + 1)) as u32;
        }
        if self.left == 0 {
            return false;
        }
        self.left -= 1;
        true
    }
}

/// Counters of TCP.
#[derive(Clone, Copy, Debug, Default)]
pub struct Stats {
    pub segs_in: u64,
    pub segs_out: u64,
    pub active_opens: u64,
    pub passive_opens: u64,
    /// Bytes of data sent for the first time, and sent again.
    pub bytes_out: u64,
    pub bytes_retransmitted: u64,
    pub retransmits: u64,
    pub fast_retransmits: u64,
    pub timeouts: u64,
    pub resets_in: u64,
    pub resets_out: u64,
    pub challenge_acks: u64,
    pub challenge_limited: u64,
    pub delayed_acks: u64,
    pub persist_probes: u64,
    pub keepalive_probes: u64,
    pub out_of_order: u64,
    /// Connections that ended by a timeout of retransmissions, SYNs or
    /// keep-alives.
    pub timed_out: u64,
    /// Recoveries that SACK drove (of `fast_retransmits`).
    pub sack_recoveries: u64,
    /// Tail-loss probes sent, and those that repaired a loss.
    pub tlp_probes: u64,
    pub tlp_recoveries: u64,
    /// D-SACK blocks received (something was sent needlessly).
    pub dsacks_in: u64,
    /// Segments dropped by PAWS, and for lacking timestamps.
    pub paws_drops: u64,
    pub no_timestamp: u64,
    /// Path MTUs learned from ICMP, and those refused (RFC 5927's checks).
    pub pmtu_updates: u64,
    pub pmtu_refused: u64,
    /// Receive buffers grown by auto-tuning.
    pub rcvbuf_grown: u64,
}

/// What a connection's calls need besides itself.
pub struct Ctx<'a> {
    pub now: u64,
    pub t: &'a Timing,
    pub out: &'a mut Vec<Seg>,
    pub challenge: &'a mut GlobalLimiter,
    pub stats: &'a mut Stats,
    /// Buffer growth charged by auto-tuning, for all connections.
    pub tuned: &'a mut u64,
}

/// RFC 6528's initial sequence number: a clock ticking every 4 µs plus a
/// keyed hash of the connection's addresses and ports. The hash is
/// ChaCha20 (RFC 8439) chained over the identifiers in 12-byte nonces,
/// each block's first 32 bytes the key of the next, under the stack's
/// secret; so only someone who knows the secret can tell one connection's
/// numbers from another's.
pub fn isn(secret: &[u8; 32], local: SockAddr, remote: SockAddr, now_us: u64) -> u32 {
    let mut id = Vec::with_capacity(36);
    for a in [local.addr, remote.addr] {
        match a {
            IpAddr::V4(v) => id.extend_from_slice(&v.0),
            IpAddr::V6(v) => id.extend_from_slice(&v.0),
        }
    }
    id.extend_from_slice(&local.port.to_be_bytes());
    id.extend_from_slice(&remote.port.to_be_bytes());
    let out = keyed_hash(secret, &id);
    let f = u32::from_le_bytes([out[32], out[33], out[34], out[35]]);
    ((now_us / 4) as u32).wrapping_add(f)
}

/// The keyed hash [`isn`] uses (also RFC 7217's pseudo-random function
/// for IPv6 interface identifiers): ChaCha20 blocks chained over `id` in
/// 12-byte nonces under `secret`; the last block.
pub fn keyed_hash(secret: &[u8; 32], id: &[u8]) -> [u8; 64] {
    let mut key = *secret;
    let mut out = [0u8; 64];
    for (k, chunk) in id.chunks(12).enumerate() {
        let mut nonce = [0u8; 12];
        nonce[..chunk.len()].copy_from_slice(chunk);
        // The counter says which piece and how long the whole is, so two
        // inputs that pad alike still differ.
        out = opos_crypto::chacha20::block(&key, (k as u32) << 8 | id.len() as u32, &nonce);
        key.copy_from_slice(&out[..32]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::addr::Ipv4;

    #[test]
    fn isns_differ_by_connection_and_advance_with_time() {
        let secret = [9u8; 32];
        let a = SockAddr::v4(Ipv4::new(192, 0, 2, 15), 49152);
        let b = SockAddr::v4(Ipv4::new(192, 0, 2, 1), 80);
        let c = SockAddr::v4(Ipv4::new(192, 0, 2, 1), 81);
        let x = isn(&secret, a, b, 0);
        assert_ne!(x, isn(&secret, a, c, 0));
        assert_ne!(x, isn(&secret, b, a, 0));
        assert_ne!(x, isn(&[8; 32], a, b, 0));
        assert_eq!(isn(&secret, a, b, 4_000), x.wrapping_add(1000));
        let v6 = SockAddr { addr: IpAddr::V6(crate::addr::Ipv6([1; 16])), port: 80 };
        assert_ne!(isn(&secret, a, v6, 0), isn(&secret, a, SockAddr { addr: IpAddr::V6(crate::addr::Ipv6([2; 16])), port: 80 }, 0));
    }

    #[test]
    fn the_global_limit_is_random_between_half_and_all() {
        let mut g = GlobalLimiter::new([7; 32]);
        let mut seen = Vec::new();
        for k in 0..20u64 {
            let t = k * 1000;
            let n = (0..200).take_while(|_| g.take(t, 100, 1000)).count();
            assert!((50..=100).contains(&n), "{n}");
            seen.push(n);
        }
        seen.dedup();
        assert!(seen.len() > 5, "not random: {seen:?}");
    }

    #[test]
    fn the_bucket_refills() {
        let mut l = Limiter::new(2);
        assert!(l.take(0, 2, 100) && l.take(0, 2, 100) && !l.take(50, 2, 100));
        assert!(l.take(100, 2, 100) && !l.take(150, 2, 100));
        assert!(l.take(1000, 2, 100) && l.take(1000, 2, 100) && !l.take(1000, 2, 100));
    }
}
