//! Where a blit lands: the destination rectangle through the DC's
//! transform, and which source pixel each of its pixels shows.

use crate::paint::{Paint, Target};
use crate::xform::Xform;
use opos_gdi::region::Op;
use opos_gdi::{Rect, Rgn, raster};

/// The destination of a blit.
pub enum Place {
    /// An upright rectangle of pixels, mirrored along x and y or not.
    Upright { rect: Rect, flip: (bool, bool) },
    /// A rectangle in logical units that the transform turns or shears.
    Turned { rect: Rect, map: Xform },
}

/// Maps destination index i (0..dn) to a source index (0..sn), at the
/// centres of the destination pixels; mirrored if `flip`.
#[inline]
pub fn sample(i: i32, dn: i32, sn: i32, flip: bool) -> i32 {
    let s = if dn == sn { i } else { ((2 * i64::from(i) + 1) * i64::from(sn) / (2 * i64::from(dn))) as i32 };
    if flip { sn - 1 - s } else { s }
}

impl Place {
    /// The place of the logical rectangle at `x`, `y`, `w` x `h` big. One
    /// that the transform mirrors lies a pixel further on, as StretchBlt's
    /// negative sizes do.
    pub fn new(map: &Xform, x: i32, y: i32, w: i32, h: i32) -> Place {
        let rect = Rect::new(x, y, x.saturating_add(w), y.saturating_add(h));
        if !map.upright() {
            return Place::Turned { rect, map: *map };
        }
        let (a, b) = (map.point((rect.left, rect.top)), map.point((rect.right, rect.bottom)));
        let flip = (b.0 < a.0, b.1 < a.1);
        let side = |a: i32, b: i32, mirrored: bool| if mirrored { (b.saturating_add(1), a.saturating_add(1)) } else { (a, b) };
        let ((left, right), (top, bottom)) = (side(a.0, b.0, flip.0), side(a.1, b.1, flip.1));
        Place::Upright { rect: Rect::new(left, top, right, bottom), flip }
    }

    /// Calls `f` with the target, each pixel inside the clip and the pixel
    /// of a `size` big source it shows; the pixels count as touched.
    pub fn each(&self, p: &mut Paint, size: (i32, i32), mut f: impl FnMut(&Target, (i32, i32), (i32, i32))) {
        let (sw, sh) = size;
        let area = match self {
            Place::Upright { rect, .. } => Rgn::rect(*rect),
            Place::Turned { rect, map } => raster::polygons_in(&[map.corners(rect)], raster::FillMode::Winding, Some(p.clip.bounds())),
        };
        let area = Rgn::combine(&area, p.clip, Op::And);
        if area.is_empty() || sw <= 0 || sh <= 0 {
            return;
        }
        match self {
            Place::Upright { rect, flip } => {
                for r in area.rects() {
                    for y in r.top..r.bottom {
                        let sy = sample(y - rect.top, rect.height(), sh, flip.1);
                        for x in r.left..r.right {
                            f(&p.t, (x, y), (sample(x - rect.left, rect.width(), sw, flip.0), sy));
                        }
                    }
                }
            }
            Place::Turned { rect, map } => {
                let Some(back) = map.inverse() else { return };
                // The source's pixels along a side of the rectangle.
                let index = |v: f64, start: i32, end: i32, n: i32| {
                    let part = (v - f64::from(start)) / (f64::from(end) - f64::from(start));
                    ((part * f64::from(n)) as i32).clamp(0, n - 1)
                };
                for r in area.rects() {
                    for y in r.top..r.bottom {
                        for x in r.left..r.right {
                            let (u, v) = back.apply(f64::from(x) + 0.5, f64::from(y) + 0.5);
                            f(&p.t, (x, y), (index(u, rect.left, rect.right, sw), index(v, rect.top, rect.bottom, sh)));
                        }
                    }
                }
            }
        }
        p.grow(area.bounds());
    }
}
