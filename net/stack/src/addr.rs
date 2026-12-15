//! IP and Ethernet addresses.

use core::fmt;

/// An Ethernet (MAC) address.
pub type Mac = [u8; 6];

/// The Ethernet broadcast address.
pub const BROADCAST_MAC: Mac = [0xFF; 6];

/// An IPv4 address, in network order.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Ipv4(pub [u8; 4]);

impl Ipv4 {
    pub const UNSPECIFIED: Ipv4 = Ipv4([0; 4]);
    pub const BROADCAST: Ipv4 = Ipv4([255; 4]);
    pub const LOCALHOST: Ipv4 = Ipv4([127, 0, 0, 1]);

    pub const fn new(a: u8, b: u8, c: u8, d: u8) -> Ipv4 {
        Ipv4([a, b, c, d])
    }

    pub const fn from_u32(v: u32) -> Ipv4 {
        Ipv4(v.to_be_bytes())
    }

    pub const fn to_u32(self) -> u32 {
        u32::from_be_bytes(self.0)
    }

    pub fn is_unspecified(self) -> bool {
        self.0 == [0; 4]
    }

    /// 255.255.255.255, the limited broadcast address.
    pub fn is_broadcast(self) -> bool {
        self.0 == [255; 4]
    }

    /// 224.0.0.0/4.
    pub fn is_multicast(self) -> bool {
        self.0[0] & 0xF0 == 0xE0
    }

    /// 127.0.0.0/8.
    pub fn is_loopback(self) -> bool {
        self.0[0] == 127
    }

    /// 0.0.0.0/8: "this network", valid only as a source while a host has
    /// no address (RFC 1122 3.2.1.3).
    pub fn is_this_network(self) -> bool {
        self.0[0] == 0
    }

    /// 240.0.0.0/4 less the broadcast address: reserved (RFC 1112).
    pub fn is_reserved(self) -> bool {
        self.0[0] & 0xF0 == 0xF0 && !self.is_broadcast()
    }

    /// An address one host may have: not 0/8, loopback, multicast,
    /// reserved or broadcast.
    pub fn is_unicast(self) -> bool {
        !(self.is_this_network() || self.is_loopback() || self.is_multicast() || self.is_reserved() || self.is_broadcast())
    }

    /// Whether `self` and `other` share their first `prefix` bits.
    pub fn same_prefix(self, other: Ipv4, prefix: u8) -> bool {
        (self.to_u32() ^ other.to_u32()) & mask(prefix) == 0
    }

    /// The network of `self` under `prefix`.
    pub fn network(self, prefix: u8) -> Ipv4 {
        Ipv4::from_u32(self.to_u32() & mask(prefix))
    }

    /// The directed broadcast address of `self`'s network (none for /31 and
    /// /32, which have no broadcast address, RFC 3021).
    pub fn subnet_broadcast(self, prefix: u8) -> Option<Ipv4> {
        (prefix <= 30).then(|| Ipv4::from_u32(self.to_u32() | !mask(prefix)))
    }

    /// Parses dotted decimal ("192.0.2.1"): four numbers of 0-255, no
    /// leading zeros beyond a single "0", nothing else.
    pub fn parse(s: &str) -> Option<Ipv4> {
        let mut out = [0u8; 4];
        let mut parts = s.split('.');
        for b in &mut out {
            let p = parts.next()?;
            if p.is_empty() || p.len() > 3 || !p.bytes().all(|c| c.is_ascii_digit()) || (p.len() > 1 && p.starts_with('0')) {
                return None;
            }
            *b = p.parse().ok()?;
        }
        parts.next().is_none().then_some(Ipv4(out))
    }
}

/// The netmask of a prefix length (0-32) as a number.
pub const fn mask(prefix: u8) -> u32 {
    if prefix == 0 { 0 } else if prefix >= 32 { u32::MAX } else { u32::MAX << (32 - prefix) }
}

/// The prefix length of a netmask, None unless its ones are contiguous.
pub fn prefix_of_mask(m: Ipv4) -> Option<u8> {
    let v = m.to_u32();
    let ones = v.leading_ones();
    (v.checked_shl(ones).unwrap_or(0) == 0).then_some(ones as u8)
}

/// The netmask of a prefix length as an address.
pub fn mask_addr(prefix: u8) -> Ipv4 {
    Ipv4::from_u32(mask(prefix))
}

/// The prefix of an address's class (A /8, B /16, C /24), which Windows
/// uses when a DHCP server sends no subnet mask.
pub fn classful_prefix(a: Ipv4) -> u8 {
    match a.0[0] {
        0..=127 => 8,
        128..=191 => 16,
        _ => 24,
    }
}

impl fmt::Display for Ipv4 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}.{}", self.0[0], self.0[1], self.0[2], self.0[3])
    }
}

impl fmt::Debug for Ipv4 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

/// An IPv6 address, in network order (RFC 4291).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Ipv6(pub [u8; 16]);

/// Scopes (RFC 4291 2.7 and RFC 6724 3.1): what a multicast address says
/// in its fourth nibble, and what a unicast address's prefix implies.
pub const SCOPE_INTERFACE: u8 = 0x1;
pub const SCOPE_LINK: u8 = 0x2;
pub const SCOPE_SITE: u8 = 0x5;
pub const SCOPE_GLOBAL: u8 = 0xE;

impl Ipv6 {
    pub const UNSPECIFIED: Ipv6 = Ipv6([0; 16]);
    pub const LOCALHOST: Ipv6 = Ipv6([0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]);
    /// ff02::1, every node on the link.
    pub const ALL_NODES: Ipv6 = Ipv6([0xFF, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]);
    /// ff02::2, every router on the link.
    pub const ALL_ROUTERS: Ipv6 = Ipv6([0xFF, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2]);
    /// ff02::16, where MLDv2 reports go (RFC 3810 5.2.14).
    pub const MLDV2_ROUTERS: Ipv6 = Ipv6([0xFF, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x16]);

    /// An address from eight 16-bit groups.
    pub const fn new(g: [u16; 8]) -> Ipv6 {
        let mut b = [0u8; 16];
        let mut k = 0;
        while k < 8 {
            b[2 * k] = (g[k] >> 8) as u8;
            b[2 * k + 1] = g[k] as u8;
            k += 1;
        }
        Ipv6(b)
    }

    pub fn segments(self) -> [u16; 8] {
        let mut g = [0u16; 8];
        for (k, w) in self.0.chunks_exact(2).enumerate() {
            g[k] = u16::from_be_bytes([w[0], w[1]]);
        }
        g
    }

    pub fn is_unspecified(self) -> bool {
        self.0 == [0; 16]
    }

    pub fn is_loopback(self) -> bool {
        self == Ipv6::LOCALHOST
    }

    /// ff00::/8.
    pub fn is_multicast(self) -> bool {
        self.0[0] == 0xFF
    }

    /// fe80::/10.
    pub fn is_link_local(self) -> bool {
        self.0[0] == 0xFE && self.0[1] & 0xC0 == 0x80
    }

    /// fec0::/10 (deprecated by RFC 3879, but QEMU's user-mode network
    /// still hands out fec0::/64).
    pub fn is_site_local(self) -> bool {
        self.0[0] == 0xFE && self.0[1] & 0xC0 == 0xC0
    }

    /// fc00::/7 (RFC 4193).
    pub fn is_unique_local(self) -> bool {
        self.0[0] & 0xFE == 0xFC
    }

    /// The IPv4 address of an IPv4-mapped address (::ffff:a.b.c.d).
    pub fn to_v4_mapped(self) -> Option<Ipv4> {
        (self.0[..10] == [0; 10] && self.0[10] == 0xFF && self.0[11] == 0xFF).then(|| Ipv4([self.0[12], self.0[13], self.0[14], self.0[15]]))
    }

    /// ::ffff:a.b.c.d.
    pub fn v4_mapped(a: Ipv4) -> Ipv6 {
        let mut b = [0u8; 16];
        b[10] = 0xFF;
        b[11] = 0xFF;
        b[12..].copy_from_slice(&a.0);
        Ipv6(b)
    }

    /// An address one interface may have: not unspecified, loopback,
    /// multicast or IPv4-mapped.
    pub fn is_unicast(self) -> bool {
        !(self.is_unspecified() || self.is_loopback() || self.is_multicast() || self.to_v4_mapped().is_some())
    }

    /// The address's scope (RFC 6724 3.1): a multicast address's own,
    /// link for link-local unicast and loopback, site for site-local,
    /// global for the rest.
    pub fn scope(self) -> u8 {
        if self.is_multicast() {
            self.0[1] & 0x0F
        } else if self.is_link_local() || self.is_loopback() {
            SCOPE_LINK
        } else if self.is_site_local() {
            SCOPE_SITE
        } else {
            SCOPE_GLOBAL
        }
    }

    /// The solicited-node multicast address (RFC 4291 2.7.1):
    /// ff02::1:ffXX:XXXX with the address's last 24 bits.
    pub fn solicited_node(self) -> Ipv6 {
        let mut b = [0u8; 16];
        b[0] = 0xFF;
        b[1] = 0x02;
        b[11] = 0x01;
        b[12] = 0xFF;
        b[13..].copy_from_slice(&self.0[13..]);
        Ipv6(b)
    }

    /// The Ethernet address a multicast address goes to (RFC 2464 7):
    /// 33:33 and its last 32 bits.
    pub fn multicast_mac(self) -> Mac {
        [0x33, 0x33, self.0[12], self.0[13], self.0[14], self.0[15]]
    }

    /// The bits the two addresses share from the start.
    pub fn common_prefix(self, other: Ipv6) -> u8 {
        let mut n = 0;
        for k in 0..16 {
            let x = self.0[k] ^ other.0[k];
            if x != 0 {
                return n + x.leading_zeros() as u8;
            }
            n += 8;
        }
        128
    }

    /// Whether `self` and `other` share their first `prefix` bits.
    pub fn same_prefix(self, other: Ipv6, prefix: u8) -> bool {
        self.common_prefix(other) >= prefix.min(128)
    }

    /// The network of `self` under `prefix`.
    pub fn network(self, prefix: u8) -> Ipv6 {
        let mut b = self.0;
        for (k, byte) in b.iter_mut().enumerate() {
            let keep = usize::from(prefix).saturating_sub(8 * k).min(8);
            *byte &= if keep == 0 { 0 } else { 0xFFu8 << (8 - keep) };
        }
        Ipv6(b)
    }

    /// Parses the text forms of RFC 4291 2.2: eight groups of up to four
    /// hex digits, one `::` for a run of zero groups, and an IPv4 address
    /// in dotted decimal as the last 32 bits. Nothing else (no zone).
    pub fn parse(s: &str) -> Option<Ipv6> {
        let b = s.as_bytes();
        if b.is_empty() || b.len() > 45 {
            return None;
        }
        let (head, tail) = match s.find("::") {
            Some(at) => {
                if s[at + 2..].contains("::") {
                    return None;
                }
                (&s[..at], Some(&s[at + 2..]))
            }
            None => (s, None),
        };
        // Groups of one side; the last may be dotted decimal.
        fn groups(part: &str, last_side: bool, out: &mut [u16; 8], n: &mut usize) -> Option<()> {
            if part.is_empty() {
                return Some(());
            }
            let pieces: alloc::vec::Vec<&str> = part.split(':').collect();
            for (k, p) in pieces.iter().enumerate() {
                if last_side && k + 1 == pieces.len() && p.contains('.') {
                    let v4 = Ipv4::parse(p)?;
                    if *n + 2 > 8 {
                        return None;
                    }
                    out[*n] = u16::from_be_bytes([v4.0[0], v4.0[1]]);
                    out[*n + 1] = u16::from_be_bytes([v4.0[2], v4.0[3]]);
                    *n += 2;
                    continue;
                }
                if p.is_empty() || p.len() > 4 || !p.bytes().all(|c| c.is_ascii_hexdigit()) || *n >= 8 {
                    return None;
                }
                out[*n] = u16::from_str_radix(p, 16).ok()?;
                *n += 1;
            }
            Some(())
        }
        let mut first = [0u16; 8];
        let mut nf = 0;
        groups(head, tail.is_none(), &mut first, &mut nf)?;
        let mut g = [0u16; 8];
        match tail {
            None => {
                if nf != 8 {
                    return None;
                }
                g = first;
            }
            Some(t) => {
                let mut last = [0u16; 8];
                let mut nl = 0;
                groups(t, true, &mut last, &mut nl)?;
                // "::" stands for at least one group.
                if nf + nl > 7 {
                    return None;
                }
                g[..nf].copy_from_slice(&first[..nf]);
                g[8 - nl..].copy_from_slice(&last[..nl]);
            }
        }
        Some(Ipv6::new(g))
    }
}

/// RFC 5952's text: lower case, no leading zeros, the longest run of two
/// or more zero groups (the first of equal runs) as `::`, and an
/// IPv4-mapped address's last 32 bits in dotted decimal.
impl fmt::Display for Ipv6 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let g = self.segments();
        let v4 = self.to_v4_mapped();
        let n = if v4.is_some() { 6 } else { 8 };
        let (mut best, mut best_len) = (n, 0);
        let mut k = 0;
        while k < n {
            if g[k] == 0 {
                let start = k;
                while k < n && g[k] == 0 {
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
        let mut k = 0;
        while k < n {
            if k == best {
                f.write_str("::")?;
                k += best_len;
                continue;
            }
            if k > 0 && k != best + best_len {
                f.write_str(":")?;
            }
            write!(f, "{:x}", g[k])?;
            k += 1;
        }
        if let Some(a) = v4 {
            if best + best_len != 6 {
                f.write_str(":")?;
            }
            write!(f, "{a}")?;
        }
        Ok(())
    }
}

impl fmt::Debug for Ipv6 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

/// An address of either family. Structures that outlive a datagram (TCP's
/// connections, sockets) take this.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum IpAddr {
    V4(Ipv4),
    V6(Ipv6),
}

impl IpAddr {
    pub const UNSPECIFIED_V4: IpAddr = IpAddr::V4(Ipv4::UNSPECIFIED);
    pub const UNSPECIFIED_V6: IpAddr = IpAddr::V6(Ipv6::UNSPECIFIED);

    pub fn v4(self) -> Option<Ipv4> {
        match self {
            IpAddr::V4(a) => Some(a),
            IpAddr::V6(_) => None,
        }
    }

    pub fn v6(self) -> Option<Ipv6> {
        match self {
            IpAddr::V6(a) => Some(a),
            IpAddr::V4(_) => None,
        }
    }

    pub fn is_v6(self) -> bool {
        matches!(self, IpAddr::V6(_))
    }

    pub fn is_unspecified(self) -> bool {
        match self {
            IpAddr::V4(a) => a.is_unspecified(),
            IpAddr::V6(a) => a.is_unspecified(),
        }
    }

    pub fn is_multicast(self) -> bool {
        match self {
            IpAddr::V4(a) => a.is_multicast(),
            IpAddr::V6(a) => a.is_multicast(),
        }
    }

    pub fn is_loopback(self) -> bool {
        match self {
            IpAddr::V4(a) => a.is_loopback(),
            IpAddr::V6(a) => a.is_loopback(),
        }
    }

    /// An IPv4-mapped IPv6 address as the IPv4 address it stands for
    /// (what a dual-stack socket does with one); others as they are.
    pub fn unmapped(self) -> IpAddr {
        match self {
            IpAddr::V6(a) => a.to_v4_mapped().map_or(self, IpAddr::V4),
            v => v,
        }
    }

    /// The unspecified address of the same family.
    pub fn unspecified_like(self) -> IpAddr {
        match self {
            IpAddr::V4(_) => IpAddr::UNSPECIFIED_V4,
            IpAddr::V6(_) => IpAddr::UNSPECIFIED_V6,
        }
    }
}

impl From<Ipv4> for IpAddr {
    fn from(a: Ipv4) -> IpAddr {
        IpAddr::V4(a)
    }
}

impl From<Ipv6> for IpAddr {
    fn from(a: Ipv6) -> IpAddr {
        IpAddr::V6(a)
    }
}

impl fmt::Display for IpAddr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            IpAddr::V4(a) => fmt::Display::fmt(a, f),
            IpAddr::V6(a) => fmt::Display::fmt(a, f),
        }
    }
}

impl fmt::Debug for IpAddr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

/// An address and a port.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct SockAddr {
    pub addr: IpAddr,
    pub port: u16,
}

impl SockAddr {
    pub const fn v4(addr: Ipv4, port: u16) -> SockAddr {
        SockAddr { addr: IpAddr::V4(addr), port }
    }

    pub const fn v6(addr: Ipv6, port: u16) -> SockAddr {
        SockAddr { addr: IpAddr::V6(addr), port }
    }
}

impl fmt::Display for SockAddr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.addr {
            IpAddr::V4(a) => write!(f, "{a}:{}", self.port),
            IpAddr::V6(_) => write!(f, "[{}]:{}", self.addr, self.port),
        }
    }
}

/// `aa:bb:cc:dd:ee:ff`.
pub struct MacDisplay(pub Mac);

impl fmt::Display for MacDisplay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let m = self.0;
        write!(f, "{:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}", m[0], m[1], m[2], m[3], m[4], m[5])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_classified() {
        assert!(Ipv4::new(192, 0, 2, 1).is_unicast());
        for a in [Ipv4::UNSPECIFIED, Ipv4::new(0, 1, 2, 3), Ipv4::LOCALHOST, Ipv4::new(224, 0, 0, 1), Ipv4::new(240, 0, 0, 1), Ipv4::BROADCAST] {
            assert!(!a.is_unicast(), "{a}");
        }
        assert_eq!(Ipv4::new(10, 0, 2, 15).subnet_broadcast(24), Some(Ipv4::new(10, 0, 2, 255)));
        assert_eq!(Ipv4::new(10, 0, 2, 15).subnet_broadcast(31), None);
        assert!(Ipv4::new(10, 0, 2, 15).same_prefix(Ipv4::new(10, 0, 2, 2), 24));
        assert!(!Ipv4::new(10, 0, 2, 15).same_prefix(Ipv4::new(10, 0, 3, 2), 24));
        assert!(Ipv4::new(1, 2, 3, 4).same_prefix(Ipv4::new(200, 2, 3, 4), 0));
    }

    #[test]
    fn masks_and_prefixes() {
        assert_eq!(mask(0), 0);
        assert_eq!(mask(24), 0xFFFF_FF00);
        assert_eq!(mask(32), u32::MAX);
        assert_eq!(prefix_of_mask(Ipv4::new(255, 255, 255, 0)), Some(24));
        assert_eq!(prefix_of_mask(Ipv4::new(255, 255, 255, 255)), Some(32));
        assert_eq!(prefix_of_mask(Ipv4::UNSPECIFIED), Some(0));
        assert_eq!(prefix_of_mask(Ipv4::new(255, 0, 255, 0)), None);
        assert_eq!(classful_prefix(Ipv4::new(10, 1, 1, 1)), 8);
        assert_eq!(classful_prefix(Ipv4::new(172, 16, 1, 1)), 16);
        assert_eq!(classful_prefix(Ipv4::new(192, 168, 1, 1)), 24);
    }

    #[test]
    fn dotted_decimal() {
        assert_eq!(Ipv4::parse("10.0.2.15"), Some(Ipv4::new(10, 0, 2, 15)));
        assert_eq!(Ipv4::parse("0.0.0.0"), Some(Ipv4::UNSPECIFIED));
        for bad in ["", "1.2.3", "1.2.3.4.5", "256.1.1.1", "01.2.3.4", "1..3.4", "a.b.c.d", "1.2.3.4 ", "+1.2.3.4"] {
            assert_eq!(Ipv4::parse(bad), None, "{bad:?}");
        }
        assert_eq!(alloc_fmt(Ipv4::new(192, 0, 2, 1)), "192.0.2.1");
    }

    fn alloc_fmt(a: Ipv4) -> String {
        format!("{a}")
    }

    #[test]
    fn ipv6_text_round_trips_as_rfc_5952_writes_it() {
        for (text, canon) in [
            ("::", "::"),
            ("::1", "::1"),
            ("2001:db8::1", "2001:db8::1"),
            ("2001:0DB8:0000:0000:0000:0000:0000:0001", "2001:db8::1"),
            ("2001:db8:0:0:1:0:0:1", "2001:db8::1:0:0:1"),
            ("2001:db8:0:1:1:1:1:1", "2001:db8:0:1:1:1:1:1"),
            ("fe80::5054:ff:fe12:3456", "fe80::5054:ff:fe12:3456"),
            ("::ffff:127.0.0.1", "::ffff:127.0.0.1"),
            ("::ffff:7f00:1", "::ffff:127.0.0.1"),
            ("1::", "1::"),
            ("1:0:0:2:0:0:0:3", "1:0:0:2::3"),
            ("ff02::1:ff00:15", "ff02::1:ff00:15"),
        ] {
            let a = Ipv6::parse(text).unwrap_or_else(|| panic!("{text}"));
            assert_eq!(format!("{a}"), canon, "{text}");
            assert_eq!(Ipv6::parse(canon), Some(a));
        }
        for bad in ["", ":", ":::", "1::2::3", "1:2:3:4:5:6:7", "1:2:3:4:5:6:7:8:9", "12345::", "g::", "::1.2.3", "1:2:3:4:5:6:7:1.2.3.4", "::1%2", " ::1", "1:2:3:4:5:6:7:8::"] {
            assert_eq!(Ipv6::parse(bad), None, "{bad:?}");
        }
        assert_eq!(Ipv6::parse("1:2:3:4:5:6:1.2.3.4"), Some(Ipv6::new([1, 2, 3, 4, 5, 6, 0x0102, 0x0304])));
    }

    #[test]
    fn ipv6_addresses_are_classified() {
        let ll = Ipv6::parse("fe80::1").unwrap();
        assert!(ll.is_link_local() && ll.is_unicast() && ll.scope() == SCOPE_LINK);
        assert!(Ipv6::parse("fec0::15").unwrap().is_site_local());
        assert_eq!(Ipv6::parse("2001:db8::1").unwrap().scope(), SCOPE_GLOBAL);
        assert_eq!(Ipv6::ALL_NODES.scope(), SCOPE_LINK);
        assert!(!Ipv6::LOCALHOST.is_unicast() && Ipv6::LOCALHOST.scope() == SCOPE_LINK);
        assert_eq!(Ipv6::parse("::ffff:10.0.2.15").unwrap().to_v4_mapped(), Some(Ipv4::new(10, 0, 2, 15)));
        assert_eq!(Ipv6::v4_mapped(Ipv4::LOCALHOST), Ipv6::parse("::ffff:127.0.0.1").unwrap());
        let a = Ipv6::parse("2001:db8::12:3456").unwrap();
        assert_eq!(a.solicited_node(), Ipv6::parse("ff02::1:ff12:3456").unwrap());
        assert_eq!(a.solicited_node().multicast_mac(), [0x33, 0x33, 0xFF, 0x12, 0x34, 0x56]);
        assert_eq!(a.network(64), Ipv6::parse("2001:db8::").unwrap());
        assert_eq!(a.network(24), Ipv6::parse("2001:d00::").unwrap());
        assert_eq!(a.network(20), Ipv6::parse("2001::").unwrap());
        assert_eq!(a.common_prefix(Ipv6::parse("2001:db8::").unwrap()), 107);
        assert_eq!(a.common_prefix(a), 128);
        assert!(a.same_prefix(Ipv6::parse("2001:db8::99").unwrap(), 64));
        assert_eq!(IpAddr::V6(Ipv6::v4_mapped(Ipv4::new(1, 2, 3, 4))).unmapped(), IpAddr::V4(Ipv4::new(1, 2, 3, 4)));
    }
}
