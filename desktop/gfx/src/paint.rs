//! Drawing into images: the shapes the theme is made of.
//!
//! Rectangles, rounded rectangles and their 1-pixel rims, coverage masks
//! blended in a colour (text, glyphs), and the caption buttons' glyphs.
//! Shapes are measured like the rounded corners are ([`crate::corner`]):
//! 16 x 16 samples per pixel, in integers, so the same shape always gives
//! the same bytes. Colours are premultiplied; every operation is "source
//! over" what the image holds.

use crate::corner::{CornerMask, clamp_radius};
use crate::image::Image;
use crate::pixel::{div255, over, premultiply, scale};
use crate::rect::Rect;
use alloc::vec;
use alloc::vec::Vec;

/// A coverage mask: `width x height` bytes, 0 (outside) to 255.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mask {
    pub width: u32,
    pub height: u32,
    pub cover: Vec<u8>,
}

/// Samples per pixel along each axis.
const SAMPLES: i64 = 16;
/// Positions are in 1/32 pixel: sample `k` of pixel `i` is at
/// `32 i + 2 k + 1`.
pub const UNIT: i64 = 2 * SAMPLES;

impl Mask {
    /// The coverage of the shape `inside` says a point (in 1/32 pixel) is
    /// in, over `width x height` pixels.
    pub fn of(width: u32, height: u32, inside: impl Fn(i64, i64) -> bool) -> Mask {
        let mut cover = vec![0u8; (width * height) as usize];
        for j in 0..height as i64 {
            for i in 0..width as i64 {
                let mut n = 0i64;
                for sy in 0..SAMPLES {
                    let y = UNIT * j + 2 * sy + 1;
                    for sx in 0..SAMPLES {
                        if inside(UNIT * i + 2 * sx + 1, y) {
                            n += 1;
                        }
                    }
                }
                cover[(j * width as i64 + i) as usize] = ((n * 255 + SAMPLES * SAMPLES / 2) / (SAMPLES * SAMPLES)) as u8;
            }
        }
        Mask { width, height, cover }
    }

    pub fn at(&self, x: u32, y: u32) -> u8 {
        self.cover[(y * self.width + x) as usize]
    }
}

/// Whether point `(x, y)` (1/32 pixel) lies in the rectangle `[x0, x1) x
/// [y0, y1)` (1/32 pixel) with corners of radius `r` (1/32 pixel).
pub fn in_round_rect(x: i64, y: i64, x0: i64, y0: i64, x1: i64, y1: i64, r: i64) -> bool {
    if x < x0 || x >= x1 || y < y0 || y >= y1 {
        return false;
    }
    let cx = if x < x0 + r {
        x0 + r
    } else if x >= x1 - r {
        x1 - r
    } else {
        return true;
    };
    let cy = if y < y0 + r {
        y0 + r
    } else if y >= y1 - r {
        y1 - r
    } else {
        return true;
    };
    (x - cx) * (x - cx) + (y - cy) * (y - cy) <= r * r
}

/// Blends `color` over `r` (clipped to the image).
pub fn fill(img: &mut Image, r: Rect, color: u32) {
    let r = r.intersect(&Rect::new(0, 0, img.width as i32, img.height as i32));
    for y in r.y0..r.y1 {
        for p in &mut img.row_mut(y as u32)[r.x0 as usize..r.x1 as usize] {
            *p = over(color, *p);
        }
    }
}

/// Replaces `r` (clipped) with `color`.
pub fn set(img: &mut Image, r: Rect, color: u32) {
    img.fill_rect(r, color);
}

/// Blends `color` through `mask` placed with its top-left at `(x, y)`.
pub fn blend_mask(img: &mut Image, x: i32, y: i32, mask: &Mask, color: u32) {
    blend_cover(img, x, y, mask.width, mask.height, &mask.cover, color, None);
}

/// Blends `color` through `width x height` coverage bytes placed at
/// `(x, y)`, clipped to the image and to `clip` (image coordinates).
#[allow(clippy::too_many_arguments)]
pub fn blend_cover(img: &mut Image, x: i32, y: i32, width: u32, height: u32, cover: &[u8], color: u32, clip: Option<Rect>) {
    let mut room = Rect::new(0, 0, img.width as i32, img.height as i32);
    if let Some(c) = clip {
        room = room.intersect(&c);
    }
    let r = Rect::new(x, y, width as i32, height as i32).intersect(&room);
    for py in r.y0..r.y1 {
        let row = &cover[((py - y) as u32 * width) as usize..];
        let dst = img.row_mut(py as u32);
        for px in r.x0..r.x1 {
            let c = u32::from(row[(px - x) as usize]);
            if c != 0 {
                let d = &mut dst[px as usize];
                *d = over(scale(color, c), *d);
            }
        }
    }
}

/// A rounded rectangle of `w x h` pixels with corners of `radius`.
pub fn round_rect(w: u32, h: u32, radius: u32) -> Mask {
    let r = i64::from(clamp_radius(radius, w, h)) * UNIT;
    Mask::of(w, h, |x, y| in_round_rect(x, y, 0, 0, i64::from(w) * UNIT, i64::from(h) * UNIT, r))
}

/// Blends `color` over a rounded rectangle.
pub fn fill_round(img: &mut Image, r: Rect, radius: u32, color: u32) {
    if r.is_empty() {
        return;
    }
    let m = round_rect(r.width() as u32, r.height() as u32, radius);
    blend_mask(img, r.x0, r.y0, &m, color);
}

/// The 1-pixel rim inside a `w x h` rectangle whose corners have
/// `radius` (as the layer's own corner mask makes them): per pixel, the
/// part of the covered area that is not inside the rectangle shrunk by a
/// pixel (with corners of `radius - 1`), as a fraction of the covered area.
/// Blended over a layer's pixels and then cut by its corner mask, it gives
/// a rim exactly one pixel wide along the curve.
pub fn rim(w: u32, h: u32, radius: u32) -> Mask {
    let r = clamp_radius(radius, w, h);
    let outer = (r > 0).then(|| CornerMask::new(r));
    let inner_r = r.saturating_sub(1);
    let inner = (inner_r > 0).then(|| CornerMask::new(inner_r));
    let mut cover = vec![0u8; (w * h) as usize];
    for y in 0..h {
        for x in 0..w {
            let o = outer.as_ref().map_or(255, |m| m.at(x, y, w, h));
            let i = if x == 0 || y == 0 || x + 1 >= w || y + 1 >= h {
                0
            } else {
                inner.as_ref().map_or(255, |m| m.at(x - 1, y - 1, w - 2, h - 2))
            };
            let v = if o == 0 { 0 } else { 255 - (u32::from(i.min(o)) * 255 + u32::from(o) / 2) / u32::from(o) };
            cover[(y * w + x) as usize] = v as u8;
        }
    }
    Mask { width: w, height: h, cover }
}

/// The caption buttons' glyphs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Glyph {
    Minimize,
    Maximize,
    Restore,
    Close,
}

/// A glyph `size` pixels square, its strokes 1 pixel wide on whole pixels
/// (the close cross: 1.25 pixels across, anti-aliased).
pub fn glyph(g: Glyph, size: u32) -> Mask {
    let s = i64::from(size) * UNIT;
    let px = UNIT;
    // The rim of a square [x0, x1) x [y0, y1) (pixels), corners rounded
    // by `r` (pixels, as a fraction: 1/32).
    let square = move |x: i64, y: i64, x0: i64, y0: i64, x1: i64, y1: i64, r: i64| {
        in_round_rect(x, y, x0 * px, y0 * px, x1 * px, y1 * px, r) && !in_round_rect(x, y, (x0 + 1) * px, (y0 + 1) * px, (x1 - 1) * px, (y1 - 1) * px, (r - px).max(0))
    };
    let n = i64::from(size);
    match g {
        Glyph::Minimize => Mask::of(size, size, |x, y| y >= (n / 2) * px && y < (n / 2 + 1) * px && x >= 0 && x < s),
        Glyph::Maximize => Mask::of(size, size, |x, y| square(x, y, 0, 0, n, n, px * 3 / 2)),
        Glyph::Restore => Mask::of(size, size, |x, y| {
            // The front window, and the back one where the front does not
            // cover it.
            let front = square(x, y, 0, 2, n - 2, n, px);
            let front_inside = in_round_rect(x, y, 0, 2 * px, (n - 2) * px, n * px, px);
            let back = square(x, y, 2, 0, n, n - 2, px);
            front || (back && !front_inside)
        }),
        Glyph::Close => Mask::of(size, size, |x, y| {
            // Within 0.625 pixel of either diagonal (|d| / sqrt 2), inside
            // the square.
            if x < 0 || y < 0 || x >= s || y >= s {
                return false;
            }
            let w = 5 * px / 8;
            let (a, b) = (x - y, x + y - s);
            a * a <= 2 * w * w || b * b <= 2 * w * w
        }),
    }
}

/// `color` (straight `0xAARRGGBB`) premultiplied, its alpha times `k`.
pub fn tint(color: u32, k: u32) -> u32 {
    let p = premultiply(color);
    if k >= 255 { p } else { scale(p, k) }
}

/// The alpha of a premultiplied pixel scaled by `k`/255 (for tests).
pub fn alpha_scaled(p: u32, k: u32) -> u32 {
    div255((p >> 24) * k)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_rects_cover_their_area() {
        let m = round_rect(20, 12, 4);
        assert_eq!(m.at(0, 0), 0);
        assert_eq!(m.at(10, 6), 255);
        assert_eq!(m.at(10, 0), 255);
        // The same corners as a layer's.
        let c = CornerMask::new(4);
        for y in 0..12 {
            for x in 0..20 {
                assert_eq!(m.at(x, y), c.at(x, y, 20, 12), "({x},{y})");
            }
        }
    }

    #[test]
    fn a_rim_is_one_pixel_wide() {
        let m = rim(30, 20, 8);
        // Straight edges: full on the edge, nothing inside.
        assert_eq!(m.at(15, 0), 255);
        assert_eq!(m.at(0, 10), 255);
        assert_eq!(m.at(29, 10), 255);
        assert_eq!(m.at(15, 19), 255);
        assert_eq!(m.at(15, 1), 0);
        assert_eq!(m.at(15, 10), 0);
        // Along the curve: some rim, and no rim deep inside the corner.
        assert!(m.at(2, 2) > 0);
        assert_eq!(m.at(6, 6), 0);
        // Rim plus inside makes the whole covered area: the sum of rim
        // coverage times the outer coverage is about the ring's area.
        let outer = CornerMask::new(8);
        let mut ring = 0u32;
        for y in 0..20 {
            for x in 0..30 {
                ring += u32::from(m.at(x, y)) * u32::from(outer.at(x, y, 30, 20)) / 255;
            }
        }
        // The ring between a 30 x 20 rectangle with corners of 8 and a
        // 28 x 18 one with corners of 7: 600 - 64 (4 - pi) - (504 - 49 (4 -
        // pi)) = 96 - 15 (4 - pi), about 83.1 pixels.
        assert!((ring / 255).abs_diff(83) <= 2, "{}", ring / 255);
    }

    #[test]
    fn glyphs_are_symmetric_and_crisp() {
        let x = glyph(Glyph::Close, 10);
        for y in 0..10 {
            for i in 0..10 {
                assert_eq!(x.at(i, y), x.at(9 - i, y), "close ({i},{y})");
                assert_eq!(x.at(i, y), x.at(i, 9 - y));
            }
        }
        assert!(x.at(0, 0) > 100 && x.at(4, 4) > 200);
        assert_eq!(x.at(4, 0), 0);
        let m = glyph(Glyph::Minimize, 10);
        assert!((0..10).all(|i| m.at(i, 5) == 255 && m.at(i, 4) == 0 && m.at(i, 6) == 0));
        let q = glyph(Glyph::Maximize, 10);
        assert_eq!(q.at(5, 0), 255);
        assert_eq!(q.at(0, 5), 255);
        assert_eq!(q.at(5, 5), 0);
        let r = glyph(Glyph::Restore, 10);
        assert_eq!(r.at(4, 2), 255, "the front window's top");
        assert_eq!(r.at(5, 0), 255, "the back window's top");
        assert_eq!(r.at(4, 5), 0, "inside the front window");
    }

    #[test]
    fn masks_blend_in_their_colour() {
        let mut img = Image::new(4, 4, 0xFF00_0000);
        let m = Mask { width: 2, height: 1, cover: vec![255, 128] };
        blend_mask(&mut img, 1, 1, &m, 0xFFFF_FFFF);
        assert_eq!(img.get(1, 1), 0xFFFF_FFFF);
        assert_eq!(img.get(2, 1), 0xFF80_8080);
        assert_eq!(img.get(0, 1), 0xFF00_0000);
    }
}
