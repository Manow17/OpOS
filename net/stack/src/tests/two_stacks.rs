//! Two stacks joined by a simulated link that loses, duplicates, reorders
//! and delays frames on a seeded plan: neither resolves the other's
//! address in advance, datagrams of every size (most in fragments) go
//! both ways, and every one that arrives is exactly one that was sent. A
//! failing seed is printed so it can be replayed.

use super::*;
use crate::stack::EchoEvent;
use std::collections::{BTreeMap, BTreeSet};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn chance(&mut self, per_1000: u64) -> bool {
        self.next() % 1000 < per_1000
    }
}

const A_MAC: Mac = [2, 0, 0, 0, 0, 0xA];
const B_MAC: Mac = [2, 0, 0, 0, 0, 0xB];
const A: Ipv4 = Ipv4::new(198, 51, 100, 1);
const B: Ipv4 = Ipv4::new(198, 51, 100, 2);

struct Link {
    rng: Rng,
    loss: u64,
    dup: u64,
    /// (delivery time, sequence for a stable order, to B?, frame)
    flight: BTreeMap<(u64, u64), (bool, Vec<u8>)>,
    seq: u64,
}

impl Link {
    fn carry(&mut self, now: u64, to_b: bool, w: &mut Wire) {
        for (_, f) in w.frames.drain(..) {
            if self.rng.chance(self.loss) {
                continue;
            }
            let copies = if self.rng.chance(self.dup) { 2 } else { 1 };
            for _ in 0..copies {
                let delay = 50 + self.rng.next() % 3000;
                self.seq += 1;
                self.flight.insert((now + delay, self.seq), (to_b, f.clone()));
            }
        }
    }
}

fn one_run(seed: u64, loss: u64, dup: u64) -> (usize, usize) {
    let mut ta = timing();
    ta.probes = 0;
    let mut a = Stack::new([seed as u8; 32], ta);
    let mut b = Stack::new([(seed >> 8) as u8 ^ 0x55; 32], ta);
    let (mut wa, mut wb) = (Wire::default(), Wire::default());
    a.add_ethernet(IF, A_MAC, true);
    b.add_ethernet(IF, B_MAC, true);
    a.add_address(0, IF, A, 24, None).unwrap();
    b.add_address(0, IF, B, 24, None).unwrap();
    a.poll(0, &mut wa);
    b.poll(0, &mut wb);
    let sa = a.udp_open().unwrap();
    let sb = b.udp_open().unwrap();
    a.udp_bind(sa, SockAddr::v4(Ipv4::UNSPECIFIED, 1111)).unwrap();
    b.udp_bind(sb, SockAddr::v4(Ipv4::UNSPECIFIED, 2222)).unwrap();
    let ea = a.echo_open().unwrap();
    let mut link = Link { rng: Rng(seed | 1), loss, dup, flight: BTreeMap::new(), seq: 0 };
    let mut sent_ab = BTreeSet::new();
    let mut sent_ba = BTreeSet::new();
    let mut got = 0;
    let mut pings = 0;
    let mut t = 1;
    let mut r = Rng(seed.wrapping_mul(31) | 1);
    for k in 0..60u32 {
        // Datagrams of 1 to 9,000 bytes, carrying their number.
        let len = 1 + (r.next() % 9000) as usize;
        let mut d = vec![(k % 251) as u8; len];
        d[..len.min(4)].copy_from_slice(&k.to_be_bytes()[..len.min(4)]);
        if k % 2 == 0 {
            a.udp_send_to(t, &mut wa, sa, SockAddr::v4(B, 2222), &d).unwrap();
            sent_ab.insert(d);
        } else {
            b.udp_send_to(t, &mut wb, sb, SockAddr::v4(A, 1111), &d).unwrap();
            sent_ba.insert(d);
        }
        if k % 10 == 0 {
            a.echo_send(t, &mut wa, ea, IpAddr::from(B), k as u16, &[7; 2000], false).unwrap();
        }
        // Let the link run for a while.
        let until = t + 20_000;
        loop {
            link.carry(t, true, &mut wa);
            link.carry(t, false, &mut wb);
            let next_frame = link.flight.keys().next().map(|k| k.0);
            let next = [next_frame, a.next_deadline(), b.next_deadline()].into_iter().flatten().min();
            match next {
                Some(n) if n <= until => {
                    t = t.max(n);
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
                }
                _ => {
                    t = until;
                    break;
                }
            }
        }
        for (s, id, sent) in [(&mut a, sa, &sent_ba), (&mut b, sb, &sent_ab)] {
            while let Ok(d) = s.udp_recv(id) {
                assert!(sent.contains(&d.data), "seed {seed}: a datagram of {} bytes that was never sent", d.data.len());
                got += 1;
            }
        }
        while let Ok(e) = a.echo_recv(ea) {
            match e {
                EchoEvent::Reply { from, data, .. } => {
                    assert_eq!((from, data.len()), (IpAddr::V4(B), 2000), "seed {seed}");
                    assert!(data.iter().all(|&x| x == 7), "seed {seed}: echo data changed");
                    pings += 1;
                }
                EchoEvent::Error { .. } => {}
            }
        }
    }
    (got, pings)
}

#[test]
fn a_clean_link_delivers_everything_once() {
    for seed in 1..20 {
        let (got, pings) = one_run(seed, 0, 0);
        assert_eq!((got, pings), (60, 6), "seed {seed}");
    }
}

#[test]
fn a_bad_link_delivers_only_what_was_sent() {
    let mut total = 0;
    for seed in 100..300 {
        let (got, _) = one_run(seed, 50, 30);
        total += got;
    }
    // A loss of 5% per frame loses a datagram of seven fragments a third
    // of the time; most get through.
    assert!(total > 200 * 60 / 3, "only {total} datagrams of {} arrived", 200 * 60);
}
