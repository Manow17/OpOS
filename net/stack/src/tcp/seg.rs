//! TCP's segment format (RFC 9293 3.1): the header, its options and the
//! checksum over the pseudo-header, and sequence-number arithmetic
//! (comparisons modulo 2^32, RFC 9293 3.4).
//!
//! The parser takes its input as hostile: the data offset must lie within
//! the segment, options are walked within the header (a length under two
//! or past the end drops the segment, as do known options of the wrong
//! length), ports of zero are refused. SACK blocks (RFC 2018) are read up
//! to four, their length a multiple of eight plus two.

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

/// SACK blocks a segment carries at most (RFC 2018: four fit in the
/// option space, three beside timestamps).
pub const MAX_SACK: usize = 4;

/// The options of a segment: the MSS (RFC 9293 3.7.1), the window scale
/// and timestamps (RFC 7323), SACK-permitted and SACK blocks (RFC 2018).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub mss: Option<u16>,
    pub wscale: Option<u8>,
    pub sack_ok: bool,
    /// (TSval, TSecr).
    pub timestamp: Option<(u32, u32)>,
    /// SACK blocks: `sack[..sack_n]`, each (left edge, right edge).
    pub sack: [(u32, u32); MAX_SACK],
    pub sack_n: u8,
}

impl Options {
    pub fn sack_blocks(&self) -> &[(u32, u32)] {
        &self.sack[..usize::from(self.sack_n).min(MAX_SACK)]
    }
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
                IpAddr::V6(v) => v.0,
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
                    OPT_SACK if len >= 10 && (len - 2) % 8 == 0 && (len - 2) / 8 <= MAX_SACK => {
                        let n = (len - 2) / 8;
                        for k in 0..n {
                            opts.sack[k] = (be32(body, 8 * k), be32(body, 8 * k + 4));
                        }
                        opts.sack_n = n as u8;
                    }
                    OPT_MSS | OPT_WSCALE | OPT_SACK_OK | OPT_TIMESTAMP | OPT_SACK => return Err(SegError::BadOption),
                    // Unknown kinds are skipped.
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
        Segment::parse_checked(p, src, dst, false)
    }

    /// [`parse`](Self::parse), without summing the segment again when
    /// `verified` (the network device checked its checksum, or it came
    /// over the loopback interface).
    pub fn parse_checked(p: &'a [u8], src: IpAddr, dst: IpAddr, verified: bool) -> Result<Segment<'a>, SegError> {
        if p.len() < HEADER {
            return Err(SegError::TooShort);
        }
        let off = usize::from(p[12] >> 4) * 4;
        if off < HEADER || off > p.len() {
            return Err(SegError::Offset);
        }
        if !verified && finish(sum(p, pseudo(src, dst, p.len()))) != 0 {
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

/// The header of a segment to send. Options are written in this order,
/// each word-aligned with NOPs as Windows lays them out: MSS, window scale,
/// SACK-permitted, timestamps, SACK blocks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Header {
    pub src_port: u16,
    pub dst_port: u16,
    pub seq: u32,
    pub ack: u32,
    pub flags: u8,
    pub window: u16,
    /// Sent on SYNs (RFC 9293 3.7.1).
    pub mss: Option<u16>,
    /// Our shift (RFC 7323 2), on SYNs.
    pub wscale: Option<u8>,
    /// SACK-permitted (RFC 2018 2), on SYNs.
    pub sack_ok: bool,
    /// (TSval, TSecr) (RFC 7323 3).
    pub ts: Option<(u32, u32)>,
    /// SACK blocks: `sack[..sack_n]`.
    pub sack: [(u32, u32); MAX_SACK],
    pub sack_n: u8,
}

impl Header {
    /// The length of the options (a multiple of four).
    pub fn options_len(&self) -> usize {
        let mut n = 0;
        if self.mss.is_some() {
            n += 4;
        }
        if self.wscale.is_some() {
            n += 4;
        }
        // SACK-permitted and timestamps share a word's padding.
        n += if self.ts.is_some() { 12 } else { 4 * usize::from(self.sack_ok) };
        if self.sack_n > 0 {
            n += 4 + 8 * usize::from(self.sack_n).min(MAX_SACK);
        }
        n
    }

    pub fn len(&self) -> usize {
        HEADER + self.options_len()
    }

    pub fn is_empty(&self) -> bool {
        false
    }

    fn write_options(&self, o: &mut [u8]) {
        let mut at = 0;
        let mut put = |b: &[u8]| {
            o[at..at + b.len()].copy_from_slice(b);
            at += b.len();
        };
        if let Some(m) = self.mss {
            let m = m.to_be_bytes();
            put(&[OPT_MSS, 4, m[0], m[1]]);
        }
        if let Some(s) = self.wscale {
            put(&[OPT_NOP, OPT_WSCALE, 3, s]);
        }
        match (self.sack_ok, self.ts) {
            (true, Some(_)) => put(&[OPT_SACK_OK, 2]),
            (true, None) => put(&[OPT_NOP, OPT_NOP, OPT_SACK_OK, 2]),
            (false, Some(_)) => put(&[OPT_NOP, OPT_NOP]),
            (false, None) => {}
        }
        if let Some((v, e)) = self.ts {
            put(&[OPT_TIMESTAMP, 10]);
            put(&v.to_be_bytes());
            put(&e.to_be_bytes());
        }
        let n = usize::from(self.sack_n).min(MAX_SACK);
        if n > 0 {
            put(&[OPT_NOP, OPT_NOP, OPT_SACK, (2 + 8 * n) as u8]);
            for &(l, r) in &self.sack[..n] {
                put(&l.to_be_bytes());
                put(&r.to_be_bytes());
            }
        }
    }

    /// Writes the header into `out`, which is `self.len()` bytes long,
    /// with its checksum over `data` (`csum`), or with the sum of the
    /// pseudo-header alone for a device to finish (`!csum`).
    pub fn write_with(&self, out: &mut [u8], src: IpAddr, dst: IpAddr, data: &[u8], csum: bool) {
        let hl = self.len();
        out[0..2].copy_from_slice(&self.src_port.to_be_bytes());
        out[2..4].copy_from_slice(&self.dst_port.to_be_bytes());
        out[4..8].copy_from_slice(&self.seq.to_be_bytes());
        out[8..12].copy_from_slice(&self.ack.to_be_bytes());
        out[12] = ((hl / 4) as u8) << 4;
        out[13] = self.flags;
        out[14..16].copy_from_slice(&self.window.to_be_bytes());
        out[16..20].fill(0);
        self.write_options(&mut out[HEADER..hl]);
        let p = pseudo(src, dst, hl + data.len());
        let c = if csum { finish(sum(data, sum(&out[..hl], p))) } else { !finish(p) };
        out[16..18].copy_from_slice(&c.to_be_bytes());
    }

    /// Writes the header with its checksum over `data`.
    pub fn write(&self, out: &mut [u8], src: IpAddr, dst: IpAddr, data: &[u8]) {
        self.write_with(out, src, dst, data, true);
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
        let h = Header { src_port: 80, dst_port: 49152, seq: 0x1234_5678, ack: 0x9ABC_DEF0, flags: SYN | ACK, window: 65535, mss: Some(1460), ..Header::default() };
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
        let h = Header { src_port: 1, dst_port: 2, seq: 0, ack: 0, flags: ACK, window: 0, ..Header::default() };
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
        assert_eq!(o, Options { mss: Some(1460), wscale: Some(7), sack_ok: true, timestamp: Some((1, 2)), ..Options::default() });
        // Unknown kinds are skipped; an end stops the walk.
        assert_eq!(with_options(&[30, 3, 9, 0, 2, 0]).unwrap(), Options::default());
        // SACK blocks: one to four, eight bytes each.
        let o = with_options(&[1, 1, 5, 18, 0, 0, 0, 10, 0, 0, 0, 20, 0, 0, 0, 30, 0, 0, 0, 40]).unwrap();
        assert_eq!(o.sack_blocks(), &[(10, 20), (30, 40)]);
        for bad in [&[2u8, 0][..], &[2, 1], &[2, 9, 0, 0], &[2, 3, 1], &[3, 4, 1, 1], &[4, 3, 0], &[8, 9, 0, 0, 0, 0, 0, 0, 0], &[30], &[5, 2], &[5, 9, 0, 0, 0, 0, 0, 0, 0], &[5, 11, 0, 0, 0, 0, 0, 0, 0, 0, 0]] {
            assert_eq!(with_options(bad).err(), Some(SegError::BadOption), "{bad:?}");
        }
    }

    #[test]
    fn options_are_written_word_aligned_as_windows_lays_them_out() {
        // A SYN: MSS, NOP, window scale, NOP, NOP, SACK-permitted.
        let syn = Header { src_port: 1, dst_port: 2, flags: SYN, mss: Some(1460), wscale: Some(8), sack_ok: true, ..Header::default() };
        let b = seg(&syn, &[]);
        assert_eq!(&b[20..], &[2, 4, 5, 0xB4, 1, 3, 3, 8, 1, 1, 4, 2]);
        // A SYN-ACK answering timestamps: SACK-permitted beside them.
        let sa = Header { flags: SYN | ACK, ts: Some((7, 9)), ..syn };
        let b = seg(&sa, &[]);
        assert_eq!(&b[20..], &[2, 4, 5, 0xB4, 1, 3, 3, 8, 4, 2, 8, 10, 0, 0, 0, 7, 0, 0, 0, 9]);
        let o = Segment::parse(&b, S, D).unwrap().opts;
        assert_eq!((o.mss, o.wscale, o.sack_ok, o.timestamp), (Some(1460), Some(8), true, Some((7, 9))));
        // Timestamps and three SACK blocks fill the forty bytes.
        let mut a = Header { src_port: 1, dst_port: 2, flags: ACK, ts: Some((1, 2)), sack_n: 3, ..Header::default() };
        a.sack[..3].copy_from_slice(&[(10, 20), (30, 40), (50, 60)]);
        assert_eq!(a.len(), MAX_HEADER);
        let b = seg(&a, b"x");
        let s = Segment::parse(&b, S, D).unwrap();
        assert_eq!((s.opts.timestamp, s.opts.sack_blocks(), s.data), (Some((1, 2)), &[(10, 20), (30, 40), (50, 60)][..], &b"x"[..]));
        // The pseudo-header's sum alone, for a device to finish.
        let mut part = vec![0u8; a.len() + 1];
        let (hd, body) = part.split_at_mut(a.len());
        body[0] = b'x';
        a.write_with(hd, S, D, body, false);
        let field = u16::from_be_bytes([part[16], part[17]]);
        assert_eq!(field, !finish(pseudo(S, D, part.len())));
        part[16] = 0;
        part[17] = 0;
        let c = finish(sum(&part, pseudo(S, D, part.len())));
        assert_eq!(&b[16..18], &c.to_be_bytes());
    }

    #[test]
    fn malformed_headers() {
        let h = Header { src_port: 80, dst_port: 81, seq: 1, ack: 2, flags: ACK, window: 3, ..Header::default() };
        let b = seg(&h, b"data");
        assert_eq!(Segment::parse(&b[..19], S, D).err(), Some(SegError::TooShort));
        let mut off = b.clone();
        off[12] = 4 << 4;
        assert_eq!(Segment::parse(&off, S, D).err(), Some(SegError::Offset));
        off[12] = 7 << 4;
        assert_eq!(Segment::parse(&off[..24], S, D).err(), Some(SegError::Offset));
        let zero = seg(&Header { src_port: 0, ..h }, &[]);
        assert_eq!(Segment::parse(&zero, S, D).err(), Some(SegError::Port));
        // A checksum the device verified is not summed again.
        let mut bad = b.clone();
        bad[21] ^= 1;
        assert_eq!(Segment::parse(&bad, S, D).err(), Some(SegError::Checksum));
        assert!(Segment::parse_checked(&bad, S, D, true).is_ok());
    }
}
