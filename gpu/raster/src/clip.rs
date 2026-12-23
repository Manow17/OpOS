//! Clipping in homogeneous coordinates: near and far, the shader's own
//! distances, and the band around the screen in which edges keep their
//! exact numbers. The viewport itself is no plane here: `cover` leaves out
//! the samples beyond it, so a triangle that crosses the border keeps its
//! corners and its edges.

use crate::plan::{Plan, View};
use alloc::vec::Vec;
use opos_gputypes::GraphicsDesc;

/// The smallest w a vertex keeps: nothing behind the eye is divided.
const W: f32 = 1e-20;

/// A corner: the place of its vertex among the chunk's shaded ones, and
/// whether the edge to the next corner is one of the primitive's own.
#[derive(Clone, Copy)]
pub struct Corner {
    pub vertex: u32,
    pub edge: bool,
}

/// The planes, by number: near, far, w, the band's four, then the shader's.
const FIXED: usize = 7;

/// How far inside plane `n` a vertex is; negative: outside.
fn distance(p: &Plan, view: &View, vertex: &[u32], n: usize) -> f32 {
    let at = |i: usize| f32::from_bits(vertex[p.position + i]);
    let w = at(3);
    match n {
        0 => at(2),
        1 => w - at(2),
        2 => w - W,
        3 => at(0) - view.band[0] * w,
        4 => view.band[1] * w - at(0),
        5 => at(1) - view.band[2] * w,
        6 => view.band[3] * w - at(1),
        _ => {
            let d = f32::from_bits(vertex[p.clip[n - FIXED]]);
            if d.is_nan() { -1.0 } else { d }
        }
    }
}

/// A bit for each side of what the viewport shows on which a vertex lies
/// outside: for throwing away what cannot be seen.
fn outside(p: &Plan, vertex: &[u32], depth: bool) -> u32 {
    let at = |i: usize| f32::from_bits(vertex[p.position + i]);
    let (x, y, z, w) = (at(0), at(1), at(2), at(3));
    let mut code = (x < -w) as u32 | ((x > w) as u32) << 1 | ((y < -w) as u32) << 2 | ((y > w) as u32) << 3;
    if depth {
        code |= ((z < 0.0) as u32) << 4 | ((z > w) as u32) << 5;
    }
    for (i, &c) in p.clip.iter().enumerate() {
        let d = f32::from_bits(vertex[c]);
        code |= ((d < 0.0 || d.is_nan()) as u32) << (6 + i);
    }
    code
}

/// What is left of a primitive.
pub enum Left {
    Nothing,
    /// It needs no clipping.
    Whole,
    /// These planes cut it.
    Cut(u32),
}

/// Looks at a primitive's corners.
pub fn check(p: &Plan, state: &GraphicsDesc, view: &View, out: &[u32], corners: &[u32]) -> Left {
    let vertex = |v: u32| &out[v as usize * p.stride..][..p.stride];
    if corners.iter().any(|&v| vertex(v)[p.position..p.position + 4].iter().any(|&x| !f32::from_bits(x).is_finite())) {
        return Left::Nothing;
    }
    // One cull distance negative at every corner: gone.
    let gone = |&c: &usize| {
        corners.iter().all(|&v| {
            let d = f32::from_bits(vertex(v)[c]);
            d < 0.0 || d.is_nan()
        })
    };
    if p.cull.iter().any(gone) {
        return Left::Nothing;
    }
    let depth = state.raster.clip_depth;
    if corners.iter().fold(u32::MAX, |code, &v| code & outside(p, vertex(v), depth)) != 0 {
        return Left::Nothing;
    }
    let mut planes = 0;
    for n in if depth { 0 } else { 2 }..FIXED + p.clip.len() {
        if corners.iter().any(|&v| distance(p, view, vertex(v), n) < 0.0) {
            planes |= 1 << n;
        }
    }
    if planes == 0 { Left::Whole } else { Left::Cut(planes) }
}

/// The vertex where the way from `a` (inside) to `b` (outside) meets the
/// plane. It is always worked out from the inside, so two triangles that
/// share an edge share the new vertex.
fn cut(p: &Plan, out: &mut Vec<u32>, a: u32, b: u32, da: f32, db: f32) -> u32 {
    let (a, b) = (a as usize * p.stride, b as usize * p.stride);
    let t = da / (da - db);
    let new = (out.len() / p.stride) as u32;
    let mix = |out: &[u32], i: usize, t: f32| {
        let (x, y) = (f32::from_bits(out[a + i]), f32::from_bits(out[b + i]));
        (x + (y - x) * t).to_bits()
    };
    for i in 0..p.stride {
        let v = mix(out, i, t);
        out.push(v);
    }
    if !p.linear.is_empty() {
        // Straight on the screen, not in space.
        let w = |v: usize| f32::from_bits(out[v + p.position + 3]);
        let (wa, wb) = (w(a), w(b));
        let s = t * wb / (wa + (wb - wa) * t);
        for &i in &p.linear {
            out[new as usize * p.stride + i] = mix(out, i, s);
        }
    }
    new
}

/// Cuts a convex polygon, `next` being room for the work.
pub fn polygon(p: &Plan, view: &View, out: &mut Vec<u32>, planes: u32, poly: &mut Vec<Corner>, next: &mut Vec<Corner>) {
    for n in (0..FIXED + p.clip.len()).filter(|n| planes & 1 << n != 0) {
        next.clear();
        for i in 0..poly.len() {
            let (a, b) = (poly[i], poly[if i + 1 == poly.len() { 0 } else { i + 1 }]);
            let d = |out: &[u32], v: u32| distance(p, view, &out[v as usize * p.stride..][..p.stride], n);
            let (da, db) = (d(out, a.vertex), d(out, b.vertex));
            if da >= 0.0 {
                next.push(a);
                if db < 0.0 {
                    let vertex = cut(p, out, a.vertex, b.vertex, da, db);
                    next.push(Corner { vertex, edge: false });
                }
            } else if db >= 0.0 {
                let vertex = cut(p, out, b.vertex, a.vertex, db, da);
                next.push(Corner { vertex, edge: a.edge });
            }
        }
        core::mem::swap(poly, next);
        if poly.len() < 3 {
            poly.clear();
            return;
        }
    }
}

/// Cuts a line; none is left when it lies outside.
pub fn line(p: &Plan, view: &View, out: &mut Vec<u32>, planes: u32, mut ends: [u32; 2]) -> Option<[u32; 2]> {
    for n in (0..FIXED + p.clip.len()).filter(|n| planes & 1 << n != 0) {
        let d = |v: u32| distance(p, view, &out[v as usize * p.stride..][..p.stride], n);
        let (da, db) = (d(ends[0]), d(ends[1]));
        match (da >= 0.0, db >= 0.0) {
            (true, true) => {}
            (false, false) => return None,
            (true, false) => ends[1] = cut(p, out, ends[0], ends[1], da, db),
            (false, true) => ends[0] = cut(p, out, ends[1], ends[0], db, da),
        }
    }
    Some(ends)
}
