//! The peer's own encoders and decoders, written apart from the kernel's
//! code: QEMU's stream framing, Ethernet II headers, and the test pattern
//! both sides compute (the kernel's tests have their own copy of it).
//!
//! **Stream framing.** QEMU's `-netdev stream` (and `-netdev socket`)
//! carries each Ethernet frame (without its frame check sequence) after its
//! length as four big-endian bytes.

/// Longest frame the peer accepts from QEMU (a standard frame is at most
/// 1514 bytes; anything far beyond is a broken stream, not a frame).
pub const MAX_STREAM_FRAME: usize = 9216;
/// Ethernet II header length.
pub const HEADER: usize = 14;
/// The longest standard frame (1500 bytes of payload).
pub const MAX_FRAME: usize = 1514;
/// Frames shorter than this arrive padded with zeros to it.
pub const MIN_TX_FRAME: usize = 60;
/// The EtherType of test frames: IEEE 802 "local experimental 1".
pub const ETHERTYPE_TEST: u16 = 0x88B5;

/// The guest's address (given to QEMU's device with `mac=`).
pub const GUEST_MAC: [u8; 6] = [0x52, 0x54, 0x00, 0x12, 0x34, 0x56];
/// The peer's own address (locally administered).
pub const PEER_MAC: [u8; 6] = [0x02, 0x00, 0x5E, 0x00, 0x00, 0x01];

/// `frame` with its length in front, as QEMU's stream expects.
pub fn encode(frame: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(frame.len() + 4);
    out.extend_from_slice(&(frame.len() as u32).to_be_bytes());
    out.extend_from_slice(frame);
    out
}

#[derive(Debug, PartialEq, Eq)]
pub enum FramingError {
    /// A length of zero, or larger than [`MAX_STREAM_FRAME`].
    BadLength(u32),
}

/// Takes the stream's bytes as they come (any pieces) and gives back whole
/// frames.
#[derive(Default)]
pub struct Decoder {
    buf: Vec<u8>,
    start: usize,
}

impl Decoder {
    pub fn push(&mut self, bytes: &[u8]) {
        // Keep the buffer from growing: drop what was consumed first.
        if self.start > 0 && self.start * 2 >= self.buf.len() {
            self.buf.drain(..self.start);
            self.start = 0;
        }
        self.buf.extend_from_slice(bytes);
    }

    /// The next whole frame, None if it has not all come yet.
    pub fn next_frame(&mut self) -> Result<Option<Vec<u8>>, FramingError> {
        let rest = &self.buf[self.start..];
        let Some(len) = rest.get(..4) else { return Ok(None) };
        let len = u32::from_be_bytes([len[0], len[1], len[2], len[3]]);
        if len == 0 || len as usize > MAX_STREAM_FRAME {
            return Err(FramingError::BadLength(len));
        }
        let Some(frame) = rest.get(4..4 + len as usize) else { return Ok(None) };
        let frame = frame.to_vec();
        self.start += 4 + frame.len();
        Ok(Some(frame))
    }

    /// Bytes received but not yet part of a whole frame.
    #[cfg(test)]
    pub fn pending(&self) -> usize {
        self.buf.len() - self.start
    }
}

/// An Ethernet II header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ether {
    pub dst: [u8; 6],
    pub src: [u8; 6],
    pub ethertype: u16,
}

impl Ether {
    /// The header and the payload after it; None if `frame` is shorter
    /// than a header.
    pub fn parse(frame: &[u8]) -> Option<(Ether, &[u8])> {
        let h = frame.get(..HEADER)?;
        let mut dst = [0; 6];
        let mut src = [0; 6];
        dst.copy_from_slice(&h[..6]);
        src.copy_from_slice(&h[6..12]);
        Some((Ether { dst, src, ethertype: u16::from_be_bytes([h[12], h[13]]) }, &frame[HEADER..]))
    }

    pub fn write(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.dst);
        out.extend_from_slice(&self.src);
        out.extend_from_slice(&self.ethertype.to_be_bytes());
    }
}

/// Byte `k` (counted from the start of the frame, `k` >= 14) of test frame
/// `seq`. Bytes 14 to 17 carry the sequence number (big-endian) when the
/// frame is long enough; the rest follow this rule.
pub fn pattern_byte(seq: u32, k: usize) -> u8 {
    (seq.wrapping_mul(31).wrapping_add(k as u32 * 7) ^ (k as u32 >> 8)) as u8
}

/// Test frame `seq` of `len` bytes (at least [`HEADER`]) from `src` to
/// `dst`, EtherType [`ETHERTYPE_TEST`].
pub fn test_frame(dst: [u8; 6], src: [u8; 6], seq: u32, len: usize) -> Vec<u8> {
    let mut f = Vec::with_capacity(len);
    Ether { dst, src, ethertype: ETHERTYPE_TEST }.write(&mut f);
    let s = seq.to_be_bytes();
    for k in HEADER..len {
        f.push(if k < HEADER + 4 { s[k - HEADER] } else { pattern_byte(seq, k) });
    }
    f.truncate(len);
    f
}

/// The sequence number of a test frame (None if it is not one or too short
/// to carry it).
pub fn test_seq(frame: &[u8]) -> Option<u32> {
    let (h, payload) = Ether::parse(frame)?;
    if h.ethertype != ETHERTYPE_TEST {
        return None;
    }
    let s = payload.get(..4)?;
    Some(u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

/// Why a frame the guest sent is not the test frame expected: None when it
/// is (`len` bytes, padded with zeros to [`MIN_TX_FRAME`]).
#[cfg(test)]
pub fn check_sent(frame: &[u8], seq: u32, len: usize) -> Option<String> {
    check_sent_by(frame, GUEST_MAC, seq, len)
}

/// [`check_sent`] for a guest whose address is `guest`.
pub fn check_sent_by(frame: &[u8], guest: [u8; 6], seq: u32, len: usize) -> Option<String> {
    let want_len = len.max(MIN_TX_FRAME);
    if frame.len() != want_len {
        return Some(format!("frame {seq}: {} bytes, expected {want_len}", frame.len()));
    }
    let want = test_frame(PEER_MAC, guest, seq, len);
    if let Some(k) = (0..len).find(|&k| frame[k] != want[k]) {
        return Some(format!("frame {seq} ({len} bytes): byte {k} is {:#04x}, expected {:#04x}", frame[k], want[k]));
    }
    if let Some(k) = (len..want_len).find(|&k| frame[k] != 0) {
        return Some(format!("frame {seq} ({len} bytes): padding byte {k} is {:#04x}, expected 0", frame[k]));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_come_out_whole_however_the_stream_is_cut() {
        let frames: Vec<Vec<u8>> = (0..50u32).map(|i| test_frame(GUEST_MAC, PEER_MAC, i, 14 + (i as usize * 37) % 1501)).collect();
        let stream: Vec<u8> = frames.iter().flat_map(|f| encode(f)).collect();
        for piece in [1, 2, 3, 5, 64, 1517, 4096, stream.len()] {
            let mut d = Decoder::default();
            let mut out = Vec::new();
            for chunk in stream.chunks(piece) {
                d.push(chunk);
                while let Some(f) = d.next_frame().unwrap() {
                    out.push(f);
                }
            }
            assert_eq!(out, frames, "pieces of {piece} bytes");
            assert_eq!(d.pending(), 0);
        }
    }

    #[test]
    fn broken_lengths_are_refused() {
        let mut d = Decoder::default();
        d.push(&[0, 0, 0, 0]);
        assert_eq!(d.next_frame(), Err(FramingError::BadLength(0)));
        let mut d = Decoder::default();
        d.push(&(MAX_STREAM_FRAME as u32 + 1).to_be_bytes());
        assert_eq!(d.next_frame(), Err(FramingError::BadLength(MAX_STREAM_FRAME as u32 + 1)));
        // A length that is fine but whose frame is cut short waits.
        let mut d = Decoder::default();
        d.push(&[0, 0, 0, 20, 1, 2, 3]);
        assert_eq!(d.next_frame(), Ok(None));
        assert_eq!(d.pending(), 7);
        assert_eq!(encode(&[9; 3]), [0, 0, 0, 3, 9, 9, 9]);
    }

    #[test]
    fn ethernet_headers_and_test_frames() {
        let f = test_frame(GUEST_MAC, PEER_MAC, 0x0102_0304, 64);
        let (h, payload) = Ether::parse(&f).unwrap();
        assert_eq!(h, Ether { dst: GUEST_MAC, src: PEER_MAC, ethertype: 0x88B5 });
        assert_eq!(&f[12..14], &[0x88, 0xB5]);
        assert_eq!(payload.len(), 50);
        assert_eq!(&payload[..4], &[1, 2, 3, 4]);
        assert_eq!(test_seq(&f), Some(0x0102_0304));
        assert_eq!(f[20], pattern_byte(0x0102_0304, 20));
        // Short frames: header only, then part of the sequence number.
        assert_eq!(test_frame(GUEST_MAC, PEER_MAC, 7, 14).len(), 14);
        assert_eq!(test_seq(&test_frame(GUEST_MAC, PEER_MAC, 7, 16)), None);
        assert_eq!(test_frame(GUEST_MAC, PEER_MAC, 7, 16)[14..], [0, 0]);
        assert!(Ether::parse(&f[..13]).is_none());
        // Frames long enough to carry their number differ from their neighbours.
        let all: Vec<Vec<u8>> = (18..=1514).map(|l| test_frame(GUEST_MAC, PEER_MAC, l as u32, l)).collect();
        assert!(all.windows(2).all(|w| w[0][..] != w[1][..w[0].len()]));
    }

    #[test]
    fn sent_frames_are_checked_byte_for_byte() {
        let good = test_frame(PEER_MAC, GUEST_MAC, 30, 30);
        let mut padded = good.clone();
        padded.resize(60, 0);
        assert_eq!(check_sent(&padded, 30, 30), None);
        assert!(check_sent(&good, 30, 30).unwrap().contains("30 bytes, expected 60"));
        let mut bad_pad = padded.clone();
        bad_pad[59] = 1;
        assert!(check_sent(&bad_pad, 30, 30).unwrap().contains("padding byte 59"));
        let mut bad = test_frame(PEER_MAC, GUEST_MAC, 1000, 1000);
        assert_eq!(check_sent(&bad, 1000, 1000), None);
        bad[500] ^= 0x10;
        assert!(check_sent(&bad, 1000, 1000).unwrap().contains("byte 500"));
        // The wrong direction's addresses do not pass.
        assert!(check_sent(&test_frame(GUEST_MAC, PEER_MAC, 70, 70), 70, 70).is_some());
    }
}
