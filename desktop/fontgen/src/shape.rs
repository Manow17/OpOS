//! The geometry glyphs are drawn with: strokes (straight, slanted and
//! elliptical) turned into closed contours of quadratic B-splines, in font
//! units with y up.
//!
//! Every contour of ink runs clockwise (TrueType's rule); a counter (the
//! hole of a ring) runs the other way. Strokes may overlap: the fonts are
//! filled with the non-zero rule, so overlaps are simply ink.

use std::f64::consts::PI;

/// A point of a contour: (x, y, on the curve).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pt {
    pub x: f64,
    pub y: f64,
    pub on: bool,
}

pub type Contour = Vec<Pt>;

fn on(x: f64, y: f64) -> Pt {
    Pt { x, y, on: true }
}

fn off(x: f64, y: f64) -> Pt {
    Pt { x, y, on: false }
}

/// The signed area of a contour's polygon of points (positive when it runs
/// counter-clockwise with y up).
pub fn area(c: &Contour) -> f64 {
    let mut a = 0.0;
    for i in 0..c.len() {
        let (p, q) = (c[i], c[(i + 1) % c.len()]);
        a += p.x * q.y - q.x * p.y;
    }
    a * 0.5
}

/// Makes a contour run clockwise (ink) or counter-clockwise (a counter).
pub fn orient(mut c: Contour, clockwise: bool) -> Contour {
    if (area(&c) < 0.0) != clockwise {
        c.reverse();
    }
    c
}

/// A polygon of on-curve points.
pub fn poly(pts: &[(f64, f64)]) -> Contour {
    orient(pts.iter().map(|&(x, y)| on(x, y)).collect(), true)
}

pub fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Contour {
    poly(&[(x0, y0), (x0, y1), (x1, y1), (x1, y0)])
}

/// The angles (degrees) where an arc from a0 to a1 is cut into pieces: its
/// ends and every multiple of 45 between them, so that the extremes of
/// the ellipse (0, 90, 180, 270) are on-curve points.
fn cuts(a0: f64, a1: f64) -> Vec<f64> {
    let mut v = vec![a0];
    let mut k = (a0 / 45.0).floor() + 1.0;
    while k * 45.0 < a1 {
        let a = k * 45.0;
        // A multiple too close to an end is left out (a piece of up to
        // 48 degrees is still close enough).
        if a - a0 > 3.0 && a1 - a > 3.0 {
            v.push(a);
        }
        k += 1.0;
    }
    v.push(a1);
    v
}

/// The points of the elliptical arc around (cx, cy) with radii (rx, ry)
/// from angle a0 to a1 (degrees, counter-clockwise; a1 may be below a0 to
/// go clockwise), starting with the on-curve point at a0.
pub fn arc_pts(cx: f64, cy: f64, rx: f64, ry: f64, a0: f64, a1: f64) -> Vec<Pt> {
    let (lo, hi, rev) = if a1 >= a0 { (a0, a1, false) } else { (a1, a0, true) };
    let cs = cuts(lo, hi);
    let mut pts = Vec::new();
    let at = |a: f64| {
        let r = a * PI / 180.0;
        (cx + rx * r.cos(), cy + ry * r.sin())
    };
    let p0 = at(cs[0]);
    pts.push(on(p0.0, p0.1));
    for w in cs.windows(2) {
        let (t0, t1) = (w[0] * PI / 180.0, w[1] * PI / 180.0);
        let (tm, dt) = ((t0 + t1) / 2.0, (t1 - t0) / 2.0);
        let k = 1.0 / dt.cos();
        pts.push(off(cx + rx * k * tm.cos(), cy + ry * k * tm.sin()));
        let p = at(w[1]);
        pts.push(on(p.0, p.1));
    }
    if rev {
        pts.reverse();
    }
    pts
}

/// A stroke along an elliptical arc: the skeleton (cx, cy, rx, ry) from a0
/// to a1 degrees, `tv` thick where it runs vertically (at 0 and 180) and
/// `th` where it runs horizontally (at 90 and 270); its ends cut along the
/// radius.
pub fn arc(cx: f64, cy: f64, rx: f64, ry: f64, a0: f64, a1: f64, tv: f64, th: f64) -> Contour {
    let mut c = arc_pts(cx, cy, rx + tv / 2.0, ry + th / 2.0, a0, a1);
    let mut inner = arc_pts(cx, cy, rx - tv / 2.0, ry - th / 2.0, a0, a1);
    inner.reverse();
    c.extend(inner);
    orient(c, true)
}

/// A whole ring: the skeleton ellipse, as an outer contour and a counter.
pub fn ring(cx: f64, cy: f64, rx: f64, ry: f64, tv: f64, th: f64) -> Vec<Contour> {
    let mut outer = arc_pts(cx, cy, rx + tv / 2.0, ry + th / 2.0, 0.0, 360.0);
    outer.pop();
    let mut inner = arc_pts(cx, cy, rx - tv / 2.0, ry - th / 2.0, 0.0, 360.0);
    inner.pop();
    vec![orient(outer, true), orient(inner, false)]
}

/// A filled ellipse.
pub fn disc(cx: f64, cy: f64, rx: f64, ry: f64) -> Contour {
    let mut c = arc_pts(cx, cy, rx, ry, 0.0, 360.0);
    c.pop();
    orient(c, true)
}

/// Moves a contour.
pub fn shift(c: &Contour, dx: f64, dy: f64) -> Contour {
    c.iter().map(|p| Pt { x: p.x + dx, y: p.y + dy, on: p.on }).collect()
}

/// Mirrors a contour left to right about x = axis (keeping it clockwise).
pub fn mirror_x(c: &Contour, axis: f64) -> Contour {
    let m: Contour = c.iter().map(|p| Pt { x: 2.0 * axis - p.x, y: p.y, on: p.on }).collect();
    let cw = area(c) < 0.0;
    orient(m, cw)
}

/// Rotates a contour by 180 degrees about (cx, cy).
pub fn rotate180(c: &Contour, cx: f64, cy: f64) -> Contour {
    c.iter().map(|p| Pt { x: 2.0 * cx - p.x, y: 2.0 * cy - p.y, on: p.on }).collect()
}

/// How a stroke's end is cut.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cut {
    /// Horizontally (along y = const).
    H,
    /// Vertically (along x = const).
    V,
    /// Square to the stroke.
    P,
}

/// A straight stroke `w` wide across, from a to b (its skeleton), each end
/// cut as given (a cut parallel to the stroke becomes square).
pub fn stroke(a: (f64, f64), b: (f64, f64), w: f64, ca: Cut, cb: Cut) -> Contour {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = (dx * dx + dy * dy).sqrt().max(1e-9);
    let d = (dx / len, dy / len);
    let n = (-d.1, d.0);
    let dir = |c: Cut| match c {
        Cut::H => (1.0, 0.0),
        Cut::V => (0.0, 1.0),
        Cut::P => n,
    };
    // Where side s (+1 or -1) meets the cut through p.
    let meet = |p: (f64, f64), c: Cut, s: f64| -> (f64, f64) {
        let mut cd = dir(c);
        if (cd.0 * d.1 - cd.1 * d.0).abs() < 0.05 {
            cd = n;
        }
        let o = (p.0 + n.0 * s * w / 2.0, p.1 + n.1 * s * w / 2.0);
        // o + t d = p + u cd  =>  t d - u cd = p - o
        let (rx, ry) = (p.0 - o.0, p.1 - o.1);
        let det = d.0 * (-cd.1) - d.1 * (-cd.0);
        let t = (rx * (-cd.1) - ry * (-cd.0)) / det;
        (o.0 + t * d.0, o.1 + t * d.1)
    };
    poly(&[meet(a, ca, 1.0), meet(b, cb, 1.0), meet(b, cb, -1.0), meet(a, ca, -1.0)])
}
