//! Ellipses, rounded rectangles, arcs, pies and chords: figures of Bézier
//! curves (`opos_gdi::curve` has Windows's control points), filled, stroked,
//! or recorded into a path.
//!
//! Arcs run from the direction of their first radial point to that of the
//! second, seen from the middle of the whole rectangle, but lie on the
//! ellipse Ellipse draws: whole quarters are its curves, the parts at the ends
//! curves of their own. Windows's control points of such a part are up to a
//! pixel off the true ones for some short arcs; these here are true (98 of
//! 100 random arcs have Windows's pixels).

use crate::draw::{draw, figure_rect, paint_path};
use crate::path::{self, BEZIER, Fine, LINE, Path};
use crate::state::*;
use crate::stroke::{PenInfo, TOO_LONG, pen_shape};
use crate::xform::{Xform, floor, round, sqrt};
use opos_gdi::Rect;
use opos_gdi::curve::{self, Box16};
use opos_gdi::raster::FillMode;

const AD_CLOCKWISE: i32 = 2;

/// The box of a figure between two logical corners, and the way its points
/// go afterwards: none for an upright transform, whose box is in pixels
/// already. `pen`: the box a figure drawn with a pen has. None: Windows draws
/// nothing.
pub fn figure_box(dc: &Dc, shape: &PenInfo, corners: &Rect, pen: bool) -> Option<(Box16, impl Fn(Fine) -> Fine + use<>)> {
    let map = dc.a.map();
    let (mut bx, after) = if map.upright() {
        let r = figure_rect(dc, shape, corners);
        (curve::path_box(r.left, r.top, r.right, r.bottom, pen)?, Xform::IDENTITY)
    } else {
        let r = corners.ordered();
        let [l, t, r, b] = [r.left, r.top, r.right, r.bottom].map(|v| 16 * i64::from(v));
        ((l, t, r, b), map)
    };
    if dc.a.arc_direction == AD_CLOCKWISE {
        (bx.1, bx.3) = (bx.3, bx.1);
    }
    Some((bx, move |p| after.fine16(p)))
}

/// Draws the figure `make` builds, or records it.
fn figure(hdc: usize, fill: bool, make: impl Fn(&Dc, &PenInfo) -> Option<Path>) -> i32 {
    let recorded = path::record(hdc, |g, dc, r| {
        if let Some(p) = make(dc, &pen_shape(g, dc)) {
            r.add(&p);
        }
    });
    if recorded {
        return 1;
    }
    draw(hdc, 0, |g, dc, p| {
        let Some(p) = p else { return 1 };
        if let Some(path) = make(dc, &pen_shape(g, dc)).filter(|f| !f.reaches(TOO_LONG)) {
            paint_path(g, dc, p, &path, fill.then_some(FillMode::Winding), true);
        }
        1
    })
}

fn ellipse(bx: Box16) -> Path {
    let q = curve::quarters(bx, (bx.2 - bx.0) / 2, (bx.3 - bx.1) / 2);
    let mut out = Path::default();
    out.start(q[0][0]);
    for arc in &q {
        out.go(&arc[1..], BEZIER);
    }
    out.close();
    out
}

#[unsafe(no_mangle)]
pub extern "system" fn Ellipse(hdc: usize, l: i32, t: i32, r: i32, b: i32) -> i32 {
    figure(hdc, true, |dc, pen| {
        let (bx, after) = figure_box(dc, pen, &Rect::new(l, t, r, b), !pen.null)?;
        Some(ellipse(bx).map(after))
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn RoundRect(hdc: usize, l: i32, t: i32, r: i32, b: i32, w: i32, h: i32) -> i32 {
    figure(hdc, true, |dc, pen| {
        let corners = Rect::new(l, t, r, b);
        let (bx, after) = figure_box(dc, pen, &corners, !pen.null)?;
        let map = dc.a.map();
        let (size, scale) = if map.upright() { (figure_rect(dc, pen, &corners), map.scale()) } else { (corners.ordered(), (1.0, 1.0)) };
        let size = (i64::from(size.right) - i64::from(size.left), i64::from(size.bottom) - i64::from(size.top));
        let mut out = Path::default();
        let (w, h) = (round(f64::from(w) * scale.0), round(f64::from(h) * scale.1));
        if w == 0 || h == 0 || size.0 == 0 || size.1 == 0 {
            out.polygon(&[(bx.2, bx.1), (bx.0, bx.1), (bx.0, bx.3), (bx.2, bx.3)]);
            return Some(out.map(after));
        }
        let (rx, ry) = curve::radii(bx, size, w, h);
        for (i, arc) in curve::quarters(bx, rx, ry).iter().enumerate() {
            if i == 0 {
                out.start(arc[0]);
            } else {
                out.go(&arc[..1], LINE);
            }
            out.go(&arc[1..], BEZIER);
        }
        out.close();
        Some(out.map(after))
    })
}

// ------------------------------------------------------------ arcs ----

/// A direction: across and up.
type Way = (f64, f64);

/// Where each quarter of `curve::quarters` ends.
const ENDS: [Way; 4] = [(0.0, 1.0), (-1.0, 0.0), (0.0, -1.0), (1.0, 0.0)];

fn dot(a: Way, b: Way) -> f64 {
    a.0 * b.0 + a.1 * b.1
}

/// The direction made one long (none at all: to the right).
fn unit(v: Way) -> Way {
    let n = sqrt(dot(v, v));
    if n == 0.0 { (1.0, 0.0) } else { (v.0 / n, v.1 / n) }
}

/// The quarter a direction lies in.
fn quarter(v: Way) -> usize {
    match (v.0 < 0.0, v.1 < 0.0) {
        (false, false) => 0,
        (true, false) => 1,
        (true, true) => 2,
        (false, true) => 3,
    }
}

/// The part of the ellipse in `bx` from one direction to the other, all of it
/// if they are the same: a curve for each quarter it touches (of no length
/// where an end lies between two, as on Windows).
fn arc(bx: Box16, from: Way, to: Way) -> Path {
    let (rx, ry) = ((bx.2 - bx.0) / 2, (bx.3 - bx.1) / 2);
    let at = |p: Way| (bx.0 + rx + floor(p.0 * rx as f64 + 0.5), bx.1 + ry - floor(p.1 * ry as f64 + 0.5));
    let whole = curve::quarters(bx, rx, ry);
    let (from, to) = (unit(from), unit(to));
    let first = quarter(from);
    let further = if from.0 * to.1 - from.1 * to.0 > 0.0 && quarter(to) == first { 0 } else { (quarter(to) + 3 - first) % 4 + 1 };
    let mut out = Path::default();
    out.start(at(from));
    for i in 0..=further {
        let q = (first + i) % 4;
        if i > 0 && i < further {
            out.go(&whole[q][1..], BEZIER);
            continue;
        }
        let a = if i == 0 { from } else { ENDS[(q + 3) % 4] };
        let b = if i == further { to } else { ENDS[q] };
        // Control points 4/3 tan(angle / 4) along the tangents.
        let half = sqrt((1.0 + dot(a, b)).max(0.0) / 2.0);
        let k = 4.0 / 3.0 * sqrt((1.0 - half).max(0.0) / (1.0 + half));
        out.go(&[at((a.0 - k * a.1, a.1 + k * a.0)), at((b.0 + k * b.1, b.1 - k * b.0)), at(b)], BEZIER);
    }
    out
}

/// How the ends of an arc are joined.
#[derive(Clone, Copy, PartialEq)]
enum Join {
    Open,
    Chord,
    Middle,
}

/// Draws an arc of the ellipse between two corners; `ends`: the points its
/// ends lie towards.
fn arc_figure(hdc: usize, corners: Rect, ends: [(i32, i32); 2], join: Join) -> i32 {
    figure(hdc, join != Join::Open, |dc, pen| {
        let (bx, after) = figure_box(dc, pen, &corners, !pen.null)?;
        let map = dc.a.map();
        let r = if map.upright() { figure_rect(dc, pen, &corners) } else { corners.ordered() };
        let (w, h) = (f64::from(r.right) - f64::from(r.left), f64::from(r.bottom) - f64::from(r.top));
        let up = if dc.a.arc_direction == AD_CLOCKWISE { -1.0 } else { 1.0 };
        let [from, to] = ends.map(|(x, y)| {
            let (x, y) = (f64::from(x), f64::from(y));
            let (x, y) = if map.upright() { map.apply(x, y) } else { (x, y) };
            ((x - f64::from(r.left) - w / 2.0) / w, -up * (y - f64::from(r.top) - h / 2.0) / h)
        });
        let mut out = arc(bx, from, to);
        if join == Join::Middle {
            out.go(&[((bx.0 + bx.2) / 2, (bx.1 + bx.3) / 2)], LINE);
        }
        if join != Join::Open {
            out.close();
        }
        Some(out.map(after))
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Arc(hdc: usize, l: i32, t: i32, r: i32, b: i32, x1: i32, y1: i32, x2: i32, y2: i32) -> i32 {
    arc_figure(hdc, Rect::new(l, t, r, b), [(x1, y1), (x2, y2)], Join::Open)
}

#[unsafe(no_mangle)]
pub extern "system" fn Chord(hdc: usize, l: i32, t: i32, r: i32, b: i32, x1: i32, y1: i32, x2: i32, y2: i32) -> i32 {
    arc_figure(hdc, Rect::new(l, t, r, b), [(x1, y1), (x2, y2)], Join::Chord)
}

#[unsafe(no_mangle)]
pub extern "system" fn Pie(hdc: usize, l: i32, t: i32, r: i32, b: i32, x1: i32, y1: i32, x2: i32, y2: i32) -> i32 {
    arc_figure(hdc, Rect::new(l, t, r, b), [(x1, y1), (x2, y2)], Join::Middle)
}
