//! Cases of a row of points, a pixel each, for the fixed functions.

use super::case::{Case, POINTS, element};
use super::random::Random;
use opos_sm3::Usage;
use opos_sm3::fixed::Matrix;
use std::array::from_fn;

pub const WIDE: u32 = 8;

pub fn between(r: &mut Random, least: f32, most: f32) -> f32 {
    least + (most - least) * (r.below(4096) as f32 / 4095.0)
}

pub fn some<const N: usize>(r: &mut Random, least: f32, most: f32) -> [f32; N] {
    from_fn(|_| between(r, least, most))
}

pub fn one_of(r: &mut Random, list: &[f32]) -> f32 {
    list[r.below(list.len())]
}

pub fn bits(v: &[f32]) -> Vec<u32> {
    v.iter().map(|v| v.to_bits()).collect()
}

/// x and y of clip space where pixel `n` is.
pub fn place(n: u32) -> [f32; 2] {
    [2.0 * n as f32 / WIDE as f32 - 1.0, 1.0]
}

/// Gives the case a point for each pixel; `vertex` says what a point has of an
/// element.
pub fn points(c: &mut Case, elements: &[(u8, Usage, u8)], mut vertex: impl FnMut(u32, Usage, u8) -> Vec<u32>) {
    let rows: Vec<Vec<Vec<u32>>> = (0..WIDE).map(|n| elements.iter().map(|&(_, usage, index)| vertex(n, usage, index)).collect()).collect();
    let mut offset = 0;
    c.elements.clear();
    for (&(kind, usage, index), words) in elements.iter().zip(&rows[0]) {
        c.elements.push(element(0, offset, kind, usage, index));
        offset += 4 * words.len() as u16;
    }
    c.streams = vec![(offset.into(), rows.concat().concat())];
    c.draws = vec![(POINTS, WIDE)];
}

/// x and y go straight to the picture; depths of -50 to 50 fit.
pub const PROJECTION: Matrix = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 0.01, 0.0], [0.0, 0.0, 0.5, 1.0]];

/// Turned, made larger, and moved.
pub struct Moved {
    turn: [[f32; 3]; 3],
    size: f32,
    shift: [f32; 3],
}

impl Moved {
    pub fn new(r: &mut Random, size: f32) -> Moved {
        let q: [f32; 4] = some(r, 0.2, 1.0);
        let signs = r.below(16);
        let over = 1.0 / q.iter().map(|v| v * v).sum::<f32>().sqrt();
        let [a, b, c, d] = from_fn(|n| if signs >> n & 1 != 0 { -q[n] * over } else { q[n] * over });
        let turn = [
            [a * a + b * b - c * c - d * d, 2.0 * (b * c - a * d), 2.0 * (b * d + a * c)],
            [2.0 * (b * c + a * d), a * a - b * b + c * c - d * d, 2.0 * (c * d - a * b)],
            [2.0 * (b * d - a * c), 2.0 * (c * d + a * b), a * a - b * b - c * c + d * d],
        ];
        Moved { turn, size, shift: some(r, -3.0, 3.0) }
    }

    pub fn matrix(&self) -> Matrix {
        from_fn(|r| if r < 3 { from_fn(|c| if c < 3 { self.turn[r][c] * self.size } else { 0.0 }) } else { [self.shift[0], self.shift[1], self.shift[2], 1.0] })
    }

    /// Where a place comes from.
    pub fn back(&self, v: [f32; 3]) -> [f32; 3] {
        from_fn(|r| (0..3).map(|c| (v[c] - self.shift[c]) * self.turn[r][c]).sum::<f32>() / self.size)
    }
}
