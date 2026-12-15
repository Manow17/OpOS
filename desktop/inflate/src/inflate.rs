//! DEFLATE (RFC 1951) and the zlib wrapper (RFC 1950), decompressed into a
//! buffer whose size the caller knows (PNG knows its rows' size exactly, a
//! ZIP entry's directory record gives its size):
//! a stream that would write past the buffer is an error, so no input can
//! make the decoder use more memory than the caller gave it.
//!
//! Stored, fixed-Huffman and dynamic-Huffman blocks. Huffman codes are
//! decoded through a table of their first [`FAST`] bits, longer codes by
//! walking the canonical code. Code lengths that over-subscribe the code
//! space are an error; incomplete codes are accepted (RFC 1951 allows one
//! distance code of one bit, and encoders write others), and reaching a
//! code no symbol has is an error. Distances reaching back before the start
//! of the output, lengths and distances with the reserved symbols (286,
//! 287, 30, 31), and stored blocks whose length and its complement
//! disagree are errors. Reading past the end of the input is
//! [`Error::Truncated`].

use crate::Error;

/// Bits looked up at once.
const FAST: u32 = 10;

/// Bits of the input, least significant first.
struct Bits<'a> {
    src: &'a [u8],
    pos: usize,
    buf: u64,
    n: u32,
    /// Zero bytes added past the end of the input.
    over: usize,
}

impl<'a> Bits<'a> {
    fn new(src: &'a [u8]) -> Bits<'a> {
        Bits { src, pos: 0, buf: 0, n: 0, over: 0 }
    }

    /// At least 56 bits in `buf`; past the end of the input, zeros.
    #[inline(always)]
    fn refill(&mut self) {
        if self.n > 56 {
            return;
        }
        if let Some(b) = self.src.get(self.pos..self.pos + 8) {
            let v = u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]);
            self.buf |= v << self.n;
            let take = (63 - self.n) >> 3;
            self.pos += take as usize;
            self.n += take * 8;
        } else {
            while self.n <= 56 {
                let b = match self.src.get(self.pos) {
                    Some(&b) => {
                        self.pos += 1;
                        b
                    }
                    None => {
                        self.over += 1;
                        0
                    }
                };
                self.buf |= (b as u64) << self.n;
                self.n += 8;
            }
        }
    }

    #[inline(always)]
    fn peek(&self, k: u32) -> u32 {
        (self.buf & ((1u64 << k) - 1)) as u32
    }

    #[inline(always)]
    fn consume(&mut self, k: u32) {
        self.buf >>= k;
        self.n -= k;
    }

    /// `k` (at most 32) bits; needs a refill first when `k` is more than
    /// what is left.
    #[inline(always)]
    fn get(&mut self, k: u32) -> u32 {
        if self.n < k {
            self.refill();
        }
        let v = self.peek(k);
        self.consume(k);
        v
    }

    /// The bits used so far reach into the zeros added past the end.
    fn overrun(&self) -> bool {
        (self.n as usize) < self.over * 8
    }

    /// Drops the bits up to the next byte boundary.
    fn align(&mut self) {
        let k = self.n % 8;
        self.consume(k);
    }

    /// The input bytes after the bits used so far (after [`Bits::align`]).
    fn byte_pos(&self) -> usize {
        // Whole bytes left in `buf`, some of them perhaps added zeros.
        (self.pos + self.over).saturating_sub(self.n as usize / 8)
    }

    /// Moves to byte `pos` of the input, emptying `buf`.
    fn seek(&mut self, pos: usize) {
        self.pos = pos;
        self.buf = 0;
        self.n = 0;
        self.over = 0;
    }
}

/// A canonical Huffman code (RFC 1951 3.2.2).
struct Huffman {
    /// For the first [`FAST`] bits of the input (least significant first):
    /// `symbol << 4 | length`, or 0 for a code longer than [`FAST`] bits or
    /// none.
    fast: [u16; 1 << FAST],
    /// Codes of each length.
    count: [u16; 16],
    /// The symbols ordered by code length, then by value.
    symbols: [u16; 288],
}

impl Huffman {
    fn new(lengths: &[u8]) -> Result<Huffman, Error> {
        let mut h = Huffman { fast: [0; 1 << FAST], count: [0; 16], symbols: [0; 288] };
        for &l in lengths {
            h.count[l as usize] += 1;
        }
        h.count[0] = 0;
        let mut left: i32 = 1;
        for len in 1..16 {
            left = (left << 1) - h.count[len] as i32;
            if left < 0 {
                return Err(Error::Corrupt("over-subscribed Huffman code"));
            }
        }
        let mut offs = [0u16; 16];
        for len in 1..15 {
            offs[len + 1] = offs[len] + h.count[len];
        }
        for (sym, &l) in lengths.iter().enumerate() {
            if l != 0 {
                h.symbols[offs[l as usize] as usize] = sym as u16;
                offs[l as usize] += 1;
            }
        }
        // Canonical codes, first code of each length.
        let mut code = 0u32;
        let mut index = 0usize;
        for len in 1..=FAST {
            for k in 0..h.count[len as usize] as usize {
                let sym = h.symbols[index + k];
                let c = code + k as u32;
                // Reversed: the stream gives the code's first bit first.
                let rev = c.reverse_bits() >> (32 - len);
                let entry = sym << 4 | len as u16;
                let mut f = rev as usize;
                while f < 1 << FAST {
                    h.fast[f] = entry;
                    f += 1 << len;
                }
            }
            index += h.count[len as usize] as usize;
            code = (code + h.count[len as usize] as u32) << 1;
        }
        Ok(h)
    }

    /// The next symbol; `bits` must hold at least 15 bits.
    #[inline(always)]
    fn decode(&self, bits: &mut Bits) -> Result<u32, Error> {
        let e = self.fast[bits.peek(FAST) as usize];
        if e != 0 {
            bits.consume((e & 15) as u32);
            return Ok((e >> 4) as u32);
        }
        self.slow(bits)
    }

    /// Walks the canonical code one bit at a time (RFC 1951's codes are
    /// read first bit first).
    #[cold]
    fn slow(&self, bits: &mut Bits) -> Result<u32, Error> {
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for len in 1..16 {
            code |= ((bits.buf >> (len - 1)) & 1) as i32;
            let count = self.count[len] as i32;
            if code - first < count {
                bits.consume(len as u32);
                return Ok(self.symbols[(index + code - first) as usize] as u32);
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err(Error::Corrupt("unknown Huffman code"))
    }
}

const LEN_BASE: [u16; 29] =
    [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
const LEN_EXTRA: [u8; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193,
    12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];

/// The order the code length code's lengths come in.
const CL_ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];

/// Decompresses the DEFLATE stream at the start of `src` into `dst`.
/// Returns the number of input bytes the stream took (up to the byte
/// boundary after its last block) and the number of bytes written.
pub fn inflate(src: &[u8], dst: &mut [u8]) -> Result<(usize, usize), Error> {
    let mut bits = Bits::new(src);
    let mut out = 0usize;
    let r = blocks(&mut bits, dst, &mut out);
    if bits.overrun() {
        return Err(Error::Truncated);
    }
    r?;
    bits.align();
    Ok((bits.byte_pos(), out))
}

fn blocks(bits: &mut Bits, dst: &mut [u8], out: &mut usize) -> Result<(), Error> {
    loop {
        bits.refill();
        let last = bits.get(1);
        match bits.get(2) {
            0 => stored(bits, dst, out)?,
            1 => {
                let mut l = [0u8; 288];
                l[..144].fill(8);
                l[144..256].fill(9);
                l[256..280].fill(7);
                l[280..].fill(8);
                let lit = Huffman::new(&l)?;
                let dist = Huffman::new(&[5u8; 30])?;
                codes(bits, dst, out, &lit, &dist)?;
            }
            2 => {
                let (lit, dist) = dynamic(bits)?;
                codes(bits, dst, out, &lit, &dist)?;
            }
            _ => return Err(Error::Corrupt("reserved block type")),
        }
        if bits.overrun() {
            return Err(Error::Truncated);
        }
        if last == 1 {
            return Ok(());
        }
    }
}

fn stored(bits: &mut Bits, dst: &mut [u8], out: &mut usize) -> Result<(), Error> {
    bits.align();
    let len = bits.get(16) as usize;
    let nlen = bits.get(16) as usize;
    if len != !nlen & 0xFFFF {
        return Err(Error::Corrupt("stored block length"));
    }
    if bits.overrun() {
        return Err(Error::Truncated);
    }
    // The bytes are read straight from the input.
    let at = bits.byte_pos();
    let data = bits.src.get(at..at + len).ok_or(Error::Truncated)?;
    let to = dst.get_mut(*out..*out + len).ok_or(Error::Corrupt("too much data"))?;
    to.copy_from_slice(data);
    *out += len;
    bits.seek(at + len);
    Ok(())
}

fn dynamic(bits: &mut Bits) -> Result<(Huffman, Huffman), Error> {
    bits.refill();
    let hlit = bits.get(5) as usize + 257;
    let hdist = bits.get(5) as usize + 1;
    let hclen = bits.get(4) as usize + 4;
    if hlit > 286 || hdist > 30 {
        return Err(Error::Corrupt("too many codes"));
    }
    let mut cl = [0u8; 19];
    for &i in CL_ORDER.iter().take(hclen) {
        bits.refill();
        cl[i] = bits.get(3) as u8;
    }
    let clh = Huffman::new(&cl)?;
    let mut lengths = [0u8; 286 + 30];
    let mut i = 0;
    while i < hlit + hdist {
        bits.refill();
        if bits.overrun() {
            return Err(Error::Truncated);
        }
        let sym = clh.decode(bits)?;
        let (value, repeat) = match sym {
            0..=15 => (sym as u8, 1),
            16 => {
                if i == 0 {
                    return Err(Error::Corrupt("length repeated with none before"));
                }
                (lengths[i - 1], 3 + bits.get(2) as usize)
            }
            17 => (0, 3 + bits.get(3) as usize),
            _ => (0, 11 + bits.get(7) as usize),
        };
        if i + repeat > hlit + hdist {
            return Err(Error::Corrupt("code lengths overflow"));
        }
        lengths[i..i + repeat].fill(value);
        i += repeat;
    }
    if lengths[256] == 0 {
        return Err(Error::Corrupt("no end-of-block code"));
    }
    Ok((Huffman::new(&lengths[..hlit])?, Huffman::new(&lengths[hlit..hlit + hdist])?))
}

fn codes(bits: &mut Bits, dst: &mut [u8], out: &mut usize, lit: &Huffman, dist: &Huffman) -> Result<(), Error> {
    let mut o = *out;
    let r = (|| loop {
        bits.refill();
        let sym = lit.decode(bits)?;
        if sym < 256 {
            *dst.get_mut(o).ok_or(Error::Corrupt("too much data"))? = sym as u8;
            o += 1;
            continue;
        }
        if sym == 256 {
            return Ok(());
        }
        let s = sym as usize - 257;
        if s >= 29 {
            return Err(Error::Corrupt("bad length symbol"));
        }
        let len = LEN_BASE[s] as usize + bits.get(LEN_EXTRA[s] as u32) as usize;
        // 15 + 5 bits used of the 56 or more: refill for the distance.
        bits.refill();
        let ds = dist.decode(bits)? as usize;
        if ds >= 30 {
            return Err(Error::Corrupt("bad distance symbol"));
        }
        let d = DIST_BASE[ds] as usize + bits.get(DIST_EXTRA[ds] as u32) as usize;
        if d > o {
            if bits.overrun() {
                return Err(Error::Truncated);
            }
            return Err(Error::Corrupt("distance too far back"));
        }
        if len > dst.len() - o {
            return Err(Error::Corrupt("too much data"));
        }
        if d >= len {
            dst.copy_within(o - d..o - d + len, o);
        } else if d == 1 {
            let b = dst[o - 1];
            dst[o..o + len].fill(b);
        } else {
            for k in o..o + len {
                dst[k] = dst[k - d];
            }
        }
        o += len;
        if bits.overrun() {
            return Err(Error::Truncated);
        }
    })();
    *out = o;
    r
}

/// Adler-32 (RFC 1950 8.2).
pub fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    // 5552 bytes at most before the sums could overflow 32 bits.
    for chunk in data.chunks(5552) {
        for &x in chunk {
            a += x as u32;
            b += a;
        }
        a %= 65521;
        b %= 65521;
    }
    b << 16 | a
}

/// Decompresses the zlib stream `src` into `dst` and checks its header
/// and its Adler-32. Returns the number of bytes written.
pub fn zlib(src: &[u8], dst: &mut [u8]) -> Result<usize, Error> {
    let (cmf, flg) = match (src.first(), src.get(1)) {
        (Some(&c), Some(&f)) => (c, f),
        _ => return Err(Error::Truncated),
    };
    if cmf & 15 != 8 || cmf >> 4 > 7 {
        return Err(Error::Corrupt("zlib compression method"));
    }
    if (cmf as u32 * 256 + flg as u32) % 31 != 0 {
        return Err(Error::Corrupt("zlib header check"));
    }
    if flg & 0x20 != 0 {
        return Err(Error::Corrupt("zlib preset dictionary"));
    }
    let (used, n) = inflate(&src[2..], dst)?;
    let at = 2 + used;
    let sum = match src.get(at..at + 4) {
        Some(b) => u32::from_be_bytes([b[0], b[1], b[2], b[3]]),
        None => return Err(Error::Truncated),
    };
    if sum != adler32(&dst[..n]) {
        return Err(Error::Corrupt("zlib checksum"));
    }
    Ok(n)
}
