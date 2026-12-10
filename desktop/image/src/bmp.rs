//! Windows bitmaps (`.bmp`), from Microsoft's documentation of
//! `BITMAPFILEHEADER`, `BITMAPCOREHEADER`, `BITMAPINFOHEADER`,
//! `BITMAPV4HEADER` and `BITMAPV5HEADER`.
//!
//! * Headers of 12 bytes (core, OS/2 1.x), 40 (info), 52 and 56 (info with
//!   the masks inside, Adobe's V2 and V3), 108 (V4) and 124 (V5).
//! * 1, 2, 4 and 8 bits per pixel through the colour table, 16 and 32
//!   through bit fields (BI_RGB means 5-5-5 and 8-8-8 with no alpha), 24 as
//!   B, G, R; BI_RLE8 and BI_RLE4; BI_BITFIELDS (masks after an info
//!   header, or in a V2-V5 header, the alpha mask only from V3 on) and
//!   BI_ALPHABITFIELDS (four masks after an info header).
//! * Rows bottom-up (positive height) or top-down (negative height), also
//!   for RLE.
//!
//! Rules where the documentation leaves a choice:
//!
//! * 32 bits with BI_RGB are opaque (the documentation says the fourth
//!   byte is not used), as Windows draws them; alpha comes only from an
//!   alpha mask.
//! * A field of fewer than 8 bits is widened by repeating its bits (5 bits
//!   `v` become `v << 3 | v >> 2`), a wider one keeps its top 8 bits; this
//!   is what Windows's decoder (WIC) gives for 5-5-5 and 5-6-5.
//! * A colour index beyond the colour table gives opaque black.
//! * Pixels an RLE bitmap skips (by a delta or the end of a line or of the
//!   bitmap) are opaque black, as WIC decodes them.
//! * Pixels are taken from `bfOffBits`; a colour table is read up to it.
//!   Missing row padding after the last row is accepted, missing pixels
//!   are not ([`Error::Truncated`]).
//!
//! Left out: OS/2 2.x headers (64 bytes) and bitmap arrays, BI_JPEG and
//! BI_PNG (JPEG and PNG inside a bitmap, which only printers take), 64-bit
//! pixels, CMYK, and colour profiles (V5's own or linked ones).

use crate::{le16, le32, Error, Image, Limits};

const BI_RGB: u32 = 0;
const BI_RLE8: u32 = 1;
const BI_RLE4: u32 = 2;
const BI_BITFIELDS: u32 = 3;
const BI_JPEG: u32 = 4;
const BI_PNG: u32 = 5;
const BI_ALPHABITFIELDS: u32 = 6;

/// What the headers say.
struct Header {
    width: u32,
    height: u32,
    top_down: bool,
    bpp: u32,
    compression: u32,
    /// Red, green, blue and alpha masks.
    masks: [u32; 4],
    /// The colour table: where, how many entries, 3 or 4 bytes each.
    palette_at: usize,
    palette_len: usize,
    entry: usize,
    /// The pixels.
    data_at: usize,
}

fn header(d: &[u8]) -> Result<Header, Error> {
    if !d.starts_with(b"BM") {
        return Err(Error::UnknownFormat);
    }
    let off_bits = le32(d, 10)? as usize;
    let hsize = le32(d, 14)? as usize;
    let (width, height, top_down, bpp, compression, clr_used, entry);
    let mut masks = [0u32; 4];
    let mut palette_at = 14 + hsize;
    match hsize {
        12 => {
            width = le16(d, 18)? as u32;
            height = le16(d, 20)? as u32;
            top_down = false;
            bpp = le16(d, 24)? as u32;
            compression = BI_RGB;
            clr_used = 0;
            entry = 3;
            if !matches!(bpp, 1 | 2 | 4 | 8 | 24) {
                return Err(Error::Corrupt("bits per pixel"));
            }
        }
        40 | 52 | 56 | 108 | 124 => {
            let w = le32(d, 18)? as i32;
            let h = le32(d, 22)? as i32;
            if w <= 0 || h == 0 || h == i32::MIN {
                return Err(Error::Corrupt("bitmap size"));
            }
            width = w as u32;
            height = h.unsigned_abs();
            top_down = h < 0;
            bpp = le16(d, 28)? as u32;
            compression = le32(d, 30)?;
            clr_used = le32(d, 46)?;
            entry = 4;
            if hsize >= 52 {
                for (i, m) in masks.iter_mut().enumerate().take(if hsize >= 56 { 4 } else { 3 }) {
                    *m = le32(d, 54 + 4 * i)?;
                }
            } else if compression == BI_BITFIELDS || compression == BI_ALPHABITFIELDS {
                let n = if compression == BI_BITFIELDS { 3 } else { 4 };
                for (i, m) in masks.iter_mut().enumerate().take(n) {
                    *m = le32(d, 54 + 4 * i)?;
                }
                palette_at += 4 * n;
            }
        }
        64 => return Err(Error::Unsupported("OS/2 2.x bitmap")),
        _ => return Err(Error::Corrupt("bitmap header size")),
    }
    if width == 0 || height == 0 {
        return Err(Error::Corrupt("bitmap size"));
    }
    match compression {
        BI_RGB => {
            if !matches!(bpp, 1 | 2 | 4 | 8 | 16 | 24 | 32) {
                return Err(if bpp == 0 || bpp == 64 { Error::Unsupported("bits per pixel") } else { Error::Corrupt("bits per pixel") });
            }
            masks = match bpp {
                16 => [0x7C00, 0x03E0, 0x001F, 0],
                32 => [0xFF_0000, 0xFF00, 0xFF, 0],
                _ => masks,
            };
        }
        BI_RLE8 if bpp == 8 => {}
        BI_RLE4 if bpp == 4 => {}
        BI_RLE8 | BI_RLE4 => return Err(Error::Corrupt("RLE bits per pixel")),
        BI_BITFIELDS | BI_ALPHABITFIELDS => {
            if bpp != 16 && bpp != 32 {
                return Err(Error::Corrupt("bit fields need 16 or 32 bits per pixel"));
            }
            if compression == BI_BITFIELDS && hsize < 56 {
                masks[3] = 0;
            }
        }
        BI_JPEG | BI_PNG => return Err(Error::Unsupported("JPEG or PNG inside a bitmap")),
        _ => return Err(Error::Unsupported("bitmap compression")),
    }
    if off_bits < palette_at {
        return Err(Error::Corrupt("pixel data overlaps the header"));
    }
    let mut palette_len = 0;
    if bpp <= 8 {
        let max = 1usize << bpp;
        palette_len = if clr_used == 0 || clr_used as usize > max { max } else { clr_used as usize };
        // Some writers give fewer entries than the depth allows; never read
        // the pixels as colours.
        palette_len = palette_len.min((off_bits - palette_at) / entry);
        if palette_at + palette_len * entry > d.len() {
            return Err(Error::Truncated);
        }
    }
    Ok(Header { width, height, top_down, bpp, compression, masks, palette_at, palette_len, entry, data_at: off_bits })
}

/// The size of the bitmap in `d`.
pub fn info(d: &[u8]) -> Result<(u32, u32), Error> {
    let h = header(d)?;
    Ok((h.width, h.height))
}

/// One channel of a bit-field pixel, widened to 8 bits through a table.
struct Field {
    mask: u32,
    shift: u32,
    /// Bits below 8: the widened value of each field value; otherwise
    /// empty, and the top 8 bits are taken.
    table: [u8; 256],
    bits: u32,
}

impl Field {
    fn new(mask: u32) -> Field {
        let shift = if mask == 0 { 0 } else { mask.trailing_zeros() };
        let bits = if mask == 0 { 0 } else { 32 - mask.leading_zeros() - shift };
        let mut table = [0u8; 256];
        if bits > 0 && bits < 8 {
            for (v, t) in table.iter_mut().enumerate().take(1 << bits) {
                *t = widen(v as u32, bits);
            }
        }
        Field { mask, shift, table, bits }
    }

    #[inline(always)]
    fn get(&self, p: u32) -> u32 {
        let v = (p & self.mask) >> self.shift;
        if self.bits >= 8 {
            v >> (self.bits - 8)
        } else {
            self.table[v as usize] as u32
        }
    }
}

/// A field value of `bits` (1-7) bits widened to 8 by repeating its bits.
fn widen(v: u32, bits: u32) -> u8 {
    let mut out = 0u32;
    let mut have = 0;
    while have < 8 {
        out = (out << bits) | v;
        have += bits;
    }
    (out >> (have - 8)) as u8
}

/// Decodes the bitmap in `d`.
pub fn decode(d: &[u8], limits: &Limits) -> Result<Image, Error> {
    let h = header(d)?;
    limits.check(h.width as u64, h.height as u64)?;
    let mut palette = [0xFF00_0000u32; 256];
    for (i, p) in palette.iter_mut().enumerate().take(h.palette_len) {
        let at = h.palette_at + i * h.entry;
        *p = 0xFF00_0000 | (d[at + 2] as u32) << 16 | (d[at + 1] as u32) << 8 | d[at] as u32;
    }
    let data = d.get(h.data_at..).ok_or(Error::Truncated)?;
    let mut img = match h.compression {
        BI_RLE8 | BI_RLE4 => rle(&h, data, &palette)?,
        _ => plain(&h, data, &palette)?,
    };
    img.find_alpha();
    Ok(img)
}

/// Uncompressed rows.
fn plain(h: &Header, data: &[u8], palette: &[u32; 256]) -> Result<Image, Error> {
    let w = h.width as usize;
    let stride = (w * h.bpp as usize).div_ceil(32) * 4;
    let used = (w * h.bpp as usize).div_ceil(8);
    let need = stride * (h.height as usize - 1) + used;
    if data.len() < need {
        return Err(Error::Truncated);
    }
    let mut img = Image::new(h.width, h.height, 0)?;
    let fields = [Field::new(h.masks[0]), Field::new(h.masks[1]), Field::new(h.masks[2]), Field::new(h.masks[3])];
    let opaque = h.masks[3] == 0;
    let plain32 = h.bpp == 32 && h.masks == [0xFF_0000, 0xFF00, 0xFF, 0xFF00_0000];
    for r in 0..h.height as usize {
        let src = &data[r * stride..r * stride + used];
        let y = if h.top_down { r } else { h.height as usize - 1 - r };
        let dst = &mut img.pixels[y * w..(y + 1) * w];
        match h.bpp {
            1 | 2 | 4 | 8 => {
                let bpp = h.bpp as usize;
                let per = 8 / bpp;
                let mask = (1u32 << bpp) - 1;
                for (x, p) in dst.iter_mut().enumerate() {
                    let byte = src[x / per] as u32;
                    let shift = 8 - bpp - (x % per) * bpp;
                    *p = palette[((byte >> shift) & mask) as usize];
                }
            }
            24 => {
                for (p, s) in dst.iter_mut().zip(src.chunks_exact(3)) {
                    *p = 0xFF00_0000 | (s[2] as u32) << 16 | (s[1] as u32) << 8 | s[0] as u32;
                }
            }
            16 => {
                for (p, s) in dst.iter_mut().zip(src.chunks_exact(2)) {
                    *p = field_pixel(&fields, opaque, u16::from_le_bytes([s[0], s[1]]) as u32);
                }
            }
            _ => {
                if plain32 {
                    for (p, s) in dst.iter_mut().zip(src.chunks_exact(4)) {
                        *p = u32::from_le_bytes([s[0], s[1], s[2], s[3]]);
                    }
                } else {
                    for (p, s) in dst.iter_mut().zip(src.chunks_exact(4)) {
                        *p = field_pixel(&fields, opaque, u32::from_le_bytes([s[0], s[1], s[2], s[3]]));
                    }
                }
            }
        }
    }
    Ok(img)
}

#[inline(always)]
fn field_pixel(f: &[Field; 4], opaque: bool, v: u32) -> u32 {
    let a = if opaque { 0xFF } else { f[3].get(v) };
    a << 24 | f[0].get(v) << 16 | f[1].get(v) << 8 | f[2].get(v)
}

/// BI_RLE8 and BI_RLE4: runs of one index (two alternating ones for RLE4),
/// literal runs, and escapes for the end of a line, the end of the bitmap
/// and moving ahead ("delta"). Pixels past the end of a row are dropped.
fn rle(h: &Header, data: &[u8], palette: &[u32; 256]) -> Result<Image, Error> {
    let four = h.compression == BI_RLE4;
    let (w, ht) = (h.width as usize, h.height as usize);
    let mut img = Image::new(h.width, h.height, 0xFF00_0000)?;
    let (mut x, mut y) = (0usize, 0usize);
    let mut i = 0usize;
    let row_of = |y: usize| if h.top_down { y } else { ht - 1 - y };
    loop {
        if y >= ht {
            // Every row is done; whatever follows does not matter.
            break;
        }
        let (n, c) = match (data.get(i), data.get(i + 1)) {
            (Some(&n), Some(&c)) => (n as usize, c),
            _ => return Err(Error::Truncated),
        };
        i += 2;
        if n > 0 {
            let row = row_of(y);
            let end = (x + n).min(w);
            for (k, p) in img.pixels[row * w + x.min(w)..row * w + end].iter_mut().enumerate() {
                let idx = if four { if k % 2 == 0 { c >> 4 } else { c & 15 } } else { c };
                *p = palette[idx as usize];
            }
            x += n;
            continue;
        }
        match c {
            0 => {
                x = 0;
                y += 1;
            }
            1 => break,
            2 => {
                let (dx, dy) = match (data.get(i), data.get(i + 1)) {
                    (Some(&dx), Some(&dy)) => (dx as usize, dy as usize),
                    _ => return Err(Error::Truncated),
                };
                i += 2;
                x += dx;
                y += dy;
            }
            n => {
                let n = n as usize;
                let bytes = if four { n.div_ceil(2) } else { n };
                let lit = data.get(i..i + bytes).ok_or(Error::Truncated)?;
                i += bytes + (bytes & 1);
                let row = row_of(y);
                let end = (x + n).min(w);
                for (k, p) in img.pixels[row * w + x.min(w)..row * w + end].iter_mut().enumerate() {
                    let idx = if four { if k % 2 == 0 { lit[k / 2] >> 4 } else { lit[k / 2] & 15 } } else { lit[k] };
                    *p = palette[idx as usize];
                }
                x += n;
            }
        }
    }
    Ok(img)
}
