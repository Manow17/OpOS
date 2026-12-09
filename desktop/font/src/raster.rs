//! The rasterizer: how much of each pixel an outline covers, exactly.
//!
//! An outline is a set of closed polygons (curves are flattened to lines
//! first, see [`Lines`]) filled with the non-zero winding rule, the rule
//! TrueType uses. A pixel's coverage is the area of the filled region
//! inside it, computed, not sampled:
//!
//! * Each pixel row is cut into horizontal bands at every y where an edge
//!   starts, ends or crosses another. Inside a band no edges cross, so
//!   they are ordered from left to right, and walking them while adding up
//!   their directions tells which ones bound the filled region: an edge
//!   where the winding number goes from zero to non-zero opens it, one
//!   where it goes back to zero closes it, and edges between two non-zero
//!   windings (inside overlapping contours) bound nothing.
//! * A bounding edge's piece in a band adds, to each pixel column, the
//!   area between it and the column's right side (and the whole band's
//!   height to every column right of it); a closing edge subtracts the
//!   same. In a column the edge crosses this is an integral of a
//!   piecewise linear function, done in closed form.
//!
//! So overlapping contours (which OpOS's own fonts have: their strokes
//! overlap) are filled as their union, with exact anti-aliasing at their
//! junctions, and coverage never needs clamping beyond rounding errors.

use crate::math::{abs, floor, sqrt};
use alloc::vec;
use alloc::vec::Vec;

/// Line segments `[x0, y0, x1, y1]` in pixel space (y grows downwards),
/// forming closed contours.
#[derive(Clone, Default, Debug)]
pub struct Lines {
    pub segs: Vec<[f64; 4]>,
}

/// How far a flattened curve may stray from the true one, in pixels.
pub const FLATNESS: f64 = 1.0 / 20.0;

impl Lines {
    pub fn new() -> Lines {
        Lines { segs: Vec::new() }
    }

    #[inline]
    pub fn line(&mut self, a: (f64, f64), b: (f64, f64)) {
        if a != b {
            self.segs.push([a.0, a.1, b.0, b.1]);
        }
    }

    /// A quadratic Bézier curve from `a` to `b` with control point `c`, as
    /// lines no further than [`FLATNESS`] from it.
    pub fn quad(&mut self, a: (f64, f64), c: (f64, f64), b: (f64, f64)) {
        // The curve's greatest distance from its chord is |a - 2c + b| / 4;
        // n equal steps in t leave at most that over n^2.
        let (dx, dy) = (a.0 - 2.0 * c.0 + b.0, a.1 - 2.0 * c.1 + b.1);
        let dev = sqrt(dx * dx + dy * dy) / 4.0;
        let n = if dev <= FLATNESS { 1 } else { (sqrt(dev / FLATNESS) as usize + 1).min(256) };
        let mut prev = a;
        for i in 1..n {
            let t = i as f64 / n as f64;
            let u = 1.0 - t;
            let p = (u * u * a.0 + 2.0 * u * t * c.0 + t * t * b.0, u * u * a.1 + 2.0 * u * t * c.1 + t * t * b.1);
            self.line(prev, p);
            prev = p;
        }
        self.line(prev, b);
    }

    /// The bounds `(x0, y0, x1, y1)` of the segments' end points.
    pub fn bounds(&self) -> Option<(f64, f64, f64, f64)> {
        let mut it = self.segs.iter();
        let s = it.next()?;
        let mut b = (s[0].min(s[2]), s[1].min(s[3]), s[0].max(s[2]), s[1].max(s[3]));
        for s in it {
            b = (b.0.min(s[0]).min(s[2]), b.1.min(s[1]).min(s[3]), b.2.max(s[0]).max(s[2]), b.3.max(s[1]).max(s[3]));
        }
        Some(b)
    }

    /// Moves every point by (dx, dy).
    pub fn translate(&mut self, dx: f64, dy: f64) {
        for s in &mut self.segs {
            s[0] += dx;
            s[1] += dy;
            s[2] += dx;
            s[3] += dy;
        }
    }
}

/// An edge with y0 < y1, and +1 if it was drawn downwards, -1 if upwards.
#[derive(Clone, Copy)]
struct Edge {
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    dir: i32,
}

impl Edge {
    #[inline]
    fn x_at(&self, y: f64) -> f64 {
        if y <= self.y0 {
            self.x0
        } else if y >= self.y1 {
            self.x1
        } else {
            self.x0 + (self.x1 - self.x0) * ((y - self.y0) / (self.y1 - self.y0))
        }
    }
}

/// The integral from -inf to c + t of clamp(1 - u, 0, 1) du relative to
/// its value at t = 0: the area left of x = c + 1 between x = c and a
/// vertical line at c + t, as a function of t.
#[inline]
fn k(t: f64) -> f64 {
    if t <= 0.0 {
        t
    } else if t >= 1.0 {
        0.5
    } else {
        t - t * t * 0.5
    }
}

/// A row's accumulators: `acc[c]` the area of partial columns, `delta[c]`
/// the band heights that cover column c and everything right of it.
struct Row {
    acc: Vec<f64>,
    delta: Vec<f64>,
}

impl Row {
    /// Adds sign * (the area of the band [ya, yb) right of the piece from
    /// (xa, ya) to (xb, yb), column by column).
    fn add(&mut self, xa: f64, xb: f64, h: f64, sign: f64) {
        let w = self.acc.len() as i64;
        let (xl, xr) = if xa < xb { (xa, xb) } else { (xb, xa) };
        let c0 = floor(xl) as i64;
        let c1 = floor(xr) as i64;
        let span = xr - xl;
        for c in c0.max(0)..=c1.min(w - 1) {
            let cf = c as f64;
            let d = if span < 1e-6 {
                // Nearly vertical: the midpoint rule is exact for the
                // linear pieces and off by at most h * span / 8 at a kink.
                let t = (xl + xr) * 0.5 - cf;
                h * if t <= 0.0 {
                    1.0
                } else if t >= 1.0 {
                    0.0
                } else {
                    1.0 - t
                }
            } else {
                h * (k(xr - cf) - k(xl - cf)) / span
            };
            self.acc[c as usize] += sign * d;
        }
        let f = c1 + 1;
        if f < w {
            self.delta[f.max(0) as usize] += sign * h;
        }
    }
}

/// The coverage (0 to 1) of each pixel of the `width` x `height` grid whose
/// top-left pixel is (left, top), by the non-zero fill of `lines`, row by
/// row from the top.
pub fn coverage(lines: &Lines, left: i32, top: i32, width: usize, height: usize) -> Vec<f64> {
    let mut out = vec![0.0f64; width * height];
    if width == 0 || height == 0 {
        return out;
    }
    let mut edges: Vec<Edge> = lines
        .segs
        .iter()
        .filter(|s| s[1] != s[3])
        .map(|s| {
            let (sx0, sy0, sx1, sy1) = (s[0] - f64::from(left), s[1] - f64::from(top), s[2] - f64::from(left), s[3] - f64::from(top));
            if sy0 < sy1 { Edge { x0: sx0, y0: sy0, x1: sx1, y1: sy1, dir: 1 } } else { Edge { x0: sx1, y0: sy1, x1: sx0, y1: sy0, dir: -1 } }
        })
        .collect();
    edges.sort_by(|a, b| a.y0.total_cmp(&b.y0));
    let mut row = Row { acc: vec![0.0; width], delta: vec![0.0; width] };
    let mut active: Vec<Edge> = Vec::new();
    let mut next = 0;
    let mut ys: Vec<f64> = Vec::new();
    let mut band: Vec<(f64, f64, f64, i32)> = Vec::new();
    for r in 0..height {
        let (yt, yb) = (r as f64, r as f64 + 1.0);
        active.retain(|e| e.y1 > yt);
        while next < edges.len() && edges[next].y0 < yb {
            if edges[next].y1 > yt {
                active.push(edges[next]);
            }
            next += 1;
        }
        if active.is_empty() {
            continue;
        }
        // The band boundaries: the row's edges, edge ends, crossings.
        ys.clear();
        ys.push(yt);
        ys.push(yb);
        for e in &active {
            if e.y0 > yt {
                ys.push(e.y0);
            }
            if e.y1 < yb {
                ys.push(e.y1);
            }
        }
        for i in 0..active.len() {
            let a = active[i];
            for b in &active[i + 1..] {
                let lo = a.y0.max(b.y0).max(yt);
                let hi = a.y1.min(b.y1).min(yb);
                if lo >= hi {
                    continue;
                }
                let dlo = a.x_at(lo) - b.x_at(lo);
                let dhi = a.x_at(hi) - b.x_at(hi);
                if (dlo < 0.0 && dhi > 0.0) || (dlo > 0.0 && dhi < 0.0) {
                    let y = lo + (hi - lo) * (dlo / (dlo - dhi));
                    if y > lo && y < hi {
                        ys.push(y);
                    }
                }
            }
        }
        ys.sort_by(f64::total_cmp);
        ys.dedup();
        row.acc.iter_mut().for_each(|v| *v = 0.0);
        row.delta.iter_mut().for_each(|v| *v = 0.0);
        for w in ys.windows(2) {
            let (ya, yb2) = (w[0], w[1]);
            if yb2 <= ya {
                continue;
            }
            band.clear();
            for e in &active {
                if e.y0 <= ya && e.y1 >= yb2 {
                    let (xa, xb) = (e.x_at(ya), e.x_at(yb2));
                    band.push((xa + xb, xa, xb, e.dir));
                }
            }
            band.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut wind = 0;
            let h = yb2 - ya;
            for &(_, xa, xb, dir) in &band {
                let before = wind;
                wind += dir;
                if before == 0 && wind != 0 {
                    row.add(xa, xb, h, 1.0);
                } else if before != 0 && wind == 0 {
                    row.add(xa, xb, h, -1.0);
                }
            }
        }
        let line = &mut out[r * width..(r + 1) * width];
        let mut run = 0.0;
        for c in 0..width {
            run += row.delta[c];
            let v = row.acc[c] + run;
            line[c] = if v < 0.0 {
                0.0
            } else if v > 1.0 {
                1.0
            } else {
                v
            };
        }
    }
    out
}

/// A glyph's image: coverage from 0 to 255 per pixel, rows top-down;
/// (left, top) is its top-left pixel relative to the glyph's origin.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bitmap {
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

/// Rasterizes `lines` (relative to the glyph origin) into the smallest
/// bitmap that holds them. `bilevel`: a pixel is fully on when at least
/// half of it is covered, else off.
pub fn render(lines: &Lines, bilevel: bool) -> Bitmap {
    let Some((x0, y0, x1, y1)) = lines.bounds() else { return Bitmap::default() };
    let (l, t) = (floor(x0) as i32, floor(y0) as i32);
    let (r, b) = (crate::math::ceil(x1) as i32, crate::math::ceil(y1) as i32);
    let (w, h) = ((r - l).max(0) as usize, (b - t).max(0) as usize);
    if w == 0 || h == 0 || w > 4096 || h > 4096 {
        return Bitmap::default();
    }
    let cov = coverage(lines, l, t, w, h);
    let data = cov
        .iter()
        .map(|&v| {
            if bilevel {
                if v >= 0.5 { 255 } else { 0 }
            } else {
                (v * 255.0 + 0.5) as u8
            }
        })
        .collect();
    Bitmap { left: l, top: t, width: w as u32, height: h as u32, data }
}

/// The signed area of the polygons (positive for contours drawn clockwise
/// on the screen, y down), for tests and checks.
pub fn signed_area(lines: &Lines) -> f64 {
    let mut a = 0.0;
    for s in &lines.segs {
        a += (s[0] * s[3] - s[2] * s[1]) * 0.5;
    }
    a
}

/// |a - b| with a tolerance, for tests.
pub fn close(a: f64, b: f64, tol: f64) -> bool {
    abs(a - b) <= tol
}
