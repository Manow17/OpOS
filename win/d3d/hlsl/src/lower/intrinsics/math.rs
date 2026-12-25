//! Arithmetic, number by number: the same operations in the same order as in
//! fxc's listings, so that the results are equal bit for bit. Constants that
//! have no short name are given by their bits.

use super::range;
use crate::check::intrinsics::Intrinsic;
use crate::lower::Lower;
use crate::report::{Got, Span};
use crate::types::Scalar;
use opos_shader::{Bin, Cmp, Conv, Tri, Type, Un, Value};

const PI: u32 = 0x40490fdb;
const HALF_PI: u32 = 0x3fc90fdb;
/// log2 of e.
const LOG2_E: u32 = 0x3fb8aa3b;

impl Lower<'_> {
    /// A float by its bits.
    pub(super) fn hex(&mut self, bits: u32) -> Value {
        self.c.constant(Type::F32, bits.into())
    }

    pub(super) fn add(&mut self, a: Value, b: Value) -> Value {
        self.c.bin(Bin::Add, a, b)
    }

    pub(super) fn sub(&mut self, a: Value, b: Value) -> Value {
        self.c.bin(Bin::Sub, a, b)
    }

    pub(super) fn mul(&mut self, a: Value, b: Value) -> Value {
        self.c.bin(Bin::Mul, a, b)
    }

    pub(super) fn neg(&mut self, a: Value) -> Value {
        self.c.un(Un::Neg, a)
    }

    fn times(&mut self, a: Value, bits: u32) -> Value {
        let b = self.hex(bits);
        self.mul(a, b)
    }

    fn plus(&mut self, a: Value, bits: u32) -> Value {
        let b = self.hex(bits);
        self.add(a, b)
    }

    /// `a * b + c`, rounded twice.
    fn mad(&mut self, a: Value, b: Value, c: Value) -> Value {
        let product = self.mul(a, b);
        self.add(product, c)
    }

    /// A polynomial, the highest power first.
    fn polynomial(&mut self, x: Value, bits: &[u32]) -> Value {
        let mut sum = self.hex(bits.first().copied().unwrap_or(0));
        for &b in bits.iter().skip(1) {
            let next = self.hex(b);
            sum = self.mad(sum, x, next);
        }
        sum
    }

    /// The type's 1 (`one`) or 0.
    pub(super) fn number(&mut self, t: Type, one: bool) -> Value {
        let bits = if one { crate::check::known::one(t) } else { 0 };
        self.c.constant(t, bits)
    }

    fn inverse(&mut self, a: Value) -> Value {
        let one = self.number(self.c.ty(a), true);
        self.c.bin(Bin::Div, one, a)
    }

    /// `a / b`; by a number known now fxc multiplies with its inverse.
    pub fn quotient(&mut self, a: Value, b: Value) -> Value {
        if self.c.known(b).is_none() {
            return self.c.bin(Bin::Div, a, b);
        }
        let inverse = self.inverse(b);
        self.mul(a, inverse)
    }

    /// `v` where `of >= -of`, else `-v`.
    fn signed_as(&mut self, of: Value, v: Value) -> Value {
        let against = self.neg(of);
        let on = self.c.cmp(Cmp::Le, against, of);
        let other = self.neg(v);
        self.c.select(on, v, other)
    }

    /// `a % b` of floats (F32), which is not how `fmod` does it.
    pub fn float_rem(&mut self, a: Value, b: Value) -> Value {
        let product = self.mul(a, b);
        let by = self.signed_as(product, b);
        let inverse = self.inverse(by);
        let parts = self.mul(a, inverse);
        let rest = self.c.un(Un::Fract, parts);
        self.mul(rest, by)
    }

    fn fmod(&mut self, a: Value, b: Value) -> Value {
        let parts = self.quotient(a, b);
        let size = self.c.un(Un::Abs, parts);
        let rest = self.c.un(Un::Fract, size);
        let rest = self.signed_as(parts, rest);
        self.mul(rest, b)
    }

    /// `x < -x`: negative, and not -0.
    fn negative(&mut self, x: Value) -> Value {
        let against = self.neg(x);
        self.c.cmp(Cmp::Lt, x, against)
    }

    fn acos(&mut self, x: Value) -> Value {
        let a = self.c.un(Un::Abs, x);
        let rest = self.neg(a);
        let rest = self.plus(rest, 0x3f800000);
        let root = self.c.un(Un::Sqrt, rest);
        let p = self.polynomial(a, &[0xbc996e30, 0x3d981627, 0xbe593484, 0x3fc90da4]);
        let q = self.mul(root, p);
        let other = self.times(q, 0xc0000000);
        let other = self.plus(other, PI);
        let on = self.negative(x);
        let zero = self.hex(0);
        let turned = self.c.select(on, other, zero);
        self.add(turned, q)
    }

    fn atan2(&mut self, y: Value, x: Value) -> Value {
        let (ay, ax) = (self.c.un(Un::Abs, y), self.c.un(Un::Abs, x));
        let (least, most) = (self.c.bin(Bin::Min, ax, ay), self.c.bin(Bin::Max, ax, ay));
        let inverse = self.inverse(most);
        let q = self.mul(least, inverse);
        let square = self.mul(q, q);
        let p = self.polynomial(square, &[0x3caaae5f, 0xbdae5a36, 0x3e3876e2, 0xbea91d04, 0x3f7ff738]);
        let r = self.mul(q, p);
        let zero = self.hex(0);
        // Beyond the diagonal, left of the middle, below it.
        let turned = self.times(r, 0xc0000000);
        let turned = self.plus(turned, HALF_PI);
        let steep = self.c.cmp(Cmp::Lt, ax, ay);
        let more = self.c.select(steep, turned, zero);
        let r = self.add(r, more);
        let left = self.negative(x);
        let turn = self.hex(PI | 1 << 31);
        let more = self.c.select(left, turn, zero);
        let r = self.add(more, r);
        let (low, high) = (self.c.bin(Bin::Min, y, x), self.c.bin(Bin::Max, y, x));
        let below = self.negative(low);
        let against = self.neg(high);
        let right = self.c.cmp(Cmp::Le, against, high);
        let on = self.c.bin(Bin::And, below, right);
        let other = self.neg(r);
        self.c.select(on, other, r)
    }

    /// `(e^x, e^-x)`.
    fn two_powers(&mut self, x: Value) -> (Value, Value) {
        let k = self.times(x, LOG2_E);
        let less = self.neg(k);
        (self.c.un(Un::Exp2, k), self.c.un(Un::Exp2, less))
    }

    fn pow(&mut self, at: Span, x: Value, y: Value) -> Got<Value> {
        if let Some(bits) = self.c.known(y) {
            let power = f32::from_bits(bits as u32);
            if let Some(v) = self.power(x, power) {
                return Ok(v);
            }
        }
        if range::of(&self.c, x).0 < 0.0 {
            self.report.warning(at, 3571, format_args!("pow(f, e) will not work for negative f, use abs(f) or conditionally handle negative values if you expect them"))?;
        }
        let log = self.c.un(Un::Log2, x);
        let log = self.mul(log, y);
        Ok(self.c.un(Un::Exp2, log))
    }

    /// The powers that fxc writes as products and roots.
    fn power(&mut self, x: Value, power: f32) -> Option<Value> {
        // So close to 0 that it counts as 0.
        const NOTHING: f32 = 1e-9;
        if power.abs() < NOTHING {
            return Some(self.hex(0x3f800000));
        }
        if power == 0.5 || power == -0.5 {
            let root = self.c.un(Un::Rsqrt, x);
            return Some(if power < 0.0 { root } else { self.inverse(root) });
        }
        let mut left = [1u16, 2, 3, 4, 5, 6, 8].into_iter().find(|&n| f32::from(n) == power.abs() && power >= -4.0)?;
        let (mut square, mut product) = (x, None);
        while left > 0 {
            if left & 1 != 0 {
                product = Some(match product {
                    Some(p) => self.mul(square, p),
                    None => square,
                });
            }
            left >>= 1;
            if left > 0 {
                square = self.mul(square, square);
            }
        }
        let product = product?;
        Some(if power < 0.0 { self.inverse(product) } else { product })
    }

    fn smoothstep(&mut self, a: Value, b: Value, x: Value) -> Value {
        let width = self.sub(b, a);
        let inverse = self.inverse(width);
        let far = self.sub(x, a);
        let t = self.mul(inverse, far);
        let t = self.c.un(Un::Saturate, t);
        let square = self.mul(t, t);
        let rest = self.times(t, 0xc0000000);
        let rest = self.plus(rest, 0x40400000);
        self.mul(square, rest)
    }

    /// 1, 0 or -1.
    fn sign(&mut self, x: Value, unsigned: bool) -> Value {
        let zero = self.c.zero(self.c.ty(x));
        if unsigned {
            let on = self.c.cmp(Cmp::LtU, zero, x);
            return self.c.digit(on);
        }
        let (above, below) = (self.c.cmp(Cmp::Lt, zero, x), self.c.cmp(Cmp::Lt, x, zero));
        let (above, below) = (self.c.digit(above), self.c.digit(below));
        self.sub(above, below)
    }

    /// Counted from the lowest bit, though the form counts from the highest.
    fn first_high(&mut self, x: Value, unsigned: bool) -> Value {
        let found = self.c.un(if unsigned { Un::FirstHigh } else { Un::FirstHighSigned }, x);
        let (none, last) = (self.c.i32(-1), self.c.i32(31));
        let on = self.c.cmp(Cmp::Eq, found, none);
        let from_low = self.sub(last, found);
        self.c.select(on, none, from_low)
    }

    /// The bits that say whether a float is a number, and what they are compared with.
    fn exponent(&mut self, x: Value, mask: u32, op: Cmp) -> Value {
        let bits = self.c.bits(Type::I32, x);
        let (mask, full) = (self.c.u32(mask), self.c.u32(0x7f800000));
        let part = self.c.bin(Bin::And, bits, mask);
        self.c.cmp(op, part, full)
    }

    fn saturate(&mut self, x: Value) -> Value {
        if self.c.ty(x) == Type::F32 {
            return self.c.un(Un::Saturate, x);
        }
        let (zero, one) = (self.number(Type::F64, false), self.number(Type::F64, true));
        let x = self.c.bin(Bin::Max, x, zero);
        self.c.bin(Bin::Min, x, one)
    }

    /// What works on each number alone. `s`: the kind of the first argument.
    pub(super) fn math(&mut self, at: Span, which: Intrinsic, s: Scalar, [x, y, z]: [Value; 3]) -> Got<Value> {
        use Intrinsic::*;
        let unsigned = s.is_unsigned();
        let (least, most) = if unsigned { (Bin::MinU, Bin::MaxU) } else { (Bin::Min, Bin::Max) };
        Ok(match which {
            Abs if unsigned => {
                self.report.warning(at, 3581, format_args!("abs on unsigned values is not meaningful, ignoring"))?;
                x
            }
            Abs => self.c.un(Un::Abs, x),
            Acos => self.acos(x),
            Asin => {
                let r = self.acos(x);
                let r = self.neg(r);
                self.plus(r, HALF_PI)
            }
            Atan => {
                let one = self.hex(0x3f800000);
                self.atan2(x, one)
            }
            Atan2 => self.atan2(x, y),
            Ceil => self.c.un(Un::Ceil, x),
            Clamp => {
                let v = self.c.bin(most, y, x);
                self.c.bin(least, v, z)
            }
            Cos => self.c.un(Un::Cos, x),
            Cosh => {
                let (p, n) = self.two_powers(x);
                let sum = self.add(p, n);
                self.times(sum, 0x3f000000)
            }
            CountBits => self.c.un(Un::CountBits, x),
            Ddx | DdxCoarse => self.slope(false, false, x),
            DdxFine => self.slope(false, true, x),
            Ddy | DdyCoarse => self.slope(true, false, x),
            DdyFine => self.slope(true, true, x),
            Degrees => self.times(x, 0x42652ee1),
            Exp => {
                let k = self.times(x, LOG2_E);
                self.c.un(Un::Exp2, k)
            }
            Exp2 => self.c.un(Un::Exp2, x),
            F16ToF32 => {
                let mask = self.c.i32(0xffff);
                let low = self.c.bin(Bin::And, x, mask);
                self.c.convert(Conv::HalfToFloat, Type::F32, low)
            }
            F32ToF16 => self.c.convert(Conv::FloatToHalf, Type::I32, x),
            FirstBitHigh => self.first_high(x, unsigned),
            FirstBitLow => self.c.un(Un::FirstLow, x),
            Floor => self.c.un(Un::Floor, x),
            Fma => self.c.tri(Tri::Fma, x, y, z),
            Fmod => self.fmod(x, y),
            Frac => self.c.un(Un::Fract, x),
            Fwidth => {
                let (a, b) = (self.slope(false, false, x), self.slope(true, false, x));
                let (a, b) = (self.c.un(Un::Abs, a), self.c.un(Un::Abs, b));
                self.add(a, b)
            }
            IsFinite => self.exponent(x, 0x7f800000, Cmp::Ne),
            IsInf => self.exponent(x, 0x7fffffff, Cmp::Eq),
            IsNan => self.c.cmp(Cmp::Ne, x, x),
            Ldexp => {
                let power = self.c.un(Un::Exp2, y);
                self.mul(power, x)
            }
            Lerp => {
                let width = self.sub(y, x);
                self.mad(z, width, x)
            }
            Log => {
                let log = self.c.un(Un::Log2, x);
                self.times(log, 0x3f317218)
            }
            Log10 => {
                let log = self.c.un(Un::Log2, x);
                self.times(log, 0x3e9a209b)
            }
            Log2 => self.c.un(Un::Log2, x),
            Mad => self.c.tri(Tri::Mad, x, y, z),
            // fxc writes the second first, which decides between NaN and NaN, 0 and -0.
            Max => self.c.bin(most, y, x),
            Min => self.c.bin(least, y, x),
            Pow => self.pow(at, x, y)?,
            Radians => self.times(x, 0x3c8efa35),
            Rcp => self.c.un(Un::Rcp, x),
            ReverseBits => self.c.un(Un::ReverseBits, x),
            Round => self.c.un(Un::RoundEven, x),
            Rsqrt => self.c.un(Un::Rsqrt, x),
            Saturate => self.saturate(x),
            Sign => self.sign(x, unsigned),
            Sin => self.c.un(Un::Sin, x),
            Sinh => {
                let (p, n) = self.two_powers(x);
                let difference = self.sub(p, n);
                self.times(difference, 0x3f000000)
            }
            Smoothstep => self.smoothstep(x, y, z),
            Sqrt => self.c.un(Un::Sqrt, x),
            Step => {
                let on = self.c.cmp(Cmp::Le, x, y);
                let (one, zero) = (self.hex(0x3f800000), self.hex(0));
                self.c.select(on, one, zero)
            }
            Tan => {
                let (sin, cos) = (self.c.un(Un::Sin, x), self.c.un(Un::Cos, x));
                self.c.bin(Bin::Div, sin, cos)
            }
            Tanh => {
                let (p, n) = self.two_powers(x);
                let (sum, difference) = (self.add(p, n), self.sub(p, n));
                let inverse = self.inverse(sum);
                self.mul(inverse, difference)
            }
            Trunc => self.c.un(Un::Trunc, x),
            _ => x,
        })
    }
}
