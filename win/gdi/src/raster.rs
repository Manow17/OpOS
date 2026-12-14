//! Which pixels GDI's shapes cover, measured on Windows 11 (probe programs
//! that draw into DIB sections and dump the pixels; win/tests/c/gdi*.c
//! compare the results):
//!
//! * **Lines** (cosmetic pens): Windows's "grid intersection quantization".
//!   Around each pixel centre (the integer point) lies a diamond, the
//!   points with |dx| + |dy| < 1/2, which also holds its bottom and right
//!   corners and no other point of its edges. A pixel is drawn when the
//!   line meets its diamond and does not end inside it. With end points
//!   in 1/16 pixel (GDI's 28.4 device coordinates, as curves made into
//!   lines have them) that is everything there is, except for lines at
//!   exactly 45 degrees that run along the diamonds' edges: there each
//!   diamond holds the whole of its lower edge on that line (south-west
//!   for lines going down to the right, south-east for the others), ends
//!   included. With whole-pixel end points this is the older rule: one
//!   pixel per step along the major axis, at the minor coordinate rounded
//!   to nearest with halves rounded down (towards negative infinity), the
//!   last pixel not drawn. 5116 lines at random and along the edges, and
//!   the outlines of 444 ellipses, were drawn as Windows draws them.
//! * **Polygons**: a pixel is inside if its top-left corner (the integer
//!   point) is inside the polygon, with edges half-open: an edge covers the
//!   rows from its upper end up to but not including its lower end, and a
//!   crossing at `x` starts or ends the span at `ceil(x)`. ALTERNATE pairs
//!   the crossings; WINDING fills where the winding number is not 0. The
//!   pen's outline is drawn after the fill.
//! * **Rectangles**: the polygon of the corners `(left, top)` and
//!   `(right - 1, bottom - 1)` with the outline drawn as a closed polyline
//!   (so a 1x1 rectangle draws nothing).
//!
//! Points given to [`polygon`] and [`line16`] are in 1/16 pixel (GDI's 28.4
//! device coordinates); integer points are multiplied by 16.

use crate::region::{Rect, Rgn};
use alloc::vec::Vec;

/// The pixels of a line from `(x0, y0)` to `(x1, y1)` without the last,
/// in drawing order.
pub fn line(x0: i32, y0: i32, x1: i32, y1: i32, mut plot: impl FnMut(i32, i32)) {
    let p = |v: i32| i64::from(v) * 16;
    line16((p(x0), p(y0)), (p(x1), p(y1)), None, |s| {
        if let Step::Pixel(x, y) = s {
            plot(x, y)
        }
    });
}

/// What [`line16`] reports, in drawing order.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Step {
    /// A pixel inside the clip.
    Pixel(i32, i32),
    /// This many pixels of the line, outside the clip, were passed over
    /// (styled pens count them).
    Skip(u64),
}

/// Which diamonds a 45-degree line along their edges belongs to.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Edges {
    Usual,
    SouthWest,
    SouthEast,
}

fn floor_div(a: i128, b: i128) -> i128 {
    a.div_euclid(b)
}

fn ceil_div128(a: i128, b: i128) -> i128 {
    -((-a).div_euclid(b))
}

/// The nearest pixel centre to a 28.4 coordinate, halves down.
fn nearest(v: i64) -> i64 {
    ceil_div128(i128::from(v) - 8, 16) as i64
}

/// The pixel whose diamond holds point (x, y) (28.4), if any.
fn diamond_of(x: i64, y: i64, e: Edges) -> Option<(i64, i64)> {
    match e {
        Edges::Usual => {
            let (cx, cy) = (nearest(x), nearest(y));
            let (u, v) = (x - cx * 16, y - cy * 16);
            (u.abs() + v.abs() < 8 || (u, v) == (8, 0) || (u, v) == (0, 8)).then_some((cx, cy))
        }
        Edges::SouthWest => {
            // On the closed edge from (-8, 0) to (0, 8): u in [-8, 0], v = 8 + u.
            let cx = ceil_div128(i128::from(x), 16) as i64;
            let u = x - cx * 16;
            let v = 8 + u;
            (u >= -8 && (y - v).rem_euclid(16) == 0).then(|| (cx, (y - v).div_euclid(16)))
        }
        Edges::SouthEast => {
            // On the closed edge from (8, 0) to (0, 8): u in [0, 8], v = 8 - u.
            let cx = x.div_euclid(16);
            let u = x - cx * 16;
            let v = 8 - u;
            (u <= 8 && (y - v).rem_euclid(16) == 0).then(|| (cx, (y - v).div_euclid(16)))
        }
    }
}

/// The pixels of a cosmetic line between two points in 1/16 pixel, as
/// Windows draws them (see the module's notes), in drawing order. With a
/// clip, only the pixels in it are reported (one step per pixel along the
/// major axis, so very long lines cost only what is visible), the others
/// counted.
pub fn line16(a: (i64, i64), b: (i64, i64), clip: Option<Rect>, mut f: impl FnMut(Step)) {
    let (dx, dy) = (i128::from(b.0 - a.0), i128::from(b.1 - a.1));
    if dx == 0 && dy == 0 {
        return;
    }
    let edges = if dx == dy && (a.0 - a.1).rem_euclid(16) == 8 {
        Edges::SouthWest
    } else if dx == -dy && (a.0 + a.1).rem_euclid(16) == 8 {
        Edges::SouthEast
    } else {
        Edges::Usual
    };
    let start = diamond_of(a.0, a.1, edges);
    let end = diamond_of(b.0, b.1, edges);
    if start.is_some() && start == end {
        return;
    }
    // Walk the major axis (x when |dx| >= |dy|) in "m" (major) and "n"
    // (minor) coordinates; `swap` maps them back.
    let swap = dx.abs() < dy.abs();
    let (am, an, dm, dn) = if swap { (a.1, a.0, dy, dx) } else { (a.0, a.1, dx, dy) };
    let (lo, hi) = if swap { (a.1.min(b.1), a.1.max(b.1)) } else { (a.0.min(b.0), a.0.max(b.0)) };
    let s: i64 = if dm > 0 { 1 } else { -1 };
    // Centres m with 16m in [lo, hi].
    let first_c = ceil_div128(i128::from(lo), 16) as i64;
    let last_c = floor_div(i128::from(hi), 16) as i64;
    let to_xy = |m: i64, n: i64| if swap { (n, m) } else { (m, n) };
    let emit = |f: &mut dyn FnMut(Step), p: (i64, i64)| {
        if Some(p) == end {
            return;
        }
        let inside = match clip {
            None => true,
            Some(r) => p.0 >= i64::from(r.left) && p.0 < i64::from(r.right) && p.1 >= i64::from(r.top) && p.1 < i64::from(r.bottom),
        };
        if inside && i32::try_from(p.0).is_ok() && i32::try_from(p.1).is_ok() {
            f(Step::Pixel(p.0 as i32, p.1 as i32));
        } else {
            f(Step::Skip(1));
        }
    };
    if let Some(st) = start {
        let m = if swap { st.1 } else { st.0 };
        if m < first_c || m > last_c {
            emit(&mut f, st);
        }
    }
    if first_c > last_c {
        return;
    }
    // The centres to visit, in drawing order, limited to the clip's span
    // of the major axis.
    let (cmin, cmax) = match clip {
        Some(r) if swap => (i64::from(r.top), i64::from(r.bottom) - 1),
        Some(r) => (i64::from(r.left), i64::from(r.right) - 1),
        None => (i64::MIN, i64::MAX),
    };
    let total = (last_c - first_c + 1) as u64;
    let (vis_lo, vis_hi) = (first_c.max(cmin), last_c.min(cmax));
    if vis_lo > vis_hi {
        f(Step::Skip(total));
        return;
    }
    let before = if s > 0 { (vis_lo - first_c) as u64 } else { (last_c - vis_hi) as u64 };
    let mut after = total - before - (vis_hi - vis_lo + 1) as u64;
    // The end's pixel is not drawn, so not counted either.
    if let Some(e) = end {
        let m = if swap { e.1 } else { e.0 };
        let trailing = if s > 0 { m > vis_hi && m <= last_c } else { m < vis_lo && m >= first_c };
        if trailing && after > 0 {
            after -= 1;
        }
    }
    let (from, to) = if s > 0 { (vis_lo, vis_hi) } else { (vis_hi, vis_lo) };
    if before > 0 {
        f(Step::Skip(before));
    }
    // n at centre m: an + (16m - am) dn / dm; the pixel is the nearest
    // centre, halves down: ceil((n - 8) / 16) =
    // ceil(((an - 8)|dm| + (16m - am) dn s) / (16|dm|)). Kept as a quotient
    // and remainder of (num - 1) / den, stepped by 16 dn per centre.
    let den = 16 * dm.abs();
    let num = (i128::from(an) - 8) * dm.abs() + (16 * i128::from(from) - i128::from(am)) * dn * i128::from(s) - 1;
    let mut q = floor_div(num, den);
    let mut r = num - q * den;
    let step = 16 * dn;
    let mut m = from;
    loop {
        emit(&mut f, to_xy(m, (q + 1) as i64));
        if m == to {
            break;
        }
        m += s;
        r += step;
        while r >= den {
            r -= den;
            q += 1;
        }
        while r < 0 {
            r += den;
            q -= 1;
        }
    }
    if after > 0 {
        f(Step::Skip(after));
    }
}

/// A polyline: each segment without its last pixel, so joints are drawn
/// once; with `closed` the last point joins the first.
pub fn polyline(points: &[(i32, i32)], closed: bool, mut plot: impl FnMut(i32, i32)) {
    if points.len() < 2 {
        return;
    }
    for w in points.windows(2) {
        line(w[0].0, w[0].1, w[1].0, w[1].1, &mut plot);
    }
    if closed {
        let (a, b) = (points[points.len() - 1], points[0]);
        line(a.0, a.1, b.0, b.1, &mut plot);
    }
}

/// A polyline with points in 1/16 pixel: each segment by [`line16`], so a
/// pixel two segments both draw is reported twice (raster operations such
/// as R2_XORPEN then change it twice, as on Windows).
pub fn polyline16(points: &[(i64, i64)], closed: bool, clip: Option<Rect>, mut f: impl FnMut(Step)) {
    let n = points.len();
    if n < 2 {
        return;
    }
    for w in points.windows(2) {
        line16(w[0], w[1], clip, &mut f);
    }
    if closed {
        line16(points[n - 1], points[0], clip, &mut f);
    }
}

/// SetPolyFillMode's modes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FillMode {
    Alternate,
    Winding,
}

/// `ceil(a / b)` for b > 0.
fn ceil_div(a: i128, b: i128) -> i128 {
    -((-a).div_euclid(b))
}

/// The pixels inside a polygon whose vertices are in 1/16 pixel, as a
/// region.
pub fn polygon(points: &[(i64, i64)], mode: FillMode) -> Rgn {
    polygons(&[points], mode)
}

/// The pixels inside several polygons filled together (PolyPolygon: the
/// crossings of all their edges count together), each closed.
pub fn polygons<P: AsRef<[(i64, i64)]>>(lists: &[P], mode: FillMode) -> Rgn {
    polygons_in(lists, mode, None)
}

/// As [`polygons`], only the rows of `clip` (so a polygon far larger than
/// what is drawn costs only those rows) and the spans cut to it.
pub fn polygons_in<P: AsRef<[(i64, i64)]>>(lists: &[P], mode: FillMode, clip: Option<Rect>) -> Rgn {
    let all = || lists.iter().map(|l| l.as_ref()).filter(|l| l.len() >= 2).flat_map(|l| l.iter());
    let (Some(ymin), Some(ymax)) = (all().map(|p| p.1).min(), all().map(|p| p.1).max()) else {
        return Rgn::empty();
    };
    // Rows whose sample line y*16 lies in [ymin, ymax).
    let mut top = ceil_div(i128::from(ymin), 16).clamp(i32::MIN.into(), i32::MAX.into());
    let mut bottom = ceil_div(i128::from(ymax), 16).clamp(i32::MIN.into(), i32::MAX.into());
    let (xmin, xmax) = match clip {
        Some(c) => {
            top = top.max(c.top.into());
            bottom = bottom.min(c.bottom.into());
            (i128::from(c.left), i128::from(c.right))
        }
        None => (i128::from(i32::MIN), i128::from(i32::MAX)),
    };
    if top >= bottom {
        return Rgn::empty();
    }
    let (top, bottom) = (top as i32, bottom as i32);
    // Edges that are not horizontal: (upper point, lower point, direction).
    let mut edges: Vec<((i64, i64), (i64, i64), i32)> = Vec::new();
    for l in lists.iter().map(|l| l.as_ref()).filter(|l| l.len() >= 2) {
        let n = l.len();
        for i in 0..n {
            let (a, b) = (l[i], l[(i + 1) % n]);
            match a.1.cmp(&b.1) {
                core::cmp::Ordering::Less => edges.push((a, b, 1)),
                core::cmp::Ordering::Greater => edges.push((b, a, -1)),
                core::cmp::Ordering::Equal => {}
            }
        }
    }
    let mut cross: Vec<(i128, i128, i32)> = Vec::new();
    Rgn::from_rows(top, bottom, |y, spans| {
        let sy = i64::from(y) * 16;
        cross.clear();
        for &((ux, uy), (lx, ly), dir) in &edges {
            if uy <= sy && sy < ly {
                // x (in 1/16) = ux + (lx - ux) * (sy - uy) / (ly - uy), kept
                // as a fraction num / den with den > 0.
                let den = i128::from(ly - uy);
                let num = i128::from(ux) * den + i128::from(lx - ux) * i128::from(sy - uy);
                cross.push((num, den, dir));
            }
        }
        cross.sort_by(|a, b| (a.0 * b.1).cmp(&(b.0 * a.1)));
        let px = |c: &(i128, i128, i32)| ceil_div(c.0, c.1 * 16).clamp(xmin, xmax) as i32;
        match mode {
            FillMode::Alternate => {
                for pair in cross.chunks_exact(2) {
                    let (a, b) = (px(&pair[0]), px(&pair[1]));
                    if a < b {
                        spans.push((a, b));
                    }
                }
            }
            FillMode::Winding => {
                let mut w = 0;
                let mut start = 0;
                for c in cross.iter() {
                    let nw = w + c.2;
                    if w == 0 && nw != 0 {
                        start = px(c);
                    } else if w != 0 && nw == 0 {
                        let end = px(c);
                        if start < end {
                            spans.push((start, end));
                        }
                    }
                    w = nw;
                }
            }
        }
        // Spans from crossings in order never overlap, but touching ones
        // are merged by the region builder.
    })
}

/// A polygon with integer vertices.
pub fn polygon_int(points: &[(i32, i32)], mode: FillMode) -> Rgn {
    let p: Vec<(i64, i64)> = points.iter().map(|&(x, y)| (i64::from(x) * 16, i64::from(y) * 16)).collect();
    polygon(&p, mode)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec::Vec;

    #[test]
    fn lines_round_halves_down_and_skip_the_last_pixel() {
        // Measured: from (24,24) to (5,4) the minor steps fall on halves.
        let mut px = Vec::new();
        line(24, 24, 22, 23, |x, y| px.push((x, y)));
        // i=1: y = 24 - 0.5 -> rounds down to 23.
        assert_eq!(px, [(24, 24), (23, 23)]);
        px.clear();
        line(0, 0, 4, 0, |x, y| px.push((x, y)));
        assert_eq!(px, [(0, 0), (1, 0), (2, 0), (3, 0)]);
        px.clear();
        line(3, 3, 3, 3, |x, y| px.push((x, y)));
        assert!(px.is_empty());
    }

    /// The rule for whole-pixel end points as Phase 5 measured it.
    fn old_line(x0: i32, y0: i32, x1: i32, y1: i32, mut plot: impl FnMut(i32, i32)) {
        let (dx, dy) = (i64::from(x1) - i64::from(x0), i64::from(y1) - i64::from(y0));
        if dx == 0 && dy == 0 {
            return;
        }
        let xmajor = dx.abs() >= dy.abs();
        let (n, d) = if xmajor { (dx.abs(), dy) } else { (dy.abs(), dx) };
        let step = if xmajor { dx.signum() } else { dy.signum() };
        for i in 0..n {
            // floor((2 i d + n - 1) / (2n))
            let q = (2 * i * d + n - 1).div_euclid(2 * n);
            let major = i * step;
            if xmajor {
                plot(x0 + major as i32, y0 + q as i32);
            } else {
                plot(x0 + q as i32, y0 + major as i32);
            }
        }
    }

    #[test]
    fn whole_pixel_lines_keep_the_measured_rule() {
        for x0 in -6..6 {
            for y0 in -6..6 {
                for x1 in -9..9 {
                    for y1 in -9..9 {
                        let (mut a, mut b) = (Vec::new(), Vec::new());
                        old_line(x0, y0, x1, y1, |x, y| a.push((x, y)));
                        line(x0, y0, x1, y1, |x, y| b.push((x, y)));
                        assert_eq!(a, b, "{x0},{y0} to {x1},{y1}");
                    }
                }
            }
        }
    }

    fn pix16(a: (i64, i64), b: (i64, i64)) -> Vec<(i32, i32)> {
        let mut v = Vec::new();
        line16(a, b, None, |s| {
            if let Step::Pixel(x, y) = s {
                v.push((x, y))
            }
        });
        v.sort();
        v
    }

    #[test]
    fn lines_in_sixteenths_as_measured() {
        // Windows 11, Polyline in GM_ADVANCED with a world transform of
        // 1/16: start and end pixels by the diamonds' corners.
        assert_eq!(pix16((168, 160), (320, 160)).len(), 10); // 10.5: pixel 10 (right corner)
        assert_eq!(pix16((168, 160), (320, 160))[0], (10, 10));
        assert_eq!(pix16((169, 160), (320, 160))[0], (11, 10));
        assert_eq!(pix16((160, 160), (329, 160)).last(), Some(&(20, 10)));
        assert_eq!(pix16((320, 160), (168, 160))[0], (11, 10));
        assert_eq!(pix16((132, 132), (123, 132)), [(8, 8)]); // leaves the diamond it starts in
        assert_eq!(pix16((133, 123), (137, 122)), []); // never in a diamond
        // 45 degrees along the diamonds' edges.
        assert_eq!(pix16((160, 168), (200, 208)), [(10, 10), (11, 11), (12, 12)]);
        assert_eq!(pix16((160, 168), (120, 128)), [(9, 9), (10, 10)]);
        assert_eq!(pix16((168, 160), (208, 200)), [(11, 10), (12, 11)]);
        assert_eq!(pix16((168, 160), (128, 120)), [(9, 8), (10, 9), (11, 10)]);
        assert_eq!(pix16((160, 168), (167, 161)), []);
        assert_eq!(pix16((161, 167), (201, 127)), [(10, 10), (11, 9), (12, 8)]);
        assert_eq!(pix16((168, 160), (128, 200)), [(9, 11), (10, 10)]);
        // An ordinary slanted one.
        assert_eq!(pix16((151, 195), (251, 161)), [(10, 12), (11, 12), (12, 11), (13, 11), (14, 11), (15, 10)]);
    }

    #[test]
    fn long_lines_cost_what_the_clip_shows() {
        let clip = crate::Rect::new(0, 0, 10, 10);
        let (mut px, mut skipped) = (Vec::new(), 0u64);
        line16((-(1 << 40), 5 * 16), (1 << 40, 5 * 16), Some(clip), |s| match s {
            Step::Pixel(x, y) => px.push((x, y)),
            Step::Skip(n) => skipped += n,
        });
        assert_eq!(px, (0..10).map(|x| (x, 5)).collect::<Vec<_>>());
        // 2^37 + 1 centres, the last (the end's) not drawn.
        assert_eq!(skipped + 10, 1u64 << 37);
    }

    #[test]
    fn triangle_region_as_measured() {
        // CreatePolygonRgn({0,0},{10,0},{0,10}) on Windows: rows of
        // 10, 9, ... 1 pixels.
        let r = polygon_int(&[(0, 0), (10, 0), (0, 10)], FillMode::Alternate);
        let rows: Vec<(i32, i32, i32)> = r.rects().map(|x| (x.top, x.left, x.right)).collect();
        let want: Vec<(i32, i32, i32)> = (0..10).map(|y| (y, 0, 10 - y)).collect();
        assert_eq!(rows, want);
    }

    #[test]
    fn winding_fills_the_overlap_alternate_does_not() {
        // A square traced twice in the same direction.
        let sq = [(0, 0), (8, 0), (8, 8), (0, 8), (0, 0), (8, 0), (8, 8), (0, 8)];
        let a: Vec<_> = polygon_int(&sq, FillMode::Alternate).rects().collect();
        let w = polygon_int(&sq, FillMode::Winding);
        assert!(a.is_empty());
        assert_eq!(w.rects().collect::<Vec<_>>(), [crate::Rect::new(0, 0, 8, 8)]);
    }
}
