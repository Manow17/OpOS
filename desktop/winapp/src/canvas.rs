//! A picture of (part of) a window drawn in memory: shapes with
//! `opos_gfx::paint` (smooth rounded rectangles, anti-aliased strokes)
//! into an image, then text with gdi32 over it, then copied to the
//! window with BitBlt.
//!
//! The image is a 32-bit top-down DIB section selected into a memory
//! device context: [`Canvas::upload`] copies the `opos_gfx` image into
//! it, after which the [`Dc`] draws on the same pixels.

use crate::gdi::Dc;
use crate::sys::*;
use opos_gfx::Image;

/// A memory picture `width` × `height`.
pub struct Canvas {
    /// What `opos_gfx::paint` draws into (premultiplied; keep it opaque).
    pub img: Image,
    dc: usize,
    dib: usize,
    old: usize,
    bits: *mut u32,
}

impl Canvas {
    pub fn new(width: u32, height: u32) -> Option<Canvas> {
        let (w, h) = (width.max(1), height.max(1));
        let mut bmi = [0u8; 40];
        bmi[0..4].copy_from_slice(&40u32.to_le_bytes());
        bmi[4..8].copy_from_slice(&(w as i32).to_le_bytes());
        bmi[8..12].copy_from_slice(&(-(h as i32)).to_le_bytes());
        bmi[12..14].copy_from_slice(&1u16.to_le_bytes());
        bmi[14..16].copy_from_slice(&32u16.to_le_bytes());
        let mut bits: *mut u8 = core::ptr::null_mut();
        // SAFETY: a BITMAPINFOHEADER and an out pointer; what is made is
        // released in drop (or here on failure).
        unsafe {
            let dc = CreateCompatibleDC(0);
            if dc == 0 {
                return None;
            }
            let dib = CreateDIBSection(dc, bmi.as_ptr(), 0, &mut bits, 0, 0);
            if dib == 0 || bits.is_null() {
                DeleteDC(dc);
                return None;
            }
            let old = SelectObject(dc, dib);
            Some(Canvas { img: Image::new(w, h, 0xFF00_0000), dc, dib, old, bits: bits.cast() })
        }
    }

    pub fn width(&self) -> u32 {
        self.img.width
    }

    pub fn height(&self) -> u32 {
        self.img.height
    }

    /// Copies the image into the DIB (before gdi draws over it).
    pub fn upload(&mut self) {
        // SAFETY: the DIB holds width × height pixels; nothing else writes
        // them while gdi is flushed first.
        unsafe {
            GdiFlush();
            core::ptr::copy_nonoverlapping(self.img.pixels.as_ptr(), self.bits, self.img.pixels.len());
        }
    }

    /// Copies part `r` (`[x0, y0, x1, y1]` of the picture) of the image
    /// into the DIB.
    pub fn upload_rect(&mut self, r: [i32; 4]) {
        let w = self.img.width as i32;
        let (x0, y0) = (r[0].clamp(0, w), r[1].clamp(0, self.img.height as i32));
        let (x1, y1) = (r[2].clamp(x0, w), r[3].clamp(y0, self.img.height as i32));
        // SAFETY: rows within the DIB's width × height pixels.
        unsafe {
            GdiFlush();
            for y in y0..y1 {
                let at = (y * w + x0) as usize;
                core::ptr::copy_nonoverlapping(self.img.pixels.as_ptr().add(at), self.bits.add(at), (x1 - x0) as usize);
            }
        }
    }

    /// The device context drawing on the DIB.
    pub fn dc(&self) -> Dc {
        Dc(self.dc)
    }

    /// Copies part `r` of the picture to the same place of device context
    /// `hdc` (a window's).
    pub fn show(&self, hdc: usize, r: [i32; 4]) {
        // SAFETY: plain calls on our memory DC.
        unsafe {
            BitBlt(hdc, r[0], r[1], r[2] - r[0], r[3] - r[1], self.dc, r[0], r[1], SRCCOPY);
        }
    }

    /// Copies the whole picture to (x, y) of `hdc`.
    pub fn show_at(&self, hdc: usize, x: i32, y: i32) {
        // SAFETY: plain calls on our memory DC.
        unsafe {
            BitBlt(hdc, x, y, self.img.width as i32, self.img.height as i32, self.dc, 0, 0, SRCCOPY);
        }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: the objects `new` made.
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.dib);
            DeleteDC(self.dc);
        }
    }
}

/// An opaque pixel of 0xRRGGBB.
pub fn opaque(rgb: u32) -> u32 {
    0xFF00_0000 | (rgb & 0xFF_FFFF)
}

/// Whether the point (x, y) (1/32 pixel, as `opos_gfx::paint::Mask::of`
/// gives them) is within `half` (1/32 pixel) of the segment from `a` to
/// `b` (1/32 pixel): a stroke with square-ish round ends.
pub fn near_segment(x: i64, y: i64, a: (i64, i64), b: (i64, i64), half: i64) -> bool {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let (px, py) = (x - a.0, y - a.1);
    let len2 = dx * dx + dy * dy;
    // The nearest point of the segment, as a fraction t/len2 along it.
    let t = (px * dx + py * dy).clamp(0, len2);
    // Distance² from (x, y) to a + (b - a) t / len2, times len2².
    let (ex, ey) = (px * len2 - dx * t, py * len2 - dy * t);
    if len2 == 0 {
        return px * px + py * py <= half * half;
    }
    // Compare in i128: the products reach 2^80 for long strokes.
    let d2 = i128::from(ex) * i128::from(ex) + i128::from(ey) * i128::from(ey);
    d2 <= i128::from(half) * i128::from(half) * i128::from(len2) * i128::from(len2)
}

/// A mask `w` × `h` of strokes `width` pixels wide along the segments
/// between the points of each path (pixel coordinates in 1/32 pixel
/// units: multiply by `opos_gfx::paint::UNIT`).
pub fn strokes(w: u32, h: u32, paths: &[&[(i64, i64)]], width: i64) -> opos_gfx::paint::Mask {
    let half = width * opos_gfx::paint::UNIT / 2;
    opos_gfx::paint::Mask::of(w, h, |x, y| paths.iter().any(|p| p.windows(2).any(|s| near_segment(x, y, s[0], s[1], half))))
}
