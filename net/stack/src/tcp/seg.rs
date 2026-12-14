//! TCP's segment format (RFC 9293 3.1): the header, its options and the
//! checksum over the pseudo-header, and sequence-number arithmetic
//! (comparisons modulo 2^32, RFC 9293 3.4).
//!
//! The parser takes its input as hostile: the data offset must lie within
//! the segment, options are walked within the header (a length under two
//! or past the end drops the segment, as do known options of the wrong
//! length), ports of zero are refused.

use crate::addr::IpAddr;
use crate::wire::{finish, pseudo_sum, sum};

pub const PROTO_TCP: u8 = 6;
pub const HEADER: usize = 20;
/// The longest header (data offset 15).
pub const MAX_HEADER: usize = 60;

pub const FIN: u8 = 0x01;
pub const SYN: u8 = 0x02;
pub const RST: u8 = 0x04;
pub const PSH: u8 = 0x08;
pub const ACK: u8 = 0x10;
pub const URG: u8 = 0x20;

/// The option kinds this stack reads (RFC 9293 3.2; RFC 7323; RFC 2018).
pub const OPT_END: u8 = 0;
pub const OPT_NOP: u8 = 1;
pub const OPT_MSS: u8 = 2;
pub const OPT_WSCALE: u8 = 3;
pub const OPT_SACK_OK: u8 = 4;
pub const OPT_SACK: u8 = 5;
pub const OPT_TIMESTAMP: u8 = 8;

// ------------------------------------------------- sequence numbers ----

/// `a < b` in sequence space.
pub fn lt(a: u32, b: u32) -> bool {
    (a.wrapping_sub(b) as i32) < 0
}

pub fn le(a: u32, b: u32) -> bool {
    (a.wrapping_sub(b) as i32) <= 0
}

pub fn gt(a: u32, b: u32) -> bool {
    lt(b, a)
}

pub fn ge(a: u32, b: u32) -> bool {
    le(b, a)
}

/// `lo <= x < hi` in sequence space (an empty range holds nothing).
pub fn within(lo: u32, x: u32, hi: u32) -> bool {
    le(lo, x) && lt(x, hi)
}

// ---------------------------------------------------------- options ----

/// The options of a segment. Only the MSS is acted on in piece 3; window
/// scaling, SACK and timestamps are read (and ignored) until piece 4.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub mss: Option<u16>,
    pub wscale: Option<u8>,
    pub sack_ok: bool,
    pub timestamp: Option<(u32, u32)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SegError {
    /// Shorter than a header.
    TooShort,
    /// A data offset under five words or beyond the segment.
    Offset,
    Checksum,
    /// An option whose length is wrong.
    BadOption,
    /// A port of zero.
    Port,
}

/// A received segment, borrowed from the datagram.
#[derive(Clone, Copy, Debug)]
pub struct Segment<'a> {
    pub src_port: u16,
    pub dst_port: u16,
    pub seq: u32,
    pub ack: u32,
    pub flags: u8,
    pub window: u16,
    pub urgent: u16,
    pub opts: Options,
    pub data: &'a [u8],
}

impl Segment<'_> {
    pub fn has(&self, f: u8) -> bool {
        self.flags & f != 0
    }

    /// The sequence space it occupies: its data, a SYN and a FIN.
    pub fn len(&self) -> u32 {
        self.data.len() as u32 + u32::from(self.has(SYN)) + u32::from(self.has(FIN))
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

fn be16(b: &[u8], at: usize) -> u16 {
    u16::from_be_bytes([b[at], b[at + 1]])
}

fn be32(b: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// The ones'-complement sum of the pseudo-header for either family (RFC
/// 9293 3.1 for IPv4, RFC 8200 8.1 for IPv6).
pub fn pseudo(src: IpAddr, dst: IpAddr, len: usize) -> u32 {
    match (src, dst) {
        (IpAddr::V4(s), IpAddr::V4(d)) => pseudo_sum(s, d, PROTO_TCP, len),
        _ => {
            let bytes = |a: IpAddr| match a {
                IpAddr::V4(v) => {
                    // An IPv4-mapped address (only reached by a caller's
                    // mistake: the families always match on the wire).
                    let mut m = [0u8; 16];
                    m[10] = 0xFF;
                    m[11] = 0xFF;
                    m[12..].copy_from_slice(&v.0);
                    m
                }
                IpAddr::V6(v) => v,
            };
            let mut acc = sum(&bytes(src), 0);
            acc = sum(&bytes(dst), acc);
            acc = sum(&(len as u32).to_be_bytes(), acc);
            acc + u32::from(PROTO_TCP)
        }
    }
}

fn parse_options(o: &[u8]) -> Result<Options, SegError> {
    let mut opts = Options::default();
    let mut at = 0;
    while let Some(&kind) = o.get(at) {
        match kind {
            OPT_END => break,
            OPT_NOP => at += 1,
            _ => {
                let len = usize::from(*o.get(at + 1).ok_or(SegError::BadOption)?);
                if len < 2 || at + len > o.len() {
                    return Err(SegError::BadOption);
                }
                let body = &o[at + 2..at + len];
                match kind {
                    OPT_MSS if len == 4 => opts.mss = Some(be16(body, 0)),
                    OPT_WSCALE if len == 3 => opts.wscale = Some(body[0]),
                    OPT_SACK_OK if len == 2 => opts.sack_ok = true,
                    OPT_TIMESTAMP if len == 10 => opts.timestamp = Some((be32(body, 0), be32(body, 4))),
                    OPT_MSS | OPT_WSCALE | OPT_SACK_OK | OPT_TIMESTAMP => return Err(SegError::BadOption),
                    // SACK blocks (piece 4) and unknown kinds are skipped.
                    _ => {}
                }
                at += len;
            }
        }
    }
    Ok(opts)
}

impl<'a> Segment<'a> {
    /// Checks the header and the checksum of the TCP segment `p` that came
    /// from `src` to `dst`.
    pub fn parse(p: &'a [u8], src: IpAddr, dst: IpAddr) -> Result<Segment<'a>, SegError> {
        if p.len() < HEADER {
            return Err(SegError::TooShort);
        }
        let off = usize::from(p[12] >> 4) * 4;
        if off < HEADER || off > p.len() {
            return Err(SegError::Offset);
        }
        if finish(sum(p, pseudo(src, dst, p.len()))) != 0 {
            return Err(SegError::Checksum);
        }
        let (src_port, dst_port) = (be16(p, 0), be16(p, 2));
        if src_port == 0 || dst_port == 0 {
            return Err(SegError::Port);
        }
        let opts = parse_options(&p[HEADER..off])?;
        Ok(Segment { src_port, dst_port, seq: be32(p, 4), ack: be32(p, 8), flags: p[13], window: be16(p, 14), urgent: be16(p, 18), opts, data: &p[off..] })
    }
}

// ----------------------------------------------------------- output ----

/// The header of a segment to send.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub src_port: u16,
    pub dst_port: u16,
    pub seq: u32,
    pub ack: u32,
    pub flags: u8,
    pub window: u16,
    /// Sent on SYNs (RFC 9293 3.7.1).
    pub mss: Option<u16>,
}

impl Header {
    pub fn len(&self) -> usize {
        HEADER + if self.mss.is_some() { 4 } else { 0 }
    }

    pub fn is_empty(&self) -> bool {
        false
    }

    /// Writes the header (with its checksum over `data`) into `out`, which
    /// is `self.len()` bytes long.
    pub fn write(&self, out: &mut [u8], src: IpAddr, dst: IpAddr, data: &[u8]) {
        let hl = self.len();
        out[0..2].copy_from_slice(&self.src_port.to_be_bytes());
        out[2..4].copy_from_slice(&self.dst_port.to_be_bytes());
        out[4..8].copy_from_slice(&self.seq.to_be_bytes());
        out[8..12].copy_from_slice(&self.ack.to_be_bytes());
        out[12] = ((hl / 4) as u8) << 4;
        out[13] = self.flags;
        out[14..16].copy_from_slice(&self.window.to_be_bytes());
        out[16..20].fill(0);
        if let Some(m) = self.mss {
            out[20] = OPT_MSS;
            out[21] = 4;
            out[22..24].copy_from_slice(&m.to_be_bytes());
        }
        let c = finish(sum(data, sum(&out[..hl], pseudo(src, dst, hl + data.len()))));
        out[16..18].copy_from_slice(&c.to_be_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::addr::Ipv4;

    const S: IpAddr = IpAddr::V4(Ipv4::new(192, 0, 2, 1));
    const D: IpAddr = IpAddr::V4(Ipv4::new(192, 0, 2, 15));

    fn seg(h: &Header, data: &[u8]) -> Vec<u8> {
        let mut b = vec![0u8; h.len() + data.len()];
        b[h.len()..].copy_from_slice(data);
        let (hd, body) = b.split_at_mut(h.len());
        h.write(hd, S, D, body);
        b
    }

    #[test]
    fn sequence_arithmetic_wraps() {
        assert!(lt(0xFFFF_FFF0, 5) && gt(5, 0xFFFF_FFF0));
        assert!(le(7, 7) && ge(7, 7) && !lt(7, 7));
        assert!(within(0xFFFF_FFFF, 0, 1) && !within(1, 1, 1));
        assert!(lt(0, 0x7FFF_FFFF) && !lt(0, 0x8000_0001));
    }

    #[test]
    fn header_round_trip() {
        let h = Header { src_port: 80, dst_port: 49152, seq: 0x1234_5678, ack: 0x9ABC_DEF0, flags: SYN | ACK, window: 65535, mss: Some(1460) };
        let b = seg(&h, b"hi");
        let s = Segment::parse(&b, S, D).unwrap();
        assert_eq!((s.src_port, s.dst_port, s.seq, s.ack, s.flags, s.window, s.opts.mss, s.data), (80, 49152, 0x1234_5678, 0x9ABC_DEF0, SYN | ACK, 65535, Some(1460), &b"hi"[..]));
        assert_eq!(s.len(), 3);
        // The checksum covers the pseudo-header.
        assert_eq!(Segment::parse(&b, S, IpAddr::V4(Ipv4::new(192, 0, 2, 16))).err(), Some(SegError::Checksum));
        let mut bad = b.clone();
        bad[25] ^= 1;
        assert_eq!(Segment::parse(&bad, S, D).err(), Some(SegError::Checksum));
    }

    fn with_options(o: &[u8]) -> Result<Options, SegError> {
        let h = Header { src_port: 1, dst_port: 2, seq: 0, ack: 0, flags: ACK, window: 0, mss: None };
        let mut b = seg(&h, &[]);
        let pad = (4 - o.len() % 4) % 4;
        b.extend_from_slice(o);
        b.extend(core::iter::repeat_n(0, pad));
        b[12] = (((HEADER + o.len() + pad) / 4) as u8) << 4;
        b[16] = 0;
        b[17] = 0;
        let c = finish(sum(&b, pseudo(S, D, b.len())));
        b[16..18].copy_from_slice(&c.to_be_bytes());
        Segment::parse(&b, S, D).map(|s| s.opts)
    }

    #[test]
    fn options_are_walked_within_the_header() {
        let o = with_options(&[1, 1, 2, 4, 0x05, 0xB4, 3, 3, 7, 4, 2, 8, 10, 0, 0, 0, 1, 0, 0, 0, 2]).unwrap();
        assert_eq!(o, Options { mss: Some(1460), wscale: Some(7), sack_ok: true, timestamp: Some((1, 2)) });
        // Unknown kinds are skipped; an end stops the walk.
        assert_eq!(with_options(&[30, 3, 9, 0, 2, 0]).unwrap(), Options::default());
        for bad in [&[2u8, 0][..], &[2, 1], &[2, 9, 0, 0], &[2, 3, 1], &[3, 4, 1, 1], &[4, 3, 0], &[8, 9, 0, 0, 0, 0, 0, 0, 0], &[30]] {
            assert_eq!(with_options(bad).err(), Some(SegError::BadOption), "{bad:?}");
        }
    }

    #[test]
    fn malformed_headers() {
        let h = Header { src_port: 80, dst_port: 81, seq: 1, ack: 2, flags: ACK, window: 3, mss: None };
        let b = seg(&h, b"data");
        assert_eq!(Segment::parse(&b[..19], S, D).err(), Some(SegError::TooShort));
        let mut off = b.clone();
        off[12] = 4 << 4;
        assert_eq!(Segment::parse(&off, S, D).err(), Some(SegError::Offset));
        off[12] = 7 << 4;
        assert_eq!(Segment::parse(&off[..24], S, D).err(), Some(SegError::Offset));
        let zero = seg(&Header { src_port: 0, ..h }, &[]);
        assert_eq!(Segment::parse(&zero, S, D).err(), Some(SegError::Port));
    }
}
