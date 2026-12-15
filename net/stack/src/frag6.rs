//! IPv6 reassembly (RFC 8200 4.5) with RFC 5722's rule (fragments that
//! overlap drop the whole packet, silently, and its later fragments are
//! dropped too until its time is up; an exact copy of a fragment already
//! held is ignored) and RFC 7112's (the first fragment holds the whole
//! header chain, which [`crate::ip6::walk`] checks before a fragment gets
//! here).
//!
//! The limits are IPv4's ([`crate::frag`]): 64 packets at once, 64
//! fragments each, 1 MiB in all, 60 seconds to finish, the oldest dropped
//! first when a new packet does not fit.

use crate::addr::Ipv6;
use crate::frag::{MAX_BYTES, MAX_DATAGRAMS, MAX_FRAGMENTS, TIMEOUT_US, Why};
use crate::ip6::{Frag, HEADER, Header};
use alloc::vec::Vec;

/// The most bytes of a packet an ICMPv6 error quotes: the error fits the
/// minimum MTU (RFC 4443 2.4 (c)).
pub const QUOTE: usize = crate::ip6::MIN_MTU - HEADER - 8;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Key {
    src: Ipv6,
    dst: Ipv6,
    id: u32,
}

struct Packet {
    key: Key,
    deadline: u64,
    /// (offset, bytes), sorted, never overlapping.
    frags: Vec<(usize, Vec<u8>)>,
    total: Option<usize>,
    bytes: usize,
    dead: bool,
    /// From the first fragment: its fixed header, the unfragmentable
    /// part, the next header of the fragmentable part, and its first
    /// bytes as they came (for time exceeded).
    first: Option<(Header, Vec<u8>, u8, Vec<u8>)>,
    iface: u32,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Pending,
    /// The whole packet: its fixed header (payload length and next header
    /// set) and its payload (the unfragmentable part, then the rest).
    Complete(Header, Vec<u8>),
    Duplicate,
    Dropped(Why),
    /// Answer with a parameter problem, code 0, pointing here (from the
    /// start of the IPv6 header): a fragment other than the last whose
    /// length is not a multiple of eight (the payload length field), or
    /// one that would end beyond 65,535 bytes (the fragment offset).
    Problem(usize),
}

pub struct Expired {
    pub iface: u32,
    /// The first fragment as it came (header and its first bytes), if it
    /// came: time exceeded quotes it.
    pub first: Option<Vec<u8>>,
}

#[derive(Default)]
pub struct Reassembly {
    list: Vec<Packet>,
    bytes: usize,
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

    fn remove(&mut self, i: usize) -> Packet {
        let d = self.list.swap_remove(i);
        self.bytes -= d.bytes;
        d
    }

    /// Takes a fragment: `h` its fixed header, `payload` everything after
    /// it, `f` its fragment header (in `payload` at `f.at`), `raw` the
    /// packet as it came (for time exceeded's quote).
    pub fn add(&mut self, now: u64, iface: u32, h: &Header, payload: &[u8], f: &Frag, raw: &[u8]) -> Outcome {
        let data = &payload[(f.at + 8).min(payload.len())..];
        let (off, len) = (f.offset, data.len());
        if f.more && len % 8 != 0 {
            return Outcome::Problem(4);
        }
        if off + len > 65_535 {
            return Outcome::Problem(HEADER + f.at + 2);
        }
        if len == 0 {
            return Outcome::Dropped(Why::BadLength);
        }
        let key = Key { src: h.src, dst: h.dst, id: f.id };
        let i = match self.list.iter().position(|d| d.key == key) {
            Some(i) => i,
            None => {
                while self.list.len() >= MAX_DATAGRAMS || self.bytes + len > MAX_BYTES {
                    let Some(oldest) = (0..self.list.len()).min_by_key(|&i| self.list[i].deadline) else { break };
                    self.remove(oldest);
                    self.evicted += 1;
                }
                self.list.push(Packet { key, deadline: now + TIMEOUT_US, frags: Vec::new(), total: None, bytes: 0, dead: false, first: None, iface });
                self.list.len() - 1
            }
        };
        let d = &mut self.list[i];
        if d.dead {
            return Outcome::Dropped(Why::Dead);
        }
        let end = off + len;
        let verdict = (|| {
            if !f.more {
                if d.total.is_some_and(|t| t != end) || d.frags.last().is_some_and(|x| x.0 + x.1.len() > end) {
                    return Err(Why::Overlap);
                }
            } else if d.total.is_some_and(|t| end > t) {
                return Err(Why::Overlap);
            }
            let at = d.frags.partition_point(|x| x.0 < off);
            if let Some(x) = d.frags.get(at).filter(|x| x.0 == off) {
                return if x.1 == data { Ok(false) } else { Err(Why::Overlap) };
            }
            if at > 0 && d.frags[at - 1].0 + d.frags[at - 1].1.len() > off {
                return Err(Why::Overlap);
            }
            if d.frags.get(at).is_some_and(|x| x.0 < end) {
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
        if !f.more {
            d.total = Some(end);
        }
        if off == 0 {
            let unfrag = payload[..f.at].to_vec();
            let quote = raw[..raw.len().min(QUOTE)].to_vec();
            d.first = Some((*h, unfrag, f.next, quote));
        }
        let at = d.frags.partition_point(|x| x.0 < off);
        d.frags.insert(at, (off, data.to_vec()));
        d.bytes += len;
        self.bytes += len;
        let Some(total) = d.total else { return Outcome::Pending };
        let mut covered = 0;
        for x in &d.frags {
            if x.0 != covered {
                return Outcome::Pending;
            }
            covered += x.1.len();
        }
        if covered != total {
            return Outcome::Pending;
        }
        let Some((first, unfrag, next, _)) = self.list[i].first.clone() else { return Outcome::Pending };
        if unfrag.len() + total > 65_535 {
            let d = &mut self.list[i];
            self.bytes -= d.bytes;
            d.bytes = 0;
            d.frags = Vec::new();
            d.dead = true;
            return Outcome::Dropped(Why::TooBig);
        }
        let d = self.remove(i);
        self.completed += 1;
        let mut out = unfrag;
        // The header that named the fragment header names the fragmentable
        // part's first header now.
        let mut hh = first;
        let mut at = 0;
        let mut last = None;
        while at + 1 < out.len() {
            last = Some(at);
            at += (usize::from(out[at + 1]) + 1) * 8;
        }
        match last {
            Some(k) => out[k] = next,
            None => hh.next = next,
        }
        for (_, x) in d.frags {
            out.extend_from_slice(&x);
        }
        hh.payload_len = out.len();
        Outcome::Complete(hh, out)
    }

    pub fn expire(&mut self, now: u64) -> Vec<Expired> {
        let mut out = Vec::new();
        let mut i = 0;
        while i < self.list.len() {
            if self.list[i].deadline <= now {
                let d = self.remove(i);
                if !d.dead {
                    self.timed_out += 1;
                    out.push(Expired { iface: d.iface, first: d.first.map(|f| f.3) });
                }
            } else {
                i += 1;
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ip6::{NH_DSTOPTS, NH_FRAGMENT, NH_UDP, walk};

    fn a(s: &str) -> Ipv6 {
        Ipv6::parse(s).unwrap()
    }

    /// A fragment of a packet of `data` (offset and length from it), with
    /// a destination options header before the fragment header when
    /// `opts`.
    fn fragment(data: &[u8], off: usize, len: usize, more: bool, id: u32, opts: bool) -> Vec<u8> {
        let mut payload = Vec::new();
        if opts {
            payload.extend_from_slice(&[NH_FRAGMENT, 0, 1, 4, 0, 0, 0, 0]);
        }
        let w = ((off / 8) as u16 * 8) | u16::from(more);
        payload.extend_from_slice(&[NH_UDP, 0]);
        payload.extend_from_slice(&w.to_be_bytes());
        payload.extend_from_slice(&id.to_be_bytes());
        payload.extend_from_slice(&data[off..off + len]);
        let mut p = vec![0u8; HEADER];
        Header::new(a("2001:db8::1"), a("2001:db8::15"), if opts { NH_DSTOPTS } else { NH_FRAGMENT }, 64, payload.len()).write(&mut p);
        p.extend(payload);
        p
    }

    fn add(r: &mut Reassembly, now: u64, p: &[u8]) -> Outcome {
        let (h, payload) = Header::parse(p).unwrap();
        let c = walk(h.next, payload, false).unwrap();
        r.add(now, 2, &h, payload, &c.frag.unwrap(), p)
    }

    fn data(n: usize) -> Vec<u8> {
        (0..n).map(|i| (i * 7 + 1) as u8).collect()
    }

    #[test]
    fn in_any_order() {
        let d = data(3000);
        let cuts = [(0, 1232, true), (1232, 1232, true), (2464, 536, false)];
        for order in [[0, 1, 2], [2, 1, 0], [1, 2, 0], [2, 0, 1]] {
            let mut r = Reassembly::default();
            let mut out = None;
            for k in order {
                let (o, l, m) = cuts[k];
                match add(&mut r, 0, &fragment(&d, o, l, m, 7, true)) {
                    Outcome::Pending => {}
                    Outcome::Complete(h, p) => out = Some((h, p)),
                    other => panic!("{other:?}"),
                }
            }
            let (h, p) = out.expect("complete");
            // The options header now names UDP, and stays in front.
            assert_eq!((h.next, h.payload_len), (NH_DSTOPTS, 8 + 3000));
            assert_eq!(p[0], NH_UDP);
            assert_eq!(&p[8..], &d[..]);
            assert_eq!((r.len(), r.bytes()), (0, 0));
        }
        // Without an unfragmentable part the fixed header names UDP.
        let mut r = Reassembly::default();
        assert_eq!(add(&mut r, 0, &fragment(&d, 0, 1000, true, 1, false)), Outcome::Pending);
        let Outcome::Complete(h, p) = add(&mut r, 0, &fragment(&d, 1000, 8, false, 1, false)) else { panic!() };
        assert_eq!((h.next, p.len()), (NH_UDP, 1008));
    }

    #[test]
    fn every_rule() {
        let d = data(4000);
        // RFC 5722: an overlap drops the packet and later fragments.
        let mut r = Reassembly::default();
        assert_eq!(add(&mut r, 0, &fragment(&d, 0, 1000, true, 1, false)), Outcome::Pending);
        assert_eq!(add(&mut r, 0, &fragment(&d, 992, 16, true, 1, false)), Outcome::Dropped(Why::Overlap));
        assert_eq!(add(&mut r, 0, &fragment(&d, 1000, 8, false, 1, false)), Outcome::Dropped(Why::Dead));
        assert_eq!(r.bytes(), 0);
        // An exact copy is ignored; one at the same offset that differs is
        // an overlap.
        let mut r = Reassembly::default();
        let f = fragment(&d, 0, 1000, true, 2, false);
        assert_eq!(add(&mut r, 0, &f), Outcome::Pending);
        assert_eq!(add(&mut r, 0, &f), Outcome::Duplicate);
        let mut other = fragment(&d, 0, 1000, true, 2, false);
        *other.last_mut().unwrap() ^= 1;
        assert_eq!(add(&mut r, 0, &other), Outcome::Dropped(Why::Overlap));
        // Ends that disagree.
        let mut r = Reassembly::default();
        assert_eq!(add(&mut r, 0, &fragment(&d, 1000, 16, false, 3, false)), Outcome::Pending);
        assert_eq!(add(&mut r, 0, &fragment(&d, 2000, 16, false, 3, false)), Outcome::Dropped(Why::Overlap));
        let mut r = Reassembly::default();
        assert_eq!(add(&mut r, 0, &fragment(&d, 1000, 16, false, 4, false)), Outcome::Pending);
        assert_eq!(add(&mut r, 0, &fragment(&d, 1008, 16, true, 4, false)), Outcome::Dropped(Why::Overlap));
        // A middle fragment not a multiple of eight: pointing at the
        // payload length.
        let mut r = Reassembly::default();
        assert_eq!(add(&mut r, 0, &fragment(&d, 0, 1001, true, 5, false)), Outcome::Problem(4));
        // Beyond 65,535 bytes: pointing at the fragment offset.
        let big = data(70_000);
        assert_eq!(add(&mut r, 0, &fragment(&big, 65_528, 16, false, 6, false)), Outcome::Problem(42));
        assert_eq!(add(&mut r, 0, &fragment(&big, 65_528, 16, false, 6, true)), Outcome::Problem(50));
        // Too many fragments.
        let mut r = Reassembly::default();
        for k in 0..MAX_FRAGMENTS {
            assert_eq!(add(&mut r, 0, &fragment(&d, 8 + 16 * k, 8, true, 8, false)), Outcome::Pending);
        }
        assert_eq!(add(&mut r, 0, &fragment(&d, 2000, 8, true, 8, false)), Outcome::Dropped(Why::TooBig));
    }

    #[test]
    fn time_runs_out_and_room_is_made() {
        let d = data(2000);
        let mut r = Reassembly::default();
        assert_eq!(add(&mut r, 0, &fragment(&d, 0, 1000, true, 1, false)), Outcome::Pending);
        assert_eq!(add(&mut r, 1, &fragment(&d, 1000, 8, true, 2, false)), Outcome::Pending);
        assert_eq!(r.next_deadline(), Some(TIMEOUT_US));
        let e = r.expire(TIMEOUT_US + 1);
        assert_eq!(e.len(), 2);
        // Only the packet whose first fragment came can be quoted.
        assert_eq!(e.iter().filter(|x| x.first.is_some()).count(), 1);
        // The 65th packet pushes out the oldest.
        let mut r = Reassembly::default();
        for id in 0..=MAX_DATAGRAMS as u32 {
            assert_eq!(add(&mut r, u64::from(id), &fragment(&d, 0, 8, true, id, false)), Outcome::Pending);
        }
        assert_eq!((r.len(), r.evicted), (MAX_DATAGRAMS, 1));
    }
}
