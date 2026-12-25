//! Factors to try, for all tests of the tessellator.
#![allow(dead_code)] // no test uses all of it

use opos_gputypes::shader::*;
use opos_tess::Cut;

pub type Factors = [f32; 6]; // four edges, two inside

pub const PARTITIONS: [(Partition, &str); 4] = [(Partition::Whole, "whole"), (Partition::Pow2, "pow2"), (Partition::Odd, "odd"), (Partition::Even, "even")];
pub const AREAS: [Domain; 2] = [Domain::Triangle, Domain::Quad];

/// Every pair that Direct3D lets a hull shader have.
pub const SHAPES: [(Domain, TessOutput, &str, &str); 8] = [
    (Domain::Line, TessOutput::Point, "line", "point"),
    (Domain::Line, TessOutput::Line, "line", "line"),
    (Domain::Triangle, TessOutput::Point, "triangle", "point"),
    (Domain::Triangle, TessOutput::Clockwise, "triangle", "cw"),
    (Domain::Triangle, TessOutput::CounterClockwise, "triangle", "ccw"),
    (Domain::Quad, TessOutput::Point, "quad", "point"),
    (Domain::Quad, TessOutput::Clockwise, "quad", "cw"),
    (Domain::Quad, TessOutput::CounterClockwise, "quad", "ccw"),
];

pub fn cut(domain: Domain, partition: Partition, output: TessOutput, f: Factors, into: &mut Cut) {
    let tess = Tess { domain, partition, output, most: 64.0 };
    opos_tess::cut(domain, &tess, [f[0], f[1], f[2], f[3]], [f[4], f[5]], into);
}

pub struct Random(pub u64);

impl Random {
    pub fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }

    pub fn below(&mut self, end: u32) -> u32 {
        self.next() % end
    }

    fn unit(&mut self) -> f32 {
        self.below(1 << 24) as f32 / (1 << 24) as f32
    }

    /// A factor of one of the kinds that matter.
    pub fn factor(&mut self) -> f32 {
        const SPECIAL: [f32; 17] = [0.0, -0.0, -1.0, f32::NAN, -f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1e-40, 1e30, 0.5, 1.0, 2.0, 3.0, 62.0, 63.0, 64.0, 65.0];
        let whole = (1 + self.below(64)) as f32;
        match self.below(10) {
            0 => SPECIAL[self.below(SPECIAL.len() as u32) as usize],
            1 => whole,
            // The next numbers a float can be.
            2 => f32::from_bits(whole.to_bits() + self.below(80) - 40),
            // Quarters of the least step of the fixed point.
            3 => whole + (self.below(33) as f32 - 16.0) / 4.0 / 65536.0,
            4..7 => 1.0 + self.unit() * 11.0,
            _ => self.unit() * 66.0,
        }
    }

    /// Factors of a patch. Few throw it away; many have all edges alike or an
    /// inside of nearly 1.
    pub fn factors(&mut self) -> Factors {
        const NEAR: [f32; 8] = [1.0, 1.0000001, 1.0000076, 1.0000077, 1.00001, 0.99999994, 0.0, f32::NAN];
        let mut f = [0.0; 6].map(|_: f32| self.factor());
        for edge in &mut f[..4] {
            if (edge.is_nan() || *edge <= 0.0) && self.below(10) != 0 {
                *edge = 1.0;
            }
        }
        if self.below(5) == 0 {
            let alike = if self.below(2) == 0 { NEAR[self.below(6) as usize] } else { f[0] };
            f[..4].fill(alike);
        }
        for inside in &mut f[4..] {
            if self.below(8) == 0 {
                *inside = NEAR[self.below(8) as usize];
            }
        }
        f
    }
}

/// `count` sets of factors, the same every time.
pub fn factors(count: usize) -> Vec<Factors> {
    let mut random = Random(11);
    (0..count).map(|_| random.factors()).collect()
}
