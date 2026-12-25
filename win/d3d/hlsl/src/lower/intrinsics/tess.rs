//! What makes tessellation factors of a hull shader's edges and scales, as
//! fxc writes it, which depends on how the shader's patches are divided.

use crate::check::intrinsics::Intrinsic;
use crate::lower::Lower;
use crate::lower::place::Vals;
use crate::report::Got;
use crate::tree::E;
use opos_shader::{Bin, Cmp, Partition, Type, Un, Value};

#[derive(Clone, Copy, PartialEq)]
enum Reduce { Average, Least, Most }

impl Lower<'_> {
    /// Into the range that the hardware takes.
    fn factor(&mut self, x: Value) -> Value {
        let (low, high) = match self.partition {
            Partition::Whole | Partition::Pow2 => (1.0, 64.0),
            Partition::Even => (2.0, 64.0),
            Partition::Odd => (1.0, 63.0),
        };
        let (low, high) = (self.c.f32(low), self.c.f32(high));
        let x = self.c.bin(Bin::Max, x, low);
        self.c.bin(Bin::Min, x, high)
    }

    /// Up to the next factor that can be drawn.
    fn rounded(&mut self, x: Value) -> Value {
        match self.partition {
            Partition::Whole => self.c.un(Un::Ceil, x),
            Partition::Pow2 => {
                let bits = self.c.bits(Type::I32, x);
                let (low, high, next, zero) = (self.c.i32(0x7fffff), self.c.i32(0x7f800000), self.c.i32(0x800000), self.c.i32(0));
                let rest = self.c.bin(Bin::And, bits, low);
                let power = self.c.bin(Bin::And, bits, high);
                let above = self.add(power, next);
                let on = self.c.cmp(Cmp::Ne, rest, zero);
                let bits = self.c.select(on, above, power);
                self.c.bits(Type::F32, bits)
            }
            Partition::Odd | Partition::Even => x,
        }
    }

    fn reduced(&mut self, how: Reduce, parts: &[Value]) -> Value {
        let op = match how {
            Reduce::Average => Bin::Add,
            Reduce::Least => Bin::Min,
            Reduce::Most => Bin::Max,
        };
        match *parts {
            [x, y, z, w] => {
                let (a, b) = (self.c.bin(op, z, x), self.c.bin(op, w, y));
                self.c.bin(op, b, a)
            }
            [x, y, z] => {
                let a = self.c.bin(op, y, x);
                self.c.bin(op, z, a)
            }
            [x, y] => self.c.bin(op, y, x),
            _ => self.c.f32(1.0),
        }
    }

    /// One part of an average of so many.
    fn part(&mut self, sum: Value, count: usize) -> Value {
        let one = self.c.f32(1.0 / count as f32);
        self.mul(sum, one)
    }

    /// The factor inside, from the edges that belong to it.
    fn inside(&mut self, how: Reduce, edges: &[Value], scale: Value) -> Value {
        let scale = self.c.un(Un::Saturate, scale);
        let n = edges.len();
        let all = self.reduced(how, edges);
        if self.partition != Partition::Odd {
            let v = self.mul(scale, all);
            let v = if how == Reduce::Average { self.part(v, n) } else { v };
            return self.factor(v);
        }
        // Below 3 there is no odd factor with a fraction that looks right.
        let all = if how == Reduce::Average { self.part(all, n) } else { all };
        let v = self.mul(scale, all);
        let v = self.factor(v);
        let base = if how == Reduce::Least {
            let sum = self.reduced(Reduce::Average, edges);
            self.part(sum, n)
        } else {
            all
        };
        self.below_three(v, base)
    }

    fn below_three(&mut self, v: Value, base: Value) -> Value {
        let three = self.c.f32(3.0);
        let base = self.c.bin(Bin::Min, base, three);
        let on = self.c.cmp(Cmp::Lt, v, three);
        self.c.select(on, base, v)
    }

    /// `Process...TessFactors...`: `a` are the edges and the scales, what
    /// comes out goes to the arguments from the third on.
    pub(super) fn tessellate(&mut self, which: Intrinsic, a: &[Vals], args: &[E]) -> Got<()> {
        use Intrinsic::*;
        let (Some(edges), Some(scales)) = (a.first(), a.get(1)) else { return Ok(()) };
        let mut outer = Vals::new();
        for &e in edges {
            let v = self.factor(e);
            outer.push(self.rounded(v));
        }
        let Some(&scale) = scales.first() else { return Ok(()) };
        if which == Isoline {
            let v = self.factor(scale);
            let density = self.rounded(v);
            self.give(args.get(2), &outer)?;
            return self.give(args.get(3), &[density]);
        }
        let one = self.c.f32(1.0);
        let edges: Vals = edges.iter().map(|&e| self.c.bin(Bin::Max, e, one)).collect();
        // fxc has the least and the average of triangles the wrong way round.
        let how = match which {
            Quad2DAvg | QuadAvg | TriMin => Reduce::Average,
            Quad2DMin | QuadMin | TriAvg => Reduce::Least,
            _ => Reduce::Most,
        };
        let inside = match (which, &edges[..]) {
            (Quad2DAvg | Quad2DMin | Quad2DMax, &[x, y, z, w]) => {
                let first = self.inside(how, &[x, z], scale);
                let second = self.inside(how, &[y, w], scales.get(1).copied().unwrap_or(scale));
                if self.partition == Partition::Odd {
                    let most = self.c.bin(Bin::Max, second, first);
                    Vals::from([self.below_three(first, most), self.below_three(second, most)])
                } else {
                    Vals::from([first, second])
                }
            }
            (_, edges) => {
                let v = self.inside(how, edges, scale);
                let count = if edges.len() == 4 { 2 } else { 1 };
                (0..count).map(|_| v).collect()
            }
        };
        let whole: Vals = inside.iter().map(|&v| self.rounded(v)).collect();
        self.give(args.get(2), &outer)?;
        self.give(args.get(3), &whole)?;
        self.give(args.get(4), &inside)
    }
}
