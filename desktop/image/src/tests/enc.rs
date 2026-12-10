//! Encoders used only by the tests, to make files with known pixels: BMP
//! (every header, depth and compression the decoder reads), DEFLATE
//! (stored, fixed and dynamic blocks, with matches), PNG (every colour
//! type, depth and filter, Adam7) and baseline JPEG (sampling factors,
//! restart intervals, non-interleaved scans, RGB).

use std::vec;
use std::vec::Vec;

pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    pub fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    pub fn byte(&mut self) -> u8 {
        self.next() as u8
    }
}

// ---------------------------------------------------------------------
// Huffman code lengths

/// Code lengths for `freq` no longer than `limit`: a Huffman tree, then
/// lengths over the limit moved down as T.81 K.3 (Figure K.3) does, then
/// given out again by frequency. Symbols with frequency 0 get 0; a single
/// used symbol gets length 1.
pub fn code_lengths(freq: &[u64], limit: usize) -> Vec<u8> {
    let used: Vec<usize> = (0..freq.len()).filter(|&i| freq[i] > 0).collect();
    let mut len = vec![0u8; freq.len()];
    if used.is_empty() {
        return len;
    }
    if used.len() == 1 {
        len[used[0]] = 1;
        return len;
    }
    // Nodes: (weight, members).
    let mut nodes: Vec<(u64, Vec<usize>)> = used.iter().map(|&i| (freq[i], vec![i])).collect();
    let mut depth = vec![0usize; freq.len()];
    while nodes.len() > 1 {
        nodes.sort_by(|a, b| b.0.cmp(&a.0));
        let a = nodes.pop().unwrap();
        let b = nodes.pop().unwrap();
        for &m in a.1.iter().chain(b.1.iter()) {
            depth[m] += 1;
        }
        let mut members = a.1;
        members.extend(b.1);
        nodes.push((a.0 + b.0, members));
    }
    let mut bits = vec![0usize; freq.len().max(limit) + 2];
    for &i in &used {
        bits[depth[i]] += 1;
    }
    let mut i = bits.len() - 1;
    while i > limit {
        while bits[i] > 0 {
            let mut j = i - 2;
            while bits[j] == 0 {
                j -= 1;
            }
            bits[i] -= 2;
            bits[i - 1] += 1;
            bits[j + 1] += 2;
            bits[j] -= 1;
        }
        i -= 1;
    }
    let mut order = used.clone();
    order.sort_by(|&a, &b| freq[b].cmp(&freq[a]).then(a.cmp(&b)));
    let mut k = 0;
    for (l, &n) in bits.iter().enumerate().take(limit + 1).skip(1) {
        for _ in 0..n {
            len[order[k]] = l as u8;
            k += 1;
        }
    }
    len
}

/// Canonical codes for `len` (RFC 1951 3.2.2; T.81 C.2 gives the same).
pub fn canonical(len: &[u8]) -> Vec<u32> {
    let mut count = [0u32; 33];
    for &l in len {
        count[l as usize] += 1;
    }
    count[0] = 0;
    let mut next = [0u32; 33];
    let mut code = 0;
    for l in 1..33 {
        code = (code + count[l - 1]) << 1;
        next[l] = code;
    }
    len.iter()
        .map(|&l| {
            if l == 0 {
                0
            } else {
                let c = next[l as usize];
                next[l as usize] += 1;
                c
            }
        })
        .collect()
}

// ---------------------------------------------------------------------
// DEFLATE

struct BitWriter {
    out: Vec<u8>,
    acc: u64,
    n: u32,
}

impl BitWriter {
    fn new() -> BitWriter {
        BitWriter { out: Vec::new(), acc: 0, n: 0 }
    }
    /// `k` bits of `v`, least significant first.
    fn put(&mut self, v: u32, k: u32) {
        self.acc |= (v as u64) << self.n;
        self.n += k;
        while self.n >= 8 {
            self.out.push(self.acc as u8);
            self.acc >>= 8;
            self.n -= 8;
        }
    }
    /// A Huffman code, first bit first.
    fn code(&mut self, c: u32, len: u8) {
        let rev = c.reverse_bits() >> (32 - len as u32);
        self.put(rev, len as u32);
    }
    fn align(&mut self) {
        if self.n > 0 {
            self.put(0, 8 - self.n);
        }
    }
}

#[derive(Clone, Copy)]
enum Tok {
    Lit(u8),
    Match(u16, u16),
}

fn lz77(data: &[u8], matches: bool) -> Vec<Tok> {
    let mut toks = Vec::new();
    let mut head = vec![usize::MAX; 1 << 15];
    let mut prev = vec![usize::MAX; data.len()];
    let hash = |i: usize| ((data[i] as usize) << 10 ^ (data[i + 1] as usize) << 5 ^ data[i + 2] as usize) & 0x7FFF;
    let mut i = 0;
    while i < data.len() {
        let mut best = (0usize, 0usize);
        if matches && i + 3 <= data.len() {
            let h = hash(i);
            let mut c = head[h];
            let mut tries = 32;
            while c != usize::MAX && i - c <= 32768 && tries > 0 {
                let mut l = 0;
                while l < 258 && i + l < data.len() && data[c + l] == data[i + l] {
                    l += 1;
                }
                if l > best.0 {
                    best = (l, i - c);
                }
                c = prev[c];
                tries -= 1;
            }
            prev[i] = head[h];
            head[h] = i;
        }
        if best.0 >= 3 {
            toks.push(Tok::Match(best.0 as u16, best.1 as u16));
            for k in i + 1..i + best.0 {
                if k + 3 <= data.len() {
                    let h = hash(k);
                    prev[k] = head[h];
                    head[h] = k;
                }
            }
            i += best.0;
        } else {
            toks.push(Tok::Lit(data[i]));
            i += 1;
        }
    }
    toks
}

const LEN_BASE: [u16; 29] =
    [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
const LEN_EXTRA: [u8; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193,
    12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];

fn len_sym(l: u16) -> usize {
    (0..29).rev().find(|&i| LEN_BASE[i] <= l).unwrap()
}
fn dist_sym(d: u16) -> usize {
    (0..30).rev().find(|&i| DIST_BASE[i] <= d).unwrap()
}

/// How blocks are made.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Stored,
    Fixed,
    Dynamic,
    /// Blocks of every kind, of random sizes.
    Mixed(u64),
}

fn write_codes(w: &mut BitWriter, toks: &[Tok], ll: &[u8], lc: &[u32], dl: &[u8], dc: &[u32]) {
    for t in toks {
        match *t {
            Tok::Lit(b) => w.code(lc[b as usize], ll[b as usize]),
            Tok::Match(l, d) => {
                let s = len_sym(l);
                w.code(lc[257 + s], ll[257 + s]);
                w.put((l - LEN_BASE[s]) as u32, LEN_EXTRA[s] as u32);
                let s = dist_sym(d);
                w.code(dc[s], dl[s]);
                w.put((d - DIST_BASE[s]) as u32, DIST_EXTRA[s] as u32);
            }
        }
    }
    w.code(lc[256], ll[256]);
}

fn block(w: &mut BitWriter, data: &[u8], kind: u8, last: bool) {
    w.put(last as u32, 1);
    match kind {
        0 => {
            w.put(0, 2);
            w.align();
            w.put(data.len() as u32, 16);
            w.put(!data.len() as u32 & 0xFFFF, 16);
            for &b in data {
                w.put(b as u32, 8);
            }
        }
        1 => {
            w.put(1, 2);
            let mut ll = vec![8u8; 288];
            ll[144..256].fill(9);
            ll[256..280].fill(7);
            let lc = canonical(&ll);
            let dl = vec![5u8; 30];
            let dc = canonical(&dl);
            write_codes(w, &lz77(data, true), &ll, &lc, &dl, &dc);
        }
        _ => {
            w.put(2, 2);
            let toks = lz77(data, true);
            let mut lf = vec![0u64; 286];
            let mut df = vec![0u64; 30];
            lf[256] = 1;
            for t in &toks {
                match *t {
                    Tok::Lit(b) => lf[b as usize] += 1,
                    Tok::Match(l, d) => {
                        lf[257 + len_sym(l)] += 1;
                        df[dist_sym(d)] += 1;
                    }
                }
            }
            let ll = code_lengths(&lf, 15);
            let mut dl = code_lengths(&df, 15);
            if dl.iter().all(|&l| l == 0) {
                dl[0] = 1;
            }
            let hlit = (257..=286).rev().find(|&n| ll[n - 1] != 0).unwrap_or(257).max(257);
            let hdist = (1..=30).rev().find(|&n| dl[n - 1] != 0).unwrap_or(1);
            // The lengths, run-length coded with 16, 17 and 18.
            let all: Vec<u8> = ll[..hlit].iter().chain(dl[..hdist].iter()).copied().collect();
            let mut syms: Vec<(u8, u8, u8)> = Vec::new(); // (symbol, extra, extra bits)
            let mut i = 0;
            while i < all.len() {
                let v = all[i];
                let mut run = 1;
                while i + run < all.len() && all[i + run] == v {
                    run += 1;
                }
                if v == 0 && run >= 3 {
                    let r = run.min(138);
                    if r >= 11 {
                        syms.push((18, (r - 11) as u8, 7));
                    } else {
                        syms.push((17, (r - 3) as u8, 3));
                    }
                    i += r;
                } else if v != 0 && run >= 4 {
                    syms.push((v, 0, 0));
                    let r = (run - 1).min(6);
                    syms.push((16, (r - 3) as u8, 2));
                    i += 1 + r;
                } else {
                    syms.push((v, 0, 0));
                    i += 1;
                }
            }
            let mut cf = vec![0u64; 19];
            for s in &syms {
                cf[s.0 as usize] += 1;
            }
            let cl = code_lengths(&cf, 7);
            let cc = canonical(&cl);
            const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
            let hclen = (4..=19).rev().find(|&n| cl[ORDER[n - 1]] != 0).unwrap_or(4);
            w.put((hlit - 257) as u32, 5);
            w.put((hdist - 1) as u32, 5);
            w.put((hclen - 4) as u32, 4);
            for &o in ORDER.iter().take(hclen) {
                w.put(cl[o] as u32, 3);
            }
            for s in &syms {
                w.code(cc[s.0 as usize], cl[s.0 as usize]);
                w.put(s.1 as u32, s.2 as u32);
            }
            let lc = canonical(&ll);
            let dc = canonical(&dl);
            write_codes(w, &toks, &ll, &lc, &dl, &dc);
        }
    }
}

/// A raw DEFLATE stream of `data`.
pub fn deflate(data: &[u8], mode: Mode) -> Vec<u8> {
    let mut w = BitWriter::new();
    match mode {
        Mode::Stored | Mode::Fixed | Mode::Dynamic => {
            let kind = match mode {
                Mode::Stored => 0,
                Mode::Fixed => 1,
                _ => 2,
            };
            let size = if kind == 0 { 65535 } else { 1 << 16 };
            let chunks: Vec<&[u8]> = if data.is_empty() { vec![&data[..]] } else { data.chunks(size).collect() };
            for (i, c) in chunks.iter().enumerate() {
                block(&mut w, c, kind, i + 1 == chunks.len());
            }
        }
        Mode::Mixed(seed) => {
            let mut rng = Rng(seed | 1);
            let mut at = 0;
            loop {
                let n = (rng.below(3000) as usize).min(data.len() - at);
                let last = at + n == data.len();
                block(&mut w, &data[at..at + n], rng.below(3) as u8, last);
                at += n;
                if last {
                    break;
                }
            }
        }
    }
    w.align();
    w.out
}

pub fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u64, 0u64);
    for &x in data {
        a = (a + x as u64) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16 | a) as u32
}

/// A zlib stream of `data`.
pub fn zlib(data: &[u8], mode: Mode) -> Vec<u8> {
    let mut out = vec![0x78, 0x9C];
    out.extend(deflate(data, mode));
    out.extend(adler32(data).to_be_bytes());
    out
}

// ---------------------------------------------------------------------
// BMP

/// What goes in a bitmap file.
pub struct Bmp {
    pub width: i32,
    /// Negative for top-down.
    pub height: i32,
    pub bpp: u16,
    pub compression: u32,
    /// 12, 40, 52, 56, 108 or 124.
    pub header: u32,
    /// Masks (red, green, blue, alpha), written where the header kind
    /// puts them when the compression is bit fields.
    pub masks: [u32; 4],
    pub palette: Vec<u32>,
    pub clr_used: u32,
    /// The pixel data as stored (rows with their padding, or RLE codes).
    pub data: Vec<u8>,
}

impl Bmp {
    pub fn file(&self) -> Vec<u8> {
        let mut h = Vec::new();
        if self.header == 12 {
            h.extend(12u32.to_le_bytes());
            h.extend((self.width as u16).to_le_bytes());
            h.extend((self.height as u16).to_le_bytes());
            h.extend(1u16.to_le_bytes());
            h.extend(self.bpp.to_le_bytes());
        } else {
            h.extend(self.header.to_le_bytes());
            h.extend(self.width.to_le_bytes());
            h.extend(self.height.to_le_bytes());
            h.extend(1u16.to_le_bytes());
            h.extend(self.bpp.to_le_bytes());
            h.extend(self.compression.to_le_bytes());
            h.extend((self.data.len() as u32).to_le_bytes());
            h.extend(2835u32.to_le_bytes());
            h.extend(2835u32.to_le_bytes());
            h.extend(self.clr_used.to_le_bytes());
            h.extend(0u32.to_le_bytes());
            if self.header >= 52 {
                let n = if self.header >= 56 { 4 } else { 3 };
                for m in &self.masks[..n] {
                    h.extend(m.to_le_bytes());
                }
                if self.header >= 108 {
                    h.extend(0x7352_4742u32.to_le_bytes()); // 'sRGB'
                    h.extend([0u8; 36 + 12]);
                }
                if self.header == 124 {
                    h.extend(4u32.to_le_bytes());
                    h.extend([0u8; 12]);
                }
                assert_eq!(h.len(), self.header as usize);
            } else if self.compression == 3 {
                for m in &self.masks[..3] {
                    h.extend(m.to_le_bytes());
                }
            } else if self.compression == 6 {
                for m in &self.masks {
                    h.extend(m.to_le_bytes());
                }
            }
        }
        for &p in &self.palette {
            if self.header == 12 {
                h.extend(&p.to_le_bytes()[..3]);
            } else {
                h.extend(p.to_le_bytes());
            }
        }
        let off = 14 + h.len() as u32;
        let mut f = Vec::new();
        f.extend(b"BM");
        f.extend((off + self.data.len() as u32).to_le_bytes());
        f.extend([0u8; 4]);
        f.extend(off.to_le_bytes());
        f.extend(h);
        f.extend(&self.data);
        f
    }
}

/// Rows of `values` (`bpp` bits each, `w` a row, top row first) packed as
/// a bitmap stores them (bottom-up unless `top_down`).
pub fn pack_rows(values: &[u32], w: usize, bpp: usize, top_down: bool) -> Vec<u8> {
    let h = values.len() / w;
    let stride = (w * bpp).div_ceil(32) * 4;
    let mut out = vec![0u8; stride * h];
    for y in 0..h {
        let r = if top_down { y } else { h - 1 - y };
        let row = &mut out[r * stride..(r + 1) * stride];
        for x in 0..w {
            let v = values[y * w + x];
            match bpp {
                1 | 2 | 4 => {
                    let per = 8 / bpp;
                    row[x / per] |= (v as u8) << (8 - bpp - (x % per) * bpp);
                }
                8 => row[x] = v as u8,
                16 => row[2 * x..2 * x + 2].copy_from_slice(&(v as u16).to_le_bytes()),
                24 => row[3 * x..3 * x + 3].copy_from_slice(&v.to_le_bytes()[..3]),
                _ => row[4 * x..4 * x + 4].copy_from_slice(&v.to_le_bytes()),
            }
        }
        // Junk in the padding, which must not matter.
        for b in row.iter_mut().skip((w * bpp).div_ceil(8)) {
            *b = 0xA5;
        }
    }
    out
}

// ---------------------------------------------------------------------
// PNG

pub fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend((data.len() as u32).to_be_bytes());
    out.extend(kind);
    out.extend(data);
    let mut c = kind.to_vec();
    c.extend(data);
    out.extend(crc32_slow(&c).to_be_bytes());
}

/// CRC-32 bit by bit, apart from the decoder's tables.
pub fn crc32_slow(data: &[u8]) -> u32 {
    let mut c = !0u32;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
    }
    !c
}

/// A PNG image: samples (`channels` a pixel, each `depth` bits, top row
/// first) and how to write them.
pub struct Png {
    pub width: usize,
    pub height: usize,
    pub depth: u8,
    pub colour: u8,
    pub samples: Vec<u16>,
    pub palette: Vec<[u8; 3]>,
    pub trns: Vec<u8>,
    pub interlace: bool,
    /// The filter of each row: 0-4, or 5 for a random one.
    pub filter: u8,
    pub mode: Mode,
    /// IDAT data split into chunks of this size.
    pub idat_size: usize,
    pub seed: u64,
}

pub fn channels(colour: u8) -> usize {
    match colour {
        0 | 3 => 1,
        2 => 3,
        4 => 2,
        _ => 4,
    }
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let p = a as i32 + b as i32 - c as i32;
    let (pa, pb, pc) = ((p - a as i32).abs(), (p - b as i32).abs(), (p - c as i32).abs());
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

impl Png {
    /// The packed bytes of a row of the pixels at `xs` in row `y`.
    fn row(&self, y: usize, xs: &[usize]) -> Vec<u8> {
        let ch = channels(self.colour);
        let bits = ch * self.depth as usize;
        let mut out = vec![0u8; (xs.len() * bits).div_ceil(8)];
        for (i, &x) in xs.iter().enumerate() {
            for c in 0..ch {
                let v = self.samples[(y * self.width + x) * ch + c];
                match self.depth {
                    16 => {
                        out[(i * ch + c) * 2] = (v >> 8) as u8;
                        out[(i * ch + c) * 2 + 1] = v as u8;
                    }
                    8 => out[i * ch + c] = v as u8,
                    d => {
                        let bit = i * d as usize;
                        out[bit / 8] |= (v as u8) << (8 - d as usize - bit % 8);
                    }
                }
            }
        }
        out
    }

    pub fn file(&self) -> Vec<u8> {
        let mut rng = Rng(self.seed | 1);
        let ch = channels(self.colour);
        let bpp = (ch * self.depth as usize).div_ceil(8);
        let mut raw = Vec::new();
        let passes: Vec<(usize, usize, usize, usize)> = if self.interlace {
            vec![(0, 0, 8, 8), (4, 0, 8, 8), (0, 4, 4, 8), (2, 0, 4, 4), (0, 2, 2, 4), (1, 0, 2, 2), (0, 1, 1, 2)]
        } else {
            vec![(0, 0, 1, 1)]
        };
        for (x0, y0, dx, dy) in passes {
            let xs: Vec<usize> = (x0..self.width).step_by(dx).collect();
            if xs.is_empty() {
                continue;
            }
            let mut prior: Option<Vec<u8>> = None;
            for y in (y0..self.height).step_by(dy) {
                let cur = self.row(y, &xs);
                let f = if self.filter == 5 { rng.below(5) as u8 } else { self.filter };
                raw.push(f);
                let up = |i: usize| prior.as_ref().map_or(0, |p| p[i]);
                for i in 0..cur.len() {
                    let a = if i >= bpp { cur[i - bpp] } else { 0 };
                    let c = if i >= bpp { up(i - bpp) } else { 0 };
                    let b = up(i);
                    let pred = match f {
                        0 => 0,
                        1 => a,
                        2 => b,
                        3 => ((a as u16 + b as u16) / 2) as u8,
                        _ => paeth(a, b, c),
                    };
                    raw.push(cur[i].wrapping_sub(pred));
                }
                prior = Some(cur);
            }
        }
        let z = zlib(&raw, self.mode);
        let mut f = crate::png::SIGNATURE.to_vec();
        let mut ihdr = Vec::new();
        ihdr.extend((self.width as u32).to_be_bytes());
        ihdr.extend((self.height as u32).to_be_bytes());
        ihdr.extend([self.depth, self.colour, 0, 0, self.interlace as u8]);
        chunk(&mut f, b"IHDR", &ihdr);
        chunk(&mut f, b"gAMA", &45455u32.to_be_bytes());
        if !self.palette.is_empty() {
            let p: Vec<u8> = self.palette.iter().flatten().copied().collect();
            chunk(&mut f, b"PLTE", &p);
        }
        if !self.trns.is_empty() {
            chunk(&mut f, b"tRNS", &self.trns);
        }
        chunk(&mut f, b"tEXt", b"Comment\0known pixels");
        chunk(&mut f, b"opOs", b"an unknown ancillary chunk");
        for c in z.chunks(self.idat_size.max(1)) {
            chunk(&mut f, b"IDAT", c);
        }
        chunk(&mut f, b"tIME", &[7, 234, 12, 10, 12, 0, 0]);
        chunk(&mut f, b"IEND", &[]);
        f
    }
}

// ---------------------------------------------------------------------
// JPEG

/// Quantization tables of T.81 K.1, in natural order.
const QL: [u16; 64] = [
    16, 11, 10, 16, 24, 40, 51, 61, 12, 12, 14, 19, 26, 58, 60, 55, 14, 13, 16, 24, 40, 57, 69, 56, 14, 17, 22, 29, 51, 87, 80,
    62, 18, 22, 37, 56, 68, 109, 103, 77, 24, 35, 55, 64, 81, 104, 113, 92, 49, 64, 78, 87, 103, 121, 120, 101, 72, 92, 95, 98,
    112, 100, 103, 99,
];
const QC: [u16; 64] = [
    17, 18, 24, 47, 99, 99, 99, 99, 18, 21, 26, 66, 99, 99, 99, 99, 24, 26, 56, 99, 99, 99, 99, 99, 47, 66, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
    99, 99,
];

pub struct Jpeg {
    pub width: usize,
    pub height: usize,
    /// RGB pixels (grey: R used).
    pub rgb: Vec<[u8; 3]>,
    /// Sampling factors (h, v) of each component; one for greyscale.
    pub sampling: Vec<(usize, usize)>,
    /// Quality 1-100 (the tables of K.1 scaled).
    pub quality: u32,
    pub restart: usize,
    /// Each component in its own scan.
    pub separate: bool,
    /// Components stored as R, G, B (an Adobe segment says so).
    pub rgb_space: bool,
}

struct JBits {
    out: Vec<u8>,
    acc: u32,
    n: u32,
}

impl JBits {
    fn put(&mut self, v: u32, k: u32) {
        for i in (0..k).rev() {
            self.acc = self.acc << 1 | (v >> i) & 1;
            self.n += 1;
            if self.n == 8 {
                self.out.push(self.acc as u8);
                if self.acc == 0xFF {
                    self.out.push(0);
                }
                self.acc = 0;
                self.n = 0;
            }
        }
    }
    fn flush(&mut self) {
        while self.n != 0 {
            self.put(1, 1);
        }
    }
}

fn category(v: i32) -> u32 {
    32 - v.unsigned_abs().leading_zeros()
}

/// Symbols of one block: (table: 0 DC / 1 AC, symbol, extra bits, count).
fn block_symbols(coef: &[i32; 64], pred: &mut i32, out: &mut Vec<(u8, u8, u32, u32)>) {
    let zz = crate::jpeg::ZIGZAG;
    let diff = coef[0] - *pred;
    *pred = coef[0];
    let s = category(diff);
    let bits = if diff < 0 { (diff - 1) as u32 & ((1 << s) - 1) } else { diff as u32 };
    out.push((0, s as u8, bits, s));
    let mut run = 0;
    for k in 1..64 {
        let v = coef[zz[k] as usize];
        if v == 0 {
            run += 1;
            continue;
        }
        while run > 15 {
            out.push((1, 0xF0, 0, 0));
            run -= 16;
        }
        let s = category(v);
        let bits = if v < 0 { (v - 1) as u32 & ((1 << s) - 1) } else { v as u32 };
        out.push((1, (run << 4 | s) as u8, bits, s));
        run = 0;
    }
    if run > 0 {
        out.push((1, 0, 0, 0));
    }
}

impl Jpeg {
    pub fn file(&self) -> Vec<u8> {
        let n = self.sampling.len();
        let hmax = self.sampling.iter().map(|s| s.0).max().unwrap();
        let vmax = self.sampling.iter().map(|s| s.1).max().unwrap();
        let mcux = self.width.div_ceil(8 * hmax);
        let mcuy = self.height.div_ceil(8 * vmax);
        let scale = |q: u16| -> u16 {
            let s = if self.quality < 50 { 5000 / self.quality } else { 200 - 2 * self.quality };
            ((q as u32 * s + 50) / 100).clamp(1, 255) as u16
        };
        let qt = [QL.map(scale), QC.map(scale)];
        // Full-size planes of each component, then downsampled and padded
        // to whole MCUs by repeating the edge.
        let mut planes = Vec::new();
        for (c, &(h, v)) in self.sampling.iter().enumerate() {
            let full: Vec<f64> = self
                .rgb
                .iter()
                .map(|p| {
                    let (r, g, b) = (p[0] as f64, p[1] as f64, p[2] as f64);
                    if n == 1 || self.rgb_space {
                        p[c] as f64
                    } else {
                        match c {
                            0 => 0.299 * r + 0.587 * g + 0.114 * b,
                            1 => -0.168736 * r - 0.331264 * g + 0.5 * b + 128.0,
                            _ => 0.5 * r - 0.418688 * g - 0.081312 * b + 128.0,
                        }
                    }
                })
                .collect();
            let (fx, fy) = (hmax / h, vmax / v);
            let (cw, chh) = ((self.width).div_ceil(fx), (self.height).div_ceil(fy));
            let (pw, ph) = (mcux * h * 8, mcuy * v * 8);
            let mut plane = vec![0f64; pw * ph];
            for y in 0..ph {
                for x in 0..pw {
                    let (sx, sy) = (x.min(cw - 1), y.min(chh - 1));
                    let mut sum = 0.0;
                    let mut cnt = 0.0;
                    for dy in 0..fy {
                        for dx in 0..fx {
                            let (ix, iy) = ((sx * fx + dx).min(self.width - 1), (sy * fy + dy).min(self.height - 1));
                            sum += full[iy * self.width + ix];
                            cnt += 1.0;
                        }
                    }
                    plane[y * pw + x] = sum / cnt;
                }
            }
            planes.push((plane, pw, cw, chh));
        }
        // Forward DCT and quantization of every block.
        let cos: Vec<f64> = (0..64).map(|i| (((2 * (i / 8) + 1) * (i % 8)) as f64 * std::f64::consts::PI / 16.0).cos()).collect();
        let fdct = |plane: &[f64], pw: usize, bx: usize, by: usize, q: &[u16; 64]| -> [i32; 64] {
            let mut out = [0i32; 64];
            for v in 0..8 {
                for u in 0..8 {
                    let mut s = 0.0;
                    for y in 0..8 {
                        for x in 0..8 {
                            s += (plane[(by * 8 + y) * pw + bx * 8 + x] - 128.0) * cos[x * 8 + u] * cos[y * 8 + v];
                        }
                    }
                    let cu = if u == 0 { std::f64::consts::FRAC_1_SQRT_2 } else { 1.0 };
                    let cv = if v == 0 { std::f64::consts::FRAC_1_SQRT_2 } else { 1.0 };
                    let f = 0.25 * cu * cv * s;
                    out[v * 8 + u] = (f / q[v * 8 + u] as f64).round() as i32;
                }
            }
            out
        };
        // The scans: list of (components, blocks in MCU order).
        let scans: Vec<Vec<usize>> = if self.separate { (0..n).map(|c| vec![c]).collect() } else { vec![(0..n).collect()] };
        let tbl = |c: usize| if c == 0 || self.rgb_space { 0usize } else { 1 };
        // Per scan, per restart interval: the symbols.
        let mut scan_syms: Vec<Vec<Vec<(u8, u8, u32, u32)>>> = Vec::new();
        for comps in &scans {
            let (nx, ny) = if comps.len() == 1 {
                let p = &planes[comps[0]];
                (p.2.div_ceil(8), p.3.div_ceil(8))
            } else {
                (mcux, mcuy)
            };
            let mut pred = vec![0i32; n];
            let mut chunks = Vec::new();
            let mut cur = Vec::new();
            for m in 0..nx * ny {
                if self.restart > 0 && m > 0 && m % self.restart == 0 {
                    chunks.push(core::mem::take(&mut cur));
                    pred.iter_mut().for_each(|p| *p = 0);
                }
                let (mx, my) = (m % nx, m / nx);
                for &c in comps {
                    let (h, v) = if comps.len() == 1 { (1, 1) } else { self.sampling[c] };
                    for by in 0..v {
                        for bx in 0..h {
                            let coef = fdct(&planes[c].0, planes[c].1, mx * h + bx, my * v + by, &qt[tbl(c)]);
                            let mut syms = Vec::new();
                            block_symbols(&coef, &mut pred[c], &mut syms);
                            for s in syms {
                                cur.push((s.0 + 2 * tbl(c) as u8, s.1, s.2, s.3));
                            }
                        }
                    }
                }
            }
            chunks.push(cur);
            scan_syms.push(chunks);
        }
        // Huffman tables from the symbols' frequencies (K.2), with a
        // dummy symbol so that no code is all ones.
        let mut freq = vec![vec![0u64; 257]; 4];
        for s in scan_syms.iter().flatten().flatten() {
            freq[s.0 as usize][s.1 as usize] += 1;
        }
        let mut tables = Vec::new();
        for f in freq.iter_mut() {
            f[256] = 1;
            let mut len = code_lengths(f, 16);
            len[256] = 0;
            // Removing the dummy may leave a length unused; fine.
            let codes = canonical(&len);
            tables.push((len, codes));
        }
        let mut out = vec![0xFF, 0xD8];
        let seg = |out: &mut Vec<u8>, m: u8, data: &[u8]| {
            out.extend([0xFF, m]);
            out.extend(((data.len() + 2) as u16).to_be_bytes());
            out.extend(data);
        };
        if self.rgb_space {
            let mut a = b"Adobe".to_vec();
            a.extend([0, 100, 0, 0, 0, 0, 0]);
            seg(&mut out, 0xEE, &a);
        } else {
            seg(&mut out, 0xE0, b"JFIF\0\x01\x02\0\0\x01\0\x01\0\0");
        }
        let zz = crate::jpeg::ZIGZAG;
        for (i, q) in qt.iter().enumerate().take(if n == 1 || self.rgb_space { 1 } else { 2 }) {
            let mut d = vec![i as u8];
            d.extend((0..64).map(|k| q[zz[k] as usize] as u8));
            seg(&mut out, 0xDB, &d);
        }
        let mut sof = vec![8];
        sof.extend((self.height as u16).to_be_bytes());
        sof.extend((self.width as u16).to_be_bytes());
        sof.push(n as u8);
        for (c, &(h, v)) in self.sampling.iter().enumerate() {
            let id = if self.rgb_space { b"RGB"[c] } else { c as u8 + 1 };
            sof.extend([id, (h << 4 | v) as u8, tbl(c) as u8]);
        }
        seg(&mut out, 0xC0, &sof);
        for (t, (len, _)) in tables.iter().enumerate() {
            if !len.iter().any(|&l| l > 0) {
                continue;
            }
            let mut d = vec![((t % 2) << 4 | t / 2) as u8];
            for l in 1..=16 {
                d.push(len.iter().filter(|&&x| x as usize == l).count() as u8);
            }
            for l in 1..=16 {
                for (s, &x) in len.iter().enumerate() {
                    if x as usize == l {
                        d.push(s as u8);
                    }
                }
            }
            seg(&mut out, 0xC4, &d);
        }
        if self.restart > 0 {
            seg(&mut out, 0xDD, &(self.restart as u16).to_be_bytes());
        }
        for (comps, chunks) in scans.iter().zip(&scan_syms) {
            let mut sos = vec![comps.len() as u8];
            for &c in comps {
                let id = if self.rgb_space { b"RGB"[c] } else { c as u8 + 1 };
                sos.extend([id, (tbl(c) << 4 | tbl(c)) as u8]);
            }
            sos.extend([0, 63, 0]);
            seg(&mut out, 0xDA, &sos);
            for (i, syms) in chunks.iter().enumerate() {
                let mut b = JBits { out: Vec::new(), acc: 0, n: 0 };
                for &(t, s, bits, nb) in syms {
                    let (len, codes) = &tables[t as usize];
                    b.put(codes[s as usize], len[s as usize] as u32);
                    b.put(bits, nb);
                }
                b.flush();
                out.extend(b.out);
                if i + 1 < chunks.len() {
                    out.extend([0xFF, 0xD0 + (i % 8) as u8]);
                }
            }
        }
        out.extend([0xFF, 0xD9]);
        out
    }
}
