//! Numbers as an operand names them: read out of a register's bits, rounded and
//! cut on their way back.

use opos_xe_isa::Num;

/// What an instruction computes with: wide enough that only writing rounds.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Value {
    Int(i128),
    Float(f64),
}
use Value::{Float, Int};

pub fn size(num: Num) -> usize {
    match num {
        Num::Ub | Num::B => 1,
        Num::Uw | Num::W | Num::Hf => 2,
        Num::Ud | Num::D | Num::F => 4,
        Num::Uq | Num::Q | Num::Df => 8,
    }
}

pub fn is_float(num: Num) -> bool {
    matches!(num, Num::Hf | Num::F | Num::Df)
}

pub fn is_signed(num: Num) -> bool {
    matches!(num, Num::B | Num::W | Num::D | Num::Q)
}

/// All ones in `size` bytes.
pub fn ones(size: usize) -> u64 {
    !0 >> (64 - 8 * size)
}

/// The value these bits are. Denormals stay.
pub fn load(num: Num, bits: u64) -> Value {
    let unused = 64 - 8 * size(num) as u32;
    match num {
        Num::Hf => Float(from_half(bits as u16)),
        Num::F => Float(f64::from(f32::from_bits(bits as u32))),
        Num::Df => Float(f64::from_bits(bits)),
        _ if is_signed(num) => Int(((bits << unused) as i64 >> unused).into()),
        _ => Int((bits << unused >> unused).into()),
    }
}

/// `value` as `num` holds it: floats rounded to the nearest, ties to even; whole
/// numbers cut to their low bits, or with `clamp` to the nearest there is. From a
/// float to a whole number: toward zero, always clamped, 0 for NaN.
pub fn store(num: Num, value: Value, clamp: bool) -> u64 {
    match (num, value) {
        (Num::Hf, Float(x)) => to_half(x).into(),
        (Num::Hf, Int(i)) => to_half(i as f64).into(),
        (Num::F, Float(x)) => (x as f32).to_bits().into(),
        (Num::F, Int(i)) => (i as f32).to_bits().into(),
        (Num::Df, Float(x)) => x.to_bits(),
        (Num::Df, Int(i)) => (i as f64).to_bits(),
        (_, Float(x)) => clamped(num, x as i128) as u64 & ones(size(num)),
        (_, Int(i)) => (if clamp { clamped(num, i) } else { i }) as u64 & ones(size(num)),
    }
}

fn clamped(num: Num, i: i128) -> i128 {
    let bits = 8 * size(num) as u32;
    if is_signed(num) { i.clamp(-1 << (bits - 1), (1 << (bits - 1)) - 1) } else { i.clamp(0, (1 << bits) - 1) }
}

/// Whether `num` holds `i` whole.
pub fn holds(num: Num, i: i128) -> bool {
    clamped(num, i) == i
}

/// A result below the smallest normal number, judged after rounding with as many
/// bits as a normal one has, is a zero of its sign.
pub fn flush(num: Num, x: f64) -> f64 {
    let tiny = match num {
        Num::Hf => 1.0 / 16384.0 * (1.0 - 1.0 / 4096.0),
        Num::F => f64::from_bits(0x380f_ffff_f000_0000), // 2^-126 (1 - 2^-25)
        _ => f64::MIN_POSITIVE,
    };
    if x.abs() < tiny { 0f64.copysign(x) } else { x }
}

/// As the execution's own type has it.
pub fn round(num: Num, x: f64) -> f64 {
    match num {
        Num::Hf => from_half(to_half(x)),
        Num::F => f64::from(x as f32),
        _ => x,
    }
}

/// a * b + c, rounded to odd: rounding it once more, to no more than half as
/// many bits, is rounding once. `a` and `b` have at most 24 bits.
pub fn fused(a: f64, b: f64, c: f64) -> f64 {
    let p = a * b;
    let s = p + c;
    let back = s - p;
    let lost = (p - (s - back)) + (c - back);
    if !s.is_finite() || lost == 0.0 || s.to_bits() & 1 == 1 {
        return s;
    }
    let away = (lost > 0.0) == (s > 0.0);
    f64::from_bits(if away { s.to_bits() + 1 } else { s.to_bits() - 1 })
}

pub fn from_half(h: u16) -> f64 {
    let (exponent, mantissa) = (h >> 10 & 31, h & 0x3ff);
    let x = match exponent {
        31 if mantissa != 0 => return f64::NAN,
        31 => f64::INFINITY,
        0 => f64::from(mantissa) / 16_777_216.0,
        _ => f64::from_bits(u64::from(exponent + 1008) << 52 | u64::from(mantissa) << 42),
    };
    if h >> 15 == 1 { -x } else { x }
}

pub fn to_half(x: f64) -> u16 {
    let sign = if x.is_sign_negative() { 0x8000 } else { 0 };
    let a = x.abs();
    if x.is_nan() {
        return 0x7e00;
    }
    if a >= 65520.0 {
        return sign | 0x7c00;
    }
    // In units of the half's last bit, where a denormal has those of 2^-14.
    let exponent = ((a.to_bits() >> 52) as i32 - 1023).max(-14);
    let unit = f64::from_bits(((exponent - 10 + 1023) as u64) << 52);
    const WHOLE: f64 = (1u64 << 52) as f64; // above it there are no fractions
    let n = (a / unit + WHOLE - WHOLE) as u16;
    sign | (((exponent + 14) as u16) << 10) + n
}

pub fn as_float(value: Value) -> f64 {
    match value {
        Float(x) => x,
        Int(i) => i as f64,
    }
}

impl Value {
    pub fn zero(self) -> Value {
        if matches!(self, Float(_)) { Float(0.0) } else { Int(0) }
    }

    /// As a source's modifiers have it: its size, then its opposite.
    pub fn signed(self, abs: bool, negate: bool) -> Value {
        match self {
            Float(x) => {
                let x = if abs { x.abs() } else { x };
                Float(if negate { -x } else { x })
            }
            Int(i) => {
                let i = if abs { i.abs() } else { i };
                Int(if negate { -i } else { i })
            }
        }
    }

    pub fn inverted(self) -> Value {
        match self {
            Int(i) => Int(!i),
            float => float,
        }
    }
}
