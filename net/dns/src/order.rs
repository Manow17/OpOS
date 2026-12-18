//! RFC 6724's destination address selection (section 6), with its
//! default policy table (section 2.1), which is also Windows's (`netsh
//! interface ipv6 show prefixpolicies`). Windows sorts getaddrinfo's
//! results this way (through SIO_ADDRESS_LIST_SORT), and applies rule 9
//! (longest matching prefix) to IPv4 as well as IPv6.
//!
//! Each destination comes with the source address the stack would send
//! from (and that source's prefix length), or none if it cannot be reached.
//! Rules 3, 4 and 7 (deprecated, home and native addresses) have nothing
//! to decide on in OpOS and are left out; rule 10 keeps the order given.

use crate::addr::Addr;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub dest: Addr,
    /// The source address and its prefix length, if there is a route.
    pub source: Option<(Addr, u8)>,
}

/// (prefix, length, precedence, label) of the default policy table.
const POLICY: [([u8; 16], u8, u8, u8); 9] = [
    ([0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1], 128, 50, 0),
    ([0; 16], 0, 40, 1),
    ([0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xFF, 0xFF, 0, 0, 0, 0], 96, 35, 4),
    ([0x20, 0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], 16, 30, 2),
    ([0x20, 0x01, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], 32, 5, 5),
    ([0xFC, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], 7, 3, 13),
    ([0; 16], 96, 1, 3),
    ([0xFE, 0xC0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], 10, 1, 11),
    ([0x3F, 0xFE, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], 16, 1, 12),
];

/// Bits `a` and `b` have in common from the start.
pub fn common_prefix(a: &[u8; 16], b: &[u8; 16]) -> u8 {
    let mut n = 0;
    for (x, y) in a.iter().zip(b) {
        let d = x ^ y;
        if d == 0 {
            n += 8;
        } else {
            return n + d.leading_zeros() as u8;
        }
    }
    n
}

/// The policy table's (precedence, label) for an address.
pub fn policy(a: &Addr) -> (u8, u8) {
    let v6 = a.to_v6();
    let mut best: Option<(u8, u8, u8)> = None;
    for (prefix, len, prec, label) in POLICY {
        if common_prefix(&v6, &prefix) >= len && best.is_none_or(|(l, _, _)| len > l) {
            best = Some((len, prec, label));
        }
    }
    best.map_or((40, 1), |(_, p, l)| (p, l))
}

/// The scope (RFC 4007's values: 1 interface, 2 link, 5 site, 14
/// global). IPv4 loopback and 169.254/16 are link-local (RFC 6724 3.2).
pub fn scope(a: &Addr) -> u8 {
    match a {
        Addr::V4(v) if v[0] == 127 || (v[0] == 169 && v[1] == 254) => 2,
        Addr::V4(_) => 14,
        Addr::V6(v) => {
            if v[0] == 0xFF {
                v[1] & 0x0F
            } else if *a == Addr::LOCALHOST6 || (v[0] == 0xFE && v[1] & 0xC0 == 0x80) {
                2
            } else if v[0] == 0xFE && v[1] & 0xC0 == 0xC0 {
                5
            } else if let Some(m) = a.mapped_v4() {
                scope(&Addr::V4(m))
            } else {
                14
            }
        }
    }
}

/// Whether `a` should come before `b` (`Less`), after, or either. An
/// IPv4-mapped destination compares as the IPv4 address it holds (or the
/// order would not be total: rule 9 only orders one family).
pub fn compare(a: &Candidate, b: &Candidate) -> core::cmp::Ordering {
    use core::cmp::Ordering::*;
    let plain = |c: &Candidate| Candidate { dest: c.dest.mapped_v4().map_or(c.dest, Addr::V4), source: c.source };
    let (a, b) = (&plain(a), &plain(b));
    let prefer = |x: bool, y: bool| match (x, y) {
        (true, false) => Some(Less),
        (false, true) => Some(Greater),
        _ => None,
    };
    // Rule 1: avoid unusable destinations.
    if let Some(o) = prefer(a.source.is_some(), b.source.is_some()) {
        return o;
    }
    let (Some((sa, pa)), Some((sb, pb))) = (a.source, b.source) else { return Equal };
    // Rule 2: prefer matching scope.
    if let Some(o) = prefer(scope(&a.dest) == scope(&sa), scope(&b.dest) == scope(&sb)) {
        return o;
    }
    let (prec_a, label_a) = policy(&a.dest);
    let (prec_b, label_b) = policy(&b.dest);
    // Rule 5: prefer matching label.
    if let Some(o) = prefer(policy(&sa).1 == label_a, policy(&sb).1 == label_b) {
        return o;
    }
    // Rule 6: prefer higher precedence.
    if prec_a != prec_b {
        return prec_b.cmp(&prec_a);
    }
    // Rule 8: prefer smaller scope.
    let (sc_a, sc_b) = (scope(&a.dest), scope(&b.dest));
    if sc_a != sc_b {
        return sc_a.cmp(&sc_b);
    }
    // Rule 9: longest matching prefix, within the source's prefix, for
    // destinations of one family.
    if a.dest.is_v4() == b.dest.is_v4() {
        let len = |d: &Addr, s: &Addr, p: u8| {
            let (d, s) = (d.to_v6(), s.to_v6());
            let extra = if a.dest.is_v4() { 96 } else { 0 };
            common_prefix(&d, &s).min(p.saturating_add(extra)).saturating_sub(extra)
        };
        let (la, lb) = (len(&a.dest, &sa, pa), len(&b.dest, &sb, pb));
        if la != lb {
            return lb.cmp(&la);
        }
    }
    // Rule 10: leave the order unchanged.
    Equal
}

/// Sorts the candidates (stable: rule 10).
pub fn sort(list: &mut [Candidate]) {
    list.sort_by(compare);
}
