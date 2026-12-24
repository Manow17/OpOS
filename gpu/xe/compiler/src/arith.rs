//! Operations on numbers of 32 bits. `opos_shader::arith` says what each one
//! gives; the threads run with denormal floats counting as zero and rounding to
//! the nearest, as they are started.

use crate::code::{Arg, Step, flag, test};
use crate::select::{Select, wide};
use opos_gputypes::Error;
use opos_shader::*;
use opos_xe_isa::{Num, Opcode, math};

const ONES: Arg = Arg::Fixed(opos_xe_isa::Operand::Imm { num: Num::Ud, bits: 0xffff_ffff });
const SIGN: u32 = 1 << 31;

/// The logarithm to the base 2 of what LOG and EXP have as their base. The
/// manual says 2 of LOG alone: to be measured on the chip.
const TWOS: f32 = 1.0;
/// The largest float below 1.
const BELOW_ONE: f32 = 1.0 - f32::EPSILON / 2.0;

fn zero() -> Arg {
    Arg::ud(0)
}

impl Select<'_> {
    /// Does something for each eight lanes: the first of them.
    pub fn eights(&mut self, mut f: impl FnMut(&mut Self, u8)) {
        (0..self.lanes / 8).for_each(|n| f(self, n * 8));
    }

    fn math(&mut self, f: u8, num: Num, src: &[Arg]) -> Arg {
        let src = self.operands(Opcode::Math, src);
        let dst = self.new(num);
        let whole = f >= math::IQOT;
        if whole {
            self.eights(|c, first| {
                let src: alloc::vec::Vec<_> = src.iter().map(|a| a.from_lane(first)).collect();
                c.put(Step::new(Opcode::Math, 8).first(first).function(f).to(dst.from_lane(first)).from(&src));
            });
        } else {
            self.put(Step::new(Opcode::Math, self.lanes).function(f).to(dst).from(&src));
        }
        dst
    }

    pub fn inverse(&mut self, a: Arg) -> Arg {
        self.math(math::INV, Num::F, &[a])
    }

    /// `a * (1 / b)`. From 2^126 on 1 / b would be a denormal number and count
    /// as zero, so such a `b` is made smaller and the result after it.
    fn divided(&mut self, a: Arg, b: Arg) -> Arg {
        const LARGE: f32 = 8.507_059e37; // 2^126
        let f = Num::F;
        if let Some(b) = b.imm().map(f32::from_bits) {
            let by = if b.is_subnormal() { b * 0.0 } else { b };
            if by.abs() < LARGE || by.is_infinite() {
                return self.product(f, a, Arg::f(1.0 / by));
            }
            let r = self.product(f, a, Arg::f(1.0 / (by * 0.25)));
            return self.op(Opcode::Mul, f, &[r, Arg::f(0.25)]);
        }
        self.compare(test::NOT_LESS, f, b.abs(), Arg::f(LARGE));
        let scale = self.choose(Arg::f(0.25), Arg::f(1.0)).of(f);
        let by = self.op(Opcode::Mul, f, &[b, scale]);
        let by = self.inverse(by);
        let r = self.op(Opcode::Mul, f, &[a, by]);
        self.op(Opcode::Mul, f, &[r, scale])
    }

    /// To the base 2.
    pub fn logarithm(&mut self, a: Arg) -> Arg {
        let r = self.math(math::LOG, Num::F, &[a]);
        if TWOS == 1.0 { r } else { self.op(Opcode::Mul, Num::F, &[r, Arg::f(TWOS)]) }
    }

    /// 2 to the power of `a`.
    fn power(&mut self, a: Arg) -> Arg {
        let a = if TWOS == 1.0 { a } else { self.op(Opcode::Mul, Num::F, &[a, Arg::f(1.0 / TWOS)]) };
        self.math(math::EXP, Num::F, &[a])
    }

    pub fn unary(&mut self, op: Un, v: Value) -> Result<[Arg; 2], Error> {
        let a = self.get(v);
        let r = match self.of(v) {
            Type::F32 => self.unary_float(op, a.of(Num::F)),
            Type::I64 => return self.unary_wide(op, self.get2(v)),
            Type::F64 => return Err(Error::Unsupported),
            Type::Bool => self.op(Opcode::Not, Num::Ud, &[a.of(Num::Ud)]),
            Type::I32 => {
                let (u, d) = (Num::Ud, Num::D);
                match op {
                    Un::Neg => {
                        let a = self.reg(a.of(d)).neg();
                        self.op(Opcode::Mov, d, &[a])
                    }
                    Un::Abs => {
                        let a = self.reg(a.of(d)).abs();
                        self.op(Opcode::Mov, d, &[a])
                    }
                    Un::Not => self.op(Opcode::Not, u, &[a.of(u)]),
                    Un::CountBits => self.op(Opcode::Cbit, u, &[a.of(u)]),
                    Un::FirstLow => self.op(Opcode::Fbl, u, &[a.of(u)]),
                    Un::FirstHigh => self.op(Opcode::Fbh, u, &[a.of(u)]),
                    Un::FirstHighSigned => self.op(Opcode::Fbh, u, &[a.of(d)]),
                    Un::ReverseBits => self.op(Opcode::Bfrev, u, &[a.of(u)]),
                    _ => return Err(Error::Unsupported),
                }
            }
        };
        Ok([r.of(Num::Ud), zero()])
    }

    fn unary_float(&mut self, op: Un, a: Arg) -> Arg {
        let f = Num::F;
        match op {
            // A plain move would keep a denormal's bits.
            Un::Neg | Un::Abs => {
                let a = self.reg(a);
                self.op(Opcode::Mul, f, &[if op == Un::Neg { a.neg() } else { a.abs() }, Arg::f(1.0)])
            }
            Un::Sqrt => self.math(math::SQT, f, &[a]),
            Un::Rsqrt => self.math(math::RSQT, f, &[a]),
            Un::Rcp => self.math(math::INV, f, &[a]),
            Un::Exp2 => self.power(a),
            Un::Log2 => self.logarithm(a),
            Un::Sin => self.math(math::SIN, f, &[a]),
            Un::Cos => self.math(math::COS, f, &[a]),
            Un::Floor => self.op(Opcode::Rndd, f, &[a]),
            Un::Ceil => self.op(Opcode::Rndu, f, &[a]),
            Un::Trunc => self.op(Opcode::Rndz, f, &[a]),
            Un::RoundEven => self.op(Opcode::Rnde, f, &[a]),
            Un::Fract => {
                let a = self.reg(a);
                let floor = self.op(Opcode::Rndd, f, &[a]);
                let rest = self.op(Opcode::Add, f, &[a, floor.neg()]);
                // Just below a whole number it rounds to 1. A NaN stays.
                self.compare(test::NOT_LESS, f, rest, Arg::f(1.0));
                self.choose(Arg::f(BELOW_ONE), rest)
            }
            Un::Saturate => {
                // The zero added makes -0 a 0; a comparison with a NaN gives the other side.
                let a = self.op(Opcode::Add, f, &[a, Arg::f(0.0)]);
                let a = self.least(false, f, a, Arg::f(0.0));
                self.least(true, f, a, Arg::f(1.0))
            }
            _ => unreachable!("the checker lets floats have no other"),
        }
    }

    /// The smaller or the larger one; of equal ones `b`, or `a` of the larger.
    fn least(&mut self, small: bool, num: Num, a: Arg, b: Arg) -> Arg {
        let src = self.operands(Opcode::Sel, &[a.of(num), b.of(num)]);
        let dst = self.new(num);
        self.put(Step::new(Opcode::Sel, self.lanes).to(dst).from(&src).test(if small { test::LESS } else { test::NOT_LESS }, flag::TEST));
        dst
    }

    pub fn binary(&mut self, op: Bin, x: Value, y: Value) -> Result<[Arg; 2], Error> {
        let (a, b) = (self.get(x), self.get(y));
        let r = match self.of(x) {
            Type::F32 => self.binary_float(op, a.of(Num::F), b.of(Num::F)),
            Type::I64 => return self.binary_wide(op, self.get2(x), self.get2(y)),
            Type::F64 => return Err(Error::Unsupported),
            Type::Bool | Type::I32 => self.binary_int(op, a, b),
        };
        Ok([r.of(Num::Ud), zero()])
    }

    fn binary_float(&mut self, op: Bin, a: Arg, b: Arg) -> Arg {
        let f = Num::F;
        let zero = |a: Arg| a.imm().map(f32::from_bits).is_some_and(|b| b == 0.0 || b.is_subnormal());
        match op {
            Bin::Add => self.sum(f, a, b),
            Bin::Sub => {
                let b = b.neg();
                self.sum(f, a, b)
            }
            Bin::Mul => self.product(f, a, b),
            Bin::MulLegacy => {
                let r = self.product(f, a, b);
                let (a, b) = (self.reg(a), self.reg(b));
                self.compare(test::EQUAL, f, a, Arg::f(0.0));
                // Where the first is no zero, the second may be one.
                self.put(Step::new(Opcode::Cmp, self.lanes).to(Arg::null(f)).from(&[b, Arg::f(0.0)]).test(test::EQUAL, flag::TEST).when(flag::TEST, true));
                self.choose(Arg::ud(0), r)
            }
            Bin::Div => self.divided(a, b),
            Bin::Min | Bin::Max => {
                let small = op == Bin::Min;
                let other = |a: Arg| a.imm().is_some() && !zero(a);
                // Of two zeros it is the first that counts, but the hardware
                // has -0 below +0 (vol 9 p.442). A number that is none meets
                // no second one.
                if other(b) {
                    return self.least(small, f, a, b);
                }
                if other(a) {
                    return self.least(small, f, b, a);
                }
                // A comparison with a NaN fails and gives the constant.
                let (r, by) = if let Some(b) = b.imm() {
                    (Arg::f(0f32.copysign(f32::from_bits(b))), if small { test::NOT_GREATER } else { test::NOT_LESS })
                } else {
                    (self.least(small, f, a, b), test::EQUAL)
                };
                // Choosing keeps a denormal; the sum makes it a zero of its sign.
                let first = self.op(Opcode::Add, f, &[a, Arg::f(-0.0)]);
                self.compare(by, f, a, b);
                self.choose(first, r)
            }
            _ => unreachable!("the checker lets floats have no other"),
        }
    }

    /// `a + b`, with the constant where it may be.
    pub fn sum(&mut self, num: Num, a: Arg, b: Arg) -> Arg {
        let (a, b) = if a.imm().is_some() { (b, a) } else { (a, b) };
        self.op(Opcode::Add, num, &[a, b])
    }

    fn product(&mut self, num: Num, a: Arg, b: Arg) -> Arg {
        let (a, b) = if a.imm().is_some() { (b, a) } else { (a, b) };
        self.op(Opcode::Mul, num, &[a, b])
    }

    /// The lower half of a product. One factor has 16 bits at a time.
    fn product_int(&mut self, a: Arg, b: Arg) -> Arg {
        let d = Num::D;
        let (a, b) = if a.imm().is_some() { (self.reg(b), a) } else { (a, b) };
        match b.imm() {
            Some(n) if n.is_power_of_two() => return self.op(Opcode::Shl, d, &[a, Arg::ud(n.trailing_zeros())]),
            Some(n) if let Ok(n) = u16::try_from(n) => return self.op(Opcode::Mul, d, &[a, Arg::uw(n)]),
            Some(n) if let Ok(n) = i16::try_from(n as i32) => return self.op(Opcode::Mul, d, &[a, Arg::uw(n as u16).of(Num::W)]),
            _ => {}
        }
        let low = self.op(Opcode::Mul, d, &[a, b.halves(0)]);
        let high = self.op(Opcode::Mul, d, &[a, b.halves(1)]);
        let high = self.op(Opcode::Shl, d, &[high, Arg::ud(16)]);
        self.op(Opcode::Add, d, &[low, high])
    }

    pub fn binary_int(&mut self, op: Bin, a: Arg, b: Arg) -> Arg {
        let signed = matches!(op, Bin::MulHigh | Bin::Div | Bin::Rem | Bin::Min | Bin::Max | Bin::Shr);
        let num = if signed { Num::D } else { Num::Ud };
        let (a, b) = (a.of(num), b.of(num));
        // Which side comes first does not matter to these.
        let turned = if a.imm().is_some() { [b, a] } else { [a, b] };
        match op {
            Bin::Add => self.sum(num, a, b),
            Bin::Sub => {
                let b = b.neg();
                self.sum(num, a, b)
            }
            Bin::Mul => self.product_int(a.of(Num::D), b.of(Num::D)),
            Bin::MulHigh | Bin::MulHighU => self.high(num, a, b),
            Bin::Div | Bin::DivU => self.divide(math::IQOT, num, a, b),
            Bin::Rem | Bin::RemU => self.divide(math::IREM, num, a, b),
            Bin::Min | Bin::MinU => self.least(true, num, turned[0], turned[1]),
            Bin::Max | Bin::MaxU => self.least(false, num, turned[0], turned[1]),
            Bin::And => self.op(Opcode::And, num, &turned),
            Bin::Or => self.op(Opcode::Or, num, &turned),
            Bin::Xor => self.op(Opcode::Xor, num, &turned),
            Bin::Shl => self.op(Opcode::Shl, num, &[a, b]),
            Bin::Shr => self.op(Opcode::Asr, num, &[a, b.of(Num::Ud)]),
            Bin::ShrU => self.op(Opcode::Shr, num, &[a, b]),
            Bin::MulLegacy => unreachable!("the checker wants floats"),
        }
    }

    /// The upper half of a product. The accumulator has eight lanes.
    pub fn high(&mut self, num: Num, a: Arg, b: Arg) -> Arg {
        let (a, b) = (self.reg(a.of(num)), self.reg(b.of(num)));
        let dst = self.new(num);
        self.eights(|c, first| {
            let (a, b) = (a.from_lane(first), b.from_lane(first));
            c.put(Step::new(Opcode::Mul, 8).first(first).to(Arg::accumulator(num)).from(&[a, b.halves(0)]).lasting());
            c.put(Step::new(Opcode::Mach, 8).first(first).to(dst.from_lane(first)).from(&[a, b]));
        });
        dst
    }

    fn divide(&mut self, f: u8, num: Num, a: Arg, b: Arg) -> Arg {
        let mut by = b;
        let known = b.imm();
        if num == Num::D && known.is_none_or(|b| b == !0) {
            // The smallest number by -1 does not fit; by 1 it gives what is wanted.
            let (a, b) = (self.reg(a), self.reg(b));
            by = self.op(Opcode::Mov, num, &[b]);
            self.compare(test::EQUAL, num, a, Arg::ud(SIGN).of(num));
            self.put(Step::new(Opcode::Cmp, self.lanes).to(Arg::null(num)).from(&[b, Arg::ud(!0).of(num)]).test(test::EQUAL, flag::TEST).when(flag::TEST, false));
            self.into_when(flag::TEST, false, by, Opcode::Mov, &[Arg::ud(1).of(num)]);
        }
        let r = self.math(f, num, &[a, by]);
        if known.is_none_or(|b| b == 0) {
            let b = self.reg(b);
            self.compare(test::EQUAL, num, b, Arg::ud(0).of(num));
            return self.choose(ONES, r);
        }
        r
    }

    pub fn ternary(&mut self, op: Tri, x: Value, y: Value, z: Value) -> Result<[Arg; 2], Error> {
        if wide(self.of(x)) {
            if (op, self.of(x)) != (Tri::Mad, Type::I64) {
                return Err(Error::Unsupported);
            }
            let p = self.binary_wide(Bin::Mul, self.get2(x), self.get2(y))?;
            return self.binary_wide(Bin::Add, p, self.get2(z));
        }
        let num = if self.of(x) == Type::F32 { Num::F } else { Num::D };
        let [a, b, c] = [x, y, z].map(|v| self.get(v).of(num));
        let r = match op {
            Tri::Mad => {
                let p = if num == Num::F { self.product(num, a, b) } else { self.product_int(a, b) };
                self.sum(num, p, c)
            }
            Tri::Fma if num == Num::F => self.op(Opcode::Mad, num, &[c, a, b]),
            Tri::Fma => return Err(Error::Unsupported),
            Tri::Bits | Tri::BitsU => {
                let num = if op == Tri::Bits { Num::D } else { Num::Ud };
                self.op(Opcode::Bfe, num, &[c.of(num), b.of(num), a.of(num)])
            }
        };
        Ok([r.of(Num::Ud), zero()])
    }

    pub fn compares(&mut self, op: Cmp, x: Value, y: Value) -> Result<Arg, Error> {
        let num = match (self.of(x), op) {
            (Type::I64, _) => return Ok(self.compare_wide(op, self.get2(x), self.get2(y))),
            (Type::F64, _) => return Err(Error::Unsupported),
            (Type::F32, _) => Num::F,
            (Type::I32, Cmp::Lt | Cmp::Le) => Num::D,
            _ => Num::Ud,
        };
        let (a, b) = (self.get(x), self.get(y));
        let turn = a.imm().is_some() && b.imm().is_none();
        let by = match (op, turn) {
            (Cmp::Eq, _) => test::EQUAL,
            (Cmp::Ne, _) => test::UNEQUAL,
            (Cmp::Lt | Cmp::LtU, false) => test::LESS,
            (Cmp::Lt | Cmp::LtU, true) => test::GREATER,
            (Cmp::Le | Cmp::LeU, false) => test::NOT_GREATER,
            (Cmp::Le | Cmp::LeU, true) => test::NOT_LESS,
        };
        let (a, b) = if turn { (b, a) } else { (a, b) };
        Ok(self.compare(by, num, a, b))
    }

    pub fn convert(&mut self, c: Conv, to: Type, v: Value) -> Result<[Arg; 2], Error> {
        let (from, a) = (self.of(v), self.get(v));
        if from == Type::F64 || to == Type::F64 {
            return Err(Error::Unsupported);
        }
        let (d, u, f) = (Num::D, Num::Ud, Num::F);
        let r = match c {
            Conv::Bits | Conv::Narrow | Conv::BoolToInt => a,
            Conv::FloatToInt | Conv::FloatToUint if to == Type::I64 => return Ok(self.float_to_wide(c == Conv::FloatToInt, a.of(f))),
            Conv::FloatToInt => {
                let a = self.reg(a.of(f));
                self.op(Opcode::Mov, d, &[a])
            }
            Conv::FloatToUint => {
                // What a negative float becomes the manual says in two ways.
                let a = self.least(false, f, a, Arg::f(0.0));
                self.op(Opcode::Mov, u, &[a])
            }
            Conv::IntToFloat | Conv::UintToFloat if from == Type::I64 => self.wide_to_float(c == Conv::IntToFloat, self.get2(v)),
            Conv::IntToFloat | Conv::UintToFloat => {
                let a = self.reg(a.of(if c == Conv::IntToFloat { d } else { u }));
                self.op(Opcode::Mov, f, &[a])
            }
            Conv::Widen => return Ok([a, self.op(Opcode::Asr, d, &[a.of(d), Arg::ud(31)]).of(u)]),
            Conv::WidenU => return Ok([a, zero()]),
            Conv::HalfToFloat => {
                let a = self.reg(a).halves(0).of(Num::Hf);
                self.op(Opcode::Mov, f, &[a])
            }
            Conv::FloatToHalf => self.float_to_half(a.of(u)),
        };
        Ok([r.of(u), zero()])
    }

    /// Rounds toward zero; the hardware's own way rounds to the nearest.
    fn float_to_half(&mut self, a: Arg) -> Arg {
        let u = Num::Ud;
        let a = self.reg(a);
        let size = self.op(Opcode::And, u, &[a, Arg::ud(!SIGN)]);
        // A normal half: the exponent moves by 112, ten bits stay.
        let normal = self.op(Opcode::Shr, u, &[size, Arg::ud(13)]);
        let normal = self.op(Opcode::Add, u, &[normal, Arg::ud(112 << 10).neg()]);
        // What is too large gives the largest one.
        let mut r = self.least(true, u, normal, Arg::ud(0x7bff));
        // A denormal one: the fraction with its leading 1, moved down.
        let exponent = self.op(Opcode::Shr, u, &[size, Arg::ud(23)]);
        let down = self.op(Opcode::Add, u, &[exponent.of(Num::D).neg(), Arg::ud(126).of(Num::D)]);
        let down = self.least(true, u, down, Arg::ud(31));
        let part = self.op(Opcode::And, u, &[size, Arg::ud(0x7f_ffff)]);
        let part = self.op(Opcode::Or, u, &[part, Arg::ud(0x80_0000)]);
        let small = self.op(Opcode::Shr, u, &[part, down]);
        self.compare(test::LESS, u, size, Arg::ud(113 << 23));
        r = self.choose(small, r);
        self.compare(test::EQUAL, u, size, Arg::ud(0x7f80_0000));
        r = self.choose(Arg::ud(0x7c00), r);
        let sign = self.op(Opcode::Shr, u, &[a, Arg::ud(16)]);
        let sign = self.op(Opcode::And, u, &[sign, Arg::ud(0x8000)]);
        r = self.op(Opcode::Or, u, &[r, sign]);
        self.compare(test::GREATER, u, size, Arg::ud(0x7f80_0000));
        self.choose(Arg::ud(0x7e00), r)
    }
}
