//! Two stacks joined by a simulated link that loses, duplicates, reorders
//! and delays frames on a seeded plan, with TCP between them: B connects
//! to A's listener, each sends a stream of its own (up to 300 KB, in
//! writes of random sizes, read in random sizes), shuts its side down
//! when done, reads to the end and closes. Both streams must arrive byte
//! for byte, both connections must close cleanly (TIME-WAIT included) and
//! nothing may be left. A failing seed is printed so it can be replayed.

use super::*;
use crate::addr::SockAddr;
use crate::stack::{Error, Family, SocketId};
use crate::tcp::State;
use std::collections::BTreeMap;

const RUNS: u64 = if cfg!(debug_assertions) { 150 } else { 2_000 };

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }

    fn chance(&mut self, per_1000: u64) -> bool {
        self.below(1000) < per_1000
    }
}

const A_MAC: Mac = [2, 0, 0, 0, 0, 0xA];
const B_MAC: Mac = [2, 0, 0, 0, 0, 0xB];
const A: Ipv4 = Ipv4::new(198, 51, 100, 1);
const B: Ipv4 = Ipv4::new(198, 51, 100, 2);

#[derive(Clone, Copy, Debug)]
struct Plan {
    loss: u64,
    dup: u64,
    /// Per thousand frames held back 20-60 ms (reordered past many).
    late: u64,
}

struct Link {
    rng: Rng,
    plan: Plan,
    /// (delivery time, sequence for a stable order) -> (to B?, frame)
    flight: BTreeMap<(u64, u64), (bool, Vec<u8>)>,
    seq: u64,
    frames: u64,
}

impl Link {
    fn carry(&mut self, now: u64, to_b: bool, w: &mut Wire) {
        for (_, f) in w.frames.drain(..) {
            self.frames += 1;
            let lost = self.rng.chance(self.plan.loss);
            if std::env::var("OPOS_TCP_TRACE").is_ok() && f.len() > 34 && f[23] == 6 {
                let t = seen_tcp(&f);
                println!("{now:>10} {} {}:{} seq {} ack {} fl {:02x} win {} len {}{}", if to_b { "A>B" } else { "B>A" }, t.src, t.sport, t.seq, t.ack, t.flags, t.win, t.data.len(), if lost { " LOST" } else { "" });
            }
            if lost {
                continue;
            }
            let copies = if self.rng.chance(self.plan.dup) { 2 } else { 1 };
            for _ in 0..copies {
                let delay = if self.rng.chance(self.plan.late) { 20_000 + self.rng.below(40_000) } else { 50 + self.rng.below(3000) };
                self.seq += 1;
                self.flight.insert((now + delay, self.seq), (to_b, f.clone()));
            }
        }
    }
}

fn pattern(seed: u64, dir: u8, k: usize) -> u8 {
    (k as u64).wrapping_mul(0x9E37_79B9).wrapping_add(seed).rotate_left(u32::from(dir) * 7 + (k as u32 >> 11) % 13) as u8
}

/// One side's application: writes its stream, reads the other's.
struct App {
    id: Option<SocketId>,
    out: Vec<u8>,
    sent: usize,
    shut: bool,
    got: Vec<u8>,
    eof: bool,
    closed: bool,
}

impl App {
    fn new(seed: u64, dir: u8, len: usize) -> App {
        App { id: None, out: (0..len).map(|k| pattern(seed, dir, k)).collect(), sent: 0, shut: false, got: Vec::new(), eof: false, closed: false }
    }

    /// Writes and reads what it can; Err on a connection error.
    fn step(&mut self, s: &mut Stack, now: u64, w: &mut Wire, r: &mut Rng) -> Result<(), Error> {
        let Some(id) = self.id else { return Ok(()) };
        if self.closed || matches!(s.tcp_state(id), Ok(State::SynSent | State::SynReceived)) {
            return Ok(());
        }
        // Writes of 1 byte to 20 KB.
        while self.sent < self.out.len() {
            let n = (1 + r.below(20_000) as usize).min(self.out.len() - self.sent);
            match s.tcp_send(now, w, id, &self.out[self.sent..self.sent + n]) {
                Ok(k) => self.sent += k,
                Err(Error::WouldBlock) => break,
                Err(e) => return Err(e),
            }
            if r.chance(300) {
                break;
            }
        }
        if self.sent == self.out.len() && !self.shut {
            s.tcp_shutdown(now, w, id)?;
            self.shut = true;
        }
        // Reads of 1 byte to 30 KB, now and then not at all (the window
        // closes).
        if !r.chance(100) {
            let mut buf = vec![0u8; 1 + r.below(30_000) as usize];
            loop {
                match s.tcp_recv(now, w, id, &mut buf) {
                    Ok(0) => {
                        self.eof = true;
                        break;
                    }
                    Ok(n) => self.got.extend_from_slice(&buf[..n]),
                    Err(Error::WouldBlock) => break,
                    Err(e) => return Err(e),
                }
            }
        }
        if self.eof && self.shut {
            s.tcp_close(now, w, id)?;
            self.closed = true;
        }
        Ok(())
    }
}

fn one_run(seed: u64, plan: Plan) -> crate::tcp::Stats {
    one_run_in(seed, plan, false)
}

/// One run, over IPv4 or IPv6 (2001:db8::1 and ::2, their neighbours
/// found over the same bad link); returns both stacks' TCP counters added
/// up.
fn one_run_in(seed: u64, plan: Plan, v6: bool) -> crate::tcp::Stats {
    let mut r = Rng(seed.wrapping_mul(0x2545_F491) | 1);
    // Windows gives up after five retransmissions; six losses of one
    // segment in a row happen on these links now and then, so the limits
    // are raised here (the scripted tests check Windows's).
    let mut t = timing();
    t.tcp.data_retries = 15;
    t.tcp.syn_retries = 15;
    t.tcp.synack_retries = 15;
    t.dad_transmits = 0;
    let mut a = Stack::new([seed as u8; 32], t);
    let mut b = Stack::new([(seed >> 8) as u8 ^ 0x55; 32], t);
    let (mut wa, mut wb) = (Wire::default(), Wire::default());
    a.add_ethernet(IF, A_MAC, true);
    b.add_ethernet(IF, B_MAC, true);
    let (a6, b6) = (Ipv6::new([0x2001, 0xdb8, 0, 0, 0, 0, 0, 1]), Ipv6::new([0x2001, 0xdb8, 0, 0, 0, 0, 0, 2]));
    let family = if v6 { Family::V6 { only: true } } else { Family::V4 };
    if v6 {
        a.enable_ipv6(0, &mut wa, IF, [1; 32]);
        b.enable_ipv6(0, &mut wb, IF, [2; 32]);
        a.add_address6(0, IF, a6, 64).unwrap();
        b.add_address6(0, IF, b6, 64).unwrap();
    } else {
        a.add_address(0, IF, A, 24, None).unwrap();
        b.add_address(0, IF, B, 24, None).unwrap();
    }
    a.poll(0, &mut wa);
    b.poll(0, &mut wb);
    let l = a.tcp_open_in(family).unwrap();
    a.tcp_bind(l, if v6 { SockAddr::v6(Ipv6::UNSPECIFIED, 9) } else { SockAddr::v4(Ipv4::UNSPECIFIED, 9) }).unwrap();
    a.tcp_listen(l, 4).unwrap();
    let len_ab = r.below(300_001) as usize;
    let len_ba = r.below(300_001) as usize;
    let mut app_a = App::new(seed, 1, len_ab);
    let mut app_b = App::new(seed, 2, len_ba);
    let cb = b.tcp_open_in(family).unwrap();
    // Small buffers now and then, so windows close and probes run.
    if r.chance(200) {
        b.tcp_set_buffers(cb, 500 + r.below(8000) as usize, 500 + r.below(8000) as usize).unwrap();
    }
    if r.chance(300) {
        b.tcp_set_nodelay(cb, true).unwrap();
    }
    b.tcp_connect(1, &mut wb, cb, if v6 { SockAddr::v6(a6, 9) } else { SockAddr::v4(A, 9) }).unwrap();
    app_b.id = Some(cb);
    let mut link = Link { rng: Rng(seed | 1), plan, flight: BTreeMap::new(), seq: 0, frames: 0 };
    let mut t = 1u64;
    // (A xorshift seeded with 0 stays 0: every seed here is odd.)
    let mut ra = Rng((seed ^ 0xA5A5) | 1);
    let mut rb = Rng((seed ^ 0x5A5A) | 1);
    for _ in 0..2_000_000 {
        link.carry(t, true, &mut wa);
        link.carry(t, false, &mut wb);
        if app_a.id.is_none() {
            if let Ok((id, _)) = a.tcp_accept(l) {
                app_a.id = Some(id);
            }
        }
        let busy = |x: &App| !x.closed;
        if !busy(&app_a) && !busy(&app_b) && a.tcp_sockets().len() == 1 && b.tcp_sockets().is_empty() && link.flight.is_empty() {
            break;
        }
        let next_frame = link.flight.keys().next().map(|k| k.0);
        // The applications look again every 10 ms while they are busy.
        let tick = (busy(&app_a) || busy(&app_b)).then_some(t + 10_000);
        let Some(next) = [next_frame, a.next_deadline(), b.next_deadline(), tick].into_iter().flatten().min() else {
            panic!("seed {seed} {plan:?}: stuck at {t} µs: A {:?} B {:?}", a.tcp_sockets(), b.tcp_sockets());
        };
        t = t.max(next);
        while let Some((&key, _)) = link.flight.iter().next().filter(|(k, _)| k.0 <= t) {
            let (to_b, f) = link.flight.remove(&key).unwrap();
            if to_b {
                b.receive(t, &mut wb, IF, &f);
            } else {
                a.receive(t, &mut wa, IF, &f);
            }
        }
        a.poll(t, &mut wa);
        b.poll(t, &mut wb);
        if let Err(e) = app_a.step(&mut a, t, &mut wa, &mut ra) {
            panic!("seed {seed} {plan:?}: A: {e:?} at {t} µs");
        }
        if let Err(e) = app_b.step(&mut b, t, &mut wb, &mut rb) {
            panic!("seed {seed} {plan:?}: B: {e:?} at {t} µs");
        }
    }
    let show = |x: &App| format!("sent {}/{} shut {} got {} eof {} closed {}", x.sent, x.out.len(), x.shut, x.got.len(), x.eof, x.closed);
    assert!(app_a.closed && app_b.closed, "seed {seed} {plan:?}: never finished at {t} µs: A ({}) {:?} B ({}) {:?}", show(&app_a), a.tcp_sockets(), show(&app_b), b.tcp_sockets());
    assert!(app_a.got == app_b.out, "seed {seed} {plan:?}: B to A: {} bytes of {} arrived, or different ones", app_a.got.len(), app_b.out.len());
    assert!(app_b.got == app_a.out, "seed {seed} {plan:?}: A to B: {} bytes of {} arrived, or different ones", app_b.got.len(), app_a.out.len());
    // Only the listener is left, and nothing is buffered.
    assert_eq!(a.tcp_sockets().iter().map(|i| i.state).collect::<Vec<_>>(), vec![State::Listen], "seed {seed}");
    assert_eq!(a.buffered() + b.buffered(), 0, "seed {seed}");
    assert!(link.frames > 0);
    let (x, y) = (a.stats.tcp, b.stats.tcp);
    crate::tcp::Stats {
        retransmits: x.retransmits + y.retransmits,
        fast_retransmits: x.fast_retransmits + y.fast_retransmits,
        timeouts: x.timeouts + y.timeouts,
        persist_probes: x.persist_probes + y.persist_probes,
        out_of_order: x.out_of_order + y.out_of_order,
        delayed_acks: x.delayed_acks + y.delayed_acks,
        ..Default::default()
    }
}

#[test]
#[ignore]
fn replay() {
    let seed: u64 = std::env::var("OPOS_TCP_SEED").unwrap().parse().unwrap();
    let plan = match seed % 4 {
        0 => Plan { loss: 10, dup: 10, late: 5 },
        1 => Plan { loss: 20, dup: 0, late: 20 },
        2 => Plan { loss: 50, dup: 30, late: 10 },
        _ => Plan { loss: 0, dup: 50, late: 50 },
    };
    one_run(seed, plan);
}

#[test]
fn a_clean_link_carries_both_streams_and_closes() {
    for seed in 1..50 {
        one_run(seed, Plan { loss: 0, dup: 0, late: 0 });
    }
}

#[test]
fn ipv6_carries_both_streams_over_good_and_bad_links() {
    for seed in 0..40 {
        let plan = match seed % 4 {
            0 => Plan { loss: 0, dup: 0, late: 0 },
            1 => Plan { loss: 20, dup: 0, late: 20 },
            2 => Plan { loss: 50, dup: 30, late: 10 },
            _ => Plan { loss: 0, dup: 50, late: 50 },
        };
        one_run_in(5000 + seed, plan, true);
    }
}

#[test]
fn a_bad_link_still_carries_both_streams_exactly() {
    let mut t = crate::tcp::Stats::default();
    // OPOS_TCP_RUNS=N runs more (a soak by hand).
    let runs = std::env::var("OPOS_TCP_RUNS").ok().and_then(|n| n.parse().ok()).unwrap_or(RUNS);
    for seed in 0..runs {
        let plan = match seed % 4 {
            0 => Plan { loss: 10, dup: 10, late: 5 },
            1 => Plan { loss: 20, dup: 0, late: 20 },
            2 => Plan { loss: 50, dup: 30, late: 10 },
            _ => Plan { loss: 0, dup: 50, late: 50 },
        };
        let s = one_run(1000 + seed, plan);
        t.retransmits += s.retransmits;
        t.fast_retransmits += s.fast_retransmits;
        t.timeouts += s.timeouts;
        t.persist_probes += s.persist_probes;
        t.out_of_order += s.out_of_order;
        t.delayed_acks += s.delayed_acks;
    }
    // Every mechanism of recovery had its turn. A zero window comes in
    // about one run in 500: the debug build's 150 runs are too few to
    // count on one (the scripted tests probe windows in every build).
    println!("{runs} runs: {t:?}");
    let probed = t.persist_probes > 0 || runs < 1000;
    assert!(t.retransmits > 0 && t.fast_retransmits > 0 && t.timeouts > 0 && probed && t.out_of_order > 0 && t.delayed_acks > 0, "{t:?}");
}
