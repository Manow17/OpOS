//! Packet formats: the Internet checksum (RFC 1071), Ethernet II, ARP
//! (RFC 826), the IPv4 header (RFC 791), ICMP (RFC 792) and UDP (RFC 768).
//!
//! Parsers take their input as hostile: every length and offset is checked
//! before it is used (`get`, never an index that can panic) and every
//! failure names the rule that was broken, which the stack counts.

use crate::addr::{Ipv4, Mac};

// --------------------------------------------------------- checksum ----

/// Adds `data` to a ones'-complement sum as 16-bit big-endian words (an
/// odd last byte is padded with a zero, RFC 1071).
pub fn sum(data: &[u8], mut acc: u32) -> u32 {
    let mut words = data.chunks_exact(2);
    for w in &mut words {
        acc = acc.wrapping_add(u32::from(u16::from_be_bytes([w[0], w[1]])));
        // Fold now and then so the 32-bit sum never wraps.
        if acc & 0x8000_0000 != 0 {
            acc = (acc & 0xFFFF) + (acc >> 16);
        }
    }
    if let [last] = words.remainder() {
        acc = acc.wrapping_add(u32::from(*last) << 8);
    }
    acc
}

/// The checksum of a sum: folded to 16 bits and complemented.
pub fn finish(mut acc: u32) -> u16 {
    while acc >> 16 != 0 {
        acc = (acc & 0xFFFF) + (acc >> 16);
    }
    !(acc as u16)
}

pub fn checksum(data: &[u8]) -> u16 {
    finish(sum(data, 0))
}

/// The sum of the pseudo-header TCP and UDP checksums cover (RFC 768).
pub fn pseudo_sum(src: Ipv4, dst: Ipv4, proto: u8, len: usize) -> u32 {
    let mut acc = sum(&src.0, 0);
    acc = sum(&dst.0, acc);
    acc + u32::from(proto) + len as u32
}

fn be16(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*b.get(at)?, *b.get(at + 1)?]))
}

fn ip_at(b: &[u8], at: usize) -> Option<Ipv4> {
    Some(Ipv4(b.get(at..at + 4)?.try_into().ok()?))
}

fn mac_at(b: &[u8], at: usize) -> Option<Mac> {
    b.get(at..at + 6)?.try_into().ok()
}

// --------------------------------------------------------- Ethernet ----

pub const ETHER_HEADER: usize = 14;
pub const ETHERTYPE_IPV4: u16 = 0x0800;
pub const ETHERTYPE_ARP: u16 = 0x0806;

pub struct Ether<'a> {
    pub dst: Mac,
    pub src: Mac,
    pub ethertype: u16,
    pub payload: &'a [u8],
}

impl<'a> Ether<'a> {
    pub fn parse(frame: &'a [u8]) -> Option<Ether<'a>> {
        Some(Ether { dst: mac_at(frame, 0)?, src: mac_at(frame, 6)?, ethertype: be16(frame, 12)?, payload: frame.get(ETHER_HEADER..)? })
    }
}

/// Writes an Ethernet II header into the first 14 bytes of `out`.
pub fn write_ether(out: &mut [u8], dst: Mac, src: Mac, ethertype: u16) {
    out[..6].copy_from_slice(&dst);
    out[6..12].copy_from_slice(&src);
    out[12..14].copy_from_slice(&ethertype.to_be_bytes());
}

// -------------------------------------------------------------- ARP ----

pub const ARP_LEN: usize = 28;
pub const ARP_REQUEST: u16 = 1;
pub const ARP_REPLY: u16 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Arp {
    pub op: u16,
    /// Sender hardware and protocol addresses.
    pub sha: Mac,
    pub spa: Ipv4,
    /// Target hardware and protocol addresses.
    pub tha: Mac,
    pub tpa: Ipv4,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArpError {
    /// Shorter than an Ethernet/IPv4 ARP packet.
    TooShort,
    /// Not hardware type 1 (Ethernet) with protocol 0x0800 and address
    /// lengths 6 and 4, or an operation other than request and reply.
    Unsupported,
}

impl Arp {
    pub fn parse(p: &[u8]) -> Result<Arp, ArpError> {
        if p.len() < ARP_LEN {
            return Err(ArpError::TooShort);
        }
        let (htype, ptype, hlen, plen, op) = (be16(p, 0), be16(p, 2), p[4], p[5], be16(p, 6));
        if htype != Some(1) || ptype != Some(ETHERTYPE_IPV4) || hlen != 6 || plen != 4 || !matches!(op, Some(ARP_REQUEST | ARP_REPLY)) {
            return Err(ArpError::Unsupported);
        }
        let bad = ArpError::TooShort;
        Ok(Arp {
            op: op.ok_or(bad)?,
            sha: mac_at(p, 8).ok_or(bad)?,
            spa: ip_at(p, 14).ok_or(bad)?,
            tha: mac_at(p, 18).ok_or(bad)?,
            tpa: ip_at(p, 24).ok_or(bad)?,
        })
    }

    /// Writes the packet into the first 28 bytes of `out`.
    pub fn write(&self, out: &mut [u8]) {
        out[0..2].copy_from_slice(&1u16.to_be_bytes());
        out[2..4].copy_from_slice(&ETHERTYPE_IPV4.to_be_bytes());
        out[4] = 6;
        out[5] = 4;
        out[6..8].copy_from_slice(&self.op.to_be_bytes());
        out[8..14].copy_from_slice(&self.sha);
        out[14..18].copy_from_slice(&self.spa.0);
        out[18..24].copy_from_slice(&self.tha);
        out[24..28].copy_from_slice(&self.tpa.0);
    }
}

// ------------------------------------------------------------- IPv4 ----

pub const IP_HEADER: usize = 20;
pub const PROTO_ICMP: u8 = 1;
pub const PROTO_UDP: u8 = 17;
/// The largest datagram (total length is 16 bits).
pub const MAX_DATAGRAM: usize = 65_535;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IpHeader {
    /// Header length in bytes (20 to 60).
    pub header_len: usize,
    pub tos: u8,
    pub total_len: usize,
    pub id: u16,
    pub df: bool,
    pub mf: bool,
    /// Fragment offset in bytes.
    pub frag_offset: usize,
    pub ttl: u8,
    pub protocol: u8,
    pub src: Ipv4,
    pub dst: Ipv4,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IpError {
    /// Shorter than a header, or than the header length says.
    TooShort,
    /// Not version 4.
    Version,
    /// A header length under 20 bytes.
    HeaderLength,
    /// A total length shorter than the header or longer than what came.
    TotalLength,
    Checksum,
    /// The reserved flag bit is set (RFC 791: must be zero).
    ReservedFlag,
    /// A fragment that would end beyond 65,535 bytes.
    FragmentTooLong,
    /// An option whose length is wrong; the byte it starts at, from the
    /// start of the header (for a parameter problem).
    BadOption(usize),
    /// A loose or strict source route (dropped, never acted on).
    SourceRoute,
}

impl IpHeader {
    /// A header for a datagram of `payload` bytes with no options.
    pub fn new(src: Ipv4, dst: Ipv4, protocol: u8, ttl: u8, payload: usize) -> IpHeader {
        IpHeader { header_len: IP_HEADER, tos: 0, total_len: IP_HEADER + payload, id: 0, df: false, mf: false, frag_offset: 0, ttl, protocol, src, dst }
    }

    /// Checks every field of the header at the start of `p` (which may be
    /// followed by link padding) and returns it with the payload, which
    /// ends where the total length says.
    pub fn parse(p: &[u8]) -> Result<(IpHeader, &[u8]), IpError> {
        let first = *p.first().ok_or(IpError::TooShort)?;
        if first >> 4 != 4 {
            return Err(IpError::Version);
        }
        if p.len() < IP_HEADER {
            return Err(IpError::TooShort);
        }
        let header_len = usize::from(first & 0x0F) * 4;
        if header_len < IP_HEADER {
            return Err(IpError::HeaderLength);
        }
        let total_len = usize::from(be16(p, 2).ok_or(IpError::TooShort)?);
        if total_len < header_len || total_len > p.len() {
            return Err(IpError::TotalLength);
        }
        let header = p.get(..header_len).ok_or(IpError::TotalLength)?;
        if checksum(header) != 0 {
            return Err(IpError::Checksum);
        }
        let frag = be16(p, 6).ok_or(IpError::TooShort)?;
        if frag & 0x8000 != 0 {
            return Err(IpError::ReservedFlag);
        }
        let frag_offset = usize::from(frag & 0x1FFF) * 8;
        if frag_offset + (total_len - header_len) > MAX_DATAGRAM - IP_HEADER {
            return Err(IpError::FragmentTooLong);
        }
        check_options(header)?;
        let h = IpHeader {
            header_len,
            tos: p[1],
            total_len,
            id: be16(p, 4).ok_or(IpError::TooShort)?,
            df: frag & 0x4000 != 0,
            mf: frag & 0x2000 != 0,
            frag_offset,
            ttl: p[8],
            protocol: p[9],
            src: ip_at(p, 12).ok_or(IpError::TooShort)?,
            dst: ip_at(p, 16).ok_or(IpError::TooShort)?,
        };
        Ok((h, p.get(header_len..total_len).ok_or(IpError::TotalLength)?))
    }

    pub fn is_fragment(&self) -> bool {
        self.mf || self.frag_offset != 0
    }

    /// Writes a 20-byte header (no options) with its checksum.
    pub fn write(&self, out: &mut [u8]) {
        out[0] = 0x45;
        out[1] = self.tos;
        out[2..4].copy_from_slice(&(self.total_len as u16).to_be_bytes());
        out[4..6].copy_from_slice(&self.id.to_be_bytes());
        let frag = (self.frag_offset / 8) as u16 | if self.df { 0x4000 } else { 0 } | if self.mf { 0x2000 } else { 0 };
        out[6..8].copy_from_slice(&frag.to_be_bytes());
        out[8] = self.ttl;
        out[9] = self.protocol;
        out[10..12].fill(0);
        out[12..16].copy_from_slice(&self.src.0);
        out[16..20].copy_from_slice(&self.dst.0);
        let c = checksum(&out[..IP_HEADER]);
        out[10..12].copy_from_slice(&c.to_be_bytes());
    }
}

/// Walks the options of a header: each within the header, lengths of at
/// least 2; source routes refused. Options are never acted on.
fn check_options(header: &[u8]) -> Result<(), IpError> {
    let mut at = IP_HEADER;
    while let Some(&kind) = header.get(at) {
        match kind {
            0 => return Ok(()),
            1 => at += 1,
            _ => {
                let len = usize::from(*header.get(at + 1).ok_or(IpError::BadOption(at))?);
                if len < 2 || at + len > header.len() {
                    return Err(IpError::BadOption(at + 1));
                }
                // Loose and strict source routes (RFC 791 3.1).
                if kind == 131 || kind == 137 {
                    return Err(IpError::SourceRoute);
                }
                at += len;
            }
        }
    }
    Ok(())
}

// ------------------------------------------------------------- ICMP ----

pub const ICMP_ECHO_REPLY: u8 = 0;
pub const ICMP_UNREACHABLE: u8 = 3;
pub const ICMP_REDIRECT: u8 = 5;
pub const ICMP_ECHO_REQUEST: u8 = 8;
pub const ICMP_TIME_EXCEEDED: u8 = 11;
pub const ICMP_PARAMETER_PROBLEM: u8 = 12;
pub const ICMP_HEADER: usize = 8;

/// Destination unreachable codes (RFC 792).
pub const UNREACH_NET: u8 = 0;
pub const UNREACH_HOST: u8 = 1;
pub const UNREACH_PROTOCOL: u8 = 2;
pub const UNREACH_PORT: u8 = 3;
pub const UNREACH_FRAG_NEEDED: u8 = 4;
/// Time exceeded: in transit, and in reassembly.
pub const EXCEEDED_TTL: u8 = 0;
pub const EXCEEDED_REASSEMBLY: u8 = 1;

pub struct Icmp<'a> {
    pub kind: u8,
    pub code: u8,
    /// The four bytes after the checksum (identifier and sequence number
    /// of echoes, the pointer of a parameter problem).
    pub rest: [u8; 4],
    pub data: &'a [u8],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IcmpError {
    TooShort,
    Checksum,
}

impl<'a> Icmp<'a> {
    pub fn parse(p: &'a [u8]) -> Result<Icmp<'a>, IcmpError> {
        let head = p.get(..ICMP_HEADER).ok_or(IcmpError::TooShort)?;
        if checksum(p) != 0 {
            return Err(IcmpError::Checksum);
        }
        Ok(Icmp { kind: head[0], code: head[1], rest: [head[4], head[5], head[6], head[7]], data: &p[ICMP_HEADER..] })
    }

    pub fn ident(&self) -> u16 {
        u16::from_be_bytes([self.rest[0], self.rest[1]])
    }

    pub fn seq(&self) -> u16 {
        u16::from_be_bytes([self.rest[2], self.rest[3]])
    }

    /// Error messages, as opposed to queries (RFC 1122 3.2.2: no error is
    /// ever sent about one).
    pub fn is_error(kind: u8) -> bool {
        !matches!(kind, ICMP_ECHO_REPLY | ICMP_ECHO_REQUEST | 9 | 10 | 13 | 14 | 15 | 16 | 17 | 18)
    }
}

/// Writes an ICMP header (checksum zero) into the first 8 bytes of `out`.
pub fn write_icmp_header(out: &mut [u8], kind: u8, code: u8, rest: [u8; 4]) {
    out[0] = kind;
    out[1] = code;
    out[2..4].fill(0);
    out[4..8].copy_from_slice(&rest);
}

// -------------------------------------------------------------- UDP ----

pub const UDP_HEADER: usize = 8;

pub struct Udp<'a> {
    pub src_port: u16,
    pub dst_port: u16,
    pub data: &'a [u8],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UdpError {
    TooShort,
    /// A length under 8 or beyond the datagram.
    Length,
    Checksum,
}

impl<'a> Udp<'a> {
    /// Checks the header and the checksum (zero means none was computed,
    /// which RFC 768 allows over IPv4). A datagram whose UDP length is
    /// shorter than the IP payload ends where the UDP length says.
    pub fn parse(p: &'a [u8], src: Ipv4, dst: Ipv4) -> Result<Udp<'a>, UdpError> {
        if p.len() < UDP_HEADER {
            return Err(UdpError::TooShort);
        }
        let len = usize::from(be16(p, 4).ok_or(UdpError::TooShort)?);
        if len < UDP_HEADER || len > p.len() {
            return Err(UdpError::Length);
        }
        let p = &p[..len];
        if be16(p, 6) != Some(0) && finish(sum(p, pseudo_sum(src, dst, PROTO_UDP, len))) != 0 {
            return Err(UdpError::Checksum);
        }
        Ok(Udp { src_port: be16(p, 0).ok_or(UdpError::TooShort)?, dst_port: be16(p, 2).ok_or(UdpError::TooShort)?, data: &p[UDP_HEADER..] })
    }
}

/// The UDP header of `data` from `src`:`sport` to `dst`:`dport`, with its
/// checksum (a computed zero is sent as 0xFFFF).
pub fn udp_header(src: Ipv4, sport: u16, dst: Ipv4, dport: u16, data: &[u8]) -> [u8; UDP_HEADER] {
    let len = UDP_HEADER + data.len();
    let mut h = [0u8; UDP_HEADER];
    h[0..2].copy_from_slice(&sport.to_be_bytes());
    h[2..4].copy_from_slice(&dport.to_be_bytes());
    h[4..6].copy_from_slice(&(len as u16).to_be_bytes());
    let mut c = finish(sum(data, sum(&h, pseudo_sum(src, dst, PROTO_UDP, len))));
    if c == 0 {
        c = 0xFFFF;
    }
    h[6..8].copy_from_slice(&c.to_be_bytes());
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksum_matches_rfc_1071s_example() {
        // RFC 1071 section 3: the bytes 00 01 f2 03 f4 f5 f6 f7 sum to ddf2.
        let d = [0x00, 0x01, 0xf2, 0x03, 0xf4, 0xf5, 0xf6, 0xf7];
        assert_eq!(finish(sum(&d, 0)), !0xddf2);
        // Odd lengths pad with zero; a long run of 0xFF folds correctly.
        assert_eq!(checksum(&[0x12]), !0x1200);
        let ff = vec![0xFFu8; 70_000];
        assert_eq!(checksum(&ff), 0);
    }

    fn header(total: u16) -> Vec<u8> {
        let mut p = vec![0u8; usize::from(total)];
        IpHeader { id: 0x1234, ..IpHeader::new(Ipv4::new(192, 0, 2, 1), Ipv4::new(192, 0, 2, 15), PROTO_UDP, 64, usize::from(total) - 20) }.write(&mut p);
        p
    }

    fn fix(p: &mut [u8]) {
        let hl = usize::from(p[0] & 0xF) * 4;
        p[10] = 0;
        p[11] = 0;
        let c = checksum(&p[..hl.min(p.len())]);
        p[10..12].copy_from_slice(&c.to_be_bytes());
    }

    #[test]
    fn ipv4_header_round_trip() {
        let p = header(28);
        let (h, payload) = IpHeader::parse(&p).unwrap();
        assert_eq!((h.header_len, h.total_len, h.id, h.ttl, h.protocol, payload.len()), (20, 28, 0x1234, 64, 17, 8));
        assert!(!h.df && !h.mf && h.frag_offset == 0);
        // Link padding after the datagram is not payload.
        let mut padded = p.clone();
        padded.extend_from_slice(&[0xAA; 18]);
        assert_eq!(IpHeader::parse(&padded).unwrap().1.len(), 8);
    }

    #[test]
    fn every_header_rule() {
        let good = header(40);
        let case = |f: &dyn Fn(&mut Vec<u8>), refix: bool| {
            let mut p = good.clone();
            f(&mut p);
            if refix {
                fix(&mut p);
            }
            IpHeader::parse(&p).err()
        };
        assert_eq!(IpHeader::parse(&[]).err(), Some(IpError::TooShort));
        assert_eq!(IpHeader::parse(&good[..19]).err(), Some(IpError::TooShort));
        assert_eq!(case(&|p| p[0] = 0x65, true), Some(IpError::Version));
        assert_eq!(case(&|p| p[0] = 0x44, false), Some(IpError::HeaderLength));
        assert_eq!(case(&|p| p[0] = 0x4F, false), Some(IpError::TotalLength));
        assert_eq!(case(&|p| p.truncate(30), false), Some(IpError::TotalLength));
        assert_eq!(case(&|p| p[3] = 19, true), Some(IpError::TotalLength));
        assert_eq!(case(&|p| p[8] ^= 1, false), Some(IpError::Checksum));
        assert_eq!(case(&|p| p[6] |= 0x80, true), Some(IpError::ReservedFlag));
        assert_eq!(case(&|p| p[6..8].copy_from_slice(&0x1FFFu16.to_be_bytes()), true), Some(IpError::FragmentTooLong));
        // Options: a NOP and an end is fine; a zero length, one past the
        // header and a source route are not.
        let opt = |o: [u8; 4]| {
            move |p: &mut Vec<u8>| {
                p[0] = 0x46;
                p[20..24].copy_from_slice(&o);
            }
        };
        assert_eq!(case(&opt([1, 0, 0, 0]), true), None);
        assert_eq!(case(&opt([7, 3, 4, 0]), true), None);
        assert_eq!(case(&opt([7, 0, 0, 0]), true), Some(IpError::BadOption(21)));
        assert_eq!(case(&opt([7, 5, 4, 0]), true), Some(IpError::BadOption(21)));
        assert_eq!(case(&opt([1, 1, 1, 7]), true), Some(IpError::BadOption(23)));
        assert_eq!(case(&opt([131, 3, 4, 0]), true), Some(IpError::SourceRoute));
        assert_eq!(case(&opt([137, 3, 4, 0]), true), Some(IpError::SourceRoute));
    }

    #[test]
    fn arp_packets() {
        let a = Arp { op: ARP_REQUEST, sha: [2, 0, 0, 0, 0, 1], spa: Ipv4::new(192, 0, 2, 1), tha: [0; 6], tpa: Ipv4::new(192, 0, 2, 15) };
        let mut b = [0u8; 28];
        a.write(&mut b);
        assert_eq!(Arp::parse(&b), Ok(a));
        assert_eq!(Arp::parse(&b[..27]), Err(ArpError::TooShort));
        for (at, v) in [(1, 6u8), (3, 0xDD), (4, 8), (5, 16), (7, 3)] {
            let mut c = b;
            c[at] = v;
            assert_eq!(Arp::parse(&c), Err(ArpError::Unsupported), "byte {at}");
        }
    }

    #[test]
    fn udp_checksums() {
        let (s, d) = (Ipv4::new(10, 0, 2, 15), Ipv4::new(10, 0, 2, 2));
        let data = b"hello, world";
        let mut p = udp_header(s, 1000, d, 7, data).to_vec();
        p.extend_from_slice(data);
        let u = Udp::parse(&p, s, d).unwrap();
        assert_eq!((u.src_port, u.dst_port, u.data), (1000, 7, &data[..]));
        let mut bad = p.clone();
        bad[9] ^= 1;
        assert_eq!(Udp::parse(&bad, s, d).err(), Some(UdpError::Checksum));
        // A zero checksum is accepted.
        bad[6..8].fill(0);
        assert!(Udp::parse(&bad, s, d).is_ok());
        // A wrong address in the pseudo-header fails.
        assert_eq!(Udp::parse(&p, s, Ipv4::new(10, 0, 2, 3)).err(), Some(UdpError::Checksum));
        let mut long = p.clone();
        long[5] += 1;
        assert_eq!(Udp::parse(&long, s, d).err(), Some(UdpError::Length));
        let mut short = p.clone();
        short[4..6].copy_from_slice(&7u16.to_be_bytes());
        assert_eq!(Udp::parse(&short, s, d).err(), Some(UdpError::Length));
        assert_eq!(Udp::parse(&p[..7], s, d).err(), Some(UdpError::TooShort));
    }
}
