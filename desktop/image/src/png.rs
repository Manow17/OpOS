//! PNG, from the PNG specification (ISO/IEC 15948, W3C third edition).
//!
//! * Every colour type and bit depth: greyscale (1, 2, 4, 8, 16 bits),
//!   truecolour (8, 16), indexed (1, 2, 4, 8) with PLTE, greyscale with
//!   alpha (8, 16) and truecolour with alpha (8, 16).
//! * tRNS: a colour key for greyscale and truecolour (compared with the
//!   samples at their own depth; bits above the depth are masked off, as
//!   the third edition asks), alpha for palette entries.
//! * The five filters, and Adam7 interlacing.
//! * IDAT chunks inflated by [`crate::inflate`] into a buffer of exactly
//!   the rows' size; the zlib header and Adler-32 and every chunk's CRC are
//!   checked.
//!
//! Rules where the specification leaves a choice:
//!
//! * 16-bit samples keep their high byte, as Windows's decoder (WIC) does
//!   for colour and alpha (its greyscale path rounds a little differently,
//!   never by more than 1); samples of 1, 2 and 4 bits are scaled to 0-255
//!   exactly (`v * 255 / (2^depth - 1)`).
//! * A palette index beyond PLTE gives opaque black.
//! * A CRC error in any chunk, a missing IEND, IDAT chunks that are not
//!   consecutive, an unknown critical chunk, and image data that is too
//!   short or too long are errors.
//!
//! Ignored, by design: gamma and colour space (gAMA, cHRM, sRGB, iCCP;
//! samples are used as they are stored, which is right for sRGB images,
//! the usual case), sBIT, bKGD (the alpha is kept for the caller to
//! compose), pHYs, text, time, histograms, suggested palettes, Exif, and
//! APNG's animation chunks (the default image is decoded).

use crate::{be32, crc, inflate, Error, Image, Limits};
use alloc::vec::Vec;

pub const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1A, b'\n'];

/// The header (IHDR).
#[derive(Clone, Copy)]
struct Header {
    width: u32,
    height: u32,
    depth: u8,
    colour: u8,
    interlaced: bool,
}

impl Header {
    fn channels(&self) -> usize {
        match self.colour {
            0 | 3 => 1,
            2 => 3,
            4 => 2,
            _ => 4,
        }
    }

    /// Bits per pixel.
    fn bits(&self) -> usize {
        self.channels() * self.depth as usize
    }

    /// Bytes of a row of `w` pixels, without the filter byte.
    fn row_bytes(&self, w: usize) -> usize {
        (w * self.bits()).div_ceil(8)
    }
}

fn parse_header(d: &[u8]) -> Result<Header, Error> {
    if d.len() < 8 || d[..8] != SIGNATURE {
        return Err(if SIGNATURE.starts_with(d) { Error::Truncated } else { Error::UnknownFormat });
    }
    let len = be32(d, 8)?;
    if d.get(12..16) != Some(b"IHDR") && d.len() >= 16 {
        return Err(Error::Corrupt("IHDR is not the first chunk"));
    }
    if len != 13 {
        return Err(Error::Corrupt("IHDR size"));
    }
    let h = d.get(16..29).ok_or(Error::Truncated)?;
    let width = u32::from_be_bytes([h[0], h[1], h[2], h[3]]);
    let height = u32::from_be_bytes([h[4], h[5], h[6], h[7]]);
    let (depth, colour) = (h[8], h[9]);
    if width == 0 || height == 0 || width > 0x7FFF_FFFF || height > 0x7FFF_FFFF {
        return Err(Error::Corrupt("image size"));
    }
    let ok = match colour {
        0 => matches!(depth, 1 | 2 | 4 | 8 | 16),
        3 => matches!(depth, 1 | 2 | 4 | 8),
        2 | 4 | 6 => matches!(depth, 8 | 16),
        _ => false,
    };
    if !ok {
        return Err(Error::Corrupt("colour type and bit depth"));
    }
    if h[10] != 0 || h[11] != 0 {
        return Err(Error::Corrupt("compression or filter method"));
    }
    if h[12] > 1 {
        return Err(Error::Corrupt("interlace method"));
    }
    Ok(Header { width, height, depth, colour, interlaced: h[12] == 1 })
}

/// The size of the PNG image in `d`.
pub fn info(d: &[u8]) -> Result<(u32, u32), Error> {
    let h = parse_header(d)?;
    Ok((h.width, h.height))
}

/// Adam7's passes: first column and row, then the steps between them.
const ADAM7: [(usize, usize, usize, usize); 7] =
    [(0, 0, 8, 8), (4, 0, 8, 8), (0, 4, 4, 8), (2, 0, 4, 4), (0, 2, 2, 4), (1, 0, 2, 2), (0, 1, 1, 2)];

/// The passes of an image: (x0, y0, dx, dy, width, height) of each, the
/// whole image as one pass when it is not interlaced.
fn passes(h: &Header) -> Vec<(usize, usize, usize, usize, usize, usize)> {
    let (w, ht) = (h.width as usize, h.height as usize);
    if !h.interlaced {
        return alloc::vec![(0, 0, 1, 1, w, ht)];
    }
    ADAM7
        .iter()
        .map(|&(x0, y0, dx, dy)| (x0, y0, dx, dy, (w + dx - 1 - x0) / dx, (ht + dy - 1 - y0) / dy))
        .filter(|p| p.4 > 0 && p.5 > 0)
        .collect()
}

/// Decodes the PNG image in `d`.
pub fn decode(d: &[u8], limits: &Limits) -> Result<Image, Error> {
    let h = parse_header(d)?;
    limits.check(h.width as u64, h.height as u64)?;

    // The chunks.
    let mut palette = [0xFF00_0000u32; 256];
    let mut palette_len = 0usize;
    let mut trns: Option<[u16; 3]> = None;
    let mut idat: Vec<u8> = Vec::new();
    let (mut seen_plte, mut seen_trns, mut in_idat, mut idat_done, mut ended) = (false, false, false, false, false);
    let mut pos = 8;
    while pos < d.len() {
        let len = be32(d, pos)? as usize;
        if len > 0x7FFF_FFFF {
            return Err(Error::Corrupt("chunk length"));
        }
        let kind: [u8; 4] = d.get(pos + 4..pos + 8).ok_or(Error::Truncated)?.try_into().unwrap_or([0; 4]);
        let data = d.get(pos + 8..pos + 8 + len).ok_or(Error::Truncated)?;
        let stored = be32(d, pos + 8 + len)?;
        if !kind.iter().all(|c| c.is_ascii_alphabetic()) {
            return Err(Error::Corrupt("chunk type"));
        }
        if crc::update(crc::crc32(&kind), data) != stored {
            return Err(Error::Corrupt("chunk CRC"));
        }
        pos += 12 + len;
        if in_idat && &kind != b"IDAT" {
            in_idat = false;
            idat_done = true;
        }
        match &kind {
            b"IHDR" => {
                if pos != 8 + 12 + 13 {
                    return Err(Error::Corrupt("second IHDR"));
                }
            }
            b"PLTE" => {
                if seen_plte || idat_done || in_idat || seen_trns {
                    return Err(Error::Corrupt("PLTE out of place"));
                }
                if len % 3 != 0 || len == 0 || len > 3 * 256 || (h.colour == 3 && len / 3 > 1 << h.depth) {
                    return Err(Error::Corrupt("PLTE size"));
                }
                seen_plte = true;
                palette_len = len / 3;
                for (i, p) in data.chunks_exact(3).enumerate() {
                    palette[i] = 0xFF00_0000 | (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32;
                }
            }
            b"tRNS" => {
                if seen_trns || idat_done || in_idat || (h.colour == 3 && !seen_plte) {
                    return Err(Error::Corrupt("tRNS out of place"));
                }
                seen_trns = true;
                match h.colour {
                    0 if len == 2 => trns = Some([u16::from_be_bytes([data[0], data[1]]), 0, 0]),
                    2 if len == 6 => {
                        let v = |i: usize| u16::from_be_bytes([data[2 * i], data[2 * i + 1]]);
                        trns = Some([v(0), v(1), v(2)]);
                    }
                    3 if len <= 256 => {
                        // Entries past PLTE (not allowed) change nothing
                        // an index can reach.
                        for (p, &a) in palette.iter_mut().zip(data).take(palette_len) {
                            *p = (*p & 0x00FF_FFFF) | (a as u32) << 24;
                        }
                    }
                    4 | 6 => {} // not allowed; ignored
                    _ => return Err(Error::Corrupt("tRNS size")),
                }
            }
            b"IDAT" => {
                if idat_done {
                    return Err(Error::Corrupt("IDAT chunks not consecutive"));
                }
                in_idat = true;
                idat.try_reserve(len).map_err(|_| Error::OutOfMemory)?;
                idat.extend_from_slice(data);
            }
            b"IEND" => {
                ended = true;
                break;
            }
            _ => {
                if kind[0] & 0x20 == 0 {
                    return Err(Error::Unsupported("unknown critical chunk"));
                }
            }
        }
    }
    if !ended {
        return Err(Error::Truncated);
    }
    if !in_idat && !idat_done {
        return Err(Error::Corrupt("no IDAT"));
    }
    if h.colour == 3 && !seen_plte {
        return Err(Error::Corrupt("no PLTE"));
    }

    // Inflate the rows of every pass at once.
    let passes = passes(&h);
    // (Checked: with limits raised far enough the sizes overflow.)
    let raw_len = passes
        .iter()
        .try_fold(0usize, |n, p| h.row_bytes(p.4).checked_add(1).and_then(|r| p.5.checked_mul(r)).and_then(|r| n.checked_add(r)))
        .ok_or(Error::TooLarge)?;
    // DEFLATE cannot expand by more than 1032 times (258 bytes in 2 bits):
    // refuse before allocating for data that cannot be there.
    if idat.len().saturating_mul(1032).saturating_add(64) < raw_len {
        return Err(Error::Corrupt("not enough image data"));
    }
    let mut raw = crate::alloc_filled(raw_len, 0u8)?;
    let n = inflate::zlib(&idat, &mut raw)?;
    drop(idat);
    if n != raw_len {
        return Err(Error::Corrupt("not enough image data"));
    }

    let mut img = Image::new(h.width, h.height, 0)?;
    let mask: u16 = if h.depth == 16 { 0xFFFF } else { (1u16 << h.depth) - 1 };
    let key = trns.map(|t| [t[0] & mask, t[1] & mask, t[2] & mask]);
    let bpp = h.bits().div_ceil(8);
    let mut at = 0;
    let w = h.width as usize;
    let mut row = Vec::new();
    row.try_reserve_exact(w).map_err(|_| Error::OutOfMemory)?;
    for &(x0, y0, dx, dy, pw, ph) in &passes {
        let stride = 1 + h.row_bytes(pw);
        let pass = &mut raw[at..at + ph * stride];
        at += ph * stride;
        for j in 0..ph {
            let (before, rest) = pass.split_at_mut(j * stride);
            let prior = if j == 0 { None } else { Some(&before[(j - 1) * stride + 1..]) };
            let cur = &mut rest[..stride];
            unfilter(cur[0], &mut cur[1..], prior, bpp)?;
            row.clear();
            to_bgra(&h, &cur[1..], pw, &palette, key, &mut row);
            let y = y0 + j * dy;
            let out = &mut img.pixels[y * w..(y + 1) * w];
            if dx == 1 {
                out.copy_from_slice(&row);
            } else {
                for (i, &p) in row.iter().enumerate() {
                    out[x0 + i * dx] = p;
                }
            }
        }
    }
    if h.colour == 4 || h.colour == 6 || trns.is_some() || (h.colour == 3 && seen_trns) {
        img.find_alpha();
    }
    Ok(img)
}

/// Undoes a row's filter (PNG 9.2), in place; `prior` is the row above,
/// already unfiltered (none for the first row of a pass), `bpp` the bytes
/// per complete pixel (at least 1).
fn unfilter(kind: u8, cur: &mut [u8], prior: Option<&[u8]>, bpp: usize) -> Result<(), Error> {
    let n = cur.len();
    match (kind, prior) {
        (0, _) => {}
        (1, _) | (4, None) => {
            // Sub; Paeth with a row of zeros above is Sub too.
            for i in bpp..n {
                cur[i] = cur[i].wrapping_add(cur[i - bpp]);
            }
        }
        (2, None) => {}
        (2, Some(p)) => {
            for (c, &u) in cur.iter_mut().zip(p) {
                *c = c.wrapping_add(u);
            }
        }
        (3, None) => {
            for i in bpp..n {
                cur[i] = cur[i].wrapping_add(cur[i - bpp] >> 1);
            }
        }
        (3, Some(p)) => {
            for i in 0..bpp.min(n) {
                cur[i] = cur[i].wrapping_add(p[i] >> 1);
            }
            for i in bpp..n {
                cur[i] = cur[i].wrapping_add(((cur[i - bpp] as u16 + p[i] as u16) >> 1) as u8);
            }
        }
        (4, Some(p)) => {
            for i in 0..bpp.min(n) {
                cur[i] = cur[i].wrapping_add(p[i]);
            }
            for i in bpp..n {
                cur[i] = cur[i].wrapping_add(paeth(cur[i - bpp], p[i], p[i - bpp]));
            }
        }
        _ => return Err(Error::Corrupt("filter type")),
    }
    Ok(())
}

/// The Paeth predictor (PNG 9.4).
#[inline(always)]
fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let p = a as i16 + b as i16 - c as i16;
    let pa = (p - a as i16).abs();
    let pb = (p - b as i16).abs();
    let pc = (p - c as i16).abs();
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

/// A 16-bit sample as an 8-bit one: its high byte.
#[inline(always)]
fn to8(v: u16) -> u32 {
    (v >> 8) as u32
}

/// Converts `w` pixels of an unfiltered row to straight BGRA.
fn to_bgra(h: &Header, src: &[u8], w: usize, palette: &[u32; 256], key: Option<[u16; 3]>, out: &mut Vec<u32>) {
    let be = |i: usize| u16::from_be_bytes([src[2 * i], src[2 * i + 1]]);
    match (h.colour, h.depth) {
        (0 | 3, 1 | 2 | 4) => {
            let d = h.depth as usize;
            let per = 8 / d;
            let mask = (1u32 << d) - 1;
            let scale = 255 / mask;
            for x in 0..w {
                let v = (src[x / per] as u32 >> (8 - d - (x % per) * d)) & mask;
                out.push(if h.colour == 3 {
                    palette[v as usize]
                } else {
                    let a = if key.is_some_and(|k| k[0] == v as u16) { 0 } else { 0xFF };
                    a << 24 | (v * scale) * 0x01_0101
                });
            }
        }
        (3, _) => out.extend(src[..w].iter().map(|&i| palette[i as usize])),
        (0, 8) => out.extend(src[..w].iter().map(|&g| {
            let a = if key.is_some_and(|k| k[0] == g as u16) { 0 } else { 0xFF };
            a << 24 | g as u32 * 0x01_0101
        })),
        (0, _) => out.extend((0..w).map(|x| {
            let v = be(x);
            let a = if key.is_some_and(|k| k[0] == v) { 0 } else { 0xFF };
            a << 24 | to8(v) * 0x01_0101
        })),
        (2, 8) => out.extend(src[..3 * w].chunks_exact(3).map(|p| {
            let a = if key.is_some_and(|k| k == [p[0] as u16, p[1] as u16, p[2] as u16]) { 0 } else { 0xFF };
            a << 24 | (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32
        })),
        (2, _) => out.extend((0..w).map(|x| {
            let (r, g, b) = (be(3 * x), be(3 * x + 1), be(3 * x + 2));
            let a = if key == Some([r, g, b]) { 0 } else { 0xFF };
            a << 24 | to8(r) << 16 | to8(g) << 8 | to8(b)
        })),
        (4, 8) => out.extend(src[..2 * w].chunks_exact(2).map(|p| (p[1] as u32) << 24 | p[0] as u32 * 0x01_0101)),
        (4, _) => out.extend((0..w).map(|x| to8(be(2 * x + 1)) << 24 | to8(be(2 * x)) * 0x01_0101)),
        (6, 8) => out.extend(
            src[..4 * w]
                .chunks_exact(4)
                .map(|p| (p[3] as u32) << 24 | (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32),
        ),
        _ => out.extend(
            (0..w).map(|x| to8(be(4 * x + 3)) << 24 | to8(be(4 * x)) << 16 | to8(be(4 * x + 1)) << 8 | to8(be(4 * x + 2))),
        ),
    }
}
