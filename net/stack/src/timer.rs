//! The stack's deadlines: one binary heap with lazy removal.
//!
//! Each owner of timed work (an interface's neighbour cache, its
//! addresses, its DHCP client, reassembly, ...) is a [`Kind`] and has at
//! most one live deadline. Arming a kind earlier than it is armed pushes a
//! new entry; the entry it replaces stays in the heap and is skipped when
//! it comes up (it no longer matches the kind's armed time). Arming it
//! later does nothing: the earlier wake-up comes, the owner finds nothing
//! due and arms itself again for its real deadline.

use alloc::collections::{BTreeMap, BinaryHeap};
use core::cmp::Reverse;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    /// The neighbour cache of the interface with this index.
    Arp(u32),
    /// Address probes and announcements on the interface.
    Addr(u32),
    /// The interface's DHCP client.
    Dhcp(u32),
    /// Reassembly timeouts.
    Reassembly,
    /// The TCP socket in this slot (its connection's timers, or a close
    /// to carry out).
    Tcp(u32),
    /// IPv6: the neighbour cache of the interface with this index; its
    /// addresses (duplicate address detection, lifetimes), routers,
    /// router solicitations and MLD reports; reassembly timeouts.
    Nd(u32),
    Addr6(u32),
    Reassembly6,
}

#[derive(Default)]
pub struct Timers {
    heap: BinaryHeap<Reverse<(u64, Kind)>>,
    armed: BTreeMap<Kind, u64>,
}

impl Timers {
    /// Makes sure `kind` runs at `at` or earlier.
    pub fn arm(&mut self, kind: Kind, at: u64) {
        if self.armed.get(&kind).is_some_and(|&t| t <= at) {
            return;
        }
        self.armed.insert(kind, at);
        self.heap.push(Reverse((at, kind)));
        // Stale entries pile up only when a kind is armed earlier again and
        // again; rebuild once they outnumber the live ones by far.
        if self.heap.len() > 64 + 8 * self.armed.len() {
            self.heap = self.armed.iter().map(|(&k, &t)| Reverse((t, k))).collect();
        }
    }

    /// The next kind due at `now`, taken off the heap.
    pub fn pop_due(&mut self, now: u64) -> Option<Kind> {
        while let Some(&Reverse((at, kind))) = self.heap.peek() {
            if at > now {
                return None;
            }
            self.heap.pop();
            if self.armed.get(&kind) == Some(&at) {
                self.armed.remove(&kind);
                return Some(kind);
            }
        }
        None
    }

    /// The earliest live deadline.
    pub fn next(&mut self) -> Option<u64> {
        while let Some(&Reverse((at, kind))) = self.heap.peek() {
            if self.armed.get(&kind) == Some(&at) {
                return Some(at);
            }
            self.heap.pop();
        }
        None
    }

    /// Forgets a kind (its owner went away).
    pub fn cancel(&mut self, kind: Kind) {
        self.armed.remove(&kind);
    }

    /// Entries in the heap, live and stale.
    pub fn len(&self) -> usize {
        self.heap.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn earliest_first_and_stale_entries_skipped() {
        let mut t = Timers::default();
        t.arm(Kind::Dhcp(2), 500);
        t.arm(Kind::Arp(2), 300);
        t.arm(Kind::Dhcp(2), 100); // earlier: replaces 500
        t.arm(Kind::Arp(2), 400); // later: ignored, 300 stays
        assert_eq!(t.next(), Some(100));
        assert_eq!(t.pop_due(99), None);
        assert_eq!(t.pop_due(1000), Some(Kind::Dhcp(2)));
        assert_eq!(t.pop_due(1000), Some(Kind::Arp(2)));
        // The stale 500 is skipped.
        assert_eq!(t.pop_due(1000), None);
        assert_eq!(t.next(), None);
        t.arm(Kind::Reassembly, 7);
        t.cancel(Kind::Reassembly);
        assert_eq!(t.next(), None);
    }

    #[test]
    fn the_heap_stays_bounded() {
        let mut t = Timers::default();
        for i in 0..100_000u64 {
            t.arm(Kind::Addr(3), 1_000_000 - i);
        }
        assert!(t.len() <= 64 + 8, "{} entries", t.len());
        assert_eq!(t.next(), Some(1_000_000 - 99_999));
    }
}
