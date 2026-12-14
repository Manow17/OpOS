//! An interface's neighbour cache for ARP (RFC 826, with RFC 1122 2.3.2's
//! rules for holding packets and flushing entries).
//!
//! An entry is `Incomplete` while its address is being resolved (requests
//! go out up to [`Timing::arp_tries`] times, a retransmission interval
//! apart, and up to [`HELD_PER_ADDRESS`] packets wait for the answer, the
//! oldest dropped first), `Reachable` for a random time around the base
//! reachable time once an answer came, then `Stale`: still used, but the
//! first use sends a unicast request (`Probe`), and an entry whose probes
//! all go unanswered is removed. The cache holds at most [`MAX_ENTRIES`]
//! addresses; when full, a stale entry goes first, then the one used
//! longest ago.
//!
//! [`Timing::arp_tries`]: crate::Timing

use crate::addr::{Ipv4, Mac};
use alloc::collections::{BTreeMap, VecDeque};
use alloc::vec::Vec;

pub const MAX_ENTRIES: usize = 512;
pub const HELD_PER_ADDRESS: usize = 3;
pub const HELD_IN_ALL: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Requests sent so far and when the next is due.
    Incomplete { tries: u8, next: u64 },
    Reachable { until: u64 },
    Stale,
    /// Unicast requests sent to a stale entry's address.
    Probe { tries: u8, next: u64 },
}

pub struct Entry<H> {
    /// The address's MAC; all zeros while incomplete.
    pub mac: Mac,
    pub state: State,
    pub held: VecDeque<H>,
    pub last_used: u64,
    /// Learnt from the network (false only for entries added by hand,
    /// which never age).
    pub dynamic: bool,
}

/// How to reach an address.
pub enum Resolve {
    /// Send to this MAC.
    Known(Mac),
    /// Send to this MAC, and send a unicast request to refresh the entry.
    KnownProbe(Mac),
    /// Resolution is under way: hold the packet.
    Pending,
    /// A new entry: hold the packet and send the first request.
    Start,
}

/// What the cache's timer wants done.
pub enum Work<H> {
    /// Send a request for this address (to this MAC if it is a probe).
    Request(Ipv4, Option<Mac>),
    /// Resolution failed: these packets are dropped.
    Failed(Ipv4, Vec<H>),
}

pub struct Cache<H> {
    entries: BTreeMap<Ipv4, Entry<H>>,
    /// Entries evicted to make room.
    pub evicted: u64,
}

impl<H> Default for Cache<H> {
    fn default() -> Self {
        Cache { entries: BTreeMap::new(), evicted: 0 }
    }
}

impl<H> Cache<H> {
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn get(&self, ip: Ipv4) -> Option<&Entry<H>> {
        self.entries.get(&ip)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&Ipv4, &Entry<H>)> {
        self.entries.iter()
    }

    /// Packets held across the cache.
    pub fn held(&self) -> usize {
        self.entries.values().map(|e| e.held.len()).sum()
    }

    /// Looks `ip` up to send to it, creating an incomplete entry if there
    /// is none (the caller sends the first request at once and arms
    /// the timer at `retry_at`).
    pub fn resolve(&mut self, now: u64, ip: Ipv4, retry_at: u64) -> Resolve {
        if let Some(e) = self.entries.get_mut(&ip) {
            e.last_used = now;
            return match e.state {
                State::Incomplete { .. } => Resolve::Pending,
                State::Reachable { .. } | State::Probe { .. } => Resolve::Known(e.mac),
                State::Stale => {
                    e.state = State::Probe { tries: 1, next: retry_at };
                    Resolve::KnownProbe(e.mac)
                }
            };
        }
        self.make_room();
        self.entries.insert(ip, Entry { mac: [0; 6], state: State::Incomplete { tries: 1, next: retry_at }, held: VecDeque::new(), last_used: now, dynamic: true });
        Resolve::Start
    }

    /// Holds a packet for an incomplete entry; returns a packet dropped to
    /// make room (the oldest of this address's, or `packet` itself when
    /// the whole cache holds [`HELD_IN_ALL`]).
    pub fn hold(&mut self, ip: Ipv4, packet: H) -> Option<H> {
        let total = self.held();
        let Some(e) = self.entries.get_mut(&ip) else { return Some(packet) };
        if !matches!(e.state, State::Incomplete { .. }) {
            return Some(packet);
        }
        if e.held.len() >= HELD_PER_ADDRESS {
            let old = e.held.pop_front();
            e.held.push_back(packet);
            return old;
        }
        if total >= HELD_IN_ALL {
            return Some(packet);
        }
        e.held.push_back(packet);
        None
    }

    fn make_room(&mut self) {
        while self.entries.len() >= MAX_ENTRIES {
            let victim = self
                .entries
                .iter()
                .filter(|(_, e)| e.dynamic)
                .min_by_key(|(_, e)| (!matches!(e.state, State::Stale), e.last_used))
                .map(|(ip, _)| *ip);
            match victim {
                Some(ip) => {
                    self.entries.remove(&ip);
                    self.evicted += 1;
                }
                None => break,
            }
        }
    }

    /// What an ARP packet says about `ip`: its MAC is `mac`. An existing
    /// entry is updated (RFC 826's merge); a new one is made only when
    /// `create` (the packet was addressed to us). Returns the packets that
    /// were waiting for the address.
    pub fn learn(&mut self, now: u64, ip: Ipv4, mac: Mac, create: bool, reachable_us: u64) -> Vec<H> {
        match self.entries.get_mut(&ip) {
            Some(e) => {
                if !e.dynamic {
                    return Vec::new();
                }
                e.mac = mac;
                e.state = State::Reachable { until: now + reachable_us };
                e.held.drain(..).collect()
            }
            None if create => {
                self.make_room();
                self.entries.insert(ip, Entry { mac, state: State::Reachable { until: now + reachable_us }, held: VecDeque::new(), last_used: now, dynamic: true });
                Vec::new()
            }
            None => Vec::new(),
        }
    }

    /// Adds an entry that never ages (as `netsh ... add neighbors`).
    pub fn add_static(&mut self, ip: Ipv4, mac: Mac) -> Vec<H> {
        let held = self.entries.remove(&ip).map(|e| e.held.into_iter().collect()).unwrap_or_default();
        self.make_room();
        self.entries.insert(ip, Entry { mac, state: State::Reachable { until: u64::MAX }, held: VecDeque::new(), last_used: 0, dynamic: false });
        held
    }

    pub fn remove(&mut self, ip: Ipv4) -> Option<Entry<H>> {
        self.entries.remove(&ip)
    }

    /// Forgets every entry (the link went down); returns the held packets.
    pub fn flush(&mut self) -> Vec<H> {
        let mut held = Vec::new();
        for (_, e) in core::mem::take(&mut self.entries) {
            held.extend(e.held);
        }
        held
    }

    /// Runs what is due: retransmissions, failures, ageing.
    pub fn timer(&mut self, now: u64, tries: u8, retry_us: u64) -> Vec<Work<H>> {
        let mut work = Vec::new();
        let mut dead = Vec::new();
        for (ip, e) in self.entries.iter_mut() {
            match e.state {
                State::Incomplete { tries: t, next } | State::Probe { tries: t, next } if next <= now => {
                    if t >= tries {
                        dead.push(*ip);
                    } else {
                        let probe = matches!(e.state, State::Probe { .. });
                        work.push(Work::Request(*ip, probe.then_some(e.mac)));
                        let next = now + retry_us;
                        e.state = if probe { State::Probe { tries: t + 1, next } } else { State::Incomplete { tries: t + 1, next } };
                    }
                }
                State::Reachable { until } if until <= now => e.state = State::Stale,
                _ => {}
            }
        }
        for ip in dead {
            if let Some(e) = self.entries.remove(&ip) {
                work.push(Work::Failed(ip, e.held.into_iter().collect()));
            }
        }
        work
    }

    pub fn next_deadline(&self) -> Option<u64> {
        self.entries
            .values()
            .filter_map(|e| match e.state {
                State::Incomplete { next, .. } | State::Probe { next, .. } => Some(next),
                State::Reachable { until } if e.dynamic => Some(until),
                _ => None,
            })
            .min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: Ipv4 = Ipv4::new(192, 0, 2, 1);
    const M: Mac = [2, 0, 0x5e, 0, 0, 1];

    #[test]
    fn resolution_retries_then_fails() {
        let mut c: Cache<u32> = Cache::default();
        assert!(matches!(c.resolve(0, A, 1000), Resolve::Start));
        assert!(matches!(c.resolve(1, A, 1000), Resolve::Pending));
        for p in 0..5 {
            c.hold(A, p);
        }
        // Three per address: the two oldest were dropped.
        assert_eq!(c.get(A).unwrap().held, [2, 3, 4]);
        assert_eq!(c.next_deadline(), Some(1000));
        let w = c.timer(1000, 3, 1000);
        assert!(matches!(w[..], [Work::Request(a, None)] if a == A));
        let w = c.timer(2000, 3, 1000);
        assert!(matches!(w[..], [Work::Request(_, None)]));
        let w = c.timer(3000, 3, 1000);
        match &w[..] {
            [Work::Failed(a, held)] => assert_eq!((*a, held.clone()), (A, vec![2, 3, 4])),
            _ => panic!("expected the failure"),
        }
        assert_eq!(c.len(), 0);
    }

    #[test]
    fn answers_release_held_packets_and_age() {
        let mut c: Cache<u32> = Cache::default();
        c.resolve(0, A, 1000);
        c.hold(A, 7);
        assert_eq!(c.learn(10, A, M, false, 30_000), vec![7]);
        assert!(matches!(c.resolve(20, A, 1000), Resolve::Known(m) if m == M));
        // Reachable until 30,010, then stale: the next use probes.
        c.timer(30_010, 3, 1000);
        assert_eq!(c.get(A).unwrap().state, State::Stale);
        assert!(matches!(c.resolve(40_000, A, 41_000), Resolve::KnownProbe(m) if m == M));
        let w = c.timer(41_000, 3, 1000);
        assert!(matches!(w[..], [Work::Request(a, Some(m))] if a == A && m == M));
        c.timer(42_000, 3, 1000);
        let w = c.timer(43_000, 3, 1000);
        assert!(matches!(w[..], [Work::Failed(..)]));
    }

    #[test]
    fn no_entries_from_packets_not_for_us() {
        let mut c: Cache<u32> = Cache::default();
        assert!(c.learn(0, A, M, false, 1000).is_empty());
        assert_eq!(c.len(), 0);
        c.learn(0, A, M, true, 1000);
        assert_eq!(c.len(), 1);
        // An existing entry is updated by anything (RFC 826's merge flag).
        c.learn(5, A, [9; 6], false, 1000);
        assert_eq!(c.get(A).unwrap().mac, [9; 6]);
    }

    #[test]
    fn the_cache_is_bounded() {
        let mut c: Cache<u32> = Cache::default();
        for i in 0..2000u32 {
            c.learn(u64::from(i), Ipv4::from_u32(0x0A00_0000 + i), M, true, 1_000_000);
            if i % 3 == 0 {
                c.resolve(u64::from(i), Ipv4::from_u32(0x0B00_0000 + i), 5);
                c.hold(Ipv4::from_u32(0x0B00_0000 + i), i);
            }
        }
        assert_eq!(c.len(), MAX_ENTRIES);
        assert!(c.held() <= HELD_IN_ALL);
        // Stale entries go before reachable ones.
        let mut c: Cache<u32> = Cache::default();
        for i in 0..MAX_ENTRIES as u32 {
            c.learn(u64::from(i), Ipv4::from_u32(i + 1), M, true, if i == 300 { 0 } else { 1_000_000 });
        }
        c.timer(1000, 3, 1);
        c.learn(2000, Ipv4::new(9, 9, 9, 9), M, true, 1000);
        assert!(c.get(Ipv4::from_u32(301)).is_none());
        assert!(c.get(Ipv4::from_u32(1)).is_some());
    }
}
