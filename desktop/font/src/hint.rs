//! Grid fitting, worked out by the rasterizer from the outlines (there is
//! no bytecode interpreter):
//!
//! * **Zones.** Per font, the heights of the baseline, x-height, cap height,
//!   ascender and descender, and of the round glyphs' overshoots, are
//!   measured on the glyphs that show them ('x', 'o', 'H', 'O', 'd', 'p').
//!   At a size, each flat height goes to a whole pixel, and an overshoot
//!   goes with it unless it is at least half a pixel high.
//! * **Edges.** In a glyph, the straight segments that run (nearly)
//!   horizontally, and the points where a curve's tangent is horizontal,
//!   are horizontal edges; their direction says whether the ink is above
//!   or below. The same with vertical edges.
//! * **Stems.** An edge with ink above it and the nearest edge with ink
//!   below it, close enough and overlapping, make a stem; its thickness
//!   becomes a whole number of pixels (at least one) and its edges go to
//!   pixel boundaries: from a zone that holds one of them, else keeping
//!   the stem's middle where it was as nearly as possible.
//! * **Everything else** follows by linear interpolation between the
//!   fitted edges (and moves with the nearest one outside them), so the
//!   outline keeps its shape between them.
//!
//! Advance widths are not changed (GDI's rule makes them whole pixels
//! anyway), so text measures the same fitted or not.

use crate::math::{abs, round};
use crate::ttf::{Font, Outline};
use alloc::vec::Vec;

/// A zone: a flat height and how far round glyphs go beyond it (above for
/// top zones, below for bottom ones), in font units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Zone {
    pub flat: f64,
    pub over: f64,
    pub top: bool,
}

/// The font's zones.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Zones {
    pub zones: Vec<Zone>,
}

/// The extreme y of a glyph's points (max if `top`).
fn extreme(font: &Font, ch: char, top: bool) -> Option<f64> {
    let g = font.glyph_index(ch as u32);
    if g == 0 {
        return None;
    }
    let b = font.outline(g, None).bounds()?;
    Some(if top { b.3 } else { b.1 })
}

impl Zones {
    pub fn measure(font: &Font) -> Zones {
        let m = &font.metrics;
        let mut zones = Vec::new();
        let base_over = extreme(font, 'o', false).filter(|&v| v <= 0.0).unwrap_or(0.0);
        zones.push(Zone { flat: 0.0, over: base_over, top: false });
        let xh = extreme(font, 'x', true).or((m.x_height > 0).then(|| f64::from(m.x_height)));
        if let Some(xh) = xh {
            let over = extreme(font, 'o', true).filter(|&v| v >= xh).unwrap_or(xh);
            zones.push(Zone { flat: xh, over, top: true });
        }
        let cap = extreme(font, 'H', true).or((m.cap_height > 0).then(|| f64::from(m.cap_height)));
        if let Some(cap) = cap {
            let over = extreme(font, 'O', true).filter(|&v| v >= cap).unwrap_or(cap);
            zones.push(Zone { flat: cap, over, top: true });
        }
        if let Some(asc) = extreme(font, 'd', true).or_else(|| extreme(font, 'l', true)) {
            if cap.is_none_or(|c| abs(asc - c) > f64::from(m.units_per_em) / 50.0) {
                zones.push(Zone { flat: asc, over: asc, top: true });
            }
        }
        if let Some(desc) = extreme(font, 'p', false) {
            if desc < 0.0 {
                zones.push(Zone { flat: desc, over: desc, top: false });
            }
        }
        Zones { zones }
    }
}

/// An edge: where it is (font units), the ink's side (+1: the ink is on
/// the lower side of the coordinate, -1: on the higher), and the span it
/// covers along the other axis.
#[derive(Clone, Copy, Debug)]
struct Edge {
    pos: f64,
    ink_below: bool,
    lo: f64,
    hi: f64,
}

/// The most points an outline is fitted to the grid with, and the most
/// edges one axis may have (real glyphs have a few dozen).
const MAX_HINTED_POINTS: usize = 2048;
const MAX_EDGES: usize = 256;

/// The outline as line segments (curves in eight pieces), for winding
/// tests.
fn polygon(o: &Outline) -> Vec<[f64; 4]> {
    let mut segs = Vec::new();
    o.walk(|a, c, b| match c {
        None => segs.push([a.0, a.1, b.0, b.1]),
        Some(c) => {
            let mut prev = a;
            for i in 1..=8 {
                let t = f64::from(i) / 8.0;
                let u = 1.0 - t;
                let q = (u * u * a.0 + 2.0 * u * t * c.0 + t * t * b.0, u * u * a.1 + 2.0 * u * t * c.1 + t * t * b.1);
                segs.push([prev.0, prev.1, q.0, q.1]);
                prev = q;
            }
        }
    });
    segs
}

/// Whether (x, y) is inside the outline (non-zero winding).
fn inside(segs: &[[f64; 4]], x: f64, y: f64) -> bool {
    let mut w = 0;
    for s in segs {
        let (x0, y0, x1, y1) = (s[0], s[1], s[2], s[3]);
        if (y0 <= y) != (y1 <= y) {
            let t = (y - y0) / (y1 - y0);
            if x0 + (x1 - x0) * t > x {
                w += if y1 > y0 { 1 } else { -1 };
            }
        }
    }
    w != 0
}

/// The edges of `o` across axis `y` (true: horizontal edges, positions
/// are y values) found as straight runs and as extrema of curves. An edge
/// whose outer side is ink anyway (the end of a stroke inside another one)
/// is no edge.
fn edges(o: &Outline, horizontal: bool, min_len: f64) -> Vec<Edge> {
    let mut found = raw_edges(o, horizontal, min_len);
    if found.len() > MAX_EDGES {
        return Vec::new();
    }
    let segs = polygon(o);
    // Sampled along the edge: visible where at least two of five points
    // just outside it are not ink.
    let visible = |e: &Edge| {
        let out = if e.ink_below { e.pos + 1.0 } else { e.pos - 1.0 };
        let seen = [0.1, 0.3, 0.5, 0.7, 0.9]
            .iter()
            .filter(|&&t| {
                let along = e.lo + (e.hi - e.lo) * t;
                let (x, y) = if horizontal { (along, out) } else { (out, along) };
                !inside(&segs, x, y)
            })
            .count();
        seen >= 2 || (e.lo == e.hi && seen > 0)
    };
    found.retain(|e| visible(e));
    found
}

fn raw_edges(o: &Outline, horizontal: bool, min_len: f64) -> Vec<Edge> {
    let mut out = Vec::new();
    // Per contour, its pieces in order.
    let mut pieces: Vec<((f64, f64), Option<(f64, f64)>, (f64, f64))> = Vec::new();
    let mut contours: Vec<(usize, usize)> = Vec::new();
    for c in &o.contours {
        let start = pieces.len();
        let one = Outline { contours: alloc::vec![c.clone()] };
        one.walk(|a, ctrl, b| pieces.push((a, ctrl, b)));
        contours.push((start, pieces.len()));
    }
    // (along, across): for horizontal edges, along = x, across = y.
    let ax = |p: (f64, f64)| if horizontal { (p.0, p.1) } else { (p.1, p.0) };
    for &(s, e) in &contours {
        let n = e - s;
        for i in 0..n {
            let (a, ctrl, b) = pieces[s + i];
            let (a2, b2) = (ax(a), ax(b));
            let (d_along, d_across) = (b2.0 - a2.0, b2.1 - a2.1);
            if ctrl.is_none() && abs(d_across) <= abs(d_along) * 0.06 && abs(d_along) >= min_len {
                // Horizontal: moving right (+x) means ink below (clockwise
                // outer contours, y up). Vertical: moving up (+y) means
                // ink on the right, i.e. "below" in x is false.
                let forward = d_along > 0.0;
                let ink_below = if horizontal { forward } else { !forward };
                out.push(Edge { pos: (a2.1 + b2.1) * 0.5, ink_below, lo: a2.0.min(b2.0), hi: a2.0.max(b2.0) });
            }
            // The junction at b with the next piece: an extremum where both
            // tangents run along the axis the same way.
            let (_, nctrl, nb) = pieces[s + (i + 1) % n];
            let tin = match ctrl {
                Some(c) => (ax(b).0 - ax(c).0, ax(b).1 - ax(c).1),
                None => (d_along, d_across),
            };
            let nb2 = ax(nctrl.unwrap_or(nb));
            let tout = (nb2.0 - b2.0, nb2.1 - b2.1);
            let flat = |t: (f64, f64)| abs(t.1) <= abs(t.0) * 0.06 && t.0 != 0.0;
            if (ctrl.is_some() || nctrl.is_some()) && flat(tin) && flat(tout) && (tin.0 > 0.0) == (tout.0 > 0.0) {
                let forward = tin.0 > 0.0;
                let ink_below = if horizontal { forward } else { !forward };
                out.push(Edge { pos: b2.1, ink_below, lo: b2.0, hi: b2.0 });
            }
        }
    }
    out
}

/// Whether two edges' spans overlap (round edges count as `slack` wide).
fn overlap(a: &Edge, b: &Edge, slack: f64) -> bool {
    a.lo - slack <= b.hi + slack && b.lo - slack <= a.hi + slack
}

/// Maps a coordinate through the fitted edges: `ctl` sorted by original
/// position, (original in font units, fitted in pixels); `s` pixels per
/// unit.
fn interpolate(ctl: &[(f64, f64)], v: f64, s: f64) -> f64 {
    let Some(first) = ctl.first() else { return v * s };
    if v <= first.0 {
        return first.1 + (v - first.0) * s;
    }
    let last = ctl[ctl.len() - 1];
    if v >= last.0 {
        return last.1 + (v - last.0) * s;
    }
    let i = ctl.partition_point(|c| c.0 <= v);
    let (a, b) = (ctl[i - 1], ctl[i]);
    if b.0 - a.0 <= 0.0 {
        return a.1;
    }
    a.1 + (b.1 - a.1) * (v - a.0) / (b.0 - a.0)
}

/// Keeps the control points in order: a point whose fitted value would go
/// back past the previous one's is dropped.
fn monotonic(mut ctl: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
    ctl.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let mut out: Vec<(f64, f64)> = Vec::with_capacity(ctl.len());
    for c in ctl {
        match out.last() {
            Some(l) if c.0 == l.0 => {}
            Some(l) if c.1 < l.1 => {}
            _ => out.push(c),
        }
    }
    out
}

/// The fitted values of one axis: control points (font units, pixels).
fn fit_axis(edges: &[Edge], s: f64, max_thick: f64, slack: f64, anchors: &dyn Fn(&Edge) -> Option<f64>) -> Vec<(f64, f64)> {
    let mut fitted: Vec<Option<f64>> = edges.iter().map(anchors).collect();
    let mut ctl: Vec<(f64, f64)> = Vec::new();
    // Stems: an edge with ink above it (ink_below false) and an edge
    // above that with ink below, overlapping it; the thinnest such pairs
    // first, each edge in one stem at most.
    let mut used = alloc::vec![false; edges.len()];
    let mut pairs: Vec<(f64, usize, usize)> = Vec::new();
    for (i, e) in edges.iter().enumerate() {
        if e.ink_below {
            continue;
        }
        for (j, f) in edges.iter().enumerate() {
            if f.ink_below && f.pos > e.pos && f.pos - e.pos <= max_thick && overlap(e, f, slack) {
                pairs.push((f.pos - e.pos, i, j));
            }
        }
    }
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    for &(_, i, j) in &pairs {
        if used[i] || used[j] {
            continue;
        }
        let e = edges[i];
        used[i] = true;
        used[j] = true;
        let (lo, hi) = (e.pos * s, edges[j].pos * s);
        let thick = round(hi - lo).max(1.0);
        let (fl, fh) = match (fitted[i], fitted[j]) {
            (Some(a), Some(b)) => (a, b),
            (Some(a), None) => (a, a + thick),
            (None, Some(b)) => (b - thick, b),
            (None, None) => {
                let l = round((lo + hi) * 0.5 - thick * 0.5);
                (l, l + thick)
            }
        };
        fitted[i] = Some(fl);
        fitted[j] = Some(fh);
    }
    for (e, f) in edges.iter().zip(&fitted) {
        if let Some(f) = f {
            ctl.push((e.pos, *f));
        }
    }
    monotonic(ctl)
}

/// Fits `o` (font units) to the pixel grid at `sx`, `sy` pixels per unit:
/// returns the outline in pixels (y up, origin unchanged).
pub fn fit(o: &Outline, zones: &Zones, sx: f64, sy: f64, upem: f64) -> Outline {
    // Finding edges and stems takes time growing with the square of their
    // number: an outline larger than any real glyph is only scaled.
    if o.points().count() > MAX_HINTED_POINTS {
        let mut out = o.clone();
        for p in out.contours.iter_mut().flatten() {
            p.x *= sx;
            p.y *= sy;
        }
        return out;
    }
    let min_len = upem / 64.0;
    // Vertical: zones and horizontal stems.
    let h = edges(o, true, min_len);
    let tol = upem / 80.0;
    let zone_fit = |z: &Zone| -> (f64, f64) {
        let flat = round(z.flat * sy);
        let over_px = abs(z.over - z.flat) * sy;
        let over = if over_px >= 0.5 { flat + if z.top { round(over_px).max(1.0) } else { -round(over_px).max(1.0) } } else { flat };
        (flat, over)
    };
    let anchors_y = |e: &Edge| -> Option<f64> {
        for z in &zones.zones {
            let (lo, hi) = if z.top { (z.flat - tol, z.over + tol) } else { (z.over - tol, z.flat + tol) };
            // Top zones hold edges with ink below them; bottom zones the
            // others.
            if e.pos >= lo && e.pos <= hi && e.ink_below == z.top {
                let (flat, over) = zone_fit(z);
                let beyond = if z.top { e.pos > z.flat + tol } else { e.pos < z.flat - tol };
                return Some(if beyond { over } else { flat });
            }
        }
        None
    };
    let cy = fit_axis(&h, sy, upem * 0.2, upem / 32.0, &anchors_y);
    // Horizontal: vertical stems only.
    let v = edges(o, false, min_len);
    let cx = fit_axis(&v, sx, upem * 0.22, upem / 32.0, &|_| None);
    let mut out = o.clone();
    for p in out.contours.iter_mut().flatten() {
        p.x = interpolate(&cx, p.x, sx);
        p.y = interpolate(&cy, p.y, sy);
    }
    out
}
