//! From clipped corners to a [`Prim`]: snapped to 1/256 pixel, with exact
//! edges and with planes for everything that is interpolated.

use crate::cover::to_pixels;
use crate::math::round32;
use crate::plan::{BAND, Plan, View};
use opos_gputypes::{Cull, Format};

/// A side of a triangle: `a * x + b * y + c >= 0` inside, for x and y in
/// 1/256 pixel from the corner of the reference pixel. What lies on a side
/// that is not a top or left one is outside: `c` is one less there.
#[derive(Clone, Copy, Default)]
pub struct Edge {
    pub a: i32,
    pub b: i32,
    pub c: i64,
}

#[derive(Clone, Copy)]
pub enum Shape {
    Triangle([Edge; 3]),
    /// Samples from the first corner on, before the second, in 1/256 pixel.
    Rect([i32; 4]),
    /// From, to: by the diamond rule.
    Line([i32; 4]),
}

/// A value that is linear on the screen: at the centre of the reference
/// pixel, and how much it grows with each pixel right and down.
pub type Slope = [f32; 3];

/// Something to draw.
#[derive(Clone, Copy)]
pub struct Prim {
    pub shape: Shape,
    pub front: bool,
    pub view: u32,
    pub layer: u32,
    /// What the pixel shader sees as its primitive.
    pub id: u32,
    /// The corners' vertices, and the one that gives the flat values.
    pub vertices: [u32; 3],
    pub flat: u32,
    /// What it was cut from: a place in `Chunk::corners`.
    pub source: u32,
    /// Pixels: x0, y0, x1, y1.
    pub area: [i32; 4],
    /// The reference pixel.
    pub at: [i32; 2],
    /// The weights of the second and the third corner.
    pub weights: [Slope; 2],
    /// 1/w of the corners and in between; none where w is the same.
    pub over_w: Option<([f32; 3], Slope)>,
    pub w: f32,
    pub z: Slope,
}

/// A corner on the screen.
#[derive(Clone, Copy)]
struct Point {
    x: i32,
    y: i32,
    z: f32,
    over_w: f32,
}

fn point(p: &Plan, view: &View, out: &[u32], vertex: u32) -> Point {
    let at = |i: usize| f32::from_bits(out[vertex as usize * p.stride + p.position + i]);
    let w = at(3);
    let on = |i: usize| at(i) / w * view.scale[i] + view.offset[i];
    let snap = |v: f32| round32(v.max(BAND[0]).min(BAND[1]) * 256.0);
    Point { x: snap(on(0)), y: snap(on(1)), z: on(2), over_w: 1.0 / w }
}

/// Where a primitive comes from: what it does not get from its corners.
#[derive(Clone, Copy)]
pub struct Origin {
    pub view: u32,
    pub layer: u32,
    pub id: u32,
    pub flat: u32,
    pub source: u32,
}

/// How a triangle lies on the screen.
#[derive(Clone, Copy)]
pub struct Facing {
    pub front: bool,
    /// What is added to its depth.
    pub bias: f32,
}

/// Twice the area, positive when the corners go clockwise on the screen.
fn area([a, b, c]: [Point; 3]) -> i64 {
    (b.x - a.x) as i64 * (c.y - a.y) as i64 - (c.x - a.x) as i64 * (b.y - a.y) as i64
}

fn bias(p: &Plan, z: [f32; 3], dx: f64, dy: f64) -> f32 {
    let r = &p.d.state.raster;
    if r.bias == 0 && r.bias_slope == 0.0 {
        return 0.0;
    }
    let unit = match p.d.state.depth_format {
        Format::D16Unorm => 1.0 / 65536.0,
        Format::D24UnormS8 => 1.0 / 16777216.0,
        _ => {
            // The last bit of the largest depth in it.
            let most = z[0].abs().max(z[1].abs()).max(z[2].abs());
            let exponent = (most.to_bits() >> 23) as i32 - 23;
            if exponent > 0 { f32::from_bits((exponent as u32) << 23) as f64 } else { 0.0 }
        }
    };
    let b = (r.bias as f64 * unit + r.bias_slope as f64 * dx.abs().max(dy.abs())) as f32;
    if r.bias_clamp > 0.0 {
        b.min(r.bias_clamp)
    } else if r.bias_clamp < 0.0 {
        b.max(r.bias_clamp)
    } else {
        b
    }
}

/// How the weights of the second and third corner grow from pixel to pixel.
fn weights([a, b, c]: [Point; 3], area: i64) -> [[f64; 2]; 2] {
    let k = 256.0 / area as f64;
    [[(c.y - a.y) as f64 * k, -(c.x - a.x) as f64 * k], [-(b.y - a.y) as f64 * k, (b.x - a.x) as f64 * k]]
}

fn slopes(z: [f32; 3], w: [[f64; 2]; 2]) -> [f64; 2] {
    let (d1, d2) = (z[1] as f64 - z[0] as f64, z[2] as f64 - z[0] as f64);
    core::array::from_fn(|i| d1 * w[0][i] + d2 * w[1][i])
}

/// Whether a triangle faces the eye, and its bias; none for one that is
/// culled or has no area.
pub fn facing(p: &Plan, view: &View, out: &[u32], corners: [u32; 3]) -> Option<Facing> {
    let c = corners.map(|v| point(p, view, out, v));
    let area = area(c);
    if area == 0 {
        return None;
    }
    let r = &p.d.state.raster;
    let front = (area > 0) != r.front_ccw;
    if r.cull == (if front { Cull::Front } else { Cull::Back }) {
        return None;
    }
    let z = c.map(|c| c.z);
    let [dx, dy] = slopes(z, weights(c, area));
    Some(Facing { front, bias: bias(p, z, dx, dy) })
}

/// The pixels of a box in 1/256 pixel that the view allows.
fn pixels(view: &View, x0: i32, y0: i32, x1: i32, y1: i32) -> Option<[i32; 4]> {
    let a = view.area;
    let b = [to_pixels(x0).max(a[0]), to_pixels(y0).max(a[1]), (to_pixels(x1) + 1).min(a[2]), (to_pixels(y1) + 1).min(a[3])];
    (b[0] < b[2] && b[1] < b[3]).then_some(b)
}

fn over_w(c: [Point; 3], w: [Slope; 2]) -> Option<([f32; 3], Slope)> {
    let r = c.map(|c| c.over_w);
    if r[0] == r[1] && r[0] == r[2] {
        return None;
    }
    let (d1, d2) = (r[1] as f64 - r[0] as f64, r[2] as f64 - r[0] as f64);
    let at = |i: usize| w[0][i] as f64 * d1 + w[1][i] as f64 * d2;
    Some((r, [(r[0] as f64 + at(0)) as f32, at(1) as f32, at(2) as f32]))
}

pub fn triangle(p: &Plan, view: &View, out: &[u32], mut vertices: [u32; 3], o: Origin, f: Facing) -> Option<Prim> {
    let mut c = vertices.map(|v| point(p, view, out, v));
    let mut twice = area(c);
    if twice == 0 {
        return None;
    }
    if twice < 0 {
        vertices.swap(1, 2);
        c.swap(1, 2);
        twice = -twice;
    }
    let (x, y) = (c.map(|c| c.x), c.map(|c| c.y));
    let (low, high) = (|v: [i32; 3]| v[0].min(v[1]).min(v[2]), |v: [i32; 3]| v[0].max(v[1]).max(v[2]));
    let area = pixels(view, low(x), low(y), high(x), high(y))?;
    let at = [area[0], area[1]];
    // The value at a point given in 1/256 pixel from the reference pixel.
    let side = |i: usize, j: usize| {
        let (dx, dy) = (x[j] - x[i], y[j] - y[i]);
        let c = dx as i64 * (at[1] * 256 - y[i]) as i64 - dy as i64 * (at[0] * 256 - x[i]) as i64;
        Edge { a: -dy, b: dx, c }
    };
    let mut edges = [side(0, 1), side(1, 2), side(2, 0)];
    let centre = |e: &Edge| (e.c + 128 * (e.a as i64 + e.b as i64)) as f64 / twice as f64;
    let grow = weights(c, twice);
    let slope = |v: f64, g: [f64; 2]| [v as f32, g[0] as f32, g[1] as f32];
    let (w1, w2) = (centre(&edges[2]), centre(&edges[0]));
    let weights = [slope(w1, grow[0]), slope(w2, grow[1])];
    for e in &mut edges {
        let top_left = e.a > 0 || e.a == 0 && e.b > 0;
        e.c -= !top_left as i64;
    }
    let z = c.map(|c| c.z);
    let z0 = z[0] as f64 + w1 * (z[1] as f64 - z[0] as f64) + w2 * (z[2] as f64 - z[0] as f64);
    let mut plane = slope(z0, slopes(z, grow));
    plane[0] += f.bias;
    Some(Prim {
        shape: Shape::Triangle(edges),
        front: f.front,
        view: o.view,
        layer: o.layer,
        id: o.id,
        vertices,
        flat: o.flat,
        source: o.source,
        area,
        at,
        weights,
        over_w: over_w(c, weights),
        w: 1.0 / c[0].over_w,
        z: plane,
    })
}

/// A line of the diamond rule. Values follow the axis it is longer on.
pub fn line(p: &Plan, view: &View, out: &[u32], ends: [u32; 2], o: Origin, f: Facing) -> Option<Prim> {
    let [a, b] = ends.map(|v| point(p, view, out, v));
    let area = pixels(view, a.x.min(b.x) - 128, a.y.min(b.y) - 128, a.x.max(b.x) + 128, a.y.max(b.y) + 128)?;
    let at = [area[0], area[1]];
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let along = if (dx, dy) == (0, 0) {
        return None;
    } else if dx.abs() >= dy.abs() {
        [((at[0] * 256 + 128 - a.x) as f64 / dx as f64) as f32, (256.0 / dx as f64) as f32, 0.0]
    } else {
        [((at[1] * 256 + 128 - a.y) as f64 / dy as f64) as f32, 0.0, (256.0 / dy as f64) as f32]
    };
    let weights = [along, [0.0; 3]];
    let dz = b.z - a.z;
    Some(Prim {
        shape: Shape::Line([a.x, a.y, b.x, b.y]),
        front: f.front,
        view: o.view,
        layer: o.layer,
        id: o.id,
        vertices: [ends[0], ends[1], ends[0]],
        flat: o.flat,
        source: o.source,
        area,
        at,
        weights,
        over_w: over_w([a, b, a], weights),
        w: 1.0 / a.over_w,
        z: [a.z + along[0] * dz + f.bias, along[1] * dz, along[2] * dz],
    })
}

/// The corners of the rectangle that stands for a line where a pixel has
/// several samples: 1.4 pixels wide, as WARP's. They are new vertices.
pub fn thick(p: &Plan, view: &View, out: &mut alloc::vec::Vec<u32>, ends: [u32; 2]) -> Option<[u32; 4]> {
    let on = |out: &[u32], v: u32, i: usize| f32::from_bits(out[v as usize * p.stride + p.position + i]);
    let screen = ends.map(|v| core::array::from_fn::<f32, 2, _>(|i| on(out, v, i) / on(out, v, 3) * view.scale[i]));
    let (dx, dy) = (screen[1][0] - screen[0][0], screen[1][1] - screen[0][1]);
    let length = crate::math::root(dx * dx + dy * dy);
    if !(length > 0.0 && length.is_finite()) {
        return None;
    }
    let side = [-dy / length * 0.7, dx / length * 0.7];
    let first = (out.len() / p.stride) as u32;
    for (v, sign) in [(ends[0], -1.0), (ends[1], -1.0), (ends[1], 1.0), (ends[0], 1.0)] {
        let from = v as usize * p.stride;
        let w = on(out, v, 3);
        out.extend_from_within(from..from + p.stride);
        let new = out.len() - p.stride + p.position;
        for i in 0..2 {
            out[new + i] = (f32::from_bits(out[new + i]) + sign * side[i] / view.scale[i] * w).to_bits();
        }
    }
    Some([first, first + 1, first + 2, first + 3])
}

/// A square around a vertex: a point.
pub fn square(p: &Plan, view: &View, out: &[u32], vertex: u32, o: Origin) -> Option<Prim> {
    let a = point(p, view, out, vertex);
    let half = match p.size {
        Some(c) => round32(f32::from_bits(out[vertex as usize * p.stride + c]).max(0.0).min(8192.0) * 128.0),
        None => 128,
    };
    let rect = [a.x - half, a.y - half, a.x + half, a.y + half];
    let area = pixels(view, rect[0], rect[1], rect[2], rect[3])?;
    Some(Prim {
        shape: Shape::Rect(rect),
        front: true,
        view: o.view,
        layer: o.layer,
        id: o.id,
        vertices: [vertex; 3],
        flat: o.flat,
        source: o.source,
        area,
        at: [area[0], area[1]],
        weights: [[0.0; 3]; 2],
        over_w: None,
        w: 1.0 / a.over_w,
        z: [a.z, 0.0, 0.0],
    })
}
