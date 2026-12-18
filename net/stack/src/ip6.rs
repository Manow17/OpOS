//! IPv6's formats: the header and its extension headers (RFC 8200), ICMPv6
//! (RFC 4443), neighbour discovery's messages and options (RFC 4861, RFC
//! 8106's DNS servers) and MLDv2's reports and queries (RFC 3810).
//!
//! As in [`crate::wire`], every parser takes its input as hostile: lengths
//! are checked before they are used and every loop is bounded by the
//! input. The extension headers are walked by [`walk`], which applies RFC
//! 8200's rules (hop-by-hop options only first, unknown options by their
//! two high bits, RFC 5095's type 0 routing header, at most
//! [`MAX_HEADERS`] headers) and RFC 7112's (a first fragment holds the
//! whole header chain).

use crate::addr::{Ipv6, Mac};
use crate::wire::{finish, sum};
use alloc::vec::Vec;

pub const ETHERTYPE_IPV6: u16 = 0x86DD;
pub const HEADER: usize = 40;
/// The smallest MTU a link may have (RFC 8200 5).
pub const MIN_MTU: usize = 1280;

pub const NH_HOP: u8 = 0;
pub const NH_TCP: u8 = 6;
pub const NH_UDP: u8 = 17;
pub const NH_ROUTING: u8 = 43;
pub const NH_FRAGMENT: u8 = 44;
pub const NH_ICMP6: u8 = 58;
pub const NH_NONE: u8 = 59;
pub const NH_DSTOPTS: u8 = 60;

/// Extension headers one packet may carry (ARCHITECTURE's limit).
pub const MAX_HEADERS: usize = 8;

fn be16(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*b.get(at)?, *b.get(at + 1)?]))
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn ip6_at(b: &[u8], at: usize) -> Option<Ipv6> {
    Some(Ipv6(b.get(at..at + 16)?.try_into().ok()?))
}

/// The pseudo-header's sum for an upper-layer checksum (RFC 8200 8.1).
pub fn pseudo_sum(src: Ipv6, dst: Ipv6, next: u8, len: usize) -> u32 {
    let mut acc = sum(&src.0, 0);
    acc = sum(&dst.0, acc);
    acc = sum(&(len as u32).to_be_bytes(), acc);
    acc + u32::from(next)
}

// ------------------------------------------------------------ header ----

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub traffic_class: u8,
    pub flow: u32,
    /// Bytes after the fixed header (extension headers and the upper layer).
    pub payload_len: usize,
    pub next: u8,
    pub hop_limit: u8,
    pub src: Ipv6,
    pub dst: Ipv6,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeaderError {
    TooShort,
    Version,
    /// A payload length beyond what came (or zero: jumbograms, RFC 2675,
    /// are not taken).
    PayloadLength,
}

impl Header {
    pub fn new(src: Ipv6, dst: Ipv6, next: u8, hop_limit: u8, payload_len: usize) -> Header {
        Header { traffic_class: 0, flow: 0, payload_len, next, hop_limit, src, dst }
    }

    /// The fixed header at the start of `p` (which may be followed by link
    /// padding) and the payload, which ends where its length says.
    pub fn parse(p: &[u8]) -> Result<(Header, &[u8]), HeaderError> {
        let first = *p.first().ok_or(HeaderError::TooShort)?;
        if first >> 4 != 6 {
            return Err(HeaderError::Version);
        }
        if p.len() < HEADER {
            return Err(HeaderError::TooShort);
        }
        let payload_len = usize::from(be16(p, 4).ok_or(HeaderError::TooShort)?);
        if payload_len == 0 && p[6] == NH_HOP {
            // A jumbogram's length is in its hop-by-hop option.
            return Err(HeaderError::PayloadLength);
        }
        if HEADER + payload_len > p.len() {
            return Err(HeaderError::PayloadLength);
        }
        let w = be32(p, 0).ok_or(HeaderError::TooShort)?;
        let h = Header {
            traffic_class: (w >> 20) as u8,
            flow: w & 0xF_FFFF,
            payload_len,
            next: p[6],
            hop_limit: p[7],
            src: ip6_at(p, 8).ok_or(HeaderError::TooShort)?,
            dst: ip6_at(p, 24).ok_or(HeaderError::TooShort)?,
        };
        Ok((h, &p[HEADER..HEADER + payload_len]))
    }

    /// Writes the 40-byte header into the start of `out`.
    pub fn write(&self, out: &mut [u8]) {
        let w = 6u32 << 28 | u32::from(self.traffic_class) << 20 | (self.flow & 0xF_FFFF);
        out[0..4].copy_from_slice(&w.to_be_bytes());
        out[4..6].copy_from_slice(&(self.payload_len as u16).to_be_bytes());
        out[6] = self.next;
        out[7] = self.hop_limit;
        out[8..24].copy_from_slice(&self.src.0);
        out[24..40].copy_from_slice(&self.dst.0);
    }
}

// -------------------------------------------------- extension headers ----

/// A fragment header (RFC 8200 4.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frag {
    /// Where the fragment header starts in the payload (so the
    /// unfragmentable part is the payload's bytes before it).
    pub at: usize,
    /// The header that follows it (that of the fragmentable part).
    pub next: u8,
    /// The fragment's offset in bytes.
    pub offset: usize,
    pub more: bool,
    pub id: u32,
}

/// What [`walk`] found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chain {
    /// The upper-layer protocol ([`NH_NONE`] for none), and where its
    /// header starts in the payload. For a fragment other than the first,
    /// the protocol is the fragment header's next header and the offset
    /// is where the fragment's data starts.
    pub proto: u8,
    pub offset: usize,
    /// The fragment header, when the packet is a fragment (an atomic
    /// fragment, offset 0 and no more, is taken as whole: RFC 6946).
    pub frag: Option<Frag>,
    /// A hop-by-hop Router Alert option (MLD's queries carry one).
    pub router_alert: bool,
    pub headers: usize,
    /// Where the field that names `proto` is, from the start of the IPv6
    /// header (an unknown upper layer's parameter problem points there).
    pub named: usize,
}

/// Why a chain was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChainError {
    /// Answer with a parameter problem (RFC 4443 3.4): its code, and the
    /// pointer from the start of the IPv6 header. `multicast_too`: sent
    /// even when the packet went to a multicast address (an unknown
    /// option whose high bits are 10).
    Problem { code: u8, pointer: usize, multicast_too: bool },
    /// Drop silently: an unknown option whose high bits are 01.
    Discard,
    /// An extension header beyond the packet, or more than [`MAX_HEADERS`].
    Truncated,
    TooMany,
}

/// Parameter problem codes (RFC 4443 3.4, RFC 7112).
pub const PP_HEADER: u8 = 0;
pub const PP_NEXT_HEADER: u8 = 1;
pub const PP_OPTION: u8 = 2;
pub const PP_INCOMPLETE_CHAIN: u8 = 3;

/// The bytes of an upper-layer header a first fragment must hold (RFC
/// 7112): TCP's fixed header, UDP's, ICMPv6's type, code and checksum.
fn upper_header_len(proto: u8) -> usize {
    match proto {
        NH_TCP => 20,
        NH_UDP => 8,
        NH_ICMP6 => 4,
        _ => 0,
    }
}

/// Walks the options of a hop-by-hop or destination options header
/// (`h`, whose first byte is at `base` from the IPv6 header).
fn walk_options(h: &[u8], base: usize, dst_multicast: bool, hop: bool, alert: &mut bool) -> Result<(), ChainError> {
    let mut at = 2;
    while at < h.len() {
        let kind = h[at];
        if kind == 0 {
            at += 1;
            continue;
        }
        let Some(&len) = h.get(at + 1) else {
            return Err(ChainError::Problem { code: PP_HEADER, pointer: base + at, multicast_too: false });
        };
        let end = at + 2 + usize::from(len);
        if end > h.len() {
            return Err(ChainError::Problem { code: PP_HEADER, pointer: base + at + 1, multicast_too: false });
        }
        match kind {
            1 => {}
            // Router Alert (RFC 2711), only in hop-by-hop options.
            5 if hop && len == 2 => *alert = true,
            _ => match kind >> 6 {
                0 => {}
                1 => return Err(ChainError::Discard),
                2 => return Err(ChainError::Problem { code: PP_OPTION, pointer: base + at, multicast_too: true }),
                _ => {
                    if dst_multicast {
                        return Err(ChainError::Discard);
                    }
                    return Err(ChainError::Problem { code: PP_OPTION, pointer: base + at, multicast_too: false });
                }
            },
        }
        at = end;
    }
    Ok(())
}

/// Where a packet's upper-layer header starts, its extension headers
/// skipped without being judged: (its protocol, its offset in `p`). None
/// when the chain is cut short, too long, or the packet is a later
/// fragment. For deciding whether an error may be sent about a packet.
pub fn upper(first: u8, p: &[u8]) -> Option<(u8, usize)> {
    let (mut next, mut at) = (first, 0usize);
    // As many headers as `walk` takes, then the upper layer's.
    for _ in 0..=MAX_HEADERS {
        let len = match next {
            NH_HOP | NH_ROUTING | NH_DSTOPTS => (usize::from(*p.get(at + 1)?) + 1) * 8,
            NH_FRAGMENT => {
                if u16::from_be_bytes([*p.get(at + 2)?, *p.get(at + 3)?]) >> 3 != 0 {
                    return None;
                }
                8
            }
            _ => return Some((next, at)),
        };
        next = *p.get(at)?;
        at += len;
    }
    None
}

/// Walks the extension headers of a packet whose fixed header names
/// `first` and whose payload (after the fixed header) is `p`.
pub fn walk(first: u8, p: &[u8], dst_multicast: bool) -> Result<Chain, ChainError> {
    let mut next = first;
    // Where the field that names `next` is, from the IPv6 header's start.
    let mut named_at = 6;
    let mut at = 0;
    let mut headers = 0;
    let mut alert = false;
    let mut frag: Option<Frag> = None;
    loop {
        match next {
            NH_HOP | NH_DSTOPTS | NH_ROUTING | NH_FRAGMENT => {}
            proto => {
                // The upper layer (or something unknown, which the caller
                // answers with a parameter problem pointing at `named_at`).
                if frag.is_some_and(|f| f.offset == 0) && p.len() < at + upper_header_len(proto) {
                    return Err(ChainError::Problem { code: PP_INCOMPLETE_CHAIN, pointer: 0, multicast_too: false });
                }
                return Ok(Chain { proto, offset: at, frag, router_alert: alert, headers, named: named_at });
            }
        }
        if next == NH_HOP && headers > 0 {
            // Hop-by-hop options only right after the fixed header.
            return Err(ChainError::Problem { code: PP_NEXT_HEADER, pointer: named_at, multicast_too: false });
        }
        headers += 1;
        if headers > MAX_HEADERS {
            return Err(ChainError::TooMany);
        }
        let base = HEADER + at;
        if next == NH_FRAGMENT {
            let Some(h) = p.get(at..at + 8) else { return Err(ChainError::Truncated) };
            if frag.is_some() {
                // A fragment of a fragment: nobody sends that.
                return Err(ChainError::Problem { code: PP_HEADER, pointer: base, multicast_too: false });
            }
            let w = u16::from_be_bytes([h[2], h[3]]);
            let f = Frag { at, next: h[0], offset: usize::from(w >> 3) * 8, more: w & 1 != 0, id: u32::from_be_bytes([h[4], h[5], h[6], h[7]]) };
            named_at = base;
            at += 8;
            next = f.next;
            if f.offset == 0 && !f.more {
                // An atomic fragment is a whole packet (RFC 6946).
                continue;
            }
            if f.offset != 0 {
                // A later fragment: its data is not a header chain.
                return Ok(Chain { proto: f.next, offset: at, frag: Some(f), router_alert: alert, headers, named: named_at });
            }
            frag = Some(f);
            continue;
        }
        let Some(&nh) = p.get(at) else {
            return Err(if frag.is_some() { ChainError::Problem { code: PP_INCOMPLETE_CHAIN, pointer: 0, multicast_too: false } } else { ChainError::Truncated });
        };
        let Some(&units) = p.get(at + 1) else {
            return Err(if frag.is_some() { ChainError::Problem { code: PP_INCOMPLETE_CHAIN, pointer: 0, multicast_too: false } } else { ChainError::Truncated });
        };
        let len = (usize::from(units) + 1) * 8;
        let Some(h) = p.get(at..at + len) else {
            return Err(if frag.is_some() { ChainError::Problem { code: PP_INCOMPLETE_CHAIN, pointer: 0, multicast_too: false } } else { ChainError::Truncated });
        };
        match next {
            NH_HOP | NH_DSTOPTS => walk_options(h, base, dst_multicast, next == NH_HOP, &mut alert)?,
            _ => {
                // A routing header: a host forwards nothing, so one with
                // segments left (of any type, RFC 5095's type 0 among
                // them) is refused, pointing at its type; with none left
                // it is ignored (RFC 8200 4.4).
                let segments_left = h[3];
                if segments_left != 0 {
                    return Err(ChainError::Problem { code: PP_HEADER, pointer: base + 2, multicast_too: false });
                }
            }
        }
        named_at = base;
        at += len;
        next = nh;
    }
}

// ------------------------------------------------------------- ICMPv6 ----

pub const UNREACHABLE: u8 = 1;
pub const TOO_BIG: u8 = 2;
pub const TIME_EXCEEDED: u8 = 3;
pub const PARAMETER_PROBLEM: u8 = 4;
pub const ECHO_REQUEST: u8 = 128;
pub const ECHO_REPLY: u8 = 129;
pub const MLD_QUERY: u8 = 130;
pub const MLD1_REPORT: u8 = 131;
pub const MLD1_DONE: u8 = 132;
pub const ROUTER_SOLICIT: u8 = 133;
pub const ROUTER_ADVERT: u8 = 134;
pub const NEIGHBOR_SOLICIT: u8 = 135;
pub const NEIGHBOR_ADVERT: u8 = 136;
pub const REDIRECT: u8 = 137;
pub const MLD2_REPORT: u8 = 143;

/// Destination unreachable codes.
pub const UNREACH_NO_ROUTE: u8 = 0;
pub const UNREACH_ADMIN: u8 = 1;
pub const UNREACH_ADDRESS: u8 = 3;
pub const UNREACH_PORT: u8 = 4;
/// Time exceeded: hop limit, and reassembly.
pub const EXCEEDED_HOPS: u8 = 0;
pub const EXCEEDED_REASSEMBLY: u8 = 1;

/// An ICMPv6 message whose checksum held.
pub struct Icmp6<'a> {
    pub kind: u8,
    pub code: u8,
    /// The four bytes after the checksum.
    pub rest: [u8; 4],
    /// What follows them.
    pub data: &'a [u8],
    /// The whole message.
    pub raw: &'a [u8],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IcmpError {
    TooShort,
    Checksum,
}

impl<'a> Icmp6<'a> {
    pub fn parse(p: &'a [u8], src: Ipv6, dst: Ipv6) -> Result<Icmp6<'a>, IcmpError> {
        let head = p.get(..8).ok_or(IcmpError::TooShort)?;
        if finish(sum(p, pseudo_sum(src, dst, NH_ICMP6, p.len()))) != 0 {
            return Err(IcmpError::Checksum);
        }
        Ok(Icmp6 { kind: head[0], code: head[1], rest: [head[4], head[5], head[6], head[7]], data: &p[8..], raw: p })
    }

    /// Errors are types 0 to 127 (RFC 4443 2.1).
    pub fn is_error(kind: u8) -> bool {
        kind < 128
    }

    pub fn ident(&self) -> u16 {
        u16::from_be_bytes([self.rest[0], self.rest[1]])
    }

    pub fn seq(&self) -> u16 {
        u16::from_be_bytes([self.rest[2], self.rest[3]])
    }
}

/// An ICMPv6 message from `src` to `dst`: type, code, the four bytes
/// after the checksum and the data, with its checksum.
pub fn icmp6(src: Ipv6, dst: Ipv6, kind: u8, code: u8, rest: [u8; 4], data: &[u8]) -> Vec<u8> {
    let mut m = Vec::with_capacity(8 + data.len());
    m.extend_from_slice(&[kind, code, 0, 0]);
    m.extend_from_slice(&rest);
    m.extend_from_slice(data);
    set_checksum(src, dst, &mut m);
    m
}

/// Puts the checksum into an ICMPv6 message (its bytes 2-3 zero before).
pub fn set_checksum(src: Ipv6, dst: Ipv6, m: &mut [u8]) {
    m[2] = 0;
    m[3] = 0;
    let c = finish(sum(m, pseudo_sum(src, dst, NH_ICMP6, m.len())));
    m[2..4].copy_from_slice(&c.to_be_bytes());
}

// ------------------------------------------------ neighbour discovery ----

pub const OPT_SOURCE_LL: u8 = 1;
pub const OPT_TARGET_LL: u8 = 2;
pub const OPT_PREFIX: u8 = 3;
pub const OPT_REDIRECTED: u8 = 4;
pub const OPT_MTU: u8 = 5;
pub const OPT_RDNSS: u8 = 25;

/// Most prefixes and DNS servers one advertisement is read for.
pub const MAX_PREFIXES: usize = 16;
pub const MAX_RDNSS: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PrefixInfo {
    pub prefix: Ipv6,
    pub len: u8,
    /// L: on-link; A: for autonomous address configuration.
    pub on_link: bool,
    pub autonomous: bool,
    /// Seconds; u32::MAX is infinity.
    pub valid: u32,
    pub preferred: u32,
}

/// The options of a neighbour discovery message (RFC 4861 4.6).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NdOptions<'a> {
    pub source_ll: Option<Mac>,
    pub target_ll: Option<Mac>,
    pub mtu: Option<u32>,
    pub prefixes: Vec<PrefixInfo>,
    /// DNS servers with their lifetime in seconds (RFC 8106).
    pub rdnss: Vec<(Ipv6, u32)>,
    /// A redirect's copy of the packet that drew it.
    pub redirected: Option<&'a [u8]>,
}

/// Parses options; None when one has a length of zero or runs past the
/// message (the whole message is then dropped, RFC 4861 4.6). Unknown
/// options are skipped; options beyond the limits are ignored.
pub fn nd_options(mut p: &[u8]) -> Option<NdOptions<'_>> {
    let mut o = NdOptions::default();
    while !p.is_empty() {
        let kind = *p.first()?;
        let units = usize::from(*p.get(1)?);
        if units == 0 || units * 8 > p.len() {
            return None;
        }
        let (opt, rest) = p.split_at(units * 8);
        p = rest;
        match (kind, units) {
            (OPT_SOURCE_LL, 1) => o.source_ll = opt[2..8].try_into().ok(),
            (OPT_TARGET_LL, 1) => o.target_ll = opt[2..8].try_into().ok(),
            (OPT_MTU, 1) => o.mtu = be32(opt, 4),
            (OPT_PREFIX, 4) if o.prefixes.len() < MAX_PREFIXES => o.prefixes.push(PrefixInfo {
                len: opt[2],
                on_link: opt[3] & 0x80 != 0,
                autonomous: opt[3] & 0x40 != 0,
                valid: be32(opt, 4)?,
                preferred: be32(opt, 8)?,
                prefix: ip6_at(opt, 16)?,
            }),
            (OPT_REDIRECTED, _) => o.redirected = Some(&opt[8..]),
            (OPT_RDNSS, n) if n >= 3 && n % 2 == 1 => {
                let life = be32(opt, 4)?;
                for k in 0..(n - 1) / 2 {
                    if o.rdnss.len() < MAX_RDNSS {
                        o.rdnss.push((ip6_at(opt, 8 + 16 * k)?, life));
                    }
                }
            }
            _ => {}
        }
    }
    Some(o)
}

/// A link-layer address option.
pub fn ll_option(kind: u8, mac: Mac) -> [u8; 8] {
    let mut o = [kind, 1, 0, 0, 0, 0, 0, 0];
    o[2..].copy_from_slice(&mac);
    o
}

/// Neighbour advertisement flags (the first of the four bytes after the
/// checksum).
pub const NA_ROUTER: u8 = 0x80;
pub const NA_SOLICITED: u8 = 0x40;
pub const NA_OVERRIDE: u8 = 0x20;

/// A router advertisement's fixed part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RouterAdvert {
    pub hop_limit: u8,
    pub managed: bool,
    pub other: bool,
    /// Seconds (0: not a default router).
    pub lifetime: u16,
    /// Milliseconds (0: unspecified).
    pub reachable: u32,
    pub retrans: u32,
}

impl RouterAdvert {
    /// From a message's `rest` and data; the options start 8 bytes into
    /// the data.
    pub fn parse(m: &Icmp6) -> Option<RouterAdvert> {
        Some(RouterAdvert {
            hop_limit: m.rest[0],
            managed: m.rest[1] & 0x80 != 0,
            other: m.rest[1] & 0x40 != 0,
            lifetime: u16::from_be_bytes([m.rest[2], m.rest[3]]),
            reachable: be32(m.data, 0)?,
            retrans: be32(m.data, 4)?,
        })
    }
}

// --------------------------------------------------------------- MLD ----

/// MLDv2 record types (RFC 3810 5.2.12).
pub const MODE_IS_EXCLUDE: u8 = 2;
pub const CHANGE_TO_INCLUDE: u8 = 3;
pub const CHANGE_TO_EXCLUDE: u8 = 4;

/// An MLDv2 report (without its checksum, which [`set_checksum`] adds):
/// one record of `kind` with no sources for each group.
pub fn mld2_report(records: &[(u8, Ipv6)]) -> Vec<u8> {
    let mut m = Vec::with_capacity(8 + 20 * records.len());
    m.extend_from_slice(&[MLD2_REPORT, 0, 0, 0, 0, 0]);
    m.extend_from_slice(&(records.len() as u16).to_be_bytes());
    for (kind, g) in records {
        m.extend_from_slice(&[*kind, 0, 0, 0]);
        m.extend_from_slice(&g.0);
    }
    m
}

/// A query: the multicast address asked about (unspecified: a general
/// query) and the most milliseconds to wait before answering.
pub fn mld_query(m: &Icmp6) -> Option<(Ipv6, u64)> {
    let group = ip6_at(m.data, 0)?;
    let code = u16::from_be_bytes([m.rest[0], m.rest[1]]);
    // MLDv2's Maximum Response Code (RFC 3810 5.1.3); MLDv1's is the
    // delay itself.
    let ms = if m.raw.len() >= 28 && code >= 0x8000 { u64::from((code & 0x0FFF) | 0x1000) << (((code >> 12) & 7) + 3) } else { u64::from(code) };
    Some((group, ms))
}

/// The hop-by-hop header MLD's messages carry: a Router Alert (value 0,
/// MLD) and two bytes of padding.
pub fn router_alert_header(next: u8) -> [u8; 8] {
    [next, 0, 5, 2, 0, 0, 1, 0]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(s: &str) -> Ipv6 {
        Ipv6::parse(s).unwrap()
    }

    fn header(next: u8, payload: &[u8]) -> Vec<u8> {
        let mut p = vec![0u8; HEADER];
        Header::new(a("2001:db8::1"), a("2001:db8::15"), next, 64, payload.len()).write(&mut p);
        p.extend_from_slice(payload);
        p
    }

    #[test]
    fn header_round_trip_and_rules() {
        let p = header(NH_UDP, &[1, 2, 3, 4, 5, 6, 7, 8]);
        let (h, payload) = Header::parse(&p).unwrap();
        assert_eq!((h.next, h.hop_limit, h.payload_len, payload.len()), (NH_UDP, 64, 8, 8));
        assert_eq!((h.src, h.dst), (a("2001:db8::1"), a("2001:db8::15")));
        let mut padded = p.clone();
        padded.extend_from_slice(&[0; 10]);
        assert_eq!(Header::parse(&padded).unwrap().1.len(), 8);
        assert_eq!(Header::parse(&p[..39]).err(), Some(HeaderError::TooShort));
        assert_eq!(Header::parse(&p[..47]).err(), Some(HeaderError::PayloadLength));
        let mut v = p.clone();
        v[0] = 0x45;
        assert_eq!(Header::parse(&v).err(), Some(HeaderError::Version));
        let mut jumbo = header(NH_HOP, &[]);
        jumbo.extend_from_slice(&[0; 8]);
        assert_eq!(Header::parse(&jumbo).err(), Some(HeaderError::PayloadLength));
    }

    /// An options header (hop-by-hop or destination) naming `next`.
    fn opts(next: u8, options: &[u8]) -> Vec<u8> {
        let mut h = vec![next, 0];
        h.extend_from_slice(options);
        while h.len() % 8 != 0 {
            h.push(0);
        }
        h[1] = (h.len() / 8 - 1) as u8;
        h
    }

    fn udp8() -> Vec<u8> {
        vec![0; 8]
    }

    #[test]
    fn chains_are_walked() {
        // No extension headers.
        assert_eq!(walk(NH_UDP, &udp8(), false), Ok(Chain { proto: NH_UDP, offset: 0, frag: None, router_alert: false, headers: 0, named: 6 }));
        // Hop-by-hop with a Router Alert, then destination options with
        // PadN, then ICMPv6.
        let mut p = opts(NH_DSTOPTS, &[5, 2, 0, 0, 1, 0]);
        p.extend(opts(NH_ICMP6, &[1, 4, 0, 0, 0, 0]));
        p.extend([0; 8]);
        let c = walk(NH_HOP, &p, true).unwrap();
        assert_eq!((c.proto, c.offset, c.router_alert, c.headers, c.named), (NH_ICMP6, 16, true, 2, 48));
        // A routing header with no segments left is passed over.
        let mut r = vec![NH_UDP, 0, 0, 0, 0, 0, 0, 0];
        r.extend(udp8());
        assert_eq!(walk(NH_ROUTING, &r, false).unwrap().proto, NH_UDP);
        // No next header.
        assert_eq!(walk(NH_NONE, &[], false).unwrap().proto, NH_NONE);
    }

    #[test]
    fn hostile_chains_are_refused() {
        let problem = |code, pointer| Err(ChainError::Problem { code, pointer, multicast_too: false });
        // Hop-by-hop after another header: unrecognised next header,
        // pointing at the field that named it.
        let mut p = opts(NH_HOP, &[]);
        p.extend(opts(NH_UDP, &[]));
        assert_eq!(walk(NH_DSTOPTS, &p, false), problem(PP_NEXT_HEADER, 40));
        // Type 0 routing header with segments left (RFC 5095), and an
        // unknown type with segments left: pointing at the type.
        for kind in [0u8, 77] {
            let r = [NH_UDP, 0, kind, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
            assert_eq!(walk(NH_ROUTING, &r, false), problem(PP_HEADER, 42), "type {kind}");
        }
        // Unknown options by their two high bits.
        let with = |kind: u8| opts(NH_UDP, &[kind, 2, 0, 0]);
        assert!(walk(NH_DSTOPTS, &[with(0x1E), udp8()].concat(), false).is_ok());
        assert_eq!(walk(NH_DSTOPTS, &[with(0x5E), udp8()].concat(), false), Err(ChainError::Discard));
        assert_eq!(walk(NH_DSTOPTS, &[with(0x9E), udp8()].concat(), true), Err(ChainError::Problem { code: PP_OPTION, pointer: 42, multicast_too: true }));
        assert_eq!(walk(NH_DSTOPTS, &[with(0xDE), udp8()].concat(), false), problem(PP_OPTION, 42));
        assert_eq!(walk(NH_DSTOPTS, &[with(0xDE), udp8()].concat(), true), Err(ChainError::Discard));
        // An option running past its header, and a lone option type at
        // its end.
        let mut long = opts(NH_UDP, &[0x1E, 9, 0, 0]);
        long.extend(udp8());
        assert_eq!(walk(NH_DSTOPTS, &long, false), problem(PP_HEADER, 43));
        let lone = [NH_UDP, 0, 1, 2, 0, 0, 0, 0x1E];
        assert_eq!(walk(NH_DSTOPTS, &lone, false), problem(PP_HEADER, 47));
        // A header beyond the packet.
        assert_eq!(walk(NH_DSTOPTS, &[NH_UDP, 3, 0, 0, 0, 0, 0, 0], false), Err(ChainError::Truncated));
        assert_eq!(walk(NH_DSTOPTS, &[NH_UDP], false), Err(ChainError::Truncated));
        assert_eq!(walk(NH_FRAGMENT, &[NH_UDP, 0, 0, 0], false), Err(ChainError::Truncated));
        // Nine headers are one too many; eight pass.
        let chain = |n: usize| {
            let mut p = Vec::new();
            for k in 0..n {
                p.extend(opts(if k + 1 == n { NH_UDP } else { NH_DSTOPTS }, &[]));
            }
            p.extend(udp8());
            p
        };
        assert!(walk(NH_DSTOPTS, &chain(8), false).is_ok());
        assert_eq!(walk(NH_DSTOPTS, &chain(9), false), Err(ChainError::TooMany));
        // A chain that loops through every kind and ends nowhere is
        // bounded by the limit too.
        let mut many = Vec::new();
        for _ in 0..100 {
            many.extend(opts(NH_DSTOPTS, &[]));
        }
        assert_eq!(walk(NH_DSTOPTS, &many, false), Err(ChainError::TooMany));
    }

    fn frag_header(next: u8, offset: usize, more: bool, id: u32) -> Vec<u8> {
        let w = ((offset / 8) as u16 * 8) | u16::from(more);
        let mut f = vec![next, 0];
        f.extend(w.to_be_bytes());
        f.extend(id.to_be_bytes());
        f
    }

    #[test]
    fn fragments_and_rfc_7112() {
        // A first fragment with the UDP header: found.
        let p = [frag_header(NH_UDP, 0, true, 9), udp8()].concat();
        let c = walk(NH_FRAGMENT, &p, false).unwrap();
        assert_eq!(c.frag, Some(Frag { at: 0, next: NH_UDP, offset: 0, more: true, id: 9 }));
        assert_eq!((c.proto, c.offset), (NH_UDP, 8));
        // A later fragment: its data is not walked.
        let p = [frag_header(NH_DSTOPTS, 8, false, 9), vec![0xFF; 8]].concat();
        let c = walk(NH_FRAGMENT, &p, false).unwrap();
        assert_eq!((c.frag.unwrap().offset, c.offset), (8, 8));
        // An atomic fragment is a whole packet.
        let p = [frag_header(NH_UDP, 0, false, 9), udp8()].concat();
        assert_eq!(walk(NH_FRAGMENT, &p, false).unwrap().frag, None);
        // A first fragment that stops inside the chain, or inside the
        // upper-layer header: RFC 7112's code 3.
        let incomplete = Err(ChainError::Problem { code: PP_INCOMPLETE_CHAIN, pointer: 0, multicast_too: false });
        let p = [frag_header(NH_DSTOPTS, 0, true, 9), vec![NH_UDP, 1, 0, 0, 0, 0, 0, 0]].concat();
        assert_eq!(walk(NH_FRAGMENT, &p, false), incomplete);
        let p = [frag_header(NH_UDP, 0, true, 9), vec![0; 4]].concat();
        assert_eq!(walk(NH_FRAGMENT, &p, false), incomplete);
        let p = [frag_header(NH_TCP, 0, true, 9), vec![0; 16]].concat();
        assert_eq!(walk(NH_FRAGMENT, &p, false), incomplete);
        // Two fragment headers.
        let p = [frag_header(NH_FRAGMENT, 0, true, 9), frag_header(NH_UDP, 0, true, 10), udp8()].concat();
        assert!(matches!(walk(NH_FRAGMENT, &p, false), Err(ChainError::Problem { code: PP_HEADER, .. })));
    }

    #[test]
    fn icmp6_checksums_and_nd_options() {
        let (s, d) = (a("fe80::1"), a("ff02::1"));
        let m = icmp6(s, d, ECHO_REQUEST, 0, [0, 1, 0, 2], b"ping");
        let p = Icmp6::parse(&m, s, d).unwrap();
        assert_eq!((p.kind, p.ident(), p.seq(), p.data), (ECHO_REQUEST, 1, 2, &b"ping"[..]));
        assert_eq!(Icmp6::parse(&m, s, a("ff02::2")).err(), Some(IcmpError::Checksum));
        assert_eq!(Icmp6::parse(&m[..7], s, d).err(), Some(IcmpError::TooShort));

        let mut o = ll_option(OPT_SOURCE_LL, [2, 0, 0, 0, 0, 1]).to_vec();
        o.extend_from_slice(&[OPT_MTU, 1, 0, 0, 0, 0, 0x05, 0x00]);
        let mut pi = vec![OPT_PREFIX, 4, 64, 0xC0];
        pi.extend(3600u32.to_be_bytes());
        pi.extend(1800u32.to_be_bytes());
        pi.extend([0; 4]);
        pi.extend(a("2001:db8:1::").0);
        o.extend(&pi);
        let mut r = vec![OPT_RDNSS, 5, 0, 0];
        r.extend(600u32.to_be_bytes());
        r.extend(a("2001:db8::53").0);
        r.extend(a("2001:db8::54").0);
        o.extend(&r);
        o.extend_from_slice(&[200, 1, 0, 0, 0, 0, 0, 0]);
        let n = nd_options(&o).unwrap();
        assert_eq!(n.source_ll, Some([2, 0, 0, 0, 0, 1]));
        assert_eq!(n.mtu, Some(1280));
        assert_eq!(n.prefixes, [PrefixInfo { prefix: a("2001:db8:1::"), len: 64, on_link: true, autonomous: true, valid: 3600, preferred: 1800 }]);
        assert_eq!(n.rdnss, [(a("2001:db8::53"), 600), (a("2001:db8::54"), 600)]);
        // A zero length, or one past the end, refuses the message.
        assert_eq!(nd_options(&[1, 0, 0, 0, 0, 0, 0, 0]), None);
        assert_eq!(nd_options(&[1, 2, 0, 0, 0, 0, 0, 0]), None);
        assert_eq!(nd_options(&[1]), None);
        // An RDNSS option of an even length is ignored.
        assert!(nd_options(&[25, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]).unwrap().rdnss.is_empty());
    }

    #[test]
    fn mld_codes() {
        let (s, d) = (a("fe80::1"), Ipv6::ALL_NODES);
        // MLDv1: the delay itself.
        let q1 = icmp6(s, d, MLD_QUERY, 0, [0x27, 0x10, 0, 0], &[0; 16]);
        assert_eq!(mld_query(&Icmp6::parse(&q1, s, d).unwrap()), Some((Ipv6::UNSPECIFIED, 10_000)));
        // MLDv2's exponent form: 0x8000 | exp 0 | mant 0 = 0x1000 << 3.
        let q2 = icmp6(s, d, MLD_QUERY, 0, [0x80, 0x00, 0, 0], &[0; 20]);
        assert_eq!(mld_query(&Icmp6::parse(&q2, s, d).unwrap()), Some((Ipv6::UNSPECIFIED, 0x1000 << 3)));
        let r = mld2_report(&[(CHANGE_TO_EXCLUDE, a("ff02::1:ff00:15"))]);
        assert_eq!(r.len(), 28);
        assert_eq!(&r[6..8], &[0, 1]);
        assert_eq!(r[8], CHANGE_TO_EXCLUDE);
    }
}
