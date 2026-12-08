//! The `float` forms. Each is the double function on the exactly widened
//! argument, rounded to float: the double result is within a hair of the
//! exact value, so the float is the correctly rounded one except when the
//! exact value lies within about 2^-60 of a float rounding boundary. The
//! functions that only move bits (rounding, classification, neighbours,
//! scaling, fma) are exact.
//!
//! A result that overflows the float range is a range error. NaN
//! arguments come back as from the UCRT: unchanged (even if signalling)
//! from the C99 functions, quieted from the others.

use super::c99::*;
use super::special::*;
use super::*;

/// What a float function returns besides its value.
pub type OutF = (f32, MathError);

/// The default NaN as a float.
const INVALID_F: f32 = f32::from_bits(0xFFC0_0000);

fn quietf(x: f32) -> f32 {
    f32::from_bits(x.to_bits() | 0x0040_0000)
}

/// The NaN of `a` if it is one, else of `b`, quieted.
fn nan_off(a: f32, b: f32) -> f32 {
    quietf(if a.is_nan() { a } else { b })
}

/// x as a double, a NaN keeping its sign, signalling bit and payload.
fn widen(x: f32) -> f64 {
    if !x.is_nan() {
        return f64::from(x);
    }
    let b = u64::from(x.to_bits());
    f64::from_bits(((b & 0x8000_0000) << 32) | 0x7FF0_0000_0000_0000 | ((b & 0x007F_FFFF) << 29))
}

/// The inverse of [`widen`] for NaNs; other values rounded.
fn shorten(v: f64) -> f32 {
    if !v.is_nan() {
        return v as f32;
    }
    let b = v.to_bits();
    f32::from_bits((((b >> 32) as u32) & 0x8000_0000) | 0x7F80_0000 | (((b >> 29) as u32) & 0x007F_FFFF))
}

/// The double result as a float, reporting float overflow.
fn narrow((v, e): Out) -> OutF {
    let f = v as f32;
    if e == None && f.is_infinite() && v.is_finite() { (f, Overflow) } else { (f, e) }
}

macro_rules! via_double {
    ($($name:ident = $f:path;)*) => {$(
        pub fn $name(x: f32) -> OutF {
            if x.is_nan() {
                return (quietf(x), None);
            }
            narrow($f(f64::from(x)))
        }
    )*};
}

via_double! {
    sinf = sin;
    cosf = cos;
    tanf = tan;
    asinf = asin;
    acosf = acos;
    atanf = atan;
    sinhf = sinh;
    coshf = cosh;
    tanhf = tanh;
    expf = exp;
    exp2f = exp2;
    logf = log;
    log10f = log10;
    log2f = log2;
    sqrtf = sqrt;
}

/// The C99 functions, which return a NaN argument unchanged.
macro_rules! via_double_keep_nan {
    ($($name:ident = $f:path;)*) => {$(
        pub fn $name(x: f32) -> OutF {
            if x.is_nan() {
                return (x, None);
            }
            narrow($f(f64::from(x)))
        }
    )*};
}

via_double_keep_nan! {
    expm1f = expm1;
    log1pf = log1p;
    asinhf = asinh;
    acoshf = acosh;
    atanhf = atanh;
    erff = erf;
    lgammaf = lgamma;
    logbf = logb;
}

/// erfcf: the float result is zero from about 10.06 on; the UCRT reports
/// underflow from 10.123 on.
pub fn erfcf(x: f32) -> OutF {
    if x.is_nan() {
        return (x, None);
    }
    let (v, e) = erfc(f64::from(x));
    (v as f32, if x >= 10.123 && x.is_finite() { Underflow } else { e })
}

/// tgammaf: below -38 (the UCRT's cutoff), or where the result is too
/// small for a float, +0 and a range error.
pub fn tgammaf(x: f32) -> OutF {
    if x.is_nan() {
        return (x, None);
    }
    if x < -38.0 && x != f32::NEG_INFINITY && rint(f64::from(x)) != f64::from(x) {
        return (0.0, Underflow);
    }
    let (v, e) = narrow(tgamma(f64::from(x)));
    if v == 0.0 && e == None { (0.0, Underflow) } else { (v, e) }
}

pub fn cbrtf(x: f32) -> f32 {
    if x.is_nan() { x } else { cbrt(f64::from(x)) as f32 }
}

/// powf: NaNs as [`pow`]'s, except that a NaN x keeps its sign (but for a
/// signalling NaN to the power 0, which comes back quieted and positive),
/// of two NaNs x's wins unless it is the default NaN, and 1 to a
/// signalling NaN is 1.5.
pub fn powf(x: f32, y: f32) -> OutF {
    if x.is_nan() && y.is_nan() {
        // Two NaNs: x's, unless x is the default NaN.
        return (quietf(if x.to_bits() == INVALID_F.to_bits() { y } else { x }), None);
    }
    if x.is_nan() {
        if y == 0.0 {
            return if x.to_bits() & 0x0040_0000 != 0 { (1.0, None) } else { (f32::from_bits(quietf(x).to_bits() & 0x7FFF_FFFF), None) };
        }
        return (quietf(x), None);
    }
    if x == 1.0 && y.is_nan() && y.to_bits() & 0x0040_0000 == 0 {
        // What the UCRT returns for 1 to a signalling NaN.
        return (1.5, None);
    }
    if x.is_nan() || y.is_nan() {
        return (shorten(pow(widen(x), widen(y)).0), None);
    }
    // The UCRT reports overflow only beyond 2^128 (2^128 itself rounds to
    // infinity silently) and never underflow.
    match pow(f64::from(x), f64::from(y)) {
        (v, Underflow | None) => (v as f32, if v.is_finite() && fabs_(v) > pow2(128) { Overflow } else { None }),
        (v, e) => (v as f32, e),
    }
}

pub fn atan2f(y: f32, x: f32) -> OutF {
    if x.is_nan() || y.is_nan() {
        return (nan_off(x, y), None);
    }
    narrow(atan2(f64::from(y), f64::from(x)))
}

pub fn hypotf(x: f32, y: f32) -> OutF {
    if (x.is_nan() || y.is_nan()) && !x.is_infinite() && !y.is_infinite() {
        return (nan_off(x, y), None);
    }
    narrow(hypot(f64::from(x), f64::from(y)))
}

/// fmodf: an invalid operation (including an infinite x with a NaN y)
/// gives the default NaN, in both runtimes.
pub fn fmodf(x: f32, y: f32) -> OutF {
    if x.is_nan() {
        return (quietf(x), None);
    }
    if x.is_infinite() {
        return (INVALID_F, Domain);
    }
    if y.is_nan() {
        return (quietf(y), None);
    }
    match fmod(f64::from(x), f64::from(y)) {
        (_, Domain) => (INVALID_F, Domain),
        (v, e) => (v as f32, e),
    }
}

/// remquof: +NaN for an invalid operation; the rounding comparison is
/// with |y| * 0.5 as a float.
pub fn remquof(x: f32, y: f32) -> (f32, i32, MathError) {
    if x.is_nan() || y.is_nan() {
        return (nan_off(x, y), 0, None);
    }
    let (r, q, e) = remquo_with(f64::from(x), f64::from(y), Some(f64::from(y.abs() * 0.5)));
    (r as f32, q, e)
}

/// remainderf: the default NaN for an invalid operation (including an
/// infinite x with a NaN y); exact rounding.
pub fn remainderf(x: f32, y: f32) -> OutF {
    if x.is_infinite() {
        return (INVALID_F, Domain);
    }
    if x.is_nan() || y.is_nan() {
        return (nan_off(x, y), None);
    }
    match remquo_with(f64::from(x), f64::from(y), Option::None) {
        (_, _, Domain) => (INVALID_F, Domain),
        (r, _, e) => (r as f32, e),
    }
}

/// `_logbf`: as `_logb`, but a NaN argument is a domain error in both
/// runtimes.
pub fn logb_msf(x: f32, msvcrt: bool) -> OutF {
    if x.is_nan() {
        return (quietf(x), Domain);
    }
    let (v, e) = logb_ms(f64::from(x), msvcrt);
    (v as f32, e)
}

/// The exponent of a float (subnormals counted as normalized).
pub fn ilogbf(x: f32) -> i32 {
    ilogb(f64::from(x))
}

// ------------------------------------------------------------ rounding ----

macro_rules! exact_float {
    ($($name:ident = $f:path;)*) => {$(
        pub fn $name(x: f32) -> f32 {
            if x.is_nan() {
                return quietf(x);
            }
            $f(f64::from(x)) as f32
        }
    )*};
}

exact_float! {
    floorf = floor;
    ceilf = ceil;
    truncf = trunc;
    rintf = rint;
}

/// roundf, which (as round) returns a NaN unchanged.
pub fn roundf(x: f32) -> f32 {
    if x.is_nan() { x } else { round(f64::from(x)) as f32 }
}

/// modff: as [`modf`] (a NaN is its own integer part, unchanged).
pub fn modff(x: f32) -> (f32, f32) {
    if x.is_nan() {
        return (quietf(x), x);
    }
    let (f, i) = modf(f64::from(x));
    (f as f32, i as f32)
}

/// modff as msvcrt.dll gives it: the fraction of a negative integer above
/// -2^23 is +0, not -0.
pub fn modff_ms(x: f32) -> (f32, f32) {
    let (f, i) = modff(x);
    if f == 0.0 && x < 0.0 && x > -8388608.0 { (0.0, i) } else { (f, i) }
}

// ---------------------------------------------------------------- fma ----

pub fn fmaf(x: f32, y: f32, z: f32) -> f32 {
    if let Some(&n) = [y, x, z].iter().find(|v| v.is_nan()) {
        return quietf(n);
    }
    let (x, y, z) = (f64::from(x), f64::from(y), f64::from(z));
    fma_special(x, y, z).unwrap_or_else(|| fma_round(x, y, z, 24, -149)) as f32
}

// ---------------------------------------------- differences, extrema ----

/// The positive difference; a NaN argument comes back unchanged.
pub fn fdimf(x: f32, y: f32) -> f32 {
    if x.is_nan() {
        x
    } else if y.is_nan() {
        y
    } else if x > y {
        x - y
    } else {
        0.0
    }
}

/// The larger, ignoring a NaN (y, unchanged, if both are).
pub fn fmaxf(x: f32, y: f32) -> f32 {
    if x.is_nan() {
        y
    } else if y.is_nan() {
        x
    } else {
        fmax(f64::from(x), f64::from(y)) as f32
    }
}

pub fn fminf(x: f32, y: f32) -> f32 {
    if x.is_nan() {
        y
    } else if y.is_nan() {
        x
    } else {
        fmin(f64::from(x), f64::from(y)) as f32
    }
}

// ------------------------------------------------------- neighbours ----

/// The next float after x toward y.
pub fn nextafterf(x: f32, y: f32) -> OutF {
    if y.is_nan() && !x.is_nan() {
        return (quietf(y), None);
    }
    nexttowardf(x, f64::from(y))
}

/// The next float after x toward the double y: a NaN x comes back
/// unchanged, a NaN y quieted.
pub fn nexttowardf(x: f32, y: f64) -> OutF {
    let xd = f64::from(x);
    if x.is_nan() {
        return (x, None);
    }
    if y.is_nan() {
        return (quiet(y) as f32, None);
    }
    if xd == y {
        return (y as f32, None);
    }
    let r = if x == 0.0 {
        f32::from_bits(if y < 0.0 { 0x8000_0001 } else { 1 })
    } else {
        let b = x.to_bits();
        f32::from_bits(if (xd < y) == (x > 0.0) { b + 1 } else { b - 1 })
    };
    if r.is_infinite() {
        (r, Overflow)
    } else if r.abs() < f32::MIN_POSITIVE {
        (r, Underflow)
    } else {
        (r, None)
    }
}

// ------------------------------------------------------------ scaling ----

/// x * 2^n with one rounding, reporting overflow and underflow to zero.
pub fn scalbnf(x: f32, n: i64) -> OutF {
    if x.is_nan() {
        return (f32::from_bits(x.to_bits() | 0x0040_0000), None);
    }
    // Within +-400 the product is exact as a double.
    let r = scalbn(f64::from(x), n.clamp(-400, 400) as i32) as f32;
    if r.is_infinite() && x.is_finite() {
        (r, Overflow)
    } else if r == 0.0 && x != 0.0 {
        (r, Underflow)
    } else {
        (r, None)
    }
}

// ------------------------------------------------------- classification ----

pub fn classifyf(x: f32) -> i16 {
    match x.to_bits() & 0x7FFF_FFFF {
        0 => 0,
        b if b > 0x7F80_0000 => 2,
        0x7F80_0000 => 1,
        b if b < 0x0080_0000 => -2,
        _ => -1,
    }
}

pub fn fpclassf(x: f32) -> i32 {
    let neg = x.to_bits() >> 31 != 0;
    let pick = |n: i32, p: i32| if neg { n } else { p };
    match classifyf(x) {
        2 => if x.to_bits() & 0x0040_0000 != 0 { 2 } else { 1 },
        1 => pick(4, 512),
        0 => pick(32, 64),
        -2 => pick(16, 128),
        _ => pick(8, 256),
    }
}
