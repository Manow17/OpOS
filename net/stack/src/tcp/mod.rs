//! TCP (RFC 9293): connections and reliable transfer.
//!
//! * [`seg`]: the segment format, its options and sequence arithmetic.
//! * [`conn`]: one connection's state machine: opening (simultaneous
//!   opens too), the sequence and acknowledgment checks with RFC 5961's
//!   challenge ACKs, data in both directions with the flow-control window,
//!   persist probes, delayed ACKs, Nagle, out-of-order data, closing
//!   (simultaneous closes too) and TIME-WAIT, the retransmission timer of
//!   RFC 6298, keep-alives.
//! * [`cc`]: congestion control behind an interface (RFC 5681 here; CUBIC
//!   and the rest come with piece 4).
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
    /// piece 5). The receive window is the free part of the receive
    /// buffer, at most 65,535 bytes until window scaling (piece 4).
    pub rcvbuf: usize,
    pub sndbuf: usize,
    /// The largest listen backlog (SOMAXCONN's 200, as Windows caps it).
    pub backlog_max: usize,
    /// Half-open connections in all; beyond this the oldest is dropped.
    pub half_open_max: usize,
    /// Separate ranges of out-of-order data a connection keeps.
    pub ooo_ranges: usize,
    /// Challenge ACKs (RFC 5961 7): a bucket of this many for the whole
    /// stack, one more each interval.
    pub challenge_burst: u32,
    pub challenge_interval_us: u64,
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
            delack_us: 40_000,
            delack_segments: 2,
            time_wait_us: 120_000_000,
            fin_wait2_us: 120_000_000,
            keepalive_idle_us: 7_200_000_000,
            keepalive_interval_us: 1_000_000,
            keepalive_probes: 10,
            rcvbuf: 65_535,
            sndbuf: 65_536,
            backlog_max: 200,
            half_open_max: 1024,
            ooo_ranges: 256,
            // RFC 5961 7's example: ten in five seconds.
            challenge_burst: 10,
            challenge_interval_us: 500_000,
        }
    }
}

/// A segment to send.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seg {
    pub src: SockAddr,
    pub dst: SockAddr,
    pub head: seg::Header,
    pub data: Vec<u8>,
}

/// A token bucket (the challenge-ACK limit).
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
}

/// What a connection's calls need besides itself.
pub struct Ctx<'a> {
    pub now: u64,
    pub t: &'a Timing,
    pub out: &'a mut Vec<Seg>,
    pub challenge: &'a mut Limiter,
    pub stats: &'a mut Stats,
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
            IpAddr::V6(v) => id.extend_from_slice(&v),
        }
    }
    id.extend_from_slice(&local.port.to_be_bytes());
    id.extend_from_slice(&remote.port.to_be_bytes());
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
    let f = u32::from_le_bytes([out[32], out[33], out[34], out[35]]);
    ((now_us / 4) as u32).wrapping_add(f)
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
        let v6 = SockAddr { addr: IpAddr::V6([1; 16]), port: 80 };
        assert_ne!(isn(&secret, a, v6, 0), isn(&secret, a, SockAddr { addr: IpAddr::V6([2; 16]), port: 80 }, 0));
    }

    #[test]
    fn the_bucket_refills() {
        let mut l = Limiter::new(2);
        assert!(l.take(0, 2, 100) && l.take(0, 2, 100) && !l.take(50, 2, 100));
        assert!(l.take(100, 2, 100) && !l.take(150, 2, 100));
        assert!(l.take(1000, 2, 100) && l.take(1000, 2, 100) && !l.take(1000, 2, 100));
    }
}
