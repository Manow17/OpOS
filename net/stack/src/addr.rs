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

/// An address of either family. Structures that outlive a datagram (TCP's
/// connections, from piece 3) take this, so IPv6 (piece 8) changes no
/// structure; for now only IPv4 is routed.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum IpAddr {
    V4(Ipv4),
    V6([u8; 16]),
}

impl IpAddr {
    pub const UNSPECIFIED_V4: IpAddr = IpAddr::V4(Ipv4::UNSPECIFIED);

    pub fn v4(self) -> Option<Ipv4> {
        match self {
            IpAddr::V4(a) => Some(a),
            IpAddr::V6(_) => None,
        }
    }

    pub fn is_unspecified(self) -> bool {
        match self {
            IpAddr::V4(a) => a.is_unspecified(),
            IpAddr::V6(a) => a == [0; 16],
        }
    }
}

impl From<Ipv4> for IpAddr {
    fn from(a: Ipv4) -> IpAddr {
        IpAddr::V4(a)
    }
}

impl fmt::Display for IpAddr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            IpAddr::V4(a) => fmt::Display::fmt(a, f),
            IpAddr::V6(a) => {
                for (k, w) in a.chunks_exact(2).enumerate() {
                    if k > 0 {
                        f.write_str(":")?;
                    }
                    write!(f, "{:x}", u16::from_be_bytes([w[0], w[1]]))?;
                }
                Ok(())
            }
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
}
