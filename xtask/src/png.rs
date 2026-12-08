//! PNG and PPM images, read and written with the standard library only
//! (written from the PNG specification and RFC 1950/1951).
//!
//! The writer makes 8-bit RGB PNGs: each row gets the filter that leaves
//! the smallest sum of bytes (as the specification suggests), and the zlib
//! stream is one deflate block with the fixed Huffman codes and LZ77
//! matches found through hash chains. The reader takes 8-bit RGB and RGBA
//! PNGs without interlacing and inflates all three kinds of deflate block,
//! so it also reads what other encoders (QEMU's, image editors) write.

use std::fmt;

/// An image of 8-bit RGB pixels, row by row.
#[derive(Clone, PartialEq, Eq)]
pub struct Rgb {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

impl fmt::Debug for Rgb {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "Rgb({}x{})", self.width, self.height)
    }
}

impl Rgb {
    pub fn new(width: u32, height: u32) -> Rgb {
        Rgb { width, height, data: vec![0; width as usize * height as usize * 3] }
    }

    pub fn pixel(&self, x: u32, y: u32) -> [u8; 3] {
        let i = 3 * (y as usize * self.width as usize + x as usize);
        [self.data[i], self.data[i + 1], self.data[i + 2]]
    }

    pub fn set(&mut self, x: u32, y: u32, p: [u8; 3]) {
        let i = 3 * (y as usize * self.width as usize + x as usize);
        self.data[i..i + 3].copy_from_slice(&p);
    }
}

// ------------------------------------------------------------ checksums ----

fn crc32(data: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    for (n, t) in table.iter_mut().enumerate() {
        let mut c = n as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
        *t = c;
    }
    !data.iter().fold(!0u32, |c, &b| table[((c ^ u32::from(b)) & 0xFF) as usize] ^ (c >> 8))
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for chunk in data.chunks(5552) {
        for &x in chunk {
            a += u32::from(x);
            b += a;
        }
        a %= 65521;
        b %= 65521;
    }
    (b << 16) | a
}

// ----------------------------------------------------- deflate tables ----

const LEN_BASE: [u16; 29] = [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
const LEN_EXTRA: [u8; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
const DIST_BASE: [u16; 30] =
    [1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577];
const DIST_EXTRA: [u8; 30] = [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];

/// Code lengths of the fixed literal/length code (RFC 1951, 3.2.6).
fn fixed_lengths() -> [u8; 288] {
    let mut l = [0u8; 288];
    for (i, v) in l.iter_mut().enumerate() {
        *v = match i {
            0..=143 => 8,
            144..=255 => 9,
            256..=279 => 7,
            _ => 8,
        };
    }
    l
}

/// Canonical codes for `lengths` (RFC 1951, 3.2.2): (code, length).
fn canonical_codes(lengths: &[u8]) -> Vec<(u32, u32)> {
    let mut count = [0u32; 16];
    for &l in lengths {
        count[l as usize] += 1;
    }
    count[0] = 0;
    let mut next = [0u32; 16];
    let mut code = 0;
    for bits in 1..16 {
        code = (code + count[bits - 1]) << 1;
        next[bits] = code;
    }
    lengths
        .iter()
        .map(|&l| {
            if l == 0 {
                (0, 0)
            } else {
                let c = next[l as usize];
                next[l as usize] += 1;
                (c, u32::from(l))
            }
        })
        .collect()
}

// -------------------------------------------------------------- writing ----

struct BitWriter {
    out: Vec<u8>,
    acc: u64,
    n: u32,
}

impl BitWriter {
    /// `n` bits of `v`, least significant first.
    fn bits(&mut self, v: u32, n: u32) {
        self.acc |= u64::from(v) << self.n;
        self.n += n;
        while self.n >= 8 {
            self.out.push(self.acc as u8);
            self.acc >>= 8;
            self.n -= 8;
        }
    }

    /// A Huffman code (stored most significant bit first).
    fn code(&mut self, (code, len): (u32, u32)) {
        let mut r = 0;
        for i in 0..len {
            r |= ((code >> i) & 1) << (len - 1 - i);
        }
        self.bits(r, len);
    }

    fn finish(mut self) -> Vec<u8> {
        if self.n > 0 {
            self.out.push(self.acc as u8);
        }
        self.out
    }
}

/// A zlib stream of `data` (one fixed-Huffman deflate block).
pub fn zlib_compress(data: &[u8]) -> Vec<u8> {
    let lit = canonical_codes(&fixed_lengths());
    let dist = canonical_codes(&[5u8; 30]);
    let mut w = BitWriter { out: vec![0x78, 0x01], acc: 0, n: 0 };
    w.bits(1, 1); // last block
    w.bits(1, 2); // fixed codes
    const HASH: usize = 1 << 15;
    const WINDOW: usize = 32768;
    let mut head = vec![usize::MAX; HASH];
    let mut prev = vec![usize::MAX; WINDOW];
    let hash = |i: usize| ((usize::from(data[i]) << 10) ^ (usize::from(data[i + 1]) << 5) ^ usize::from(data[i + 2])) & (HASH - 1);
    let insert = |head: &mut Vec<usize>, prev: &mut Vec<usize>, i: usize| {
        if i + 3 <= data.len() {
            let h = hash(i);
            prev[i % WINDOW] = head[h];
            head[h] = i;
        }
    };
    let mut i = 0;
    while i < data.len() {
        let (mut best_len, mut best_dist) = (0usize, 0usize);
        if i + 3 <= data.len() {
            let mut cand = head[hash(i)];
            let mut chain = 64;
            let max = (data.len() - i).min(258);
            while cand != usize::MAX && i - cand <= WINDOW && chain > 0 {
                chain -= 1;
                let mut l = 0;
                while l < max && data[cand + l] == data[i + l] {
                    l += 1;
                }
                if l > best_len {
                    best_len = l;
                    best_dist = i - cand;
                    if l == max {
                        break;
                    }
                }
                let next = prev[cand % WINDOW];
                if next == usize::MAX || next >= cand {
                    break;
                }
                cand = next;
            }
        }
        if best_len >= 3 {
            let s = LEN_BASE.iter().rposition(|&b| usize::from(b) <= best_len).unwrap();
            w.code(lit[257 + s]);
            w.bits((best_len - usize::from(LEN_BASE[s])) as u32, u32::from(LEN_EXTRA[s]));
            let d = DIST_BASE.iter().rposition(|&b| usize::from(b) <= best_dist).unwrap();
            w.code(dist[d]);
            w.bits((best_dist - usize::from(DIST_BASE[d])) as u32, u32::from(DIST_EXTRA[d]));
            for k in i..i + best_len {
                insert(&mut head, &mut prev, k);
            }
            i += best_len;
        } else {
            w.code(lit[usize::from(data[i])]);
            insert(&mut head, &mut prev, i);
            i += 1;
        }
    }
    w.code(lit[256]);
    let mut out = w.finish();
    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let p = i16::from(a) + i16::from(b) - i16::from(c);
    let (pa, pb, pc) = ((p - i16::from(a)).abs(), (p - i16::from(b)).abs(), (p - i16::from(c)).abs());
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let crc = crc32(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

/// The PNG file of `img`.
pub fn encode(img: &Rgb) -> Vec<u8> {
    let row = 3 * img.width as usize;
    let mut raw = Vec::with_capacity((row + 1) * img.height as usize);
    let zero = vec![0u8; row];
    let mut candidates: Vec<Vec<u8>> = (0..5).map(|_| vec![0u8; row]).collect();
    for y in 0..img.height as usize {
        let cur = &img.data[y * row..(y + 1) * row];
        let up = if y == 0 { &zero[..] } else { &img.data[(y - 1) * row..y * row] };
        for (f, out) in candidates.iter_mut().enumerate() {
            for i in 0..row {
                let a = if i >= 3 { cur[i - 3] } else { 0 };
                let c = if i >= 3 { up[i - 3] } else { 0 };
                let b = up[i];
                let pred = match f {
                    0 => 0,
                    1 => a,
                    2 => b,
                    3 => ((u16::from(a) + u16::from(b)) / 2) as u8,
                    _ => paeth(a, b, c),
                };
                out[i] = cur[i].wrapping_sub(pred);
            }
        }
        let best = (0..5).min_by_key(|&f| candidates[f].iter().map(|&b| u64::from((b as i8).unsigned_abs())).sum::<u64>()).unwrap();
        raw.push(best as u8);
        raw.extend_from_slice(&candidates[best]);
    }
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&img.width.to_be_bytes());
    ihdr.extend_from_slice(&img.height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &zlib_compress(&raw));
    chunk(&mut out, b"IEND", &[]);
    out
}

// -------------------------------------------------------------- reading ----

struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl BitReader<'_> {
    fn bit(&mut self) -> Result<u32, String> {
        let byte = *self.data.get(self.pos / 8).ok_or("deflate data ends early")?;
        let b = (byte >> (self.pos % 8)) & 1;
        self.pos += 1;
        Ok(u32::from(b))
    }

    fn bits(&mut self, n: u32) -> Result<u32, String> {
        let mut v = 0;
        for i in 0..n {
            v |= self.bit()? << i;
        }
        Ok(v)
    }
}

/// A canonical Huffman code, decoded a bit at a time.
struct Huffman {
    count: [u16; 16],
    symbols: Vec<u16>,
}

impl Huffman {
    fn new(lengths: &[u8]) -> Result<Huffman, String> {
        if lengths.iter().any(|&l| l > 15) {
            return Err("a code length over 15".into());
        }
        let mut count = [0u16; 16];
        for &l in lengths {
            count[l as usize] += 1;
        }
        count[0] = 0;
        let mut offs = [0u16; 16];
        for l in 1..16 {
            offs[l] = offs[l - 1] + count[l - 1];
        }
        let mut symbols = vec![0u16; lengths.len()];
        for (s, &l) in lengths.iter().enumerate() {
            if l != 0 {
                symbols[offs[l as usize] as usize] = s as u16;
                offs[l as usize] += 1;
            }
        }
        // A code with no symbols is allowed (a block without matches has
        // one); decoding with it fails.
        Ok(Huffman { count, symbols })
    }

    fn decode(&self, r: &mut BitReader) -> Result<u16, String> {
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for len in 1..16 {
            code |= r.bit()? as i32;
            let count = i32::from(self.count[len]);
            if code - first < count {
                return Ok(self.symbols[(index + code - first) as usize]);
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err("a bad Huffman code".into())
    }
}

/// The data of a zlib stream.
pub fn zlib_decompress(z: &[u8]) -> Result<Vec<u8>, String> {
    if z.len() < 6 || (u16::from(z[0]) << 8 | u16::from(z[1])) % 31 != 0 || z[0] & 0x0F != 8 || z[1] & 0x20 != 0 {
        return Err("not a zlib stream".into());
    }
    let mut r = BitReader { data: &z[2..], pos: 0 };
    let mut out = Vec::new();
    loop {
        let last = r.bit()?;
        match r.bits(2)? {
            0 => {
                r.pos = r.pos.next_multiple_of(8);
                let at = r.pos / 8;
                let b = r.data.get(at..at + 4).ok_or("a stored block ends early")?;
                let len = usize::from(u16::from_le_bytes([b[0], b[1]]));
                if u16::from_le_bytes([b[2], b[3]]) != !(len as u16) {
                    return Err("a stored block's length check fails".into());
                }
                out.extend_from_slice(r.data.get(at + 4..at + 4 + len).ok_or("a stored block ends early")?);
                r.pos = 8 * (at + 4 + len);
            }
            kind @ (1 | 2) => {
                let (lit, dist) = if kind == 1 {
                    (Huffman::new(&fixed_lengths())?, Huffman::new(&[5u8; 30])?)
                } else {
                    let hlit = r.bits(5)? as usize + 257;
                    let hdist = r.bits(5)? as usize + 1;
                    let hclen = r.bits(4)? as usize + 4;
                    const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
                    let mut cl = [0u8; 19];
                    for &o in &ORDER[..hclen] {
                        cl[o] = r.bits(3)? as u8;
                    }
                    let clh = Huffman::new(&cl)?;
                    let mut lengths = Vec::with_capacity(hlit + hdist);
                    while lengths.len() < hlit + hdist {
                        match clh.decode(&mut r)? {
                            s @ 0..=15 => lengths.push(s as u8),
                            16 => {
                                let p = *lengths.last().ok_or("a repeat with nothing to repeat")?;
                                for _ in 0..3 + r.bits(2)? {
                                    lengths.push(p);
                                }
                            }
                            17 => lengths.extend(std::iter::repeat_n(0, 3 + r.bits(3)? as usize)),
                            _ => lengths.extend(std::iter::repeat_n(0, 11 + r.bits(7)? as usize)),
                        }
                    }
                    if lengths.len() != hlit + hdist {
                        return Err("code lengths run past their count".into());
                    }
                    (Huffman::new(&lengths[..hlit])?, Huffman::new(&lengths[hlit..])?)
                };
                loop {
                    let s = lit.decode(&mut r)?;
                    match s {
                        0..=255 => out.push(s as u8),
                        256 => break,
                        _ => {
                            let i = usize::from(s - 257);
                            let len = usize::from(*LEN_BASE.get(i).ok_or("a bad length code")?) + r.bits(u32::from(LEN_EXTRA[i]))? as usize;
                            let d = usize::from(dist.decode(&mut r)?);
                            let dd = usize::from(*DIST_BASE.get(d).ok_or("a bad distance code")?) + r.bits(u32::from(DIST_EXTRA[d]))? as usize;
                            if dd > out.len() {
                                return Err("a distance before the start of the data".into());
                            }
                            let from = out.len() - dd;
                            for k in 0..len {
                                out.push(out[from + k]);
                            }
                        }
                    }
                }
            }
            _ => return Err("a deflate block of unknown kind".into()),
        }
        if last == 1 {
            break;
        }
    }
    let at = r.pos.next_multiple_of(8) / 8;
    let sum = r.data.get(at..at + 4).ok_or("the zlib checksum is missing")?;
    if u32::from_be_bytes(sum.try_into().unwrap()) != adler32(&out) {
        return Err("the zlib checksum does not match".into());
    }
    Ok(out)
}

/// Reads an 8-bit RGB or RGBA PNG (alpha is dropped).
pub fn decode(bytes: &[u8]) -> Result<Rgb, String> {
    if bytes.get(..8) != Some(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A][..]) {
        return Err("not a PNG file".into());
    }
    let (mut at, mut idat, mut header) = (8, Vec::new(), None);
    while at + 12 <= bytes.len() {
        let len = u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        let kind = &bytes[at + 4..at + 8];
        let data = bytes.get(at + 8..at + 8 + len).ok_or("a chunk runs past the end")?;
        let crc = bytes.get(at + 8 + len..at + 12 + len).ok_or("a chunk's CRC is missing")?;
        if crc32(&bytes[at + 4..at + 8 + len]) != u32::from_be_bytes(crc.try_into().unwrap()) {
            return Err(format!("bad CRC in chunk {}", String::from_utf8_lossy(kind)));
        }
        match kind {
            b"IHDR" if len == 13 => header = Some((u32::from_be_bytes(data[0..4].try_into().unwrap()), u32::from_be_bytes(data[4..8].try_into().unwrap()), data[8], data[9], data[12])),
            b"IDAT" => idat.extend_from_slice(data),
            b"IEND" => break,
            _ => {}
        }
        at += 12 + len;
    }
    let (w, h, depth, color, interlace) = header.ok_or("no IHDR chunk")?;
    let bpp = match (depth, color, interlace) {
        (8, 2, 0) => 3,
        (8, 6, 0) => 4,
        _ => return Err(format!("unsupported PNG: depth {depth}, colour type {color}, interlace {interlace}")),
    };
    let raw = zlib_decompress(&idat)?;
    let row = bpp * w as usize;
    if raw.len() != (row + 1) * h as usize {
        return Err(format!("{} bytes of image data for {w}x{h}", raw.len()));
    }
    let mut pixels = vec![0u8; row * h as usize];
    for y in 0..h as usize {
        let f = raw[y * (row + 1)];
        let src = &raw[y * (row + 1) + 1..(y + 1) * (row + 1)];
        for i in 0..row {
            let a = if i >= bpp { pixels[y * row + i - bpp] } else { 0 };
            let b = if y > 0 { pixels[(y - 1) * row + i] } else { 0 };
            let c = if i >= bpp && y > 0 { pixels[(y - 1) * row + i - bpp] } else { 0 };
            let pred = match f {
                0 => 0,
                1 => a,
                2 => b,
                3 => ((u16::from(a) + u16::from(b)) / 2) as u8,
                4 => paeth(a, b, c),
                _ => return Err(format!("unknown filter {f}")),
            };
            pixels[y * row + i] = src[i].wrapping_add(pred);
        }
    }
    let mut img = Rgb::new(w, h);
    for (i, px) in pixels.chunks(bpp).enumerate() {
        img.data[3 * i..3 * i + 3].copy_from_slice(&px[..3]);
    }
    Ok(img)
}

/// Reads a binary PPM (P6, maximum 255), as QEMU's screendump writes.
pub fn decode_ppm(bytes: &[u8]) -> Result<Rgb, String> {
    let mut fields = Vec::new();
    let mut at = 0;
    while fields.len() < 4 {
        while at < bytes.len() && (bytes[at].is_ascii_whitespace() || bytes[at] == b'#') {
            if bytes[at] == b'#' {
                while at < bytes.len() && bytes[at] != b'\n' {
                    at += 1;
                }
            } else {
                at += 1;
            }
        }
        let start = at;
        while at < bytes.len() && !bytes[at].is_ascii_whitespace() {
            at += 1;
        }
        if start == at {
            return Err("a truncated PPM header".into());
        }
        fields.push(String::from_utf8_lossy(&bytes[start..at]).into_owned());
    }
    at += 1; // the single whitespace after the maximum
    let num = |s: &str| s.parse::<u32>().map_err(|_| format!("bad PPM field {s:?}"));
    if fields[0] != "P6" || num(&fields[3])? != 255 {
        return Err(format!("unsupported PPM ({} max {})", fields[0], fields[3]));
    }
    let (w, h) = (num(&fields[1])?, num(&fields[2])?);
    let data = bytes.get(at..at + 3 * w as usize * h as usize).ok_or("PPM pixel data ends early")?;
    Ok(Rgb { width: w, height: h, data: data.to_vec() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rng(seed: &mut u64) -> u64 {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        *seed
    }

    #[test]
    fn checksums_match_known_values() {
        // Values from the PNG specification's sample code and RFC 1950.
        assert_eq!(crc32(b"IEND"), 0xAE42_6082);
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(adler32(b"Wikipedia"), 0x11E6_0398);
    }

    #[test]
    fn images_survive_a_round_trip() {
        let mut seed = 0x1234_5678_9ABC_DEF1u64;
        for (w, h) in [(1, 1), (3, 2), (17, 9), (64, 40), (300, 7)] {
            for kind in 0..3 {
                let mut img = Rgb::new(w, h);
                for y in 0..h {
                    for x in 0..w {
                        let p = match kind {
                            0 => [0x0B, 0x0F, 0x17],
                            1 => [(x * 5) as u8, (y * 3) as u8, ((x ^ y) * 7) as u8],
                            _ => {
                                let r = rng(&mut seed);
                                [r as u8, (r >> 8) as u8, (r >> 16) as u8]
                            }
                        };
                        img.set(x, y, p);
                    }
                }
                let png = encode(&img);
                assert_eq!(decode(&png).unwrap(), img, "{w}x{h} kind {kind}");
            }
        }
    }

    #[test]
    fn flat_images_compress_well() {
        let mut img = Rgb::new(1280, 800);
        for y in 0..800 {
            for x in 0..1280 {
                img.set(x, y, if (100..400).contains(&x) && (100..300).contains(&y) { [30, 36, 48] } else { [11, 15, 23] });
            }
        }
        let png = encode(&img);
        assert!(png.len() < 40_000, "{} bytes", png.len());
        assert_eq!(decode(&png).unwrap(), img);
    }

    #[test]
    fn stored_blocks_and_long_matches_inflate() {
        // A stored block followed by a fixed block, both made by hand.
        let data: Vec<u8> = (0..1000u32).map(|i| (i % 251) as u8).collect();
        let mut z = vec![0x78, 0x01, 0x00];
        z.extend_from_slice(&(data.len() as u16).to_le_bytes());
        z.extend_from_slice(&(!(data.len() as u16)).to_le_bytes());
        z.extend_from_slice(&data);
        let tail = zlib_compress(&data);
        // Re-frame the compressed block as the last one after the stored
        // block: the stored block above was marked "not last" (bit 0 = 0).
        z.extend_from_slice(&tail[2..tail.len() - 4]);
        let mut both = data.clone();
        both.extend_from_slice(&data);
        z.extend_from_slice(&adler32(&both).to_be_bytes());
        assert_eq!(zlib_decompress(&z).unwrap(), both);
        let runs = vec![7u8; 100_000];
        assert_eq!(zlib_decompress(&zlib_compress(&runs)).unwrap(), runs);
    }

    #[test]
    fn damaged_files_are_refused() {
        let mut img = Rgb::new(8, 8);
        img.set(3, 3, [1, 2, 3]);
        let png = encode(&img);
        let mut bad = png.clone();
        bad[40] ^= 0xFF;
        assert!(decode(&bad).is_err());
        assert!(decode(&png[..png.len() - 20]).is_err());
        assert!(decode(b"GIF89a").is_err());
    }

    #[test]
    fn ppm_headers_are_parsed() {
        let mut f = b"P6\n# made by a test\n2 1\n255\n".to_vec();
        f.extend_from_slice(&[1, 2, 3, 4, 5, 6]);
        let img = decode_ppm(&f).unwrap();
        assert_eq!((img.width, img.height), (2, 1));
        assert_eq!(img.pixel(1, 0), [4, 5, 6]);
        assert!(decode_ppm(b"P6\n2 1\n255\n\x01").is_err());
    }
}
