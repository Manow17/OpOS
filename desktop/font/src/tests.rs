//! Host tests of the rasterizer against exact areas, computed independently
//! by clipping polygons to each pixel (Sutherland-Hodgman) and taking their
//! areas; overlapping contours by inclusion and exclusion of convex
//! pieces.

use crate::raster::{coverage, signed_area, Lines};
use std::vec::Vec;
use std::{format, vec};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    /// Uniform in [a, b).
    fn f(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * ((self.next() >> 11) as f64 / (1u64 << 53) as f64)
    }
    fn n(&mut self, a: usize, b: usize) -> usize {
        a + (self.next() % (b - a) as u64) as usize
    }
}

type Poly = Vec<(f64, f64)>;

fn area(p: &Poly) -> f64 {
    let mut a = 0.0;
    for i in 0..p.len() {
        let (x0, y0) = p[i];
        let (x1, y1) = p[(i + 1) % p.len()];
        a += x0 * y1 - x1 * y0;
    }
    a * 0.5
}

/// Clips `p` to the half-plane where `inside` holds; `cut` gives the
/// crossing point of an edge.
fn clip_half(p: &Poly, inside: impl Fn((f64, f64)) -> bool, cut: impl Fn((f64, f64), (f64, f64)) -> (f64, f64)) -> Poly {
    let mut out = Vec::new();
    for i in 0..p.len() {
        let a = p[i];
        let b = p[(i + 1) % p.len()];
        match (inside(a), inside(b)) {
            (true, true) => out.push(b),
            (true, false) => out.push(cut(a, b)),
            (false, true) => {
                out.push(cut(a, b));
                out.push(b);
            }
            (false, false) => {}
        }
    }
    out
}

/// `p` clipped to the square [x, x+1] x [y, y+1].
fn clip_pixel(p: &Poly, x: f64, y: f64) -> Poly {
    let at_x = |v: f64| move |a: (f64, f64), b: (f64, f64)| (v, a.1 + (b.1 - a.1) * (v - a.0) / (b.0 - a.0));
    let at_y = |v: f64| move |a: (f64, f64), b: (f64, f64)| (a.0 + (b.0 - a.0) * (v - a.1) / (b.1 - a.1), v);
    let p = clip_half(p, |q| q.0 >= x, at_x(x));
    let p = clip_half(&p, |q| q.0 <= x + 1.0, at_x(x + 1.0));
    let p = clip_half(&p, |q| q.1 >= y, at_y(y));
    clip_half(&p, |q| q.1 <= y + 1.0, at_y(y + 1.0))
}

/// `p` clipped to the convex polygon `c` (either orientation).
fn clip_convex(p: &Poly, c: &Poly) -> Poly {
    let s = if area(c) >= 0.0 { 1.0 } else { -1.0 };
    let mut out = p.clone();
    for i in 0..c.len() {
        if out.is_empty() {
            break;
        }
        let a = c[i];
        let b = c[(i + 1) % c.len()];
        let side = move |q: (f64, f64)| s * ((b.0 - a.0) * (q.1 - a.1) - (b.1 - a.1) * (q.0 - a.0));
        out = clip_half(&out, |q| side(q) >= 0.0, |u, v| {
            let (su, sv) = (side(u), side(v));
            let t = su / (su - sv);
            (u.0 + (v.0 - u.0) * t, u.1 + (v.1 - u.1) * t)
        });
    }
    out
}

fn lines_of(polys: &[Poly]) -> Lines {
    let mut l = Lines::new();
    for p in polys {
        for i in 0..p.len() {
            l.line(p[i], p[(i + 1) % p.len()]);
        }
    }
    l
}

/// The area of `p` inside each pixel of the grid.
fn reference(p: &Poly, left: i32, top: i32, w: usize, h: usize) -> Vec<f64> {
    let mut out = vec![0.0; w * h];
    for r in 0..h {
        for c in 0..w {
            let q = clip_pixel(p, f64::from(left) + c as f64, f64::from(top) + r as f64);
            out[r * w + c] = if q.len() < 3 { 0.0 } else { area(&q).abs() };
        }
    }
    out
}

fn check(got: &[f64], want: &[f64], what: &str) {
    for (i, (g, w)) in got.iter().zip(want).enumerate() {
        assert!((g - w).abs() < 1e-9, "{what}: pixel {i}: coverage {g}, exact area {w}");
    }
}

/// A random simple polygon: points around a centre at increasing angles.
fn star(rng: &mut Rng, cx: f64, cy: f64, rmax: f64) -> Poly {
    let n = rng.n(3, 13);
    // Gaps between the angles under half a turn, so the edges cannot
    // cross (a triangle never does).
    let step = std::f64::consts::TAU / n as f64;
    let angles: Vec<f64> = (0..n).map(|i| if n == 3 { rng.f(0.0, std::f64::consts::TAU) } else { (i as f64 + rng.f(0.0, 0.5)) * step }).collect();
    let mut p: Poly = angles.iter().map(|&a| {
        let r = rng.f(0.1, rmax);
        (cx + r * a.cos(), cy + r * a.sin())
    }).collect();
    if rng.next() & 1 == 0 {
        p.reverse();
    }
    p
}

#[test]
fn simple_polygons_have_their_exact_area_in_each_pixel() {
    let mut rng = Rng(0x1234_5678_9ABC_DEF1);
    let (w, h) = (14, 12);
    for i in 0..400 {
        let (cx, cy, rr) = (rng.f(-2.0, 16.0), rng.f(-2.0, 14.0), rng.f(0.3, 9.0));
        let p = star(&mut rng, cx, cy, rr);
        let got = coverage(&lines_of(&[p.clone()]), 0, 0, w, h);
        check(&got, &reference(&p, 0, 0, w, h), &format!("polygon {i} {p:?}"));
    }
    // The same at an offset grid (negative left and top).
    for i in 0..100 {
        let (cx, cy, rr) = (rng.f(-8.0, 4.0), rng.f(-9.0, 2.0), rng.f(0.3, 6.0));
        let p = star(&mut rng, cx, cy, rr);
        let got = coverage(&lines_of(&[p.clone()]), -7, -8, w, h);
        check(&got, &reference(&p, -7, -8, w, h), &format!("offset polygon {i}"));
    }
}

#[test]
fn rectangles_and_pixel_aligned_edges() {
    // A rectangle from (0.25, 0.5) to (2.75, 1.5).
    let r: Poly = vec![(0.25, 0.5), (2.75, 0.5), (2.75, 1.5), (0.25, 1.5)];
    let got = coverage(&lines_of(&[r]), 0, 0, 3, 2);
    let want = [0.375, 0.5, 0.375, 0.375, 0.5, 0.375];
    check(&got, &want, "rectangle");
    // Edges on pixel boundaries: full pixels and nothing outside.
    let r: Poly = vec![(1.0, 1.0), (3.0, 1.0), (3.0, 2.0), (1.0, 2.0)];
    let got = coverage(&lines_of(&[r]), 0, 0, 4, 3);
    check(&got, &[0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0], "aligned");
    // A thin sliver and a tiny triangle.
    let t: Poly = vec![(0.5, 0.5), (0.5 + 1e-7, 0.5), (0.5, 3.5)];
    let got = coverage(&lines_of(&[t.clone()]), 0, 0, 2, 4);
    check(&got, &reference(&t, 0, 0, 2, 4), "sliver");
}

fn convex(rng: &mut Rng, size: f64) -> Poly {
    // A rotated rectangle or a triangle, clockwise on the screen.
    let (cx, cy) = (rng.f(0.0, 12.0), rng.f(0.0, 10.0));
    let mut p: Poly = if rng.next() & 1 == 0 {
        let a = rng.f(0.0, std::f64::consts::PI);
        let (hw, hh) = (rng.f(0.2, size), rng.f(0.2, size));
        let (c, s) = (a.cos(), a.sin());
        [(-hw, -hh), (hw, -hh), (hw, hh), (-hw, hh)].iter().map(|&(x, y)| (cx + x * c - y * s, cy + x * s + y * c)).collect()
    } else {
        (0..3).map(|_| (cx + rng.f(-size, size), cy + rng.f(-size, size))).collect()
    };
    if area(&p) < 0.0 {
        p.reverse();
    }
    p
}

#[test]
fn overlapping_contours_fill_their_union() {
    let mut rng = Rng(0xDEAD_BEEF_0042_1357);
    let (w, h) = (13, 11);
    for i in 0..300 {
        let (a, b, c) = (convex(&mut rng, 4.0), convex(&mut rng, 4.0), convex(&mut rng, 4.0));
        let got = coverage(&lines_of(&[a.clone(), b.clone(), c.clone()]), 0, 0, w, h);
        let mut want = vec![0.0; w * h];
        for r in 0..h {
            for col in 0..w {
                let px = |p: &Poly| {
                    let q = clip_pixel(p, col as f64, r as f64);
                    if q.len() < 3 { 0.0 } else { area(&q).abs() }
                };
                let ab = clip_convex(&a, &b);
                let ac = clip_convex(&a, &c);
                let bc = clip_convex(&b, &c);
                let abc = clip_convex(&ab, &c);
                let v = px(&a) + px(&b) + px(&c) - px(&ab) - px(&ac) - px(&bc) + px(&abc);
                want[r * w + col] = v;
            }
        }
        check(&got, &want, &format!("union {i}"));
    }
}

#[test]
fn holes_and_windings() {
    let mut rng = Rng(0x0BAD_F00D_1234_0001);
    let (w, h) = (13, 11);
    for i in 0..200 {
        let outer = convex(&mut rng, 5.0);
        let b = convex(&mut rng, 3.0);
        // A hole: b shrunk into outer's centroid region, drawn the other way.
        let (ox, oy) = outer.iter().fold((0.0, 0.0), |s, p| (s.0 + p.0, s.1 + p.1));
        let (ox, oy) = (ox / outer.len() as f64, oy / outer.len() as f64);
        let inner: Poly = outer.iter().map(|p| (ox + (p.0 - ox) * 0.4, oy + (p.1 - oy) * 0.4)).collect();
        let mut hole = inner.clone();
        hole.reverse();
        let got = coverage(&lines_of(&[outer.clone(), hole]), 0, 0, w, h);
        let ro = reference(&outer, 0, 0, w, h);
        let ri = reference(&inner, 0, 0, w, h);
        let want: Vec<f64> = ro.iter().zip(&ri).map(|(a, b)| a - b).collect();
        check(&got, &want, &format!("hole {i}"));
        // The inner contour the same way round: winding 2 inside, the
        // outer contour's area.
        let got = coverage(&lines_of(&[outer.clone(), inner.clone()]), 0, 0, w, h);
        check(&got, &ro, &format!("nested {i}"));
        // Two contours drawn opposite ways that overlap: winding 0 where
        // they overlap.
        let mut rev = b.clone();
        rev.reverse();
        let got = coverage(&lines_of(&[outer.clone(), rev]), 0, 0, w, h);
        let rb = reference(&b, 0, 0, w, h);
        let both = clip_convex(&outer, &b);
        let rboth = reference(&both, 0, 0, w, h);
        let want: Vec<f64> = (0..w * h).map(|k| ro[k] + rb[k] - 2.0 * rboth[k]).collect();
        check(&got, &want, &format!("opposite {i}"));
    }
}

#[test]
fn curves_cover_their_polygon_and_nearly_their_area() {
    // A circle of radius r from eight quadratic arcs.
    for &(cx, cy, r) in &[(8.3, 7.1, 6.2), (3.5, 3.5, 2.0), (20.0, 20.0, 15.7)] {
        let mut l = Lines::new();
        let n = 8;
        let k = 1.0 / (std::f64::consts::PI / n as f64).cos();
        for i in 0..n {
            let a0 = std::f64::consts::TAU * i as f64 / n as f64;
            let a1 = std::f64::consts::TAU * (i + 1) as f64 / n as f64;
            let am = (a0 + a1) * 0.5;
            l.quad((cx + r * a0.cos(), cy + r * a0.sin()), (cx + r * k * am.cos(), cy + r * k * am.sin()), (cx + r * a1.cos(), cy + r * a1.sin()));
        }
        let (w, h) = ((cx + r + 2.0) as usize, (cy + r + 2.0) as usize);
        let cov = coverage(&l, 0, 0, w, h);
        let sum: f64 = cov.iter().sum();
        assert!((sum - signed_area(&l).abs()).abs() < 1e-8, "the coverage adds up to the flattened polygon's area");
        // The quadratic arcs bulge past the circle by up to r * 0.0012 at
        // their middle; the flattening is within 1/20 pixel.
        let exact = std::f64::consts::PI * r * r;
        assert!((sum - exact).abs() < 0.004 * exact + 0.05 * 2.0 * std::f64::consts::PI * r, "circle r={r}: {sum} vs {exact}");
        // Each pixel against the flattened polygon.
        let poly: Poly = l.segs.iter().map(|s| (s[0], s[1])).collect();
        check(&cov, &reference(&poly, 0, 0, w, h), "circle pixels");
    }
}

#[test]
fn a_self_crossing_contour_fills_by_nonzero_winding() {
    // A pentagram drawn in one stroke: its middle has winding 2 and is
    // filled, so the fill is the ten-cornered star outline.
    let (cx, cy, r) = (9.3, 8.7, 8.1);
    let pt = |k: usize| {
        let a = -std::f64::consts::FRAC_PI_2 + std::f64::consts::TAU * k as f64 / 5.0;
        (cx + r * a.cos(), cy + r * a.sin())
    };
    let star: Poly = (0..5).map(|i| pt(i * 2 % 5)).collect();
    // The outline: outer points and the crossings between them.
    let cross = |a: (f64, f64), b: (f64, f64), c: (f64, f64), d: (f64, f64)| {
        let den = (a.0 - b.0) * (c.1 - d.1) - (a.1 - b.1) * (c.0 - d.0);
        let t = ((a.0 - c.0) * (c.1 - d.1) - (a.1 - c.1) * (c.0 - d.0)) / den;
        (a.0 + t * (b.0 - a.0), a.1 + t * (b.1 - a.1))
    };
    let mut outline: Poly = Vec::new();
    for k in 0..5 {
        outline.push(pt(k));
        // Between outer points k and k+1: where the edges k->k+2 and
        // k+1->k+4 cross.
        outline.push(cross(pt(k), pt(k + 2), pt(k + 1), pt(k + 4)));
    }
    let (w, h) = (19, 18);
    let got = coverage(&lines_of(&[star]), 0, 0, w, h);
    check(&got, &reference(&outline, 0, 0, w, h), "pentagram");
}
