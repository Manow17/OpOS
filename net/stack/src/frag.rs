//! IPv4 reassembly (RFC 791 section 3.2, RFC 815's hole rule kept simple:
//! fragments are kept sorted and the datagram is whole when they cover it
//! from 0 to the end the last fragment gives).
//!
//! Limits (ARCHITECTURE.md, "Hostile packets"): 64 datagrams at once, 64
//! fragments and 64 KiB each, 1 MiB in all, 60 seconds to finish. When a
//! new datagram does not fit, the oldest is dropped. Fragments that
//! overlap (other than an exact copy of one already there, which is
//! ignored) or disagree about the datagram's end drop the whole datagram,
//! and later fragments of it are dropped too until its time is up.

use crate::addr::Ipv4;
use crate::wire::{IP_HEADER, IpHeader, MAX_DATAGRAM};
use alloc::vec::Vec;

pub const MAX_DATAGRAMS: usize = 64;
pub const MAX_FRAGMENTS: usize = 64;
pub const MAX_BYTES: usize = 1 << 20;
pub const TIMEOUT_US: u64 = 60_000_000;
/// Bytes of a datagram an ICMP error quotes: the error stays within 576
/// bytes (its own IP and ICMP headers take 28).
pub const QUOTE: usize = 576 - IP_HEADER - 8;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Key {
    src: Ipv4,
    dst: Ipv4,
    protocol: u8,
    id: u16,
}

struct Datagram {
    key: Key,
    deadline: u64,
    /// (offset, bytes), sorted by offset, never overlapping.
    frags: Vec<(usize, Vec<u8>)>,
    /// The payload's length, once the last fragment came.
    total: Option<usize>,
    bytes: usize,
    /// Dropped (an overlap or a contradiction): later fragments are
    /// dropped too until the deadline.
    dead: bool,
    /// The first fragment's header and first bytes, for the time-exceeded
    /// message if the datagram never completes.
    first: Option<Vec<u8>>,
    /// The interface the first fragment came on.
    iface: u32,
}

/// What happened to a fragment.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Kept; the datagram is not whole yet.
    Pending,
    /// The datagram is whole: its header (first fragment's, offset and
    /// flags cleared, length set) and payload.
    Complete(IpHeader, Vec<u8>),
    /// A copy of a fragment already held.
    Duplicate,
    Dropped(Why),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// Overlapping fragments, or ends that disagree.
    Overlap,
    /// Too many fragments or bytes for one datagram.
    TooBig,
    /// A fragment of a datagram already dropped.
    Dead,
    /// A fragment other than the last whose length is not a multiple of
    /// eight, or an empty one.
    BadLength,
}

/// What [`Reassembly::expire`] gives up on.
pub struct Expired {
    pub src: Ipv4,
    pub iface: u32,
    /// The first fragment's header and first bytes (for ICMP time exceeded,
    /// code 1), if it came.
    pub first: Option<Vec<u8>>,
}

#[derive(Default)]
pub struct Reassembly {
    list: Vec<Datagram>,
    bytes: usize,
    /// Datagrams dropped to make room, completed, given up on.
    pub evicted: u64,
    pub completed: u64,
    pub timed_out: u64,
}

impl Reassembly {
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    pub fn len(&self) -> usize {
        self.list.len()
    }

    pub fn next_deadline(&self) -> Option<u64> {
        self.list.iter().map(|d| d.deadline).min()
    }

    fn remove(&mut self, i: usize) -> Datagram {
        let d = self.list.swap_remove(i);
        self.bytes -= d.bytes;
        d
    }

    /// Takes a fragment (`header` is its whole IP header as it came).
    pub fn add(&mut self, now: u64, iface: u32, h: &IpHeader, header: &[u8], payload: &[u8]) -> Outcome {
        let key = Key { src: h.src, dst: h.dst, protocol: h.protocol, id: h.id };
        let (off, len) = (h.frag_offset, payload.len());
        let i = match self.list.iter().position(|d| d.key == key) {
            Some(i) => i,
            None => {
                if len == 0 || (h.mf && len % 8 != 0) {
                    return Outcome::Dropped(Why::BadLength);
                }
                if len > MAX_DATAGRAM {
                    return Outcome::Dropped(Why::TooBig);
                }
                // Room: the oldest go first.
                while self.list.len() >= MAX_DATAGRAMS || self.bytes + len > MAX_BYTES {
                    let Some(oldest) = (0..self.list.len()).min_by_key(|&i| self.list[i].deadline) else { break };
                    self.remove(oldest);
                    self.evicted += 1;
                }
                self.list.push(Datagram { key, deadline: now + TIMEOUT_US, frags: Vec::new(), total: None, bytes: 0, dead: false, first: None, iface });
                self.list.len() - 1
            }
        };
        let d = &mut self.list[i];
        if d.dead {
            return Outcome::Dropped(Why::Dead);
        }
        if len == 0 || (h.mf && len % 8 != 0) {
            return Outcome::Dropped(Why::BadLength);
        }
        let end = off + len;
        let verdict = (|| {
            if !h.mf {
                if d.total.is_some_and(|t| t != end) || d.frags.last().is_some_and(|f| f.0 + f.1.len() > end) {
                    return Err(Why::Overlap);
                }
            } else if d.total.is_some_and(|t| end > t) {
                return Err(Why::Overlap);
            }
            // Where it goes, and whether it touches a neighbour.
            let at = d.frags.partition_point(|f| f.0 < off);
            if let Some(f) = d.frags.get(at).filter(|f| f.0 == off) {
                return if f.1 == payload { Ok(false) } else { Err(Why::Overlap) };
            }
            if at > 0 && d.frags[at - 1].0 + d.frags[at - 1].1.len() > off {
                return Err(Why::Overlap);
            }
            if d.frags.get(at).is_some_and(|f| f.0 < end) {
                return Err(Why::Overlap);
            }
            if d.frags.len() >= MAX_FRAGMENTS {
                return Err(Why::TooBig);
            }
            Ok(true)
        })();
        match verdict {
            Ok(false) => return Outcome::Duplicate,
            Err(why) => {
                self.bytes -= d.bytes;
                d.bytes = 0;
                d.frags = Vec::new();
                d.first = None;
                d.dead = true;
                return Outcome::Dropped(why);
            }
            Ok(true) => {}
        }
        if self.bytes + len > MAX_BYTES {
            return Outcome::Dropped(Why::TooBig);
        }
        let d = &mut self.list[i];
        if !h.mf {
            d.total = Some(end);
        }
        if off == 0 {
            let mut first = header.to_vec();
            first.extend_from_slice(&payload[..payload.len().min(QUOTE.saturating_sub(header.len()))]);
            d.first = Some(first);
        }
        let at = d.frags.partition_point(|f| f.0 < off);
        d.frags.insert(at, (off, payload.to_vec()));
        d.bytes += len;
        self.bytes += len;
        // Whole?
        let total = match d.total {
            Some(t) => t,
            None => return Outcome::Pending,
        };
        let mut covered = 0;
        for f in &d.frags {
            if f.0 != covered {
                return Outcome::Pending;
            }
            covered += f.1.len();
        }
        if covered != total {
            return Outcome::Pending;
        }
        let d = self.remove(i);
        self.completed += 1;
        let mut data = Vec::with_capacity(total);
        for (_, f) in d.frags {
            data.extend_from_slice(&f);
        }
        let first = d.first.as_deref().and_then(|f| IpHeader::parse_header_only(f));
        let mut h = first.unwrap_or(*h);
        h.mf = false;
        h.frag_offset = 0;
        h.total_len = h.header_len + total;
        Outcome::Complete(h, data)
    }

    /// Gives up on datagrams whose time is up.
    pub fn expire(&mut self, now: u64) -> Vec<Expired> {
        let mut out = Vec::new();
        let mut i = 0;
        while i < self.list.len() {
            if self.list[i].deadline <= now {
                let d = self.remove(i);
                if !d.dead {
                    self.timed_out += 1;
                    out.push(Expired { src: d.key.src, iface: d.iface, first: d.first });
                }
            } else {
                i += 1;
            }
        }
        out
    }
}

impl IpHeader {
    /// The header at the start of `p` without the length checks against
    /// a payload (for a header kept from a fragment).
    fn parse_header_only(p: &[u8]) -> Option<IpHeader> {
        let hl = usize::from(*p.first()? & 0x0F) * 4;
        let mut copy = p.get(..hl)?.to_vec();
        copy[2..4].copy_from_slice(&(hl as u16).to_be_bytes());
        copy[6] = 0;
        copy[7] = 0;
        copy[10] = 0;
        copy[11] = 0;
        let c = crate::wire::checksum(&copy);
        copy[10..12].copy_from_slice(&c.to_be_bytes());
        IpHeader::parse(&copy).ok().map(|(h, _)| h)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::PROTO_UDP;

    fn frag(id: u16, off: usize, data: &[u8], mf: bool) -> (IpHeader, Vec<u8>) {
        let mut h = IpHeader::new(Ipv4::new(192, 0, 2, 1), Ipv4::new(192, 0, 2, 15), PROTO_UDP, 64, data.len());
        h.id = id;
        h.frag_offset = off;
        h.mf = mf;
        let mut b = vec![0u8; 20];
        h.write(&mut b);
        (h, b)
    }

    fn add(r: &mut Reassembly, now: u64, id: u16, off: usize, data: &[u8], mf: bool) -> Outcome {
        let (h, b) = frag(id, off, data, mf);
        r.add(now, 2, &h, &b, data)
    }

    fn payload(n: usize) -> Vec<u8> {
        (0..n).map(|i| (i * 7 + i / 256) as u8).collect()
    }

    /// Every order of four fragments gives the same datagram.
    #[test]
    fn every_order() {
        let p = payload(100);
        let pieces = [(0, 24), (24, 48), (48, 96), (96, 100)];
        let mut orders = Vec::new();
        permute(&mut vec![0, 1, 2, 3], 0, &mut orders);
        assert_eq!(orders.len(), 24);
        for o in orders {
            let mut r = Reassembly::default();
            for (k, &i) in o.iter().enumerate() {
                let (a, b) = pieces[i];
                let out = add(&mut r, 0, 9, a, &p[a..b], i != 3);
                if k < 3 {
                    assert_eq!(out, Outcome::Pending, "{o:?}");
                } else {
                    match out {
                        Outcome::Complete(h, d) => {
                            assert_eq!(d, p, "{o:?}");
                            assert_eq!((h.total_len, h.mf, h.frag_offset), (120, false, 0));
                        }
                        other => panic!("{o:?}: {other:?}"),
                    }
                }
            }
            assert_eq!((r.len(), r.bytes()), (0, 0));
        }
    }

    fn permute(v: &mut Vec<usize>, k: usize, out: &mut Vec<Vec<usize>>) {
        if k == v.len() {
            out.push(v.clone());
            return;
        }
        for i in k..v.len() {
            v.swap(k, i);
            permute(v, k + 1, out);
            v.swap(k, i);
        }
    }

    #[test]
    fn overlaps_drop_the_datagram() {
        let p = payload(64);
        // Overlapping the one before, the one after, and the same offset
        // with other bytes.
        for (a, b) in [((0, 16), (8, 24)), ((16, 32), (8, 24)), ((0, 16), (0, 24))] {
            let mut r = Reassembly::default();
            assert_eq!(add(&mut r, 0, 1, a.0, &p[a.0..a.1], true), Outcome::Pending);
            assert_eq!(add(&mut r, 0, 1, b.0, &p[b.0..b.1], true), Outcome::Dropped(Why::Overlap), "{a:?} {b:?}");
            // Later fragments, even the ones that would finish it, are dropped.
            assert_eq!(add(&mut r, 0, 1, 32, &p[32..], false), Outcome::Dropped(Why::Dead));
            assert_eq!(r.bytes(), 0);
            // Nothing is sent when its time is up.
            assert!(r.expire(TIMEOUT_US).is_empty());
            assert_eq!(r.len(), 0);
        }
        // An exact copy is only ignored.
        let mut r = Reassembly::default();
        add(&mut r, 0, 1, 0, &p[..32], true);
        assert_eq!(add(&mut r, 0, 1, 0, &p[..32], true), Outcome::Duplicate);
        assert!(matches!(add(&mut r, 0, 1, 32, &p[32..], false), Outcome::Complete(_, _)));
        // Two different ends, or a fragment past the end.
        let mut r = Reassembly::default();
        add(&mut r, 0, 1, 32, &p[32..], false);
        assert_eq!(add(&mut r, 0, 1, 40, &p[40..48], false), Outcome::Dropped(Why::Overlap));
        let mut r = Reassembly::default();
        add(&mut r, 0, 1, 16, &p[16..24], false);
        assert_eq!(add(&mut r, 0, 1, 24, &p[24..32], true), Outcome::Dropped(Why::Overlap));
    }

    #[test]
    fn lengths_and_limits() {
        let p = payload(2000);
        let mut r = Reassembly::default();
        assert_eq!(add(&mut r, 0, 1, 0, &p[..13], true), Outcome::Dropped(Why::BadLength));
        assert_eq!(add(&mut r, 0, 1, 0, &[], true), Outcome::Dropped(Why::BadLength));
        // 65 fragments of one datagram: the 65th drops it.
        let mut r = Reassembly::default();
        for i in 0..64 {
            assert_eq!(add(&mut r, 0, 2, i * 8, &p[..8], true), Outcome::Pending, "{i}");
        }
        assert_eq!(add(&mut r, 0, 2, 64 * 8, &p[..8], true), Outcome::Dropped(Why::TooBig));
        // 65 datagrams: the oldest goes.
        let mut r = Reassembly::default();
        for id in 0..65u16 {
            add(&mut r, u64::from(id), id, 0, &p[..8], true);
        }
        assert_eq!((r.len(), r.evicted), (64, 1));
        // 1 MiB in all: 64 datagrams of 1496-byte fragments x 11 would pass it.
        let mut r = Reassembly::default();
        let big = payload(1496);
        for id in 0..64u16 {
            for k in 0..11 {
                add(&mut r, u64::from(id), id, k * 1496, &big, true);
            }
        }
        assert!(r.bytes() <= MAX_BYTES, "{}", r.bytes());
    }

    #[test]
    fn time_is_up_after_sixty_seconds() {
        let p = payload(64);
        let mut r = Reassembly::default();
        add(&mut r, 1000, 5, 0, &p[..32], true);
        add(&mut r, 2000, 6, 32, &p[32..], false);
        assert_eq!(r.next_deadline(), Some(1000 + TIMEOUT_US));
        assert!(r.expire(1000 + TIMEOUT_US - 1).is_empty());
        let e = r.expire(1000 + TIMEOUT_US);
        assert_eq!(e.len(), 1);
        // The first fragment came: its header and bytes are quoted.
        assert_eq!(e[0].first.as_ref().map(Vec::len), Some(20 + 32));
        let e = r.expire(2000 + TIMEOUT_US);
        assert!(e[0].first.is_none());
        assert_eq!((r.len(), r.bytes(), r.timed_out), (0, 0, 2));
    }
}
