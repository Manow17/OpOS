//! An interface's IPv6 neighbour cache (RFC 4861 7.3): the five states of
//! neighbour unreachability detection.
//!
//! * `Incomplete`: a multicast solicitation went to the address's
//!   solicited-node group; up to three are sent a retransmission interval
//!   apart (MAX_MULTICAST_SOLICIT), and up to [`HELD_PER_ADDRESS`] packets
//!   wait. When all go unanswered the packets are dropped (the caller tells
//!   their senders: address unreachable).
//! * `Reachable`: confirmed (a solicited advertisement) for a random time
//!   around the base reachable time.
//! * `Stale`: still used; the first packet sent moves it to `Delay`.
//! * `Delay`: five seconds (DELAY_FIRST_PROBE_TIME) for an upper layer to
//!   confirm reachability; then `Probe`.
//! * `Probe`: unicast solicitations to the cached address, three at most
//!   (MAX_UNICAST_SOLICIT); unanswered, the entry is removed.
//!
//! The cache holds at most [`MAX_ENTRIES`]; stale entries go first when
//! it is full, then those used longest ago. Entries added by hand never
//! age.

use crate::addr::{Ipv6, Mac};
use alloc::collections::{BTreeMap, VecDeque};
use alloc::vec::Vec;

pub use crate::arp::{HELD_IN_ALL, HELD_PER_ADDRESS, MAX_ENTRIES};

/// RFC 4861 10's constants.
pub const MAX_MULTICAST_SOLICIT: u8 = 3;
pub const MAX_UNICAST_SOLICIT: u8 = 3;
pub const DELAY_FIRST_PROBE_US: u64 = 5_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Incomplete { tries: u8, next: u64 },
    Reachable { until: u64 },
    Stale,
    Delay { until: u64 },
    Probe { tries: u8, next: u64 },
}

impl State {
    pub fn name(&self) -> &'static str {
        match self {
            State::Incomplete { .. } => "incomplete",
            State::Reachable { .. } => "reachable",
            State::Stale => "stale",
            State::Delay { .. } => "delay",
            State::Probe { .. } => "probe",
        }
    }
}

pub struct Entry<H> {
    pub mac: Mac,
    pub state: State,
    pub held: VecDeque<H>,
    pub last_used: u64,
    /// The neighbour said it is a router (an advertisement's R flag, or a
    /// router advertisement).
    pub router: bool,
    pub dynamic: bool,
}

pub enum Resolve {
    Known(Mac),
    /// Resolution is under way: hold the packet.
    Pending,
    /// A new entry: hold the packet and send the first solicitation.
    Start,
}

pub enum Work<H> {
    /// Send a solicitation for the address: multicast, or unicast to the
    /// MAC (a probe).
    Solicit(Ipv6, Option<Mac>),
    /// Resolution or probing failed: the entry is gone, with these packets.
    /// `router`: it was a router (the default router list forgets it).
    Failed(Ipv6, Vec<H>, bool),
}

/// What an advertisement did.
pub struct Advert<H> {
    /// Packets that were waiting for the address.
    pub held: Vec<H>,
    /// The neighbour was a router and says it no longer is.
    pub no_longer_router: bool,
}

pub struct Cache<H> {
    entries: BTreeMap<Ipv6, Entry<H>>,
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

    pub fn get(&self, ip: Ipv6) -> Option<&Entry<H>> {
        self.entries.get(&ip)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&Ipv6, &Entry<H>)> {
        self.entries.iter()
    }

    pub fn held(&self) -> usize {
        self.entries.values().map(|e| e.held.len()).sum()
    }

    /// Looks `ip` up to send to it: a stale entry starts its delay; a
    /// missing one is made incomplete (the caller sends the first
    /// solicitation and arms the timer at `retry_at`).
    pub fn resolve(&mut self, now: u64, ip: Ipv6, retry_at: u64) -> Resolve {
        if let Some(e) = self.entries.get_mut(&ip) {
            e.last_used = now;
            return match e.state {
                State::Incomplete { .. } => Resolve::Pending,
                State::Stale => {
                    e.state = State::Delay { until: now + DELAY_FIRST_PROBE_US };
                    Resolve::Known(e.mac)
                }
                _ => Resolve::Known(e.mac),
            };
        }
        self.make_room();
        self.entries.insert(ip, Entry { mac: [0; 6], state: State::Incomplete { tries: 1, next: retry_at }, held: VecDeque::new(), last_used: now, router: false, dynamic: true });
        Resolve::Start
    }

    pub fn hold(&mut self, ip: Ipv6, packet: H) -> Option<H> {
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
            let victim = self.entries.iter().filter(|(_, e)| e.dynamic).min_by_key(|(_, e)| (!matches!(e.state, State::Stale), e.last_used)).map(|(ip, _)| *ip);
            match victim {
                Some(ip) => {
                    self.entries.remove(&ip);
                    self.evicted += 1;
                }
                None => break,
            }
        }
    }

    /// What a solicitation, router solicitation or advertisement, or a
    /// redirect said of the sender's (or target's) link-layer address
    /// without confirming reachability (RFC 4861 7.2.3, 6.3.4, 8.3): a new
    /// entry is stale; a different address makes an entry stale; an
    /// incomplete entry is completed (stale) and its packets go.
    /// `router`: the message says the neighbour is a router.
    pub fn learn(&mut self, now: u64, ip: Ipv6, mac: Mac, router: Option<bool>) -> Vec<H> {
        match self.entries.get_mut(&ip) {
            Some(e) => {
                if let Some(r) = router {
                    e.router = r;
                }
                if !e.dynamic {
                    return Vec::new();
                }
                let incomplete = matches!(e.state, State::Incomplete { .. });
                if incomplete || e.mac != mac {
                    e.mac = mac;
                    e.state = State::Stale;
                }
                if incomplete { e.held.drain(..).collect() } else { Vec::new() }
            }
            None => {
                self.make_room();
                self.entries.insert(ip, Entry { mac, state: State::Stale, held: VecDeque::new(), last_used: now, router: router.unwrap_or(false), dynamic: true });
                Vec::new()
            }
        }
    }

    /// A neighbour advertisement for `ip` (RFC 4861 7.2.5). Advertisements
    /// for addresses not in the cache are ignored.
    #[allow(clippy::too_many_arguments)]
    pub fn advert(&mut self, now: u64, ip: Ipv6, mac: Option<Mac>, router: bool, solicited: bool, overriding: bool, reachable_us: u64) -> Advert<H> {
        let mut out = Advert { held: Vec::new(), no_longer_router: false };
        let Some(e) = self.entries.get_mut(&ip) else { return out };
        if !e.dynamic {
            return out;
        }
        if let State::Incomplete { .. } = e.state {
            let Some(mac) = mac else { return out };
            e.mac = mac;
            e.state = if solicited { State::Reachable { until: now + reachable_us } } else { State::Stale };
            e.router = router;
            out.held = e.held.drain(..).collect();
            return out;
        }
        let differs = mac.is_some_and(|m| m != e.mac);
        if !overriding && differs {
            // Keep the cached address, but doubt it.
            if let State::Reachable { .. } = e.state {
                e.state = State::Stale;
            }
            return out;
        }
        if let Some(m) = mac {
            e.mac = m;
        }
        if solicited {
            e.state = State::Reachable { until: now + reachable_us };
        } else if differs {
            e.state = State::Stale;
        }
        out.no_longer_router = e.router && !router;
        e.router = router;
        out
    }

    /// An upper layer saw the neighbour answer (RFC 4861 7.3.1).
    pub fn confirm(&mut self, now: u64, ip: Ipv6, reachable_us: u64) {
        if let Some(e) = self.entries.get_mut(&ip).filter(|e| e.dynamic && !matches!(e.state, State::Incomplete { .. })) {
            e.state = State::Reachable { until: now + reachable_us };
        }
    }

    pub fn add_static(&mut self, ip: Ipv6, mac: Mac) -> Vec<H> {
        let held = self.entries.remove(&ip).map(|e| e.held.into_iter().collect()).unwrap_or_default();
        self.make_room();
        self.entries.insert(ip, Entry { mac, state: State::Reachable { until: u64::MAX }, held: VecDeque::new(), last_used: 0, router: false, dynamic: false });
        held
    }

    pub fn remove(&mut self, ip: Ipv6) -> Option<Entry<H>> {
        self.entries.remove(&ip)
    }

    pub fn flush(&mut self) -> Vec<H> {
        let mut held = Vec::new();
        for (_, e) in core::mem::take(&mut self.entries) {
            held.extend(e.held);
        }
        held
    }

    /// Runs what is due: solicitations, failures, ageing.
    pub fn timer(&mut self, now: u64, retrans_us: u64) -> Vec<Work<H>> {
        let mut work = Vec::new();
        let mut dead = Vec::new();
        for (ip, e) in self.entries.iter_mut() {
            match e.state {
                State::Incomplete { tries, next } if next <= now => {
                    if tries >= MAX_MULTICAST_SOLICIT {
                        dead.push(*ip);
                    } else {
                        work.push(Work::Solicit(*ip, None));
                        e.state = State::Incomplete { tries: tries + 1, next: now + retrans_us };
                    }
                }
                State::Probe { tries, next } if next <= now => {
                    if tries >= MAX_UNICAST_SOLICIT {
                        dead.push(*ip);
                    } else {
                        work.push(Work::Solicit(*ip, Some(e.mac)));
                        e.state = State::Probe { tries: tries + 1, next: now + retrans_us };
                    }
                }
                State::Reachable { until } if until <= now => e.state = State::Stale,
                State::Delay { until } if until <= now => {
                    work.push(Work::Solicit(*ip, Some(e.mac)));
                    e.state = State::Probe { tries: 1, next: now + retrans_us };
                }
                _ => {}
            }
        }
        for ip in dead {
            if let Some(e) = self.entries.remove(&ip) {
                work.push(Work::Failed(ip, e.held.into_iter().collect(), e.router));
            }
        }
        work
    }

    pub fn next_deadline(&self) -> Option<u64> {
        self.entries
            .values()
            .filter_map(|e| match e.state {
                State::Incomplete { next, .. } | State::Probe { next, .. } => Some(next),
                State::Reachable { until } | State::Delay { until } if until != u64::MAX => Some(until),
                _ => None,
            })
            .min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEC: u64 = 1_000_000;
    const MAC: Mac = [2, 0, 0, 0, 0, 1];
    const OTHER: Mac = [2, 0, 0, 0, 0, 2];

    fn ip() -> Ipv6 {
        Ipv6::parse("fe80::1").unwrap()
    }

    #[test]
    fn resolution_then_unreachability_detection() {
        let mut c: Cache<u32> = Cache::default();
        assert!(matches!(c.resolve(0, ip(), SEC), Resolve::Start));
        assert_eq!(c.hold(ip(), 1), None);
        assert!(matches!(c.resolve(0, ip(), SEC), Resolve::Pending));
        // A solicited advertisement completes it: reachable, packets go.
        let a = c.advert(SEC / 2, ip(), Some(MAC), true, true, true, 30 * SEC);
        assert_eq!(a.held, [1]);
        assert_eq!(c.get(ip()).unwrap().state, State::Reachable { until: SEC / 2 + 30 * SEC });
        assert!(c.get(ip()).unwrap().router);
        // Reachable runs out: stale; the next use delays; the delay runs
        // out: three unicast probes; then it is gone.
        assert!(c.timer(31 * SEC, SEC).is_empty());
        assert_eq!(c.get(ip()).unwrap().state, State::Stale);
        assert!(matches!(c.resolve(40 * SEC, ip(), 41 * SEC), Resolve::Known(MAC)));
        assert_eq!(c.get(ip()).unwrap().state, State::Delay { until: 45 * SEC });
        assert_eq!(c.next_deadline(), Some(45 * SEC));
        let w = c.timer(45 * SEC, SEC);
        assert!(matches!(w.as_slice(), [Work::Solicit(_, Some(MAC))]));
        assert!(matches!(c.timer(46 * SEC, SEC).as_slice(), [Work::Solicit(_, Some(MAC))]));
        assert!(matches!(c.timer(47 * SEC, SEC).as_slice(), [Work::Solicit(_, Some(MAC))]));
        assert!(matches!(c.timer(48 * SEC, SEC).as_slice(), [Work::Failed(_, h, true)] if h.is_empty()));
        assert!(c.get(ip()).is_none());
    }

    #[test]
    fn an_answer_during_the_delay_or_probes_keeps_it() {
        let mut c: Cache<u32> = Cache::default();
        c.learn(0, ip(), MAC, None);
        assert!(matches!(c.resolve(0, ip(), SEC), Resolve::Known(MAC)));
        c.confirm(SEC, ip(), 30 * SEC);
        assert_eq!(c.get(ip()).unwrap().state, State::Reachable { until: 31 * SEC });
    }

    #[test]
    fn unanswered_solicitations_fail_with_the_packets() {
        let mut c: Cache<u32> = Cache::default();
        assert!(matches!(c.resolve(0, ip(), SEC), Resolve::Start));
        c.hold(ip(), 7);
        assert!(matches!(c.timer(SEC, SEC).as_slice(), [Work::Solicit(_, None)]));
        assert!(matches!(c.timer(2 * SEC, SEC).as_slice(), [Work::Solicit(_, None)]));
        assert!(matches!(c.timer(3 * SEC, SEC).as_slice(), [Work::Failed(_, h, false)] if h == &[7]));
    }

    #[test]
    fn advertisement_rules() {
        let mut c: Cache<u32> = Cache::default();
        // Unsolicited, for an address not in the cache: ignored.
        c.advert(0, ip(), Some(MAC), false, false, true, SEC);
        assert!(c.get(ip()).is_none());
        // Incomplete without a target address: ignored.
        c.resolve(0, ip(), SEC);
        c.advert(0, ip(), None, false, true, true, SEC);
        assert!(matches!(c.get(ip()).unwrap().state, State::Incomplete { .. }));
        // Unsolicited completes it as stale.
        c.advert(0, ip(), Some(MAC), false, false, false, SEC);
        assert_eq!(c.get(ip()).unwrap().state, State::Stale);
        c.advert(0, ip(), Some(MAC), true, true, false, 30 * SEC);
        assert!(matches!(c.get(ip()).unwrap().state, State::Reachable { .. }));
        // Without override, another address only makes it stale.
        c.advert(0, ip(), Some(OTHER), true, true, false, 30 * SEC);
        assert_eq!((c.get(ip()).unwrap().mac, c.get(ip()).unwrap().state), (MAC, State::Stale));
        // With override it is taken; a router that stops being one says so.
        let a = c.advert(0, ip(), Some(OTHER), false, false, true, 30 * SEC);
        assert!(a.no_longer_router);
        assert_eq!((c.get(ip()).unwrap().mac, c.get(ip()).unwrap().state), (OTHER, State::Stale));
        // A solicitation with the same address changes nothing; another
        // address makes it stale.
        c.confirm(0, ip(), 30 * SEC);
        c.learn(1, ip(), OTHER, None);
        assert!(matches!(c.get(ip()).unwrap().state, State::Reachable { .. }));
        c.learn(1, ip(), MAC, None);
        assert_eq!(c.get(ip()).unwrap().state, State::Stale);
    }
}
