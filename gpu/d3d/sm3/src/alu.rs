//! What the instructions calculate.

use crate::check::size;
use crate::code::Code;
use crate::decode::*;
use crate::ends::all;
use crate::op::Op;
use crate::translate::{Made, Translator};
use core::array::from_fn;
use opos_gputypes::shader::{self, Bin, Cmp, Conv, Type, Un, Value};
use opos_shader::Builder;

/// The greatest power `lit` raises to.
const SHINE: f32 = 127.9961;

impl Translator<'_> {
    /// The results of an instruction, written nowhere yet.
    pub fn make(&mut self, b: &mut Builder, i: &Inst) -> Made {
        let Some(d) = i.dst else { return [None; 4] };
        let s = &i.src;
        let on = |c: &usize| d.mask >> c & 1 != 0;
        // One value for each component written.
        let mut each = |me: &mut Self, f: &mut dyn FnMut(&mut Self, &mut Builder, usize) -> Value| from_fn(|c| Some(c).filter(on).map(|c| f(me, b, c)));
        let one = |v: Value| all(v).map(Some);
        match i.op {
            Op::Mov if d.file == File::Address => {
                let v = self.src(b, &s[0], 0);
                let v = b.un(Un::Floor, v);
                one(b.convert(Conv::FloatToInt, Type::I32, v))
            }
            Op::MovA => each(self, &mut |me, b, c| {
                let v = me.src(b, &s[0], c);
                let v = b.un(Un::RoundEven, v);
                b.convert(Conv::FloatToInt, Type::I32, v)
            }),
            Op::Mov => each(self, &mut |me, b, c| me.src(b, &s[0], c)),
            Op::Add | Op::Sub | Op::Mul | Op::Min | Op::Max => {
                let op = match i.op {
                    Op::Add => Bin::Add,
                    Op::Sub => Bin::Sub,
                    Op::Mul => Bin::MulLegacy,
                    Op::Min => Bin::Min,
                    _ => Bin::Max,
                };
                each(self, &mut |me, b, c| {
                    let (x, y) = (me.src(b, &s[0], c), me.src(b, &s[1], c));
                    b.bin(op, x, y)
                })
            }
            Op::Mad => each(self, &mut |me, b, c| {
                let [x, y, z] = [0, 1, 2].map(|n| me.src(b, &s[n], c));
                b.mad(x, y, z)
            }),
            Op::Lrp => each(self, &mut |me, b, c| {
                let [t, x, y] = [0, 1, 2].map(|n| me.src(b, &s[n], c));
                b.mix(t, x, y)
            }),
            Op::Slt | Op::Sge => each(self, &mut |me, b, c| {
                let (x, y) = (me.src(b, &s[0], c), me.src(b, &s[1], c));
                let (yes, no) = (b.f32(1.0), b.zero());
                let on = if i.op == Op::Slt { b.cmp(Cmp::Lt, x, y) } else { b.cmp(Cmp::Le, y, x) };
                b.select(on, yes, no)
            }),
            Op::Sgn => each(self, &mut |me, b, c| {
                let x = me.src(b, &s[0], c);
                let (zero, one, less) = (b.zero(), b.f32(1.0), b.f32(-1.0));
                let (below, above) = (b.cmp(Cmp::Lt, x, zero), b.cmp(Cmp::Lt, zero, x));
                let up = b.select(above, one, zero);
                b.select(below, less, up)
            }),
            Op::Abs => each(self, &mut |me, b, c| {
                let x = me.src(b, &s[0], c);
                b.un(Un::Abs, x)
            }),
            Op::Frc => each(self, &mut |me, b, c| {
                let x = me.src(b, &s[0], c);
                b.un(Un::Fract, x)
            }),
            Op::Cnd | Op::Cmp => each(self, &mut |me, b, c| {
                let [on, x, y] = [0, 1, 2].map(|n| me.src(b, &s[n], c));
                if i.op == Op::Cnd {
                    let half = b.f32(0.5);
                    let on = b.cmp(Cmp::Lt, half, on);
                    return b.select(on, x, y);
                }
                let zero = b.zero();
                let on = b.cmp(Cmp::Le, zero, on);
                b.select(on, x, y)
            }),
            Op::SetP => each(self, &mut |me, b, c| me.compare(b, i, c)),
            Op::Dsx | Op::Dsy => each(self, &mut |me, b, c| {
                let value = me.src(b, &s[0], c);
                b.one(shader::Op::Slope { y: i.op == Op::Dsy, fine: false, value })
            }),
            Op::Rcp => {
                let x = self.scalar(b, &s[0]);
                one(b.un(Un::Rcp, x))
            }
            Op::Rsq => {
                let x = self.scalar(b, &s[0]);
                let x = b.un(Un::Abs, x);
                one(b.un(Un::Rsqrt, x))
            }
            Op::Exp => {
                let x = self.scalar(b, &s[0]);
                one(b.un(Un::Exp2, x))
            }
            Op::Log => {
                let x = self.scalar(b, &s[0]);
                let x = b.un(Un::Abs, x);
                one(b.un(Un::Log2, x))
            }
            Op::ExpP | Op::LogP => self.parts(b, i),
            Op::Pow => {
                let (x, y) = (self.scalar(b, &s[0]), self.scalar(b, &s[1]));
                let x = b.un(Un::Abs, x);
                one(b.power(x, y))
            }
            Op::SinCos => {
                let x = self.src(b, &s[0], 0);
                [Some(b.un(Un::Cos, x)), Some(b.un(Un::Sin, x)), None, None]
            }
            Op::Dp3 | Op::Dp4 => {
                let n = if i.op == Op::Dp3 { 3 } else { 4 };
                one(self.dot(b, &s[0], &s[1], n))
            }
            Op::Dp2Add => {
                let dot = self.dot(b, &s[0], &s[1], 2);
                let z = self.src(b, &s[2], 0);
                one(b.add(dot, z))
            }
            Op::M4x4 | Op::M4x3 | Op::M3x4 | Op::M3x3 | Op::M3x2 => {
                let (columns, _) = size(i.op);
                from_fn(|r| Some(r).filter(on).map(|r| {
                    let row = Src { number: s[1].number + r as u16, ..s[1] };
                    self.dot(b, &s[0], &row, columns)
                }))
            }
            Op::Crs => {
                let (x, y) = (self.src4(b, &s[0]), self.src4(b, &s[1]));
                from_fn(|c| (c < 3).then(|| {
                    let (n, m) = ((c + 1) % 3, (c + 2) % 3);
                    let (p, q) = (b.mul(x[n], y[m]), b.mul(x[m], y[n]));
                    b.sub(p, q)
                }))
            }
            Op::Nrm => {
                let x: [Value; 3] = from_fn(|c| self.src(b, &s[0], c));
                let square = b.dot(&x, &x);
                let by = b.un(Un::Rsqrt, square);
                from_fn(|c| Some(c).filter(on).map(|c| {
                    let v = self.src(b, &s[0], c);
                    b.mul(v, by)
                }))
            }
            Op::Lit => self.lit(b, &s[0]),
            Op::Dst => {
                let (x, y) = (self.src(b, &s[0], 1), self.src(b, &s[1], 1));
                [Some(b.f32(1.0)), Some(b.mul(x, y)), Some(self.src(b, &s[0], 2)), Some(self.src(b, &s[1], 3))]
            }
            _ => self.texture(b, i, &d),
        }
    }

    /// The one number of an operand. Its swizzle names one component; an
    /// assembler makes w of none.
    fn scalar(&mut self, b: &mut Builder, s: &Src) -> Value {
        self.src(b, s, 3)
    }

    pub fn dot(&mut self, b: &mut Builder, x: &Src, y: &Src, n: usize) -> Value {
        let (x, y) = (self.src4(b, x), self.src4(b, y));
        b.dot(&x[..n], &y[..n])
    }

    /// `expp` and `logp`: in vs_1_1 also the whole and the broken part.
    fn parts(&mut self, b: &mut Builder, i: &Inst) -> Made {
        let old = self.program.model < 0x20;
        let x = self.scalar(b, &i.src[0]);
        if i.op == Op::ExpP {
            let full = b.un(Un::Exp2, x);
            if !old {
                return all(full).map(Some);
            }
            let (whole, broken) = (b.un(Un::Floor, x), b.un(Un::Fract, x));
            return [Some(b.un(Un::Exp2, whole)), Some(broken), Some(full), Some(b.f32(1.0))];
        }
        let x = b.un(Un::Abs, x);
        let full = b.un(Un::Log2, x);
        if !old {
            return all(full).map(Some);
        }
        let whole = b.un(Un::Floor, full);
        let down = b.un(Un::Neg, whole);
        let down = b.un(Un::Exp2, down);
        let mantissa = b.mul(x, down);
        let (zero, one) = (b.zero(), b.f32(1.0));
        let none = b.cmp(Cmp::Eq, x, zero);
        let mantissa = b.select(none, one, mantissa);
        [Some(whole), Some(mantissa), Some(full), Some(b.f32(1.0))]
    }

    fn lit(&mut self, b: &mut Builder, s: &Src) -> Made {
        let (x, y, w) = (self.src(b, s, 0), self.src(b, s, 1), self.src(b, s, 3));
        let (zero, one, least, most) = (b.zero(), b.f32(1.0), b.f32(-SHINE), b.f32(SHINE));
        let power = b.bin(Bin::Max, w, least);
        let power = b.bin(Bin::Min, power, most);
        let (lit, shines) = (b.cmp(Cmp::Lt, zero, x), b.cmp(Cmp::Lt, zero, y));
        let both = b.bin(Bin::And, lit, shines);
        let base = b.positive(y);
        let shine = b.power(base, power);
        [Some(one), Some(b.positive(x)), Some(b.select(both, shine, zero)), Some(one)]
    }
}
