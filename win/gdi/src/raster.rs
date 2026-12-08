//! Which pixels GDI's shapes cover, measured on Windows 11 (probe programs
//! that draw into DIB sections and dump the pixels; win/tests/c/gdi*.c
//! compare the results):
//!
//! * **Lines** (cosmetic pens, integer end points): one pixel per step
//!   along the major axis, at the minor coordinate rounded to nearest with
//!   halves rounded down (towards negative infinity); the last pixel is not
//!   drawn. Which axis is major for a 45-degree line does not matter (the
//!   rule gives the same pixels).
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
//! Points given to [`polygon`] are in 1/16 pixel (GDI's 28.4 device
//! coordinates); integer points are multiplied by 16.

use crate::region::Rgn;
use alloc::vec::Vec;

/// The pixels of a line from `(x0, y0)` to `(x1, y1)` without the last,
/// in drawing order.
pub fn line(x0: i32, y0: i32, x1: i32, y1: i32, mut plot: impl FnMut(i32, i32)) {
    let (dx, dy) = (i64::from(x1) - i64::from(x0), i64::from(y1) - i64::from(y0));
    if dx == 0 && dy == 0 {
        return;
    }
    let xmajor = dx.abs() >= dy.abs();
    let (n, d) = if xmajor { (dx.abs(), dy) } else { (dy.abs(), dx) };
    let step = if xmajor { dx.signum() } else { dy.signum() };
    // The minor offset at step i is floor((2*i*d + n - 1) / (2n)): the exact
    // i*d/n rounded to nearest, halves down. Kept as quotient q and
    // remainder r of that division, advanced by 2d each step.
    let two_n = 2 * n;
    let mut num = n - 1;
    let mut q = num.div_euclid(two_n);
    let mut r = num.rem_euclid(two_n);
    for i in 0..n {
        let major = i * step;
        if xmajor {
            plot(x0 + major as i32, y0 + q as i32);
        } else {
            plot(x0 + q as i32, y0 + major as i32);
        }
        num += 2 * d;
        r += 2 * d;
        while r >= two_n {
            r -= two_n;
            q += 1;
        }
        while r < 0 {
            r += two_n;
            q -= 1;
        }
    }
    let _ = num;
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
    let all = || lists.iter().map(|l| l.as_ref()).filter(|l| l.len() >= 2).flat_map(|l| l.iter());
    let (Some(ymin), Some(ymax)) = (all().map(|p| p.1).min(), all().map(|p| p.1).max()) else {
        return Rgn::empty();
    };
    // Rows whose sample line y*16 lies in [ymin, ymax).
    let top = ceil_div(i128::from(ymin), 16) as i32;
    let bottom = ceil_div(i128::from(ymax), 16) as i32;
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
        let px = |c: &(i128, i128, i32)| ceil_div(c.0, c.1 * 16) as i32;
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
