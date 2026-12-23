//! Small floating-point numbers and the steps from and to `f32`, without
//! the standard library.

/// The value of an unsigned float of 5 bits of exponent and `mantissa` of
/// fraction, as the bits of an `f32`.
#[inline]
fn widen(v: u32, mantissa: u32) -> u32 {
    let (exponent, fraction) = (v >> mantissa, v & ((1 << mantissa) - 1));
    match exponent {
        // Denormal: a whole number of steps of 2^(-14 - mantissa).
        0 => (fraction as f32 * f32::from_bits((127 - 14 - mantissa) << 23)).to_bits(),
        31 if fraction != 0 => 0x7fc0_0000,
        31 => 0x7f80_0000,
        _ => ((exponent + 127 - 15) << 23) | (fraction << (23 - mantissa)),
    }
}

/// Rounds a positive `f32` that is not NaN towards zero; infinity stays, and
/// what is too large becomes the largest number.
#[inline]
fn narrow(bits: u32, mantissa: u32) -> u32 {
    let exponent = (bits >> 23) as i32 - 127 + 15;
    match exponent {
        _ if bits == 0x7f80_0000 => 31 << mantissa,
        31.. => (31 << mantissa) - 1,
        1.. => ((exponent as u32) << mantissa) | ((bits & 0x7f_ffff) >> (23 - mantissa)),
        // Denormal, down to where nothing is left.
        _ => ((bits & 0x7f_ffff) | 0x80_0000).checked_shr((24 - mantissa as i32 - exponent) as u32).unwrap_or(0),
    }
}

/// A half float's value as the bits of an `f32`; NaN becomes 0x7fc00000.
#[inline]
pub fn half(v: u32) -> u32 {
    match widen(v & 0x7fff, 10) {
        0x7fc0_0000 => 0x7fc0_0000,
        w => w | (v & 0x8000) << 16,
    }
}

/// An `f32`'s bits as a half float, rounded towards zero.
#[inline]
pub fn to_half(bits: u32) -> u32 {
    let sign = bits >> 16 & 0x8000;
    match bits & 0x7fff_ffff {
        0x7f80_0001.. => sign | 0x7fff,
        magnitude => sign | narrow(magnitude, 10),
    }
}

/// An 11 or 10-bit float (6 or 5 bits of fraction) as the bits of an `f32`.
#[inline]
pub fn small(v: u32, mantissa: u32) -> u32 {
    widen(v, mantissa)
}

/// An `f32`'s bits as an 11 or 10-bit float: below zero is zero.
#[inline]
pub fn to_small(bits: u32, mantissa: u32) -> u32 {
    match bits {
        0..=0x7f80_0000 => narrow(bits, mantissa),
        _ if bits & 0x7fff_ffff > 0x7f80_0000 => (32 << mantissa) - 1,
        _ => 0,
    }
}

/// The three channels of a shared exponent's number.
#[inline]
pub fn shared(v: u32) -> [u32; 3] {
    let scale = f32::from_bits((v >> 27) + 127 - 24 << 23);
    [0, 9, 18].map(|at| ((v >> at & 511) as f32 * scale).to_bits())
}

/// Three channels with one exponent, each to the nearest step.
pub fn to_shared(channels: [u32; 3]) -> u32 {
    const MOST: f32 = 65408.0; // 511 steps of 128
    let c = channels.map(|bits| {
        let x = f32::from_bits(bits);
        if x > 0.0 { x.min(MOST) } else { 0.0 }
    });
    let most = c[0].max(c[1]).max(c[2]);
    let mut exponent = ((most.to_bits() >> 23) as i32 - 127).max(-16) + 16;
    // Steps of 2^(exponent - 24): dividing by a power of two is exact.
    let steps = |x: f32, exponent: i32| round(x * f32::from_bits(((127 + 24 - exponent) as u32) << 23));
    if steps(most, exponent) == 512 {
        exponent += 1;
    }
    steps(c[0], exponent) | steps(c[1], exponent) << 9 | steps(c[2], exponent) << 18 | (exponent as u32) << 27
}

/// Nearest, a half to the even one; for 0 to 2^24.
#[inline]
pub fn round(x: f32) -> u32 {
    (x as f64 + 4_503_599_627_370_496.0).to_bits() as u32
}

/// 0 to 1 in `most` steps. NaN is 0.
#[inline]
pub fn to_unorm(bits: u32, most: u32) -> u32 {
    let x = f32::from_bits(bits);
    let x = if x > 0.0 { x } else { 0.0 };
    let x = if x < 1.0 { x } else { 1.0 };
    round(x * most as f32)
}

/// -1 to 1 in `most` steps each way, a half away from zero. NaN is -1, as on
/// Windows.
#[inline]
pub fn to_snorm(bits: u32, most: u32) -> i32 {
    let x = f32::from_bits(bits);
    let x = if x > -1.0 { x } else { -1.0 };
    let x = if x < 1.0 { x } else { 1.0 };
    let steps = x * most as f32;
    (if steps < 0.0 { steps - 0.5 } else { steps + 0.5 }) as i32
}

#[inline]
pub fn unorm(v: u32, most: u32) -> u32 {
    // At most 24 bits, and signed numbers convert faster.
    (v as i32 as f32 / most as f32).to_bits()
}

#[inline]
pub fn snorm(v: i32, most: u32) -> u32 {
    let x = v as f32 * (1.0 / most as f32);
    if x > -1.0 { x } else { -1.0 }.to_bits()
}

/// The largest whole number not above `x`.
#[inline]
pub fn floor(x: f32) -> f32 {
    if !(x > -8_388_608.0 && x < 8_388_608.0) {
        return x; // whole already, or not a number
    }
    let whole = x as i32 as f32;
    if whole > x { whole - 1.0 } else { whole }
}

#[inline]
pub fn abs(x: f32) -> f32 {
    f32::from_bits(x.to_bits() & 0x7fff_ffff)
}

#[inline]
pub fn sqrt(x: f32) -> f32 {
    use core::arch::x86_64::{_mm_cvtss_f32, _mm_set_ss, _mm_sqrt_ss};
    // SAFETY: every x86-64 processor has SSE.
    unsafe { _mm_cvtss_f32(_mm_sqrt_ss(_mm_set_ss(x))) }
}

/// The logarithm to base 2, right to about 1 in 10^7; minus infinity for 0.
#[inline]
pub fn log2(x: f32) -> f32 {
    if x < f32::MIN_POSITIVE {
        return f32::NEG_INFINITY;
    }
    if !(x < f32::INFINITY) {
        return x;
    }
    // x = 2^e * m with m from about 0.7 to 1.4, then the series of atanh.
    let shifted = x.to_bits().wrapping_sub(0x3f35_04f3);
    let e = shifted as i32 >> 23;
    let m = f32::from_bits((shifted & 0x7f_ffff) + 0x3f35_04f3);
    let t = (m - 1.0) / (m + 1.0);
    let s = t * t;
    e as f32 + t * (2.885_39 + s * (0.961_796_7 + s * (0.577_078 + s * 0.412_198_6)))
}

/// To the nearest whole number, a half to the even one; NaN is 0.
#[inline]
pub fn nearest(x: f32) -> i32 {
    let down = floor(x);
    let rest = x - down;
    let whole = down as i32;
    if rest > 0.5 || (rest == 0.5 && whole & 1 != 0) { whole.saturating_add(1) } else { whole }
}
