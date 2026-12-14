//! Baseline JPEG, from ITU T.81 (ISO/IEC 10918-1) and JFIF 1.02.
//!
//! * Sequential DCT with Huffman coding and 8-bit samples: SOF0, and SOF1
//!   (extended sequential, which only adds tables a baseline decoder
//!   handles anyway) with 8-bit samples.
//! * One component (greyscale) or three (YCbCr as JFIF defines it; RGB
//!   when an Adobe APP14 segment says "no transform" and there is no JFIF
//!   APP0 segment, or there is neither and the components are named R, G
//!   and B: as Windows's decoder does).
//! * Sampling factors 1-4 where each component's factors divide the
//!   largest ones: 4:4:4, 4:2:2, 4:2:0, 4:4:0, 4:1:1 and the rest.
//! * Interleaved and non-interleaved scans (each component in its own
//!   scan), restart intervals and markers, quantization and Huffman tables
//!   defined anywhere before the scan that uses them.
//!
//! Decoding: Huffman decoding through a table of the first 9 bits (longer
//! codes by the MAXCODE/VALPTR walk of T.81 F.2.2.3), an integer inverse
//! DCT of its own (an even-odd split of the 8-point transform, constants
//! in 13 bits, one extra bit kept between the two passes; dequantized
//! coefficients are clamped to +-4095, which no image with 8-bit samples
//! reaches, so no sum can overflow), chroma upsampled by linear
//! interpolation with JFIF's centred sample positions (each output pixel
//! 3/4 from the nearest chroma sample and 1/4 from the next one, in each
//! direction that is subsampled by 2; nearest sample for other factors),
//! and JFIF's YCbCr to RGB conversion in 16-bit fixed point.
//!
//! Errors: a truncated file, a scan whose data ends early, a restart
//! marker missing or out of order, a Huffman code no table has, too many
//! coefficients in a block, and a component no scan covered are errors.
//! Progressive (SOF2), lossless, hierarchical and arithmetic-coded files,
//! 12-bit samples, four-component (CMYK and YCCK) files and heights given
//! by a DNL marker give [`Error::Unsupported`] without any decoding.
//! Ignored: JFIF thumbnails, Exif (and its orientation), ICC profiles,
//! comments.

use crate::{be16, Error, Image, Limits};
use alloc::vec::Vec;

/// The natural (row-major) index of each zig-zag position.
pub(crate) const ZIGZAG: [u8; 64] = zigzag();

const fn zigzag() -> [u8; 64] {
    let mut z = [0u8; 64];
    let mut k = 0;
    let mut d = 0;
    while d < 15 {
        // Diagonal `d` (row + column), going down on odd diagonals and up
        // on even ones.
        let lo = if d > 7 { d - 7 } else { 0 };
        let hi = if d < 7 { d } else { 7 };
        let mut i = 0;
        while i <= hi - lo {
            let row = if d % 2 == 1 { lo + i } else { hi - i };
            z[k] = (row * 8 + d - row) as u8;
            k += 1;
            i += 1;
        }
        d += 1;
    }
    z
}

/// A Huffman table (T.81 Annex C and F.2.2.3).
#[derive(Clone)]
struct Huffman {
    /// For the next 9 bits: `length << 8 | value`, or 0 when the code is
    /// longer (or no code starts so).
    fast: [u16; 512],
    /// The largest code of each length (1-16), -1 for none.
    maxcode: [i32; 17],
    /// Index of the values of each length minus that length's first code.
    valoff: [i32; 17],
    vals: [u8; 256],
}

impl Huffman {
    fn new(counts: &[u8], vals: &[u8]) -> Result<Huffman, Error> {
        let mut h = Huffman { fast: [0; 512], maxcode: [-1; 17], valoff: [0; 17], vals: [0; 256] };
        h.vals[..vals.len()].copy_from_slice(vals);
        let (mut code, mut k) = (0i32, 0usize);
        for len in 1..=16 {
            let n = counts[len - 1] as usize;
            if code + n as i32 > 1 << len {
                return Err(Error::Corrupt("over-subscribed Huffman table"));
            }
            if n > 0 {
                h.valoff[len] = k as i32 - code;
                for _ in 0..n {
                    if len <= 9 {
                        let first = (code as usize) << (9 - len);
                        let e = (len as u16) << 8 | vals[k] as u16;
                        h.fast[first..first + (1 << (9 - len))].fill(e);
                    }
                    code += 1;
                    k += 1;
                }
                h.maxcode[len] = code - 1;
            }
            code <<= 1;
        }
        Ok(h)
    }

    /// The next value.
    #[inline(always)]
    fn decode(&self, r: &mut Reader) -> Result<u8, Error> {
        r.fill();
        let p = (r.buf >> 48) as u32;
        let e = self.fast[(p >> 7) as usize];
        if e != 0 {
            r.consume((e >> 8) as u32);
            return Ok(e as u8);
        }
        for len in 10..=16 {
            let code = (p >> (16 - len)) as i32;
            if code <= self.maxcode[len] {
                r.consume(len as u32);
                let i = (code + self.valoff[len]) as usize;
                return self.vals.get(i).copied().ok_or(Error::Corrupt("bad Huffman code"));
            }
        }
        Err(Error::Corrupt("bad Huffman code"))
    }
}

/// The entropy-coded data of a scan, most significant bit first, with the
/// zero bytes stuffed after 0xFF taken out. It stops at a marker (or the
/// end of the file) and gives zero bits after it, counting them, so that
/// using any of them is seen.
struct Reader<'a> {
    d: &'a [u8],
    pos: usize,
    buf: u64,
    n: u32,
    marker: bool,
    pad: u32,
}

impl<'a> Reader<'a> {
    fn new(d: &'a [u8], pos: usize) -> Reader<'a> {
        Reader { d, pos, buf: 0, n: 0, marker: false, pad: 0 }
    }

    #[inline(always)]
    fn fill(&mut self) {
        while self.n <= 56 {
            let b = self.byte();
            self.buf |= (b as u64) << (56 - self.n);
            self.n += 8;
        }
    }

    #[inline(always)]
    fn byte(&mut self) -> u8 {
        if !self.marker {
            if let Some(&b) = self.d.get(self.pos) {
                if b != 0xFF {
                    self.pos += 1;
                    return b;
                }
                if self.d.get(self.pos + 1) == Some(&0) {
                    self.pos += 2;
                    return 0xFF;
                }
            }
            // A marker (or fill bytes before one, or the end): stay on it.
            self.marker = true;
        }
        self.pad += 8;
        0
    }

    #[inline(always)]
    fn consume(&mut self, k: u32) {
        self.buf <<= k;
        self.n -= k;
    }

    /// `k` (1-16) bits.
    #[inline(always)]
    fn bits(&mut self, k: u32) -> i32 {
        if self.n < k {
            self.fill();
        }
        let v = (self.buf >> (64 - k)) as i32;
        self.consume(k);
        v
    }

    /// RECEIVE and EXTEND (T.81 F.2.2.1): a `s`-bit difference.
    #[inline(always)]
    fn extend(&mut self, s: u32) -> i32 {
        if s == 0 {
            return 0;
        }
        let v = self.bits(s);
        if v < 1 << (s - 1) { v - (1 << s) + 1 } else { v }
    }

    /// Some of the zero bits added after the data were used.
    fn overrun(&self) -> bool {
        self.n < self.pad
    }

    /// At a restart: the bits left are dropped, and RSTn must come next.
    fn restart(&mut self, n: u8) -> Result<(), Error> {
        let at = next_marker_at(self.d, self.pos);
        match (self.d.get(at), self.d.get(at + 1)) {
            (Some(0xFF), Some(&m)) if m == 0xD0 + n => {}
            (None, _) | (_, None) => return Err(Error::Truncated),
            _ => return Err(Error::Corrupt("restart marker missing")),
        }
        *self = Reader::new(self.d, at + 2);
        Ok(())
    }
}

/// The position of the next marker at or after `pos`: an 0xFF (the last
/// of any fill bytes) followed by neither 0x00 nor 0xFF; the end of `d` if
/// there is none.
fn next_marker_at(d: &[u8], mut pos: usize) -> usize {
    while pos < d.len() {
        if d[pos] == 0xFF {
            match d.get(pos + 1) {
                Some(0x00) => pos += 2,
                Some(0xFF) => pos += 1,
                Some(_) => return pos,
                None => return d.len(),
            }
        } else {
            pos += 1;
        }
    }
    d.len()
}

/// The next marker from `pos` on (bytes before it are skipped): its code
/// and the position after it.
fn next_marker(d: &[u8], pos: usize) -> Result<(u8, usize), Error> {
    let at = next_marker_at(d, pos);
    match d.get(at + 1) {
        Some(&m) => Ok((m, at + 2)),
        None => Err(Error::Truncated),
    }
}

struct Component {
    id: u8,
    h: usize,
    v: usize,
    tq: usize,
    /// Samples a row and rows of the component (T.81 A.1.1).
    w: usize,
    ht: usize,
    /// Blocks a row and rows in `plane` (whole MCUs).
    bw: usize,
    bh: usize,
    plane: Vec<u8>,
    done: bool,
}

struct Frame {
    width: usize,
    height: usize,
    hmax: usize,
    vmax: usize,
    mcux: usize,
    mcuy: usize,
    comps: Vec<Component>,
}

/// The size of the JPEG image in `d`, from its frame header (of any kind
/// of JPEG, so the size of a progressive file is known too).
pub fn info(d: &[u8]) -> Result<(u32, u32), Error> {
    if !d.starts_with(&[0xFF, 0xD8]) {
        return Err(Error::UnknownFormat);
    }
    let mut pos = 2;
    loop {
        let (m, at) = next_marker(d, pos)?;
        pos = at;
        match m {
            0xD8 | 0xD9 | 0xDA => return Err(Error::Corrupt("no frame header")),
            0xD0..=0xD7 | 0x01 => continue,
            _ => {}
        }
        let len = be16(d, pos)? as usize;
        if len < 2 {
            return Err(Error::Corrupt("segment length"));
        }
        if matches!(m, 0xC0..=0xCF) && !matches!(m, 0xC4 | 0xC8 | 0xCC) {
            let (y, x) = (be16(d, pos + 3)?, be16(d, pos + 5)?);
            if y == 0 {
                return Err(Error::Unsupported("height given by a DNL marker"));
            }
            if x == 0 {
                return Err(Error::Corrupt("image size"));
            }
            return Ok((x as u32, y as u32));
        }
        pos += len;
    }
}

/// Decodes the JPEG image in `d`.
pub fn decode(d: &[u8], limits: &Limits) -> Result<Image, Error> {
    if !d.starts_with(&[0xFF, 0xD8]) {
        return Err(Error::UnknownFormat);
    }
    let mut qt = [[0u16; 64]; 4];
    let mut qt_set = [false; 4];
    let mut dc: [Option<Huffman>; 4] = [None, None, None, None];
    let mut ac: [Option<Huffman>; 4] = [None, None, None, None];
    let mut restart = 0usize;
    let mut frame: Option<Frame> = None;
    let mut adobe: Option<u8> = None;
    let mut jfif = false;
    let mut pos = 2;
    loop {
        let (m, at) = next_marker(d, pos)?;
        pos = at;
        match m {
            0xD9 => break,
            0xD8 => return Err(Error::Corrupt("SOI inside the image")),
            0xD0..=0xD7 | 0x01 => continue,
            _ => {}
        }
        let len = be16(d, pos)? as usize;
        if len < 2 {
            return Err(Error::Corrupt("segment length"));
        }
        let seg = d.get(pos + 2..pos + len).ok_or(Error::Truncated)?;
        pos += len;
        match m {
            0xC0 | 0xC1 => {
                if frame.is_some() {
                    return Err(Error::Corrupt("second frame header"));
                }
                frame = Some(parse_frame(seg, limits, d.len() - pos)?);
            }
            0xC2 => return Err(Error::Unsupported("progressive JPEG")),
            0xC3 => return Err(Error::Unsupported("lossless JPEG")),
            0xC5..=0xC7 => return Err(Error::Unsupported("hierarchical JPEG")),
            0xC9..=0xCB | 0xCD..=0xCF => return Err(Error::Unsupported("arithmetic-coded JPEG")),
            0xC4 => parse_dht(seg, &mut dc, &mut ac)?,
            0xDB => parse_dqt(seg, &mut qt, &mut qt_set)?,
            0xDD => {
                if seg.len() != 2 {
                    return Err(Error::Corrupt("DRI length"));
                }
                restart = be16(seg, 0)? as usize;
            }
            0xDC => return Err(Error::Unsupported("DNL marker")),
            0xDA => {
                let f = frame.as_mut().ok_or(Error::Corrupt("scan before the frame header"))?;
                pos = scan(seg, d, pos, f, &qt, &qt_set, &dc, &ac, restart)?;
            }
            0xE0 => jfif |= seg.starts_with(b"JFIF\0"),
            0xEE => {
                if seg.len() >= 12 && seg.starts_with(b"Adobe") {
                    adobe = Some(seg[11]);
                }
            }
            _ => {}
        }
    }
    let f = frame.ok_or(Error::Corrupt("no frame header"))?;
    if f.comps.iter().any(|c| !c.done) {
        return Err(Error::Corrupt("a component is in no scan"));
    }
    output(&f, adobe, jfif)
}

fn parse_frame(seg: &[u8], limits: &Limits, rest: usize) -> Result<Frame, Error> {
    if seg.len() < 6 {
        return Err(Error::Truncated);
    }
    if seg[0] != 8 {
        return Err(Error::Unsupported("samples of more than 8 bits"));
    }
    let height = be16(seg, 1)? as usize;
    let width = be16(seg, 3)? as usize;
    let nf = seg[5] as usize;
    if height == 0 {
        return Err(Error::Unsupported("height given by a DNL marker"));
    }
    if width == 0 {
        return Err(Error::Corrupt("image size"));
    }
    match nf {
        1 | 3 => {}
        4 => return Err(Error::Unsupported("four-component (CMYK) JPEG")),
        _ => return Err(Error::Corrupt("number of components")),
    }
    if seg.len() != 6 + 3 * nf {
        return Err(Error::Corrupt("frame header length"));
    }
    limits.check(width as u64, height as u64)?;
    let mut comps = Vec::new();
    for i in 0..nf {
        let c = &seg[6 + 3 * i..9 + 3 * i];
        let (h, v, tq) = ((c[1] >> 4) as usize, (c[1] & 15) as usize, c[2] as usize);
        if !(1..=4).contains(&h) || !(1..=4).contains(&v) || tq > 3 {
            return Err(Error::Corrupt("component parameters"));
        }
        if comps.iter().any(|x: &Component| x.id == c[0]) {
            return Err(Error::Corrupt("two components with one identifier"));
        }
        comps.push(Component { id: c[0], h, v, tq, w: 0, ht: 0, bw: 0, bh: 0, plane: Vec::new(), done: false });
    }
    let hmax = comps.iter().map(|c| c.h).max().unwrap_or(1);
    let vmax = comps.iter().map(|c| c.v).max().unwrap_or(1);
    if comps.iter().any(|c| hmax % c.h != 0 || vmax % c.v != 0) {
        return Err(Error::Unsupported("sampling factors that do not divide the largest"));
    }
    let mcux = width.div_ceil(8 * hmax);
    let mcuy = height.div_ceil(8 * vmax);
    let mut least_blocks = 0;
    for c in comps.iter_mut() {
        c.w = (width * c.h).div_ceil(hmax);
        c.ht = (height * c.v).div_ceil(vmax);
        c.bw = mcux * c.h;
        c.bh = mcuy * c.v;
        least_blocks += c.w.div_ceil(8) * c.ht.div_ceil(8);
    }
    // Each block takes at least two bits (a DC code and an end of block):
    // refuse before allocating for data that cannot be there.
    if rest.saturating_mul(4) < least_blocks {
        return Err(Error::Truncated);
    }
    for c in comps.iter_mut() {
        c.plane = crate::alloc_filled(c.bw * 8 * c.bh * 8, 0u8)?;
    }
    Ok(Frame { width, height, hmax, vmax, mcux, mcuy, comps })
}

fn parse_dht(mut seg: &[u8], dc: &mut [Option<Huffman>; 4], ac: &mut [Option<Huffman>; 4]) -> Result<(), Error> {
    while !seg.is_empty() {
        if seg.len() < 17 {
            return Err(Error::Truncated);
        }
        let (class, id) = (seg[0] >> 4, (seg[0] & 15) as usize);
        if class > 1 || id > 3 {
            return Err(Error::Corrupt("Huffman table class or number"));
        }
        let counts = &seg[1..17];
        let total: usize = counts.iter().map(|&c| c as usize).sum();
        if total > 256 {
            return Err(Error::Corrupt("Huffman table size"));
        }
        let vals = seg.get(17..17 + total).ok_or(Error::Truncated)?;
        let h = Huffman::new(counts, vals)?;
        if class == 0 { dc[id] = Some(h) } else { ac[id] = Some(h) }
        seg = &seg[17 + total..];
    }
    Ok(())
}

fn parse_dqt(mut seg: &[u8], qt: &mut [[u16; 64]; 4], set: &mut [bool; 4]) -> Result<(), Error> {
    while !seg.is_empty() {
        let (p, id) = (seg[0] >> 4, (seg[0] & 15) as usize);
        if p > 1 || id > 3 {
            return Err(Error::Corrupt("quantization table precision or number"));
        }
        let n = if p == 0 { 64 } else { 128 };
        let t = seg.get(1..1 + n).ok_or(Error::Truncated)?;
        for k in 0..64 {
            // Kept in zig-zag order, as the coefficients arrive.
            qt[id][k] = if p == 0 { t[k] as u16 } else { u16::from_be_bytes([t[2 * k], t[2 * k + 1]]) };
        }
        set[id] = true;
        seg = &seg[1 + n..];
    }
    Ok(())
}

/// Decodes a scan whose header is `seg` and whose data starts at `pos`;
/// returns the position of the marker after it.
#[allow(clippy::too_many_arguments)]
fn scan(
    seg: &[u8],
    d: &[u8],
    pos: usize,
    f: &mut Frame,
    qt: &[[u16; 64]; 4],
    qt_set: &[bool; 4],
    dc: &[Option<Huffman>; 4],
    ac: &[Option<Huffman>; 4],
    restart: usize,
) -> Result<usize, Error> {
    let ns = *seg.first().ok_or(Error::Truncated)? as usize;
    if ns == 0 || ns > f.comps.len() || seg.len() != 4 + 2 * ns {
        return Err(Error::Corrupt("scan header"));
    }
    // The scan's components: index in the frame, DC and AC tables.
    let mut sc: Vec<(usize, &Huffman, &Huffman)> = Vec::new();
    for i in 0..ns {
        let (cid, t) = (seg[1 + 2 * i], seg[2 + 2 * i]);
        let ci = f.comps.iter().position(|c| c.id == cid).ok_or(Error::Corrupt("scan names no component"))?;
        if sc.iter().any(|s| s.0 == ci) || f.comps[ci].done {
            return Err(Error::Corrupt("component scanned twice"));
        }
        let (td, ta) = ((t >> 4) as usize, (t & 15) as usize);
        let hd = dc.get(td).and_then(|h| h.as_ref()).ok_or(Error::Corrupt("missing Huffman table"))?;
        let ha = ac.get(ta).and_then(|h| h.as_ref()).ok_or(Error::Corrupt("missing Huffman table"))?;
        if !qt_set[f.comps[ci].tq] {
            return Err(Error::Corrupt("missing quantization table"));
        }
        sc.push((ci, hd, ha));
    }
    let tail = &seg[1 + 2 * ns..];
    if tail != [0, 63, 0] {
        return Err(Error::Corrupt("not a sequential scan"));
    }
    if ns > 1 && sc.iter().map(|s| f.comps[s.0].h * f.comps[s.0].v).sum::<usize>() > 10 {
        return Err(Error::Corrupt("more than 10 blocks in an MCU"));
    }
    let (nx, ny) = if ns == 1 {
        let c = &f.comps[sc[0].0];
        (c.w.div_ceil(8), c.ht.div_ceil(8))
    } else {
        (f.mcux, f.mcuy)
    };
    let mut r = Reader::new(d, pos);
    let mut pred = [0i32; 4];
    let mut coef = [0i32; 64];
    let mut rst = 0u8;
    for m in 0..nx * ny {
        if restart > 0 && m > 0 && m % restart == 0 {
            if r.overrun() {
                return Err(if r.pos >= d.len() { Error::Truncated } else { Error::Corrupt("scan data ends early") });
            }
            r.restart(rst)?;
            rst = (rst + 1) & 7;
            pred = [0; 4];
        }
        let (mx, my) = (m % nx, m / nx);
        for (k, &(ci, hd, ha)) in sc.iter().enumerate() {
            let c = &mut f.comps[ci];
            let q = &qt[c.tq];
            let (bh, bv) = if ns == 1 { (1, 1) } else { (c.h, c.v) };
            let stride = c.bw * 8;
            for v in 0..bv {
                for h in 0..bh {
                    let last = block(&mut r, hd, ha, &mut pred[k], q, &mut coef)?;
                    let (bx, by) = (mx * bh + h, my * bv + v);
                    let at = by * 8 * stride + bx * 8;
                    idct(&mut coef, last, &mut c.plane[at..], stride);
                }
            }
        }
        if r.overrun() {
            return Err(if r.pos >= d.len() { Error::Truncated } else { Error::Corrupt("scan data ends early") });
        }
    }
    for s in &sc {
        f.comps[s.0].done = true;
    }
    Ok(next_marker_at(d, r.pos))
}

/// Decodes one block's coefficients into `coef` (natural order,
/// dequantized and clamped); returns the zig-zag position of the last one
/// that is not zero.
#[inline(always)]
fn block(r: &mut Reader, hd: &Huffman, ha: &Huffman, pred: &mut i32, q: &[u16; 64], coef: &mut [i32; 64]) -> Result<usize, Error> {
    let t = hd.decode(r)? as u32;
    if t > 15 {
        return Err(Error::Corrupt("DC difference size"));
    }
    *pred = pred.wrapping_add(r.extend(t));
    coef[0] = dequant(*pred, q[0]);
    let mut last = 0;
    let mut k = 1;
    while k < 64 {
        let rs = ha.decode(r)? as usize;
        let (run, s) = (rs >> 4, (rs & 15) as u32);
        if s == 0 {
            if run == 15 {
                k += 16;
                continue;
            }
            break;
        }
        k += run;
        if k > 63 {
            return Err(Error::Corrupt("too many coefficients in a block"));
        }
        coef[ZIGZAG[k] as usize] = dequant(r.extend(s), q[k]);
        last = k;
        k += 1;
    }
    Ok(last)
}

#[inline(always)]
fn dequant(v: i32, q: u16) -> i32 {
    (v.clamp(-32767, 32767) * q as i32).clamp(-4095, 4095)
}

// cos(k * pi / 16) in 13-bit fixed point.
const C1: i32 = 8035;
const C2: i32 = 7568;
const C3: i32 = 6811;
const C4: i32 = 5793;
const C5: i32 = 4551;
const C6: i32 = 3135;
const C7: i32 = 1598;

/// The 8-point inverse DCT without its 1/2 factor (the DC term weighted by
/// cos(pi/4)), as an even part (inputs 0, 2, 4, 6) and an odd part (1, 3,
/// 5, 7): `x[n] = E[n] + O[n]`, `x[7 - n] = E[n] - O[n]`. The results are
/// scaled by 2^13.
#[inline(always)]
fn idct8(x: [i32; 8]) -> [i32; 8] {
    let t0 = (x[0] + x[4]) * C4;
    let t1 = (x[0] - x[4]) * C4;
    let z = (x[2] + x[6]) * C6;
    let t2 = z + x[2] * (C2 - C6);
    let t3 = z - x[6] * (C2 + C6);
    let e = [t0 + t2, t1 + t3, t1 - t3, t0 - t2];
    let o = [
        C1 * x[1] + C3 * x[3] + C5 * x[5] + C7 * x[7],
        C3 * x[1] - C7 * x[3] - C1 * x[5] - C5 * x[7],
        C5 * x[1] - C1 * x[3] + C7 * x[5] + C3 * x[7],
        C7 * x[1] - C5 * x[3] + C3 * x[5] - C1 * x[7],
    ];
    [e[0] + o[0], e[1] + o[1], e[2] + o[2], e[3] + o[3], e[3] - o[3], e[2] - o[2], e[1] - o[1], e[0] - o[0]]
}

/// The 2-D inverse DCT of `coef` (|values| <= 4095), level-shifted and
/// clamped, into 8 rows of `out` `stride` apart; `coef` is left zeroed.
/// `last` is the zig-zag position of the last coefficient that is not
/// zero. Pass 1 (columns) keeps one extra bit; pass 2 (rows) divides by
/// 2^(13 + 1) and by 4 (the two 1/2 factors), so the largest sum is
/// 4095 * 43284 / 2^12 * 43284 < 2^31.
pub(crate) fn idct(coef: &mut [i32; 64], last: usize, out: &mut [u8], stride: usize) {
    const SHIFT: u32 = 16;
    const BIAS: i32 = (128 << SHIFT) + (1 << (SHIFT - 1));
    let pix = |v: i32| ((v + BIAS) >> SHIFT).clamp(0, 255) as u8;
    if last == 0 {
        let dc = (coef[0] * C4 + (1 << 11)) >> 12;
        let p = pix(dc * C4);
        for y in 0..8 {
            out[y * stride..y * stride + 8].fill(p);
        }
        coef[0] = 0;
        return;
    }
    let mut ws = [0i32; 64];
    for c in 0..8 {
        if (1..8).all(|k| coef[k * 8 + c] == 0) {
            let v = (coef[c] * C4 + (1 << 11)) >> 12;
            for n in 0..8 {
                ws[n * 8 + c] = v;
            }
            continue;
        }
        let x = idct8(core::array::from_fn(|k| coef[k * 8 + c]));
        for n in 0..8 {
            ws[n * 8 + c] = (x[n] + (1 << 11)) >> 12;
        }
    }
    for r in 0..8 {
        let x = idct8(ws[r * 8..r * 8 + 8].try_into().unwrap_or([0; 8]));
        let o = &mut out[r * stride..r * stride + 8];
        for n in 0..8 {
            o[n] = pix(x[n]);
        }
    }
    coef.fill(0);
}

/// Upsamples row `y` of component `c` (by `fx` across and `fy` down) to
/// `out` (`width` samples).
fn upsample(c: &Component, fx: usize, fy: usize, y: usize, out: &mut [u8], tmp: &mut [u16]) {
    let stride = c.bw * 8;
    let row = |i: usize| &c.plane[i * stride..i * stride + c.w];
    if fx == 1 && fy == 1 {
        out.copy_from_slice(&row(y)[..out.len()]);
        return;
    }
    // Vertically: the column values in `tmp`, times 4 (`shift` 2) when
    // interpolated.
    let shift = if fy == 2 {
        let sy = y / 2;
        let other = if y % 2 == 0 { sy.saturating_sub(1) } else { (sy + 1).min(c.ht - 1) };
        for ((t, &a), &b) in tmp.iter_mut().zip(row(sy)).zip(row(other)) {
            *t = 3 * a as u16 + b as u16;
        }
        2
    } else {
        for (t, &a) in tmp.iter_mut().zip(row(y / fy)) {
            *t = a as u16;
        }
        0
    };
    let tmp = &tmp[..c.w];
    if fx == 2 {
        // Each sample gives two outputs: 3/4 of it with 1/4 of its left
        // neighbour, then with 1/4 of its right one (the edge repeated).
        let shift = shift + 2;
        let round = 1u32 << (shift - 1);
        let last = c.w - 1;
        for (i, pair) in out.chunks_mut(2).enumerate() {
            let m = 3 * tmp[i] as u32 + round;
            pair[0] = ((m + tmp[i.saturating_sub(1)] as u32) >> shift) as u8;
            if let Some(o) = pair.get_mut(1) {
                *o = ((m + tmp[(i + 1).min(last)] as u32) >> shift) as u8;
            }
        }
    } else {
        // The nearest sample, repeated `fx` times.
        let round = (1u32 << shift) >> 1;
        for (chunk, &t) in out.chunks_mut(fx).zip(tmp) {
            chunk.fill(((t as u32 + round) >> shift) as u8);
        }
    }
}

/// Upsamples and converts the planes to the image.
fn output(f: &Frame, adobe: Option<u8>, jfif: bool) -> Result<Image, Error> {
    let (w, h) = (f.width, f.height);
    let mut img = Image::new(w as u32, h as u32, 0)?;
    let n = f.comps.len();
    let mut rows: Vec<Vec<u8>> = Vec::new();
    let mut tmp = crate::alloc_filled(f.comps.iter().map(|c| c.w).max().unwrap_or(0), 0u16)?;
    for _ in 0..n {
        rows.push(crate::alloc_filled(w, 0u8)?);
    }
    let rgb = n == 3 && ((adobe == Some(0) && !jfif) || (adobe.is_none() && f.comps.iter().map(|c| c.id).eq(*b"RGB")));
    for y in 0..h {
        for (c, row) in f.comps.iter().zip(rows.iter_mut()) {
            let (fx, fy) = (f.hmax / c.h, f.vmax / c.v);
            if n == 1 {
                // A single component is never subsampled.
                let stride = c.bw * 8;
                row.copy_from_slice(&c.plane[y * stride..y * stride + w]);
            } else {
                upsample(c, fx, fy, y, row, &mut tmp);
            }
        }
        let out = &mut img.pixels[y * w..(y + 1) * w];
        if n == 1 {
            for (o, &g) in out.iter_mut().zip(&rows[0]) {
                *o = 0xFF00_0000 | g as u32 * 0x01_0101;
            }
        } else if rgb {
            for (x, o) in out.iter_mut().enumerate() {
                *o = 0xFF00_0000 | (rows[0][x] as u32) << 16 | (rows[1][x] as u32) << 8 | rows[2][x] as u32;
            }
        } else {
            for (((o, &l), &cb), &cr) in out.iter_mut().zip(&rows[0]).zip(&rows[1]).zip(&rows[2]) {
                *o = ycc(l, cb, cr);
            }
        }
    }
    Ok(img)
}

/// JFIF's YCbCr to RGB: R = Y + 1.402 Cr', G = Y - 0.344136 Cb' - 0.714136
/// Cr', B = Y + 1.772 Cb' (Cb' and Cr' less 128), in 16-bit fixed point,
/// rounded and clamped.
#[inline(always)]
fn ycc(y: u8, cb: u8, cr: u8) -> u32 {
    let (y, cb, cr) = (y as i32, cb as i32 - 128, cr as i32 - 128);
    let r = y + ((91881 * cr + 32768) >> 16);
    let g = y + ((-22554 * cb - 46802 * cr + 32768) >> 16);
    let b = y + ((116130 * cb + 32768) >> 16);
    0xFF00_0000 | (r.clamp(0, 255) as u32) << 16 | (g.clamp(0, 255) as u32) << 8 | b.clamp(0, 255) as u32
}
