//! The numbers the fixed vertex function reads, made of the device's.

use crate::device::{Device, Light, color, rs};
use crate::state::VertexState;
use alloc::boxed::Box;

/// Rows, as Direct3D has them: a vector is multiplied from the left.
pub type Matrix = [[f32; 4]; 4];

/// Bound at b1, where a translated shader has a [`VertexState`]. The caller
/// need not hand over more joints than it uses: one without blending, four
/// without indices.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct FixedState {
    /// Its planes are those of view space.
    pub vertex: VertexState,
    pub projection: Matrix,
    pub textures: [Matrix; 8],
    pub lights: [LightState; 8],
    pub diffuse: [f32; 4],
    pub ambient: [f32; 4],
    pub specular: [f32; 4],
    pub emissive: [f32; 4],
    /// D3DRS_AMBIENT.
    pub all: [f32; 3],
    /// D3DMATERIAL9's.
    pub power: f32,
    /// End, 1 / (end - start), density.
    pub fog: [f32; 3],
    pub tween: f32,
    /// D3DRS_POINTSCALE_A, B, C.
    pub scale: [f32; 3],
    pub zero: f32,
    pub joints: [Joint; 256],
}

/// A world matrix times the view.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Joint {
    pub place: Matrix,
    /// For normals: its inverse, turned over.
    pub normal: [[f32; 4]; 3],
}

/// A light in view space.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct LightState {
    pub diffuse: [f32; 3],
    pub range: f32,
    pub specular: [f32; 3],
    pub falloff: f32,
    pub ambient: [f32; 3],
    /// Between a spot's edge (a cosine) and its inner cone goes
    /// `(cosine - edge) * scale`.
    pub edge: f32,
    pub position: [f32; 3],
    pub scale: f32,
    /// Against the light, of any length.
    pub direction: [f32; 3],
    pub zero: f32,
    pub attenuation: [f32; 3],
    pub zero1: f32,
}

/// What is a division by zero elsewhere.
const HUGE: f32 = 1e30;

impl Device {
    pub fn fixed_state(&self) -> Box<FixedState> {
        let view = &self.view;
        let mut vertex = self.vertex_state();
        // A point of view space goes back into the world and to its plane.
        let back = inverse(view);
        vertex.planes = self.planes.map(|p| back.map_or([0.0; 4], |m| m.map(|row| dot(&row, &p))));

        let joint = |n: usize| {
            let place = times(self.world(n), view);
            Joint { place, normal: normals(&place) }
        };
        let mut lights = [LightState::default(); 8];
        for ((l, _), state) in self.shining().zip(&mut lights) {
            *state = seen(l, view);
        }
        let (start, end) = (self.real(rs::FOGSTART), self.real(rs::FOGEND));
        let [red, green, blue, _] = color(self.render[rs::AMBIENT]);
        let m = &self.material;
        Box::new(FixedState {
            vertex,
            projection: self.projection,
            textures: self.coordinates,
            lights,
            diffuse: m.diffuse,
            ambient: m.ambient,
            specular: m.specular,
            emissive: m.emissive,
            all: [red, green, blue],
            power: m.power,
            fog: [end, if end == start { HUGE } else { 1.0 / (end - start) }, self.real(rs::FOGDENSITY)],
            tween: self.real(rs::TWEENFACTOR),
            scale: [rs::POINTSCALE_A, rs::POINTSCALE_B, rs::POINTSCALE_C].map(|s| self.real(s)),
            zero: 0.0,
            joints: core::array::from_fn(joint),
        })
    }
}

fn seen(l: &Light, view: &Matrix) -> LightState {
    let ([x, y, z], [dx, dy, dz]) = (l.position, l.direction);
    let ([px, py, pz, _], [ax, ay, az, _]) = (through(&[x, y, z, 1.0], view), through(&[-dx, -dy, -dz, 0.0], view));
    let (inner, edge) = (cosine(l.theta / 2.0), cosine(l.phi / 2.0));
    let rgb = |c: [f32; 4]| [c[0], c[1], c[2]];
    LightState {
        diffuse: rgb(l.diffuse),
        range: l.range,
        specular: rgb(l.specular),
        falloff: l.falloff,
        ambient: rgb(l.ambient),
        edge,
        position: [px, py, pz],
        scale: if inner == edge { HUGE } else { 1.0 / (inner - edge).abs() },
        direction: [ax, ay, az],
        zero: 0.0,
        attenuation: l.attenuation,
        zero1: 0.0,
    }
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

fn through(v: &[f32; 4], m: &Matrix) -> [f32; 4] {
    core::array::from_fn(|c| dot(v, &m.map(|row| row[c])))
}

fn times(a: &Matrix, b: &Matrix) -> Matrix {
    a.map(|row| through(&row, b))
}

/// The inverse of a matrix's upper left 3 by 3, turned over; zeros where
/// there is none.
fn normals(m: &Matrix) -> [[f32; 4]; 3] {
    let cross = |a: [f32; 4], b: [f32; 4]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0], 0.0];
    let rows = [cross(m[1], m[2]), cross(m[2], m[0]), cross(m[0], m[1])];
    let size = dot(&m[0][..3], &rows[0][..3]);
    let over = if size == 0.0 { 0.0 } else { 1.0 / size };
    rows.map(|row| row.map(|v| v * over))
}

/// By Gauss and Jordan, the largest number of a column first.
fn inverse(m: &Matrix) -> Option<Matrix> {
    let size = |v: f64| if v < 0.0 { -v } else { v };
    let mut rows: [[f64; 8]; 4] = core::array::from_fn(|r| core::array::from_fn(|c| if c < 4 { m[r][c].into() } else { f64::from(u8::from(c == r + 4)) }));
    for c in 0..4 {
        let first = (c..4).fold(c, |best, r| if size(rows[r][c]) > size(rows[best][c]) { r } else { best });
        rows.swap(c, first);
        let by = rows[c][c];
        if by == 0.0 || !by.is_finite() {
            return None;
        }
        rows[c] = rows[c].map(|v| v / by);
        for r in (0..4).filter(|r| *r != c) {
            let (by, from) = (rows[r][c], rows[c]);
            for (v, f) in rows[r].iter_mut().zip(from) {
                *v -= by * f;
            }
        }
    }
    Some(rows.map(|row| core::array::from_fn(|c| row[c + 4] as f32)))
}

/// Of an angle between 0 and half a turn; `core` has no cosine.
fn cosine(angle: f32) -> f32 {
    let x = f64::from(angle).clamp(0.0, core::f64::consts::PI);
    let (mut sum, mut term) = (1.0, 1.0);
    for n in 1..12 {
        let n = f64::from(2 * n);
        term *= -x * x / ((n - 1.0) * n);
        sum += term;
    }
    sum as f32
}
