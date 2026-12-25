//! Functions of numbers that the form does not have as one operation.
//!
//! The polynomials are our own fits, by Remez' exchange, with errors far below
//! that of a float.

use super::*;

/// asin x = x + x z P(z), z = x x, to 1/2.
const ASIN: [f32; 5] = [0.166_667_54, 0.074_952_42, 0.045_477_1, 0.024_147_6, 0.042_218_57];
/// atan x = x + x z P(z), to 1.
const ATAN: [f32; 8] = [-0.333_331_67, 0.199_941_37, -0.142_142_1, 0.106_789_415, -0.075_805_81, 0.043_553_573, -0.016_581_206, 0.002_974_596];
/// sinh x = x + x z P(z), to 1.
const SINH: [f32; 4] = [0.166_666_67, 0.008_333_351, 0.000_198_360_66, 2.817_439_5e-6];
/// tanh x = x + x z P(z), to 5/8.
const TANH: [f32; 5] = [-0.333_332_84, 0.133_315_02, -0.053_744_432, 0.020_653_807, -0.005_720_821];

impl<'a> Cx<'a> {
    /// a * b + c, however the machine likes it best.
    pub fn mad(&mut self, a: Value, b: Value, c: Value) -> Value {
        let whole = matches!(self.e.type_of(a), Type::I32 | Type::I64);
        self.e.tri(if self.places.fused && !whole { Tri::Fma } else { Tri::Mad }, a, b, c)
    }

    // Halves.

    /// The nearest half, the even one of two: what an operation with native
    /// halves gives.
    pub fn round(&mut self, num: Num, v: Value) -> Value {
        if num != Num::Half || !self.entry.native {
            return v;
        }
        let bits = self.e.convert(Conv::Bits, Type::I32, v);
        let sign = self.with(Bin::And, bits, 1 << 31);
        let size = self.with(Bin::And, bits, i32::MAX as u32);
        // Halfway counts up only if the last bit that stays is odd.
        let odd = self.with(Bin::ShrU, size, 13);
        let odd = self.with(Bin::And, odd, 1);
        let up = self.sum(size, 0xfff);
        let up = self.bin(Bin::Add, up, odd);
        let large = self.with(Bin::And, up, !0x1fff);
        let is = self.is(Cmp::LtU, large, 0x4780_0000);
        let infinity = self.e.int(0x7f80_0000);
        let large = self.e.select(is, large, infinity);
        // Small ones have steps of 2^-24, as floats have from 1/2 on.
        let (half, whole) = (self.e.float(0.5), self.e.convert(Conv::Bits, Type::F32, size));
        let small = self.bin(Bin::Add, whole, half);
        let small = self.bin(Bin::Sub, small, half);
        let small = self.e.convert(Conv::Bits, Type::I32, small);
        let is = self.is(Cmp::LtU, size, 0x3880_0000);
        let got = self.e.select(is, small, large);
        let got = self.bin(Bin::Or, got, sign);
        let got = self.e.convert(Conv::Bits, Type::F32, got);
        let number = self.e.cmp(Cmp::Eq, v, v);
        self.e.select(number, got, v)
    }

    /// A float made a half: toward zero, as Direct3D asks between kinds of
    /// floats.
    pub fn shorten(&mut self, v: Value) -> Value {
        if !self.entry.native {
            return v;
        }
        let bits = self.half_bits(v);
        self.e.convert(Conv::HalfToFloat, Type::F32, bits)
    }

    pub fn half_bits(&mut self, v: Value) -> Value {
        self.e.convert(Conv::FloatToHalf, Type::I32, v)
    }

    // Division.

    /// What is left of a after b went into it a whole number of times.
    pub fn remainder(&mut self, num: Num, a: Value, b: Value) -> Value {
        let times = self.bin(Bin::Div, a, b);
        let times = if num == Num::Double {
            let whole = self.e.convert(Conv::FloatToInt, Type::I64, times);
            self.e.convert(Conv::IntToFloat, Type::F64, whole)
        } else {
            self.e.un(Un::Trunc, times)
        };
        let less = self.e.un(Un::Neg, times);
        self.mad(less, b, a)
    }

    // Angles.

    /// x + x z P(z), z = x x.
    fn odd(&mut self, x: Value, of: &[f32]) -> Value {
        let z = self.bin(Bin::Mul, x, x);
        self.odd_of(x, z, of)
    }

    fn odd_of(&mut self, x: Value, z: Value, of: &[f32]) -> Value {
        let mut p = self.e.float(0.0);
        for (i, &c) in of.iter().rev().enumerate() {
            let c = self.e.float(c);
            p = if i == 0 { c } else { self.mad(p, z, c) };
        }
        let p = self.bin(Bin::Mul, p, z);
        self.mad(p, x, x)
    }

    /// `size` with the sign of `of`.
    fn with_sign(&mut self, size: Value, of: Value) -> Value {
        let (size, of) = (self.e.convert(Conv::Bits, Type::I32, size), self.e.convert(Conv::Bits, Type::I32, of));
        let sign = self.with(Bin::And, of, 1 << 31);
        let v = self.bin(Bin::Xor, size, sign);
        self.e.convert(Conv::Bits, Type::F32, v)
    }

    pub fn tangent(&mut self, x: Value) -> Value {
        let (sin, cos) = (self.e.un(Un::Sin, x), self.e.un(Un::Cos, x));
        self.bin(Bin::Div, sin, cos)
    }

    /// asin or acos.
    pub fn arc(&mut self, x: Value, cosine: bool) -> Value {
        let (half, one, zero) = (self.e.float(0.5), self.e.float(1.0), self.e.float(0.0));
        let quarter = self.e.float(core::f32::consts::FRAC_PI_2);
        let size = self.e.un(Un::Abs, x);
        // Near 1: asin x = pi/2 - 2 asin sqrt((1 - x) / 2).
        let near = self.e.cmp(Cmp::Lt, half, size);
        let rest = self.bin(Bin::Sub, one, size);
        let rest = self.bin(Bin::Mul, rest, half);
        let root = self.e.un(Un::Sqrt, rest);
        let square = self.bin(Bin::Mul, size, size);
        let (from, z) = (self.e.select(near, root, size), self.e.select(near, rest, square));
        let angle = self.odd_of(from, z, &ASIN);
        let twice = self.bin(Bin::Add, angle, angle);
        if cosine {
            // From 0 on, or from the other end.
            let pi = self.e.float(core::f32::consts::PI);
            let less = self.e.cmp(Cmp::Lt, x, zero);
            let other = self.bin(Bin::Sub, pi, twice);
            let far = self.e.select(less, other, twice);
            let signed = self.with_sign(angle, x);
            let middle = self.bin(Bin::Sub, quarter, signed);
            return self.e.select(near, far, middle);
        }
        let far = self.bin(Bin::Sub, quarter, twice);
        let angle = self.e.select(near, far, angle);
        self.with_sign(angle, x)
    }

    pub fn arc_tangent(&mut self, x: Value) -> Value {
        let one = self.e.float(1.0);
        let size = self.e.un(Un::Abs, x);
        // atan x = pi/2 - atan 1/x.
        let large = self.e.cmp(Cmp::Lt, one, size);
        let inverse = self.bin(Bin::Div, one, size);
        let from = self.e.select(large, inverse, size);
        let angle = self.odd(from, &ATAN);
        let quarter = self.e.float(core::f32::consts::FRAC_PI_2);
        let other = self.bin(Bin::Sub, quarter, angle);
        let angle = self.e.select(large, other, angle);
        self.with_sign(angle, x)
    }

    // Hyperbolas.

    /// Half of e^|x|, and half of its inverse.
    fn halves(&mut self, x: Value) -> [Value; 2] {
        let size = self.e.un(Un::Abs, x);
        let (per, less) = (self.e.float(core::f32::consts::LOG2_E), self.e.float(-1.0));
        let power = self.mad(size, per, less);
        let up = self.e.un(Un::Exp2, power);
        let quarter = self.e.float(0.25);
        [up, self.bin(Bin::Div, quarter, up)]
    }

    pub fn cosh(&mut self, x: Value) -> Value {
        let [up, down] = self.halves(x);
        self.bin(Bin::Add, up, down)
    }

    pub fn sinh(&mut self, x: Value) -> Value {
        let [up, down] = self.halves(x);
        let far = self.bin(Bin::Sub, up, down);
        self.near(x, far, 1.0, &SINH)
    }

    pub fn tanh(&mut self, x: Value) -> Value {
        // 1 - 2 / (e^2x + 1) = 1 - 2 down / (up + down).
        let [up, down] = self.halves(x);
        let (all, twice, one) = (self.bin(Bin::Add, up, down), self.bin(Bin::Add, down, down), self.e.float(1.0));
        let part = self.bin(Bin::Div, twice, all);
        let far = self.bin(Bin::Sub, one, part);
        self.near(x, far, 0.625, &TANH)
    }

    /// `far` with the sign of x, but the series where x is below `end`.
    fn near(&mut self, x: Value, far: Value, end: f32, of: &[f32]) -> Value {
        let series = self.odd(x, of);
        let far = self.with_sign(far, x);
        let (size, end) = (self.e.un(Un::Abs, x), self.e.float(end));
        let is = self.e.cmp(Cmp::Lt, size, end);
        self.e.select(is, series, far)
    }

    // Kinds of numbers.

    pub fn special(&mut self, number: u32, num: Num, v: Value) -> Value {
        use crate::op;
        // The word with the exponent, whether the rest has a bit, and the least normal.
        let (high, low, top, least) = match num {
            Num::Double => {
                let [low, high] = self.split(v);
                (high, Some(low), 0x7ff0_0000, 0x0010_0000)
            }
            _ => {
                let least = if num == Num::Half && self.entry.native { 0x3880_0000 } else { 0x0080_0000 };
                (self.e.convert(Conv::Bits, Type::I32, v), None, 0x7f80_0000, least)
            }
        };
        let size = self.with(Bin::And, high, i32::MAX as u32);
        match number {
            op::IS_FINITE => self.is(Cmp::LtU, size, top),
            op::IS_NORMAL => {
                let from = self.sum(size, 0u32.wrapping_sub(least));
                self.is(Cmp::LtU, from, top - least)
            }
            _ => {
                let nan = number == op::IS_NAN;
                // Below the lowest word everything counts as one more bit.
                let size = match low {
                    Some(low) => {
                        let rest = self.is(Cmp::Ne, low, 0);
                        let rest = self.bit(rest);
                        self.bin(Bin::Or, size, rest)
                    }
                    None => size,
                };
                if nan {
                    let top = self.e.int(top);
                    self.e.cmp(Cmp::LtU, top, size)
                } else {
                    self.is(Cmp::Eq, size, top)
                }
            }
        }
    }

    pub fn saturate(&mut self, num: Num, v: Value) -> Value {
        if num != Num::Double {
            return self.e.un(Un::Saturate, v);
        }
        let (zero, one) = (self.e.constant(Type::F64, 0), self.e.constant(Type::F64, 1f64.to_bits()));
        let v = self.bin(Bin::Max, v, zero);
        self.bin(Bin::Min, v, one)
    }

    // Bits.

    /// An operation on the bits of an integer of any width; gives an I32, but
    /// for reversed bits.
    pub fn bits(&mut self, op: Un, bits: u32, v: Value) -> Value {
        if bits == 64 {
            let [low, high] = self.split(v);
            let (a, b) = match op {
                Un::FirstHighSigned => {
                    // The bits that differ from the sign.
                    let sign = self.with(Bin::Shr, high, 31);
                    (self.bin(Bin::Xor, low, sign), self.bin(Bin::Xor, high, sign))
                }
                _ => (low, high),
            };
            let one = if op == Un::FirstHighSigned { Un::FirstHigh } else { op };
            let (a, b) = (self.e.un(one, a), self.e.un(one, b));
            return match op {
                Un::ReverseBits => self.wide(b, a),
                Un::CountBits => self.bin(Bin::Add, a, b),
                _ => {
                    // The word looked at first, else the other, 32 further on.
                    let (first, then) = if op == Un::FirstLow { (a, b) } else { (b, a) };
                    let further = self.with(Bin::Or, then, 32);
                    let is = self.is(Cmp::Ne, first, !0);
                    self.e.select(is, first, further)
                }
            };
        }
        match op {
            Un::ReverseBits => {
                let v = self.e.un(op, v);
                self.with(Bin::ShrU, v, 32 - bits)
            }
            Un::FirstHigh => {
                let v = self.with(Bin::Shl, v, 32 - bits);
                self.e.un(op, v)
            }
            Un::FirstHighSigned if bits < 32 => {
                let v = self.signed(v, bits);
                let v = self.e.un(op, v);
                // -1 stays.
                let is = self.is(Cmp::Eq, v, !0);
                let less = self.sum(v, bits.wrapping_sub(32));
                self.e.select(is, v, less)
            }
            _ => self.e.un(op, v),
        }
    }

    /// `width` bits from `first` on of `to` become the lowest of `from`.
    pub fn insert_bits(&mut self, width: Value, first: Value, from: Value, to: Value) -> Value {
        let (width, first) = (self.with(Bin::And, width, 31), self.with(Bin::And, first, 31));
        let one = self.e.int(1);
        let mask = self.bin(Bin::Shl, one, width);
        let mask = self.sum(mask, !0);
        let mask = self.bin(Bin::Shl, mask, first);
        let new = self.bin(Bin::Shl, from, first);
        let new = self.bin(Bin::And, new, mask);
        let hole = self.e.un(Un::Not, mask);
        let old = self.bin(Bin::And, to, hole);
        self.bin(Bin::Or, new, old)
    }

    // Bytes.

    /// A byte of a word as a number.
    pub fn byte_of(&mut self, v: Value, k: u32, signed: bool) -> Value {
        let (first, width) = (self.e.int(8 * k), self.e.int(8));
        self.e.tri(if signed { Tri::Bits } else { Tri::BitsU }, v, first, width)
    }

    /// The sum of what the bytes of `a` and `b` differ, but where `a` has 0.
    pub fn differences(&mut self, a: Value, b: Value, mut sum: Value) -> Value {
        for k in 0..4 {
            let (a, b) = (self.byte_of(a, k, false), self.byte_of(b, k, false));
            let by = self.bin(Bin::Sub, a, b);
            let by = self.e.un(Un::Abs, by);
            let (is, zero) = (self.is(Cmp::Ne, a, 0), self.e.int(0));
            let by = self.e.select(is, by, zero);
            sum = self.bin(Bin::Add, sum, by);
        }
        sum
    }
}
