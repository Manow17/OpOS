//! Pixel formats and colour conversion, as measured on Windows 11.
//!
//! Colours are COLORREFs (`0x00BBGGRR`); pixels are the raw values in a
//! bitmap: `0x00RRGGBB` (with whatever is in the top byte) at 32 and 24
//! bits per pixel, 5-5-5 or 5-6-5 at 16, a palette index at 8, 4 and 1.
//!
//! * Into 16 bits the low bits are dropped; out of 16 bits each field is
//!   widened by repeating its top bits (5 bits `c` become `c << 3 | c >> 2`:
//!   0x80 becomes 0x84).
//! * Into a palette the nearest colour wins, by the squared distance in
//!   RGB, the lowest index on a tie (exact at 1 and 4 bits per pixel; at 8
//!   Windows goes through an approximate table instead, so colours that are
//!   not in an 8 bpp palette can map differently there).
//! * A monochrome device bitmap (no palette) is black (0) and white (1);
//!   a colour is white when R + G + B > 382, the nearest of the two.
//!   Blitting into one from colour, a pixel is 1 where it equals the
//!   source DC's background colour; out of one into colour, 0 becomes the
//!   destination DC's text colour and 1 its background colour.

use alloc::vec::Vec;

/// How the bits of a pixel are read.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// A monochrome device bitmap: black and white, no palette.
    Mono,
    /// An index into the bitmap's palette (1, 4 or 8 bits).
    Index,
    Rgb555,
    Rgb565,
    Rgb24,
    Rgb32,
}

/// Red, green and blue of a COLORREF.
pub const fn rgb(cr: u32) -> (u32, u32, u32) {
    (cr & 0xFF, (cr >> 8) & 0xFF, (cr >> 16) & 0xFF)
}

pub const fn colorref(r: u32, g: u32, b: u32) -> u32 {
    r | g << 8 | b << 16
}

/// The palette entry nearest to `cr` (squared RGB distance, lowest index
/// on a tie).
pub fn nearest(pal: &[u32], cr: u32) -> u32 {
    let (r, g, b) = rgb(cr);
    let mut best = u32::MAX;
    let mut at = 0;
    for (i, &p) in pal.iter().enumerate() {
        let (pr, pg, pb) = rgb(p);
        let d = (pr as i32 - r as i32).pow(2) + (pg as i32 - g as i32).pow(2) + (pb as i32 - b as i32).pow(2);
        if (d as u32) < best {
            best = d as u32;
            at = i as u32;
            if d == 0 {
                break;
            }
        }
    }
    at
}

fn widen5(c: u32) -> u32 {
    c << 3 | c >> 2
}

fn widen6(c: u32) -> u32 {
    c << 2 | c >> 4
}

/// The pixel value that stands for colour `cr`.
pub fn to_pixel(kind: Kind, pal: &[u32], cr: u32) -> u32 {
    let (r, g, b) = rgb(cr);
    match kind {
        Kind::Rgb32 | Kind::Rgb24 => r << 16 | g << 8 | b,
        Kind::Rgb555 => (r >> 3) << 10 | (g >> 3) << 5 | b >> 3,
        Kind::Rgb565 => (r >> 3) << 11 | (g >> 2) << 5 | b >> 3,
        Kind::Mono => (r + g + b > 382) as u32,
        Kind::Index => nearest(pal, cr),
    }
}

/// The colour of pixel value `px`.
pub fn to_color(kind: Kind, pal: &[u32], px: u32) -> u32 {
    match kind {
        Kind::Rgb32 | Kind::Rgb24 => colorref((px >> 16) & 0xFF, (px >> 8) & 0xFF, px & 0xFF),
        Kind::Rgb555 => colorref(widen5((px >> 10) & 31), widen5((px >> 5) & 31), widen5(px & 31)),
        Kind::Rgb565 => colorref(widen5((px >> 11) & 31), widen6((px >> 5) & 63), widen5(px & 31)),
        Kind::Mono => {
            if px & 1 != 0 {
                0xFF_FFFF
            } else {
                0
            }
        }
        Kind::Index => pal.get(px as usize).copied().unwrap_or(0),
    }
}

/// The pixels of a bitmap: `base` is the first byte of the top row and
/// `stride` the step from one row to the one below (negative for a
/// bottom-up DIB).
#[derive(Clone, Copy, Debug)]
pub struct Bits {
    pub base: *mut u8,
    pub stride: isize,
    pub width: i32,
    pub height: i32,
    pub bpp: u32,
    pub kind: Kind,
}

impl Bits {
    /// The bytes of one row, rounded up to 4 bytes (DIBs) or to `align`.
    pub const fn row_bytes(width: i32, bpp: u32, align: u32) -> usize {
        let bits = width as usize * bpp as usize;
        let a = align as usize * 8;
        bits.div_ceil(a) * align as usize
    }

    /// The mask of the bits a raster operation works on.
    pub fn mask(&self) -> u32 {
        match self.bpp {
            32 => u32::MAX,
            b => (1u32 << b) - 1,
        }
    }

    fn row(&self, y: i32) -> *mut u8 {
        self.base.wrapping_offset(y as isize * self.stride)
    }

    /// Pixel (x, y), which must be inside the bitmap.
    ///
    /// # Safety
    /// `base`, `stride` and the size must describe memory that can be read.
    pub unsafe fn get(&self, x: i32, y: i32) -> u32 {
        let row = self.row(y);
        // SAFETY: (x, y) is inside the bitmap, per the caller.
        unsafe {
            match self.bpp {
                32 => (row.add(x as usize * 4) as *const u32).read_unaligned(),
                24 => {
                    let p = row.add(x as usize * 3);
                    p.read() as u32 | (p.add(1).read() as u32) << 8 | (p.add(2).read() as u32) << 16
                }
                16 => (row.add(x as usize * 2) as *const u16).read_unaligned() as u32,
                8 => row.add(x as usize).read() as u32,
                4 => (row.add(x as usize / 2).read() >> (if x & 1 == 0 { 4 } else { 0 })) as u32 & 15,
                _ => (row.add(x as usize / 8).read() >> (7 - (x & 7))) as u32 & 1,
            }
        }
    }

    /// Sets pixel (x, y), which must be inside the bitmap.
    ///
    /// # Safety
    /// As [`Bits::get`], and the memory must be writable.
    pub unsafe fn put(&self, x: i32, y: i32, v: u32) {
        let row = self.row(y);
        // SAFETY: (x, y) is inside the bitmap, per the caller.
        unsafe {
            match self.bpp {
                32 => (row.add(x as usize * 4) as *mut u32).write_unaligned(v),
                24 => {
                    let p = row.add(x as usize * 3);
                    p.write(v as u8);
                    p.add(1).write((v >> 8) as u8);
                    p.add(2).write((v >> 16) as u8);
                }
                16 => (row.add(x as usize * 2) as *mut u16).write_unaligned(v as u16),
                8 => row.add(x as usize).write(v as u8),
                4 => {
                    let p = row.add(x as usize / 2);
                    let sh = if x & 1 == 0 { 4 } else { 0 };
                    p.write((p.read() & !(15 << sh)) | ((v as u8 & 15) << sh));
                }
                _ => {
                    let p = row.add(x as usize / 8);
                    let bit = 0x80u8 >> (x & 7);
                    p.write(if v & 1 != 0 { p.read() | bit } else { p.read() & !bit });
                }
            }
        }
    }

    /// Pixels x0..x1 of row y combined with `px` by binary raster
    /// operation `rop2` (R2_*), all inside the bitmap.
    ///
    /// # Safety
    /// As [`Bits::put`].
    pub unsafe fn span(&self, y: i32, x0: i32, x1: i32, rop2: u32, px: u32) {
        if x0 >= x1 {
            return;
        }
        if rop2 == crate::rop::R2_COPYPEN && self.bpp == 32 {
            let row = self.row(y) as *mut u32;
            for x in x0..x1 {
                // SAFETY: inside the bitmap, per the caller.
                unsafe { row.add(x as usize).write_unaligned(px) };
            }
            return;
        }
        let m = self.mask();
        for x in x0..x1 {
            // SAFETY: inside the bitmap, per the caller.
            unsafe {
                let d = self.get(x, y);
                self.put(x, y, crate::rop::rop2(rop2, px, d) & m);
            }
        }
    }
}

/// A pixel buffer of its own, for tests and for scratch rows.
pub struct Owned {
    pub data: Vec<u8>,
    pub bits: Bits,
}

impl Owned {
    pub fn new(width: i32, height: i32, bpp: u32, kind: Kind) -> Owned {
        let stride = Bits::row_bytes(width, bpp, 4);
        let mut data = alloc::vec![0u8; stride * height as usize];
        let bits = Bits { base: data.as_mut_ptr(), stride: stride as isize, width, height, bpp, kind };
        Owned { data, bits }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sixteen_bits_drop_and_widen_as_measured() {
        // 0x808080 into 5-5-5 is 0x4210 and comes back as 0x848484.
        let p = to_pixel(Kind::Rgb555, &[], 0x808080);
        assert_eq!(p, 0x4210);
        assert_eq!(to_color(Kind::Rgb555, &[], p), 0x848484);
        // COLORREF 0x563412 (R 0x12, G 0x34, B 0x56) reads back as 0x523110.
        assert_eq!(to_color(Kind::Rgb555, &[], to_pixel(Kind::Rgb555, &[], 0x563412)), 0x523110);
        // SetPixel RGB(255, 7, 129) wrote 0x7C10 and returned 0x8400FF.
        assert_eq!(to_pixel(Kind::Rgb555, &[], colorref(255, 7, 129)), 0x7C10);
        assert_eq!(to_color(Kind::Rgb555, &[], 0x7C10), 0x8400FF);
    }

    #[test]
    fn nearest_palette_colour_takes_the_lowest_index_on_a_tie() {
        let pal = [0x000000, 0x000080, 0x808080];
        assert_eq!(nearest(&pal, 0x404040), 0); // equally far from black and grey
        assert_eq!(to_pixel(Kind::Mono, &[], 0x808080), 1);
        assert_eq!(to_pixel(Kind::Mono, &[], colorref(0x7F, 0x7F, 0x80)), 0);
    }

    #[test]
    fn pixels_of_every_depth_round_trip() {
        for bpp in [1, 4, 8, 16, 24, 32] {
            let kind = match bpp {
                16 => Kind::Rgb555,
                24 => Kind::Rgb24,
                32 => Kind::Rgb32,
                _ => Kind::Index,
            };
            let o = Owned::new(13, 3, bpp, kind);
            let m = o.bits.mask();
            for y in 0..3 {
                for x in 0..13 {
                    unsafe { o.bits.put(x, y, (x as u32 * 37 + y as u32 * 101) & m) };
                }
            }
            for y in 0..3 {
                for x in 0..13 {
                    assert_eq!(unsafe { o.bits.get(x, y) }, (x as u32 * 37 + y as u32 * 101) & m, "bpp {bpp} at {x},{y}");
                }
            }
        }
    }
}
