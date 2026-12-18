//! TCP's throughput against a model of the link (piece 4): two stacks
//! joined by a simulated path with a bandwidth, a one-way delay, a
//! drop-tail queue and random loss, on simulated time. A sends a bulk
//! stream to B, which reads as it arrives. Each case states its bound:
//!
//! * without random loss, the goodput is at least three quarters of the
//!   link's rate (slow start, CUBIC's growth and the queue's overflows
//!   included), at RTTs of 2, 20 and 100 ms;
//! * with random loss p, at least half of the Mathis model's figure for
//!   delayed ACKs, MSS / RTT x sqrt(3 / 4p) (CUBIC is never below
//!   Reno-friendly), and never above the link's rate;
//! * SACK sends little needlessly: segments sent again are at most one
//!   and a half times those lost, plus a few;
//! * buffers the program fixed at 64 KiB hold a 100 ms path to 64 KiB a
//!   round trip; auto-tuned ones fill it.
//!
//! `OPOS_TCP_TRACE=1` prints each case's figures.

use super::*;
use crate::addr::SockAddr;
use crate::stack::{Error, SocketId};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
}

const A_MAC: Mac = [2, 0, 0, 0, 0, 0xA];
const B_MAC: Mac = [2, 0, 0, 0, 0, 0xB];
const A: Ipv4 = Ipv4::new(198, 51, 100, 1);
const B: Ipv4 = Ipv4::new(198, 51, 100, 2);

/// The path, the same both ways.
#[derive(Clone, Copy, Debug)]
struct Path {
    /// Bytes a second.
    rate: u64,
    /// One way, µs.
    delay: u64,
    /// The bottleneck's queue (bytes).
    queue: u64,
    /// Frames lost at random, per million.
    loss_ppm: u64,
}

/// One direction of the path.
struct Dir {
    free_at: u64,
}

/// What a run measured.
#[derive(Debug)]
struct Run {
    secs: f64,
    goodput: f64,
    lost: u64,
    retransmits: u64,
    rcvbuf: usize,
}

fn bulk(path: Path, len: usize, fixed_buffers: bool, seed: u64) -> Run {
    let mut t = timing();
    t.tcp.data_retries = 15;
    let mut a = Stack::new([1; 32], t);
    let mut b = Stack::new([2; 32], t);
    let (mut wa, mut wb) = (Wire::default(), Wire::default());
    a.add_ethernet(IF, A_MAC, true);
    b.add_ethernet(IF, B_MAC, true);
    a.add_address(0, IF, A, 24, None).unwrap();
    b.add_address(0, IF, B, 24, None).unwrap();
    a.add_neighbour(IF, B, B_MAC);
    b.add_neighbour(IF, A, A_MAC);
    a.poll(0, &mut wa);
    b.poll(0, &mut wb);
    let _ = (wa.take(), wb.take());
    let l = b.tcp_open().unwrap();
    b.tcp_bind(l, SockAddr::v4(Ipv4::UNSPECIFIED, 9)).unwrap();
    let ca = a.tcp_open().unwrap();
    if fixed_buffers {
        a.tcp_set_buffers(ca, 65_536, 65_536).unwrap();
        b.tcp_set_buffers(l, 65_536, 65_536).unwrap();
    }
    b.tcp_listen(l, 4).unwrap();
    a.tcp_connect(0, &mut wa, ca, SockAddr::v4(B, 9)).unwrap();
    let mut rng = Rng(seed | 1);
    let (mut ab, mut ba) = (Dir { free_at: 0 }, Dir { free_at: 0 });
    // (arrival, sequence) -> (to B?, frame)
    let mut flight: std::collections::BTreeMap<(u64, u64), (bool, Vec<u8>)> = Default::default();
    let (mut n, mut lost) = (0u64, 0u64);
    let data: Vec<u8> = (0..len).map(|k| (k * 7 + k / 1000) as u8).collect();
    let (mut sent, mut got, mut shut) = (0usize, 0usize, false);
    let mut cb: Option<SocketId> = None;
    let mut buf = vec![0u8; 256 * 1024];
    let mut now = 0u64;
    let mut done_at = None;
    for _ in 0..50_000_000u64 {
        // Frames onto the path.
        for (to_b, w) in [(true, &mut wa), (false, &mut wb)] {
            let d = if to_b { &mut ab } else { &mut ba };
            for f in w.take() {
                let size = f.len() as u64 + 24; // preamble, FCS, gap
                if rng.next() % 1_000_000 < path.loss_ppm {
                    lost += u64::from(to_b && f.len() > 80);
                    continue;
                }
                let backlog = d.free_at.saturating_sub(now) * path.rate / 1_000_000;
                if backlog + size > path.queue {
                    lost += u64::from(to_b && f.len() > 80);
                    continue;
                }
                let depart = d.free_at.max(now) + size * 1_000_000 / path.rate;
                d.free_at = depart;
                n += 1;
                flight.insert((depart + path.delay, n), (to_b, f));
            }
        }
        // The programs: A writes, B accepts and reads.
        let open = a.tcp_state(ca).is_ok_and(|s| s != crate::tcp::State::SynSent);
        if open && sent < len {
            match a.tcp_send(now, &mut wa, ca, &data[sent..]) {
                Ok(k) => sent += k,
                Err(Error::WouldBlock) => {}
                Err(e) => panic!("{path:?}: send: {e:?}"),
            }
        } else if open && !shut {
            a.tcp_shutdown(now, &mut wa, ca).unwrap();
            shut = true;
        }
        if cb.is_none() {
            cb = b.tcp_accept(l).ok().map(|x| x.0);
        }
        if let Some(id) = cb {
            loop {
                match b.tcp_recv(now, &mut wb, id, &mut buf) {
                    Ok(0) => {
                        done_at.get_or_insert(now);
                        break;
                    }
                    Ok(k) => {
                        assert!(buf[..k] == data[got..got + k], "{path:?}: bytes differ at {got}");
                        got += k;
                    }
                    Err(Error::WouldBlock) => break,
                    Err(e) => panic!("{path:?}: recv: {e:?}"),
                }
            }
        }
        if done_at.is_some() {
            break;
        }
        if !wa.frames.is_empty() || !wb.frames.is_empty() {
            continue;
        }
        let next = [flight.keys().next().map(|k| k.0), a.next_deadline(), b.next_deadline()].into_iter().flatten().min();
        let Some(next) = next else { panic!("{path:?}: stuck at {now} µs with {got} of {len} bytes") };
        now = now.max(next);
        while let Some((&k, _)) = flight.iter().next().filter(|(k, _)| k.0 <= now) {
            let (to_b, f) = flight.remove(&k).unwrap();
            if to_b {
                b.receive(now, &mut wb, IF, &f);
            } else {
                a.receive(now, &mut wa, IF, &f);
            }
        }
        a.poll(now, &mut wa);
        b.poll(now, &mut wb);
    }
    let done = done_at.unwrap_or_else(|| panic!("{path:?}: never finished: {got} of {len} bytes"));
    assert_eq!(got, len);
    let secs = done as f64 / 1e6;
    let rcvbuf = cb.and_then(|id| b.tcp_info(id).ok()).map_or(0, |i| i.rcvbuf);
    let r = Run { secs, goodput: len as f64 / secs, lost, retransmits: a.stats.tcp.retransmits, rcvbuf };
    if std::env::var("OPOS_TCP_TRACE").is_ok() {
        println!("{path:?} fixed {fixed_buffers}: {:.2} MB/s of {:.2} in {:.2} s, {} lost, {} sent again, rcvbuf {}", r.goodput / 1e6, path.rate as f64 / 1e6, r.secs, r.lost, r.retransmits, r.rcvbuf);
    }
    r
}

const RATE: u64 = 12_500_000; // 100 Mbit/s
const MIB: usize = 1 << 20;

fn scale(len: usize) -> usize {
    if cfg!(debug_assertions) { len / 8 } else { len }
}

/// The least time `len` bytes take over a clean path of RATE and `rtt_ms`:
/// the bytes at the line rate, plus slow start's rounds from an initial
/// window of ten segments up to the bandwidth-delay product, the
/// handshake's and the last ACK's. (The debug build's streams are short,
/// so those rounds are much of their time.)
fn ideal_secs(len: usize, rtt_ms: u64) -> f64 {
    let rtt = rtt_ms as f64 / 1000.0;
    let bdp = RATE as f64 * rtt;
    let rounds = (bdp / (10.0 * 1460.0)).log2().ceil().max(0.0) + 2.0;
    len as f64 / RATE as f64 + rounds * rtt
}

#[test]
fn a_clean_path_is_filled_at_every_rtt() {
    for (rtt_ms, len) in [(2u64, 16 * MIB), (20, 16 * MIB), (100, 48 * MIB)] {
        let bdp = RATE * rtt_ms / 1000;
        let path = Path { rate: RATE, delay: rtt_ms * 500, queue: bdp.max(64 * 1024), loss_ppm: 0 };
        let len = scale(len);
        let r = bulk(path, len, false, rtt_ms);
        // Slow start's rounds are a fixed cost; the debug build's shorter
        // stream pays more of it, so it is measured against the least
        // time with those rounds.
        let best = if cfg!(debug_assertions) { len as f64 / ideal_secs(len, rtt_ms) } else { RATE as f64 };
        assert!(r.goodput >= 0.75 * best, "RTT {rtt_ms} ms: {r:?}");
        assert!(r.goodput <= RATE as f64, "RTT {rtt_ms} ms: faster than the link: {r:?}");
        assert!(r.retransmits as f64 <= 1.5 * r.lost as f64 + 4.0, "RTT {rtt_ms} ms: {r:?}");
    }
}

#[test]
fn random_loss_keeps_within_the_model() {
    for (ppm, len) in [(1_000u64, 8 * MIB), (10_000, 4 * MIB)] {
        let rtt = 0.020;
        let path = Path { rate: RATE, delay: 10_000, queue: RATE / 50, loss_ppm: ppm };
        let p = ppm as f64 / 1e6;
        // Mathis et al. with delayed ACKs (b = 2): MSS / RTT * sqrt(3/(2bp)).
        let mathis = 1460.0 / rtt * (3.0 / (4.0 * p)).sqrt();
        let model = mathis.min(RATE as f64);
        let r = bulk(path, scale(len), false, ppm);
        assert!(r.goodput >= 0.5 * model, "loss {ppm} ppm: {r:?} against a model of {:.0} B/s", model);
        assert!(r.goodput <= RATE as f64, "{r:?}");
        assert!(r.retransmits as f64 <= 1.5 * r.lost as f64 + 10.0, "loss {ppm} ppm: {r:?}");
    }
}

#[test]
fn auto_tuning_fills_a_long_path_that_fixed_buffers_cannot() {
    let path = Path { rate: RATE, delay: 50_000, queue: RATE / 10, loss_ppm: 0 };
    let len = scale(16 * MIB);
    let fixed = bulk(path, len / 4, true, 7);
    // 64 KiB a round trip of 100 ms (and a little for the handshake).
    assert!(fixed.goodput <= 1.1 * 65_536.0 / 0.1, "{fixed:?}");
    let tuned = bulk(path, len, false, 7);
    assert!(tuned.goodput >= 5.0 * fixed.goodput || cfg!(debug_assertions), "tuned {tuned:?} against fixed {fixed:?}");
    // In the debug build the stream is short, mostly slow start: it must
    // come close to the least time a clean path allows.
    assert!(tuned.goodput >= 0.75 * len as f64 / ideal_secs(len, 100), "tuned {tuned:?}");
    // The receive buffer grew to the path's bandwidth-delay product.
    assert!(tuned.rcvbuf as u64 >= RATE / 10, "{tuned:?}");
    assert_eq!(fixed.rcvbuf, 65_536);
}
