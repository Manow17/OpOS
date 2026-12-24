//! Tables of numbers that the shaders read: how much round corners cover,
//! shadows, and the blur's weights. All are made from `opos_gfx`'s.

use crate::{address, put};
use alloc::collections::BTreeMap;
use alloc::vec;
use alloc::vec::Vec;
use opos_gfx::corner::CornerMask;
use opos_gfx::shadow::kernel;
use opos_gpu::Device;
use opos_gputypes::{Buffer, Error};

/// A table, by what it depends on.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Table {
    /// The corners of a radius.
    Corner(u32),
    /// Shadows of a radius and a blur.
    Shadow(u32, u32),
    /// The blur of a radius along a line of so many pixels (all lines of
    /// `6 radius + 1` and more have the same).
    Weights(u32, u32),
}

impl Table {
    /// Its numbers: whole ones for the weights, else the bits of f32s.
    pub fn numbers(self) -> Vec<u32> {
        let bits = |numbers: Vec<f32>| numbers.into_iter().map(f32::to_bits).collect();
        match self {
            Table::Corner(radius) => bits(corner(radius)),
            Table::Shadow(radius, blur) => bits(shadow(radius, blur)),
            Table::Weights(radius, line) => weights(radius, line),
        }
    }
}

/// Row by row how much of each pixel of the top left corner is covered, 0 to
/// 255; then 255, for everywhere else.
fn corner(radius: u32) -> Vec<f32> {
    CornerMask::new(radius).cover.into_iter().chain([255]).map(f32::from).collect()
}

/// The side of a shadow's corner square.
pub fn side(radius: u32, blur: u32) -> u32 {
    radius + 6 * blur
}

/// The kernel's sums, from the one of nothing to 1 (`6 blur + 2` numbers);
/// row by row what the round corner takes away of a pixel; then 0, for
/// everywhere else.
fn shadow(radius: u32, blur: u32) -> Vec<f32> {
    let kernel: Vec<f64> = kernel(blur).into_iter().map(|w| w as f64).collect();
    let all: f64 = kernel.iter().sum();
    let mut sum = 0.0;
    let mut out = vec![0.0];
    out.extend(kernel.iter().map(|w| {
        sum += w;
        (sum / all) as f32
    }));
    let (r, side) = (radius as usize, side(radius, blur) as usize);
    let mask = CornerMask::new(radius);
    // The kernel's weight from the corner's pixel `from` to place `to` of
    // the square, which begins `3 blur` pixels before the corner.
    let weight = |to: usize, from: usize| to.checked_sub(from).and_then(|t| kernel.get(t)).map_or(0.0, |w| w / all);
    // Blurred along the rows, then along the columns.
    let rows: Vec<f64> = (0..r * side)
        .map(|i| (0..r).map(|x| f64::from(255 - mask.cover[i / side * r + x]) / 255.0 * weight(i % side, x)).sum())
        .collect();
    out.extend((0..side * side).map(|i| (0..r).map(|y| rows[y * side + i % side] * weight(i / side, y)).sum::<f64>() as f32));
    out.push(0.0);
    out
}

/// For each place of a line of `line` pixels, at most `6 radius + 1`, the
/// weights of the line's pixels in three box sums that each go on with the
/// last pixel beyond the line's ends. Rows are `6 radius + 1` long. In a
/// longer line, places in its middle have the weights of this one's middle,
/// and those near its ends the weights of this one's ends.
fn weights(radius: u32, line: u32) -> Vec<u32> {
    let (r, n, taps) = (radius as i64, line as usize, 6 * radius as usize + 1);
    let mut out = vec![0; n * taps];
    for from in 0..n {
        let mut sums = vec![0_u32; n];
        sums[from] = 1;
        for _ in 0..3 {
            sums = (0..n as i64).map(|at| (at - r..=at + r).map(|p| sums[p.clamp(0, n as i64 - 1) as usize]).sum()).collect();
        }
        sums.iter().enumerate().for_each(|(at, &s)| out[at * taps + from] = s);
    }
    out
}

/// How many tables are kept.
const MOST: usize = 64;

/// The tables made so far, in memory the GPU reads.
#[derive(Default)]
pub struct Tables(BTreeMap<Table, Buffer>);

impl Tables {
    /// The table's address, which holds for this frame.
    pub fn address(&mut self, device: &Device, table: Table) -> Result<u64, Error> {
        if let Some(b) = self.0.get(&table) {
            return Ok(address(b));
        }
        let numbers = table.numbers();
        let b = device.buffer(numbers.len() as u64 * 4)?;
        put(&b, &numbers);
        let at = address(&b);
        self.0.insert(table, b);
        Ok(at)
    }

    /// Between two frames: does not let an animation of radii fill the
    /// memory.
    pub fn trim(&mut self) {
        if self.0.len() > MOST {
            self.0.clear();
        }
    }
}
