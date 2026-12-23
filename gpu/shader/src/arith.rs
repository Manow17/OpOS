//! What each operation gives, one lane at a time: the reference for the
//! interpreter, for folding, and for both compilers' tests.
//!
//! Every value is 64 bits here: a 32-bit one in the low half, the high half
//! zero; a Bool is 0 or 1. The rules are those of Direct3D 11.3's functional
//! specification, and where it leaves a choice, WARP's (`tests/warp.txt` holds
//! what it answered):
//!
//! * 32-bit floats: a denormal counts as a zero of its sign, going in and
//!   coming out, also of Neg and Abs. A result is denormal when it is below
//!   2^-126 after rounding to 24 bits, as x86's flush-to-zero judges it.
//!   64-bit floats keep theirs, and so do Widen and Narrow on their 32-bit side.
//! * What only moves bits (Select, Get, Set, Bits, loads and stores) keeps
//!   them all.
//! * A NaN is a NaN: which one is nobody's promise. Here it is `0x7fc00000`,
//!   `0x7ff8000000000000` and, as a half, `0x7e00`; a shader that looks at a
//!   NaN's bits may see others elsewhere.
//! * Min and Max give the first of two that are equal (WARP gives the second;
//!   the specification leaves it open), the number when the other side is NaN.
//! * Fract stays below 1.

use opos_gputypes::shader::{Bin, Cmp, Conv, Tri, Type, Un};
use opos_rtl::math;

/// The NaN every operation gives.
pub const NAN32: u32 = 0x7fc0_0000;
pub const NAN64: u64 = 0x7ff8_0000_0000_0000;

const SIGN: u32 = 1 << 31;
/// 2^-126 (1 - 2^-25): what is nearer to zero rounds, at 24 bits, to less than
/// the smallest normal number; the tie itself goes to the even one, which is it.
const TINY: f64 = f64::from_bits(0x380f_ffff_f000_0000);
const BELOW_ONE: f64 = 1.0 - 1.0 / 16_777_216.0;

/// The float these bits are to an operation.
pub fn float(bits: u64) -> f32 {
    let b = bits as u32;
    f32::from_bits(if b & 0x7f80_0000 == 0 { b & SIGN } else { b })
}

fn bits32(x: f32) -> u64 {
    let b = x.to_bits();
    u64::from(if x.is_nan() { NAN32 } else if b & 0x7f80_0000 == 0 { b & SIGN } else { b })
}

fn bits64(x: f64) -> u64 {
    if x.is_nan() { NAN64 } else { x.to_bits() }
}

/// Rounds to 24 bits. `x` is exact, or rounded to odd.
fn round32(x: f64) -> u64 {
    if x.abs() < TINY { u64::from((x.to_bits() >> 32) as u32 & SIGN) } else { bits32(x as f32) }
}

fn word(x: i32) -> u64 {
    u64::from(x as u32)
}

pub fn unary(op: Un, t: Type, a: u64) -> u64 {
    match t {
        Type::F32 => unary32(op, a),
        Type::F64 => match op {
            Un::Neg => a ^ 1 << 63,
            Un::Abs => a & !(1 << 63),
            Un::Rcp => bits64(1.0 / f64::from_bits(a)),
            _ => 0,
        },
        Type::I32 => {
            let x = a as u32;
            u64::from(match op {
                Un::Neg => x.wrapping_neg(),
                Un::Abs => (x as i32).unsigned_abs(),
                Un::Not => !x,
                Un::CountBits => x.count_ones(),
                Un::FirstLow => first(x, x.trailing_zeros()),
                Un::FirstHigh => first(x, x.leading_zeros()),
                Un::FirstHighSigned => {
                    let y = if (x as i32) < 0 { !x } else { x };
                    first(y, y.leading_zeros())
                }
                Un::ReverseBits => x.reverse_bits(),
                _ => 0,
            })
        }
        Type::I64 => match op {
            Un::Neg => a.wrapping_neg(),
            Un::Abs => (a as i64).unsigned_abs(),
            Un::Not => !a,
            _ => 0,
        },
        Type::Bool => a ^ 1,
    }
}

fn first(x: u32, at: u32) -> u32 {
    if x == 0 { !0 } else { at }
}

fn unary32(op: Un, a: u64) -> u64 {
    let x = float(a);
    let w = f64::from(x);
    match op {
        Un::Neg => bits32(-x),
        Un::Abs => bits32(x.abs()),
        Un::Sqrt => round32(math::sqrt(w).0),
        // -0 has a root, -0; its inverse is -inf.
        Un::Rsqrt => round32(1.0 / math::sqrt(w).0),
        Un::Rcp => round32(1.0 / w),
        Un::Exp2 => round32(math::exp2(w).0),
        Un::Log2 => round32(math::log2(w).0),
        Un::Sin => round32(math::sin(w).0),
        Un::Cos => round32(math::cos(w).0),
        // Just below a whole number the difference would round to 1.
        Un::Fract if x.is_finite() => round32((w - math::floor(w)).min(BELOW_ONE)),
        Un::Fract => u64::from(NAN32),
        Un::Floor => round32(math::floor(w)),
        Un::Ceil => round32(math::ceil(w)),
        Un::Trunc => round32(math::trunc(w)),
        Un::RoundEven => round32(math::rint(w)),
        Un::Saturate => {
            if x >= 1.0 {
                u64::from(1f32.to_bits())
            } else if x > 0.0 {
                bits32(x)
            } else {
                0
            }
        }
        _ => 0,
    }
}

pub fn binary(op: Bin, t: Type, a: u64, b: u64) -> u64 {
    match t {
        Type::F32 => {
            let (x, y) = (float(a), float(b));
            let (v, w) = (f64::from(x), f64::from(y));
            match op {
                // Exact where the sum is small, so rounded once.
                Bin::Add => bits32(x + y),
                Bin::Sub => bits32(x - y),
                Bin::Mul => round32(v * w),
                Bin::MulLegacy if x == 0.0 || y == 0.0 => 0,
                Bin::MulLegacy => round32(v * w),
                Bin::Div => round32(v / w),
                Bin::Min => bits32(if x <= y || y.is_nan() { x } else { y }),
                Bin::Max => bits32(if x >= y || y.is_nan() { x } else { y }),
                _ => 0,
            }
        }
        Type::F64 => {
            let (x, y) = (f64::from_bits(a), f64::from_bits(b));
            bits64(match op {
                Bin::Add => x + y,
                Bin::Sub => x - y,
                Bin::Mul => x * y,
                Bin::Div => x / y,
                Bin::Min => if x <= y || y.is_nan() { x } else { y },
                Bin::Max => if x >= y || y.is_nan() { x } else { y },
                _ => 0.0,
            })
        }
        Type::I32 => {
            let (x, y) = (a as u32, b as u32);
            let (i, j) = (x as i32, y as i32);
            u64::from(match op {
                Bin::Add => x.wrapping_add(y),
                Bin::Sub => x.wrapping_sub(y),
                Bin::Mul => x.wrapping_mul(y),
                Bin::MulHigh => (i64::from(i) * i64::from(j) >> 32) as u32,
                Bin::MulHighU => (u64::from(x) * u64::from(y) >> 32) as u32,
                Bin::Div | Bin::Rem | Bin::DivU | Bin::RemU if y == 0 => !0,
                Bin::Div => i.wrapping_div(j) as u32,
                Bin::Rem => i.wrapping_rem(j) as u32,
                Bin::DivU => x / y,
                Bin::RemU => x % y,
                Bin::Min => i.min(j) as u32,
                Bin::Max => i.max(j) as u32,
                Bin::MinU => x.min(y),
                Bin::MaxU => x.max(y),
                Bin::And => x & y,
                Bin::Or => x | y,
                Bin::Xor => x ^ y,
                Bin::Shl => x << (y & 31),
                Bin::Shr => (i >> (y & 31)) as u32,
                Bin::ShrU => x >> (y & 31),
                Bin::MulLegacy => 0,
            })
        }
        Type::I64 => {
            let (i, j) = (a as i64, b as i64);
            match op {
                Bin::Add => a.wrapping_add(b),
                Bin::Sub => a.wrapping_sub(b),
                Bin::Mul => a.wrapping_mul(b),
                Bin::MulHigh => (i128::from(i) * i128::from(j) >> 64) as u64,
                Bin::MulHighU => (u128::from(a) * u128::from(b) >> 64) as u64,
                Bin::Div | Bin::Rem | Bin::DivU | Bin::RemU if b == 0 => !0,
                Bin::Div => i.wrapping_div(j) as u64,
                Bin::Rem => i.wrapping_rem(j) as u64,
                Bin::DivU => a / b,
                Bin::RemU => a % b,
                Bin::Min => i.min(j) as u64,
                Bin::Max => i.max(j) as u64,
                Bin::MinU => a.min(b),
                Bin::MaxU => a.max(b),
                Bin::And => a & b,
                Bin::Or => a | b,
                Bin::Xor => a ^ b,
                Bin::Shl => a << (b & 63),
                Bin::Shr => (i >> (b & 63)) as u64,
                Bin::ShrU => a >> (b & 63),
                Bin::MulLegacy => 0,
            }
        }
        Type::Bool => match op {
            Bin::And => a & b,
            Bin::Or => a | b,
            Bin::Xor => a ^ b,
            _ => 0,
        },
    }
}

pub fn ternary(op: Tri, t: Type, a: u64, b: u64, c: u64) -> u64 {
    match (op, t) {
        (Tri::Mad, _) => binary(Bin::Add, t, binary(Bin::Mul, t, a, b), c),
        (Tri::Fma, Type::F64) => bits64(math::fma(f64::from_bits(a), f64::from_bits(b), f64::from_bits(c))),
        (Tri::Fma, _) => {
            // The product fits; the sum is rounded to odd, so that rounding it
            // again to 24 bits is rounding once.
            let (p, z) = (f64::from(float(a)) * f64::from(float(b)), f64::from(float(c)));
            let s = p + z;
            let back = s - p;
            let lost = (p - (s - back)) + (z - back);
            let odd = if s.is_finite() && lost != 0.0 && s.to_bits() & 1 == 0 {
                let away = (lost > 0.0) == (s > 0.0);
                f64::from_bits(if away { s.to_bits() + 1 } else { s.to_bits() - 1 })
            } else {
                s
            };
            round32(odd)
        }
        (Tri::Bits | Tri::BitsU, _) => {
            let (x, at, width) = (a as u32, b as u32 & 31, c as u32 & 31);
            let up = 32u32.saturating_sub(at + width);
            u64::from(if width == 0 {
                0
            } else if op == Tri::BitsU {
                x << up >> (up + at)
            } else {
                ((x << up) as i32 >> (up + at)) as u32
            })
        }
    }
}

pub fn compare(op: Cmp, t: Type, a: u64, b: u64) -> bool {
    fn of<T: PartialOrd>(op: Cmp, a: T, b: T) -> bool {
        match op {
            Cmp::Eq => a == b,
            Cmp::Ne => a != b,
            Cmp::Lt | Cmp::LtU => a < b,
            Cmp::Le | Cmp::LeU => a <= b,
        }
    }
    match t {
        Type::F32 => of(op, float(a), float(b)),
        Type::F64 => of(op, f64::from_bits(a), f64::from_bits(b)),
        Type::I32 if matches!(op, Cmp::Lt | Cmp::Le) => of(op, a as i32, b as i32),
        Type::I64 if matches!(op, Cmp::Lt | Cmp::Le) => of(op, a as i64, b as i64),
        _ => of(op, a, b),
    }
}

/// `from` is the type of `a`, `to` that of the result.
pub fn convert(op: Conv, from: Type, to: Type, a: u64) -> u64 {
    let wide = || if from == Type::F64 { f64::from_bits(a) } else { f64::from(f32::from_bits(a as u32)) };
    match op {
        Conv::Bits => a,
        Conv::FloatToInt if to == Type::I64 => wide() as i64 as u64,
        Conv::FloatToInt => word(wide() as i32),
        Conv::FloatToUint if to == Type::I64 => wide() as u64,
        Conv::FloatToUint => u64::from(wide() as u32),
        Conv::IntToFloat | Conv::UintToFloat => {
            let i = match (from, op) {
                (Type::I64, Conv::IntToFloat) => i128::from(a as i64),
                (_, Conv::IntToFloat) => i128::from(a as i32),
                _ => i128::from(a),
            };
            if to == Type::F64 { (i as f64).to_bits() } else { u64::from((i as f32).to_bits()) }
        }
        Conv::Widen if from == Type::F32 => bits64(wide()),
        Conv::Widen => a as i32 as i64 as u64,
        Conv::WidenU => a,
        Conv::Narrow if from == Type::F64 => narrow(wide()),
        Conv::Narrow => u64::from(a as u32),
        Conv::HalfToFloat => half_to_float(a as u32),
        Conv::FloatToHalf => u64::from(float_to_half(a as u32)),
        Conv::BoolToInt => u64::from((a as u32).wrapping_neg()),
    }
}

/// Denormal results stay.
fn narrow(x: f64) -> u64 {
    u64::from(if x.is_nan() { NAN32 } else { (x as f32).to_bits() })
}

/// The low 16 bits as a float. Denormal halves are normal floats.
fn half_to_float(h: u32) -> u64 {
    let sign = (h & 0x8000) << 16;
    let (e, m) = (h >> 10 & 31, h & 0x3ff);
    u64::from(match e {
        31 if m != 0 => NAN32,
        31 => sign | 0x7f80_0000,
        0 => sign | (m as f32 * (1.0 / 16_777_216.0)).to_bits(),
        _ => sign | (e + 112) << 23 | m << 13,
    })
}

/// Rounds toward zero, as the specification asks between kinds of floats: what
/// is too large gives the largest half, only infinity gives infinity.
fn float_to_half(b: u32) -> u32 {
    let sign = b >> 16 & 0x8000;
    let (e, m) = ((b >> 23 & 0xff) as i32 - 112, b & 0x7f_ffff);
    if e == 143 && m != 0 {
        return 0x7e00;
    }
    sign | match e {
        143 => 0x7c00,
        31.. => 0x7bff,
        1.. => (e as u32) << 10 | m >> 13,
        -10..=0 => (m | 0x80_0000) >> (14 - e),
        _ => 0,
    }
}
