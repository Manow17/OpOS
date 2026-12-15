//! IPv4 and IPv6 addresses: what DNS answers carry, their text forms and
//! their reverse-lookup names (RFC 1035 3.5, RFC 3596 2.5).

use crate::name::Name;
use alloc::string::String;
use core::fmt::{self, Write};

/// An address (network order).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Addr {
    V4([u8; 4]),
    V6([u8; 16]),
}

impl Addr {
    pub const LOCALHOST4: Addr = Addr::V4([127, 0, 0, 1]);
    pub const LOCALHOST6: Addr = Addr::V6([0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]);

    pub fn is_v4(&self) -> bool {
        matches!(self, Addr::V4(_))
    }

    /// The address as IPv6 (an IPv4 one mapped, `::ffff:a.b.c.d`).
    pub fn to_v6(&self) -> [u8; 16] {
        match *self {
            Addr::V6(a) => a,
            Addr::V4(a) => {
                let mut v = [0u8; 16];
                v[10] = 0xFF;
                v[11] = 0xFF;
                v[12..].copy_from_slice(&a);
                v
            }
        }
    }

    /// The IPv4 address inside an IPv4-mapped IPv6 one.
    pub fn mapped_v4(&self) -> Option<[u8; 4]> {
        match self {
            Addr::V6(a) if a[..10] == [0; 10] && a[10] == 0xFF && a[11] == 0xFF => Some([a[12], a[13], a[14], a[15]]),
            _ => None,
        }
    }

    pub fn is_loopback(&self) -> bool {
        match self {
            Addr::V4(a) => a[0] == 127,
            Addr::V6(a) => *a == Addr::LOCALHOST6.to_v6(),
        }
    }

    pub fn is_unspecified(&self) -> bool {
        match self {
            Addr::V4(a) => *a == [0; 4],
            Addr::V6(a) => *a == [0; 16],
        }
    }

    /// Strict text forms: IPv4's four decimal parts, IPv6 as RFC 4291 2.2
    /// writes it (with `::` and a final IPv4 part).
    pub fn parse(s: &str) -> Option<Addr> {
        parse_v4(s).map(Addr::V4).or_else(|| parse_v6(s).map(Addr::V6))
    }

    /// The name a PTR query for this address asks for:
    /// `d.c.b.a.in-addr.arpa` or the 32 nibbles of `ip6.arpa`.
    pub fn reverse_name(&self) -> Name {
        let mut s = String::new();
        match self {
            Addr::V4(a) => {
                let _ = write!(s, "{}.{}.{}.{}.in-addr.arpa", a[3], a[2], a[1], a[0]);
            }
            Addr::V6(a) => {
                for b in a.iter().rev() {
                    let _ = write!(s, "{:x}.{:x}.", b & 0xF, b >> 4);
                }
                s.push_str("ip6.arpa");
            }
        }
        // Always a valid name: at most 73 bytes of short labels.
        Name::from_text(&s).unwrap_or_else(|_| Name::root())
    }

    /// The address a reverse-lookup name stands for, if it is one whole.
    pub fn from_reverse_name(n: &Name) -> Option<Addr> {
        let labels: alloc::vec::Vec<&[u8]> = n.labels().collect();
        let is = |l: &[u8], w: &str| l.eq_ignore_ascii_case(w.as_bytes());
        if labels.len() == 6 && is(labels[4], "in-addr") && is(labels[5], "arpa") {
            let mut a = [0u8; 4];
            for (k, l) in labels[..4].iter().enumerate() {
                let t = core::str::from_utf8(l).ok()?;
                if t.is_empty() || t.len() > 3 || !t.bytes().all(|c| c.is_ascii_digit()) || (t.len() > 1 && t.starts_with('0')) {
                    return None;
                }
                a[3 - k] = t.parse().ok()?;
            }
            return Some(Addr::V4(a));
        }
        if labels.len() == 34 && is(labels[32], "ip6") && is(labels[33], "arpa") {
            let mut a = [0u8; 16];
            for (k, l) in labels[..32].iter().enumerate() {
                let [c] = l else { return None };
                let v = (*c as char).to_digit(16)? as u8;
                let byte = 15 - k / 2;
                a[byte] |= if k % 2 == 0 { v } else { v << 4 };
            }
            return Some(Addr::V6(a));
        }
        None
    }
}

impl fmt::Display for Addr {
    /// IPv4 dotted; IPv6 as RFC 5952 4 recommends (lower case, the longest
    /// run of two or more zero groups as `::`, the first of equal runs).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Addr::V4(a) => write!(f, "{}.{}.{}.{}", a[0], a[1], a[2], a[3]),
            Addr::V6(a) => {
                let g: [u16; 8] = core::array::from_fn(|i| u16::from_be_bytes([a[2 * i], a[2 * i + 1]]));
                let (mut best, mut best_len, mut k) = (8, 0, 0);
                while k < 8 {
                    if g[k] == 0 {
                        let start = k;
                        while k < 8 && g[k] == 0 {
                            k += 1;
                        }
                        if k - start > best_len && k - start >= 2 {
                            best = start;
                            best_len = k - start;
                        }
                    } else {
                        k += 1;
                    }
                }
                let mut i = 0;
                while i < 8 {
                    if i == best {
                        f.write_str("::")?;
                        i += best_len;
                        continue;
                    }
                    if i > 0 && i != best + best_len {
                        f.write_str(":")?;
                    }
                    write!(f, "{:x}", g[i])?;
                    i += 1;
                }
                Ok(())
            }
        }
    }
}

/// `a.b.c.d`, each part 0-255 in decimal without leading zeros.
pub fn parse_v4(s: &str) -> Option<[u8; 4]> {
    let mut out = [0u8; 4];
    let mut parts = s.split('.');
    for o in out.iter_mut() {
        let p = parts.next()?;
        if p.is_empty() || p.len() > 3 || !p.bytes().all(|c| c.is_ascii_digit()) || (p.len() > 1 && p.starts_with('0')) {
            return None;
        }
        *o = p.parse().ok()?;
    }
    parts.next().is_none().then_some(out)
}

/// RFC 4291 2.2's three forms.
pub fn parse_v6(s: &str) -> Option<[u8; 16]> {
    if s.len() > 45 || s.is_empty() {
        return None;
    }
    let (head, tail) = match s.find("::") {
        Some(i) => (&s[..i], Some(&s[i + 2..])),
        None => (s, None),
    };
    if tail.is_some_and(|t| t.contains("::")) {
        return None;
    }
    let mut groups = [0u16; 8];
    let parse_side = |part: &str, out: &mut [u16; 8], at: &mut usize, last: bool| -> Option<()> {
        if part.is_empty() {
            return Some(());
        }
        let pieces: alloc::vec::Vec<&str> = part.split(':').collect();
        for (k, p) in pieces.iter().enumerate() {
            if last && k == pieces.len() - 1 && p.contains('.') {
                let v4 = parse_v4(p)?;
                if *at + 2 > 8 {
                    return None;
                }
                out[*at] = u16::from_be_bytes([v4[0], v4[1]]);
                out[*at + 1] = u16::from_be_bytes([v4[2], v4[3]]);
                *at += 2;
                continue;
            }
            if p.is_empty() || p.len() > 4 || *at >= 8 {
                return None;
            }
            out[*at] = u16::from_str_radix(p, 16).ok()?;
            *at += 1;
        }
        Some(())
    };
    let mut h = [0u16; 8];
    let mut hn = 0;
    parse_side(head, &mut h, &mut hn, tail.is_none())?;
    match tail {
        None => {
            if hn != 8 {
                return None;
            }
            groups = h;
        }
        Some(t) => {
            let mut tg = [0u16; 8];
            let mut tn = 0;
            parse_side(t, &mut tg, &mut tn, true)?;
            if hn + tn > 7 {
                return None;
            }
            groups[..hn].copy_from_slice(&h[..hn]);
            groups[8 - tn..].copy_from_slice(&tg[..tn]);
        }
    }
    let mut out = [0u8; 16];
    for (k, g) in groups.iter().enumerate() {
        out[2 * k..2 * k + 2].copy_from_slice(&g.to_be_bytes());
    }
    Some(out)
}
