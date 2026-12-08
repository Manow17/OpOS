//! The C math library (`<math.h>`) in software.
//!
//! Every function works on IEEE doubles with the default rounding mode and
//! returns the result with what went wrong ([`MathError`], which the C
//! runtimes turn into `errno` and `_matherr` calls). Invalid operations
//! return the processor's default NaN (sign set, quiet) or +NaN, and NaN
//! arguments come back quieted or unchanged, each function as the UCRT's
//! does (the C99 functions mostly return even a signalling NaN unchanged;
//! the two-argument ones differ in which NaN wins: see each function).
//! The C99 additions are in `c99.rs`, `erf` and the gamma functions in
//! `special.rs`, the float forms in `float.rs`.
//!
//! Accuracy: `sqrt`, `fmod`, `remainder`, `fma`, the rounding functions,
//! `frexp`, `ldexp` and `modf` are exact. The others carry about 70 bits
//! (more in `cbrt`, `erf` and the gamma functions) through argument
//! reduction and evaluation ("double-double" arithmetic: a value as the sum
//! of two doubles), so their results are the correctly rounded value except
//! in rare near-halfway cases. `sinh`, `cosh` and `tanh` are built from
//! `exp`/`expm1` and are within 2 units in the last place. The float
//! forms round the double result.
//!
//! Methods: `exp` reduces by multiples of ln 2/64 with a 64-entry table of
//! 2^(j/64); `log` by a 128-entry table of reciprocals; trigonometric
//! functions reduce modulo pi/2 (four-part pi/2 for moderate arguments, the
//! bits of 2/pi for huge ones) and evaluate Taylor polynomials on
//! [-pi/4, pi/4]; `atan` uses a table of atan(k/16).

#[allow(clippy::all)]
mod tables;

mod c99;
mod float;
mod special;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests99;

pub use c99::*;
pub use float::*;
pub use special::*;
use tables::*;

/// What a math function reports besides its value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MathError {
    None,
    /// An argument outside the domain (EDOM, _DOMAIN).
    Domain,
    /// An exact infinity from finite arguments, such as log(0) (ERANGE,
    /// _SING).
    Pole,
    /// The result is too large (ERANGE, _OVERFLOW).
    Overflow,
    /// The result is too small. The C89 functions (`exp`, `ldexp`, msvcrt's
    /// `pow`) report it only to `_matherr` (_UNDERFLOW, errno untouched),
    /// and only for a zero result; the C99 ones set ERANGE.
    Underflow,
}

pub type Out = (f64, MathError);

use MathError::*;

const SIGN: u64 = 1 << 63;
/// The default NaN: what an invalid operation produces.
pub const INVALID: f64 = f64::from_bits(0xFFF8_0000_0000_0000);
const MAGIC: f64 = 6755399441055744.0; // 1.5 * 2^52: rounds to an integer when added

fn ok(v: f64) -> Out {
    (v, None)
}

fn is_nan(x: f64) -> bool {
    x != x
}

fn fabs_(x: f64) -> f64 {
    f64::from_bits(x.to_bits() & !SIGN)
}

fn copysign_(x: f64, s: f64) -> f64 {
    f64::from_bits((x.to_bits() & !SIGN) | (s.to_bits() & SIGN))
}

/// A NaN argument, quieted.
fn quiet(x: f64) -> f64 {
    f64::from_bits(x.to_bits() | (1 << 51))
}

/// 2^k for -1022 <= k <= 1023.
fn pow2(k: i32) -> f64 {
    f64::from_bits(((k + 1023) as u64) << 52)
}

// ------------------------------------------------- double-double helpers ----

/// a + b exactly, as (sum, error).
fn two_sum(a: f64, b: f64) -> (f64, f64) {
    let s = a + b;
    let bb = s - a;
    (s, (a - (s - bb)) + (b - bb))
}

/// Like [`two_sum`], for |a| >= |b| (or a == 0).
fn fast_two_sum(a: f64, b: f64) -> (f64, f64) {
    let s = a + b;
    (s, b - (s - a))
}

/// Splits `a` into two halves of 26 bits.
fn split(a: f64) -> (f64, f64) {
    let c = 134217729.0 * a; // 2^27 + 1
    let hi = c - (c - a);
    (hi, a - hi)
}

/// a * b exactly, as (product, error). |a|, |b| < 2^995.
fn two_prod(a: f64, b: f64) -> (f64, f64) {
    let p = a * b;
    let (ah, al) = split(a);
    let (bh, bl) = split(b);
    (p, ((ah * bh - p) + ah * bl + al * bh) + al * bl)
}

/// (nh + nl) / (dh + dl) as a pair.
fn dd_div(nh: f64, nl: f64, dh: f64, dl: f64) -> (f64, f64) {
    let q = nh / dh;
    let (p, pe) = two_prod(q, dh);
    let r = (((nh - p) - pe) + nl - q * dl) / dh;
    fast_two_sum(q, r)
}

/// (ah + al) * (bh + bl) as a pair.
fn dd_mul(ah: f64, al: f64, bh: f64, bl: f64) -> (f64, f64) {
    let (p, pe) = two_prod(ah, bh);
    fast_two_sum(p, pe + ah * bl + al * bh)
}

// ------------------------------------------------------ exact functions ----

/// x * 2^n with one rounding.
pub fn scalbn(x: f64, n: i32) -> f64 {
    let mut x = x;
    let mut n = n;
    if n > 1023 {
        x *= pow2(1023);
        n -= 1023;
        if n > 1023 {
            x *= pow2(1023);
            n = (n - 1023).min(1023);
        }
    } else if n < -1022 {
        // Steps that keep 53 bits of headroom above the subnormal range, so
        // only the last multiplication rounds.
        x *= pow2(-1022 + 53);
        n += 1022 - 53;
        if n < -1022 {
            x *= pow2(-1022 + 53);
            n = (n + 1022 - 53).max(-1022);
        }
    }
    x * pow2(n)
}

/// ldexp: x * 2^n, reporting overflow and underflow to zero. A quiet NaN
/// comes back unchanged; a signalling one quieted, as a domain error.
pub fn ldexp(x: f64, n: i32) -> Out {
    let r = scalbn(x, n);
    if is_nan(x) {
        return if c99::is_snan(x) { (quiet(x), Domain) } else { ok(x) };
    }
    if r.is_infinite() && x.is_finite() {
        (r, Overflow)
    } else if r == 0.0 && x != 0.0 {
        (r, Underflow)
    } else {
        ok(r)
    }
}

/// Rounds toward zero.
pub fn trunc(x: f64) -> f64 {
    let b = x.to_bits();
    let e = ((b >> 52) & 0x7FF) as i32 - 1023;
    if e >= 52 {
        return if is_nan(x) { quiet(x) } else { x };
    }
    if e < 0 {
        return f64::from_bits(b & SIGN);
    }
    f64::from_bits(b & !((1u64 << (52 - e)) - 1))
}

pub fn floor(x: f64) -> f64 {
    let t = trunc(x);
    if t > x { t - 1.0 } else { t }
}

pub fn ceil(x: f64) -> f64 {
    let t = trunc(x);
    if t < x { t + 1.0 } else { t }
}

/// Rounds half away from zero. A NaN comes back unchanged (as from the
/// UCRT, even a signalling one).
pub fn round(x: f64) -> f64 {
    if is_nan(x) {
        return x;
    }
    let t = trunc(x);
    if fabs_(x - t) >= 0.5 { t + copysign_(1.0, x) } else { t }
}

/// Rounds to the nearest integer, halves to even (the default mode).
pub fn rint(x: f64) -> f64 {
    if !(fabs_(x) < 4503599627370496.0) {
        return if is_nan(x) { quiet(x) } else { x };
    }
    let r = (fabs_(x) + 4503599627370496.0) - 4503599627370496.0;
    copysign_(r, x)
}

/// (fraction, integer part), both with the sign of x. A NaN is its own
/// integer part, unchanged (even a signalling one, as on Windows), and its
/// fraction quieted.
pub fn modf(x: f64) -> (f64, f64) {
    if is_nan(x) {
        return (quiet(x), x);
    }
    let i = trunc(x);
    let f = if x.is_infinite() { 0.0 } else { x - i };
    (copysign_(f, x), i)
}

/// modf as msvcrt.dll gives it: the fraction of a negative integer above
/// -2^53 is +0 (the difference of the two), not -0.
pub fn modf_ms(x: f64) -> (f64, f64) {
    let (f, i) = modf(x);
    if f == 0.0 && x < 0.0 && x > -9007199254740992.0 { (0.0, i) } else { (f, i) }
}

/// (mantissa in [0.5, 1), exponent) with x = mantissa * 2^exponent. A zero
/// gives itself and 0; an infinity or a NaN gives itself (quieted) and -1,
/// as the UCRT does.
pub fn frexp(x: f64) -> (f64, i32) {
    if x == 0.0 {
        return (x, 0);
    }
    if !x.is_finite() {
        return (if is_nan(x) { quiet(x) } else { x }, -1);
    }
    let (mut b, mut adj) = (x.to_bits(), 0);
    if (b >> 52) & 0x7FF == 0 {
        b = (x * pow2(54)).to_bits();
        adj = -54;
    }
    let e = ((b >> 52) & 0x7FF) as i32 - 1022 + adj;
    (f64::from_bits((b & !(0x7FF << 52)) | (1022 << 52)), e)
}

/// frexp as a runtime gives it, with the error it reports: (mantissa,
/// exponent, error). The UCRT (`msvcrt` false) reports a signalling NaN as
/// a domain error. msvcrt.dll reports every infinity and NaN so, an
/// infinity giving the default NaN, and gives -0 as +0.
pub fn frexp_rt(x: f64, msvcrt: bool) -> (f64, i32, MathError) {
    let (v, e) = frexp(x);
    if !msvcrt {
        return (v, e, if c99::is_snan(x) { Domain } else { None });
    }
    if x.is_infinite() {
        (INVALID, e, Domain)
    } else if is_nan(x) {
        (v, e, Domain)
    } else if x == 0.0 {
        (0.0, e, None)
    } else {
        (v, e, None)
    }
}

/// The square root, correctly rounded.
pub fn sqrt(x: f64) -> Out {
    if is_nan(x) {
        return ok(quiet(x));
    }
    if x < 0.0 {
        return (INVALID, Domain);
    }
    ok(sqrt_(x))
}

#[cfg(target_feature = "sse2")]
fn sqrt_(x: f64) -> f64 {
    let r: f64;
    // SAFETY: SSE2's square root instruction.
    unsafe { core::arch::asm!("sqrtsd {0}, {0}", inlateout(xmm_reg) x => r, options(pure, nomem, nostack)) };
    r
}

/// Software square root (targets without SSE2): digit by digit on the
/// integer mantissa, exact.
#[cfg(not(target_feature = "sse2"))]
fn sqrt_(x: f64) -> f64 {
    if x == 0.0 || x.is_infinite() {
        return x;
    }
    let (m, e) = frexp(x); // x = m * 2^e, m in [0.5, 1)
    // x = M * 2^(e - 53) with M a 53-bit integer; make the exponent even.
    let mut big = (m * pow2(53)) as u128;
    let mut ex = e - 53;
    if ex & 1 != 0 {
        big <<= 1;
        ex -= 1;
    }
    // sqrt(big * 2^(2s)) with 2s extra bits, giving a 54+ bit root.
    let s = 30;
    let n = big << (2 * s);
    let mut r: u128 = 0;
    let mut rem: u128 = 0;
    let bits = 128 - n.leading_zeros() + 1;
    let mut i = (bits & !1) as i32;
    while i >= 0 {
        rem = (rem << 2) | ((n >> i) & 3);
        let t = (r << 2) | 1;
        r <<= 1;
        if rem >= t {
            rem -= t;
            r |= 1;
        }
        i -= 2;
    }
    // r = floor(sqrt(n)); round to nearest (an exact tie cannot happen).
    let lz = 128 - r.leading_zeros();
    let shift = lz.saturating_sub(53);
    let mut q = r >> shift;
    let rest = r & ((1u128 << shift) - 1);
    let half = if shift > 0 { 1u128 << (shift - 1) } else { 0 };
    if shift > 0 && (rest > half || (rest == half && (rem != 0 || q & 1 != 0))) {
        q += 1;
    }
    scalbn(q as f64, ex / 2 - s + shift as i32)
}

/// fmod: x - n*y for the integer n that makes the result have x's sign and
/// be smaller than y in magnitude. Exact. NaNs as msvcrt's: x's quieted,
/// an infinite x is invalid even with a NaN y, then y's quieted.
pub fn fmod(x: f64, y: f64) -> Out {
    if is_nan(x) {
        return ok(quiet(x));
    }
    if x.is_infinite() {
        return (INVALID, Domain);
    }
    if is_nan(y) {
        return ok(quiet(y));
    }
    if y == 0.0 {
        return (INVALID, Domain);
    }
    if fabs_(x) < fabs_(y) || y.is_infinite() {
        return ok(x);
    }
    // x = mx * 2^ex, y = my * 2^ey with 53-bit integer mantissas.
    let parts = |v: f64| -> (u64, i32) {
        let b = v.to_bits();
        let e = ((b >> 52) & 0x7FF) as i32;
        let m = b & ((1 << 52) - 1);
        if e == 0 {
            let lz = m.leading_zeros() as i32 - 11;
            (m << lz, -1074 - lz)
        } else {
            (m | (1 << 52), e - 1075)
        }
    };
    let (mut m, mut e) = parts(x);
    let (my, ey) = parts(y);
    while e > ey {
        if m >= my {
            m -= my;
        }
        m <<= 1;
        e -= 1;
    }
    if m >= my {
        m -= my;
    }
    if m == 0 {
        return ok(copysign_(0.0, x));
    }
    // m * 2^e is exactly representable.
    ok(copysign_(scalbn(m as f64, e), x))
}

/// fmod as the UCRT returns it: a NaN argument unchanged (y's first), an
/// invalid operation +NaN, or a NaN with x's sign when x is infinite
/// (msvcrt always gives the default NaN).
pub fn fmod_ucrt(x: f64, y: f64) -> Out {
    if is_nan(x) || is_nan(y) {
        return ok(c99::nan_raw(y, x));
    }
    match fmod(x, y) {
        (_, Domain) => (copysign_(f64::NAN, if x.is_infinite() { x } else { 1.0 }), Domain),
        r => r,
    }
}

// ------------------------------------------------------------------ exp ----

/// e^(xh + xl) as (k, hi, lo): 2^k * (hi + lo), hi + lo in [0.99, 2.02).
/// |xh| < 746.
fn exp_core(xh: f64, xl: f64) -> (i32, f64, f64) {
    let t = (xh * INV_LN2_64 + MAGIC) - MAGIC;
    let n = t as i32;
    let r_hi = xh - t * LN2_64_HI; // exact
    let (r, re) = two_sum(r_hi, -t * LN2_64_LO);
    let rl = re + xl;
    // e^(r + rl) = 1 + r + q for |r| <= ln 2/128 (plus rounding).
    let q = r * r * (0.5 + r * (1.0 / 6.0 + r * (1.0 / 24.0 + r * (1.0 / 120.0 + r * (1.0 / 720.0 + r * (1.0 / 5040.0)))))) + rl * (1.0 + r);
    // 2^(j/64) (1 + r + q), keeping the product with r exact.
    let (th, tl) = EXP2_64[(n & 63) as usize];
    let (a, ae) = two_prod(th, r);
    let (h, hl) = fast_two_sum(th, a);
    let (h, l) = fast_two_sum(h, hl + ae + th * q + tl * (1.0 + r + q));
    (n >> 6, h, l)
}

/// The largest x with e^x finite, and the smallest with e^x nonzero.
const EXP_MAX: f64 = 709.782712893383973096;
const EXP_MIN: f64 = -745.13321910194110842;

pub fn exp(x: f64) -> Out {
    if is_nan(x) {
        return ok(quiet(x));
    }
    if x > EXP_MAX {
        return (f64::INFINITY, if x.is_infinite() { None } else { Overflow });
    }
    if x < EXP_MIN {
        return (0.0, if x == f64::NEG_INFINITY { None } else { Underflow });
    }
    if fabs_(x) < pow2(-54) {
        return ok(1.0 + x);
    }
    let (k, h, l) = exp_core(x, 0.0);
    let r = scalbn(h + l, k);
    // Windows reports underflow (to `_matherr`) only for a zero result.
    (r, if r == 0.0 { Underflow } else { None })
}

/// e^x - 1, accurate for small x. A NaN comes back unchanged (as from
/// the UCRT, even a signalling one).
pub fn expm1(x: f64) -> Out {
    if is_nan(x) || x == f64::INFINITY {
        return ok(x);
    }
    if x > EXP_MAX {
        return (f64::INFINITY, Overflow);
    }
    if x < -40.0 {
        return ok(-1.0);
    }
    let a = fabs_(x);
    if a < pow2(-54) {
        return ok(x);
    }
    if a <= 0.34657359027997264 {
        let (q, qe) = two_prod(x, x);
        let p = x * x * x
            * (1.0 / 6.0
                + x * (1.0 / 24.0
                    + x * (1.0 / 120.0
                        + x * (1.0 / 720.0
                            + x * (1.0 / 5040.0
                                + x * (1.0 / 40320.0
                                    + x * (1.0 / 362880.0
                                        + x * (1.0 / 3628800.0 + x * (1.0 / 39916800.0 + x * (1.0 / 479001600.0 + x * (1.0 / 6227020800.0 + x * (1.0 / 87178291200.0))))))))))));
        let (h, e) = two_sum(x, 0.5 * q);
        return ok(h + (e + 0.5 * qe + p));
    }
    if x > 700.0 {
        return exp(x);
    }
    let (k, h, l) = exp_core(x, 0.0);
    let (s, sl) = (scalbn(h, k), scalbn(l, k));
    let (a, b) = two_sum(s, -1.0);
    ok(a + (b + sl))
}

// ------------------------------------------------------------------ log ----

/// ln x as a pair, for finite x > 0.
fn log_dd(x: f64) -> (f64, f64) {
    if fabs_(x - 1.0) <= pow2(-7) {
        let f = x - 1.0; // exact
        let (q, qe) = two_prod(f, f);
        let poly = f * f * f
            * (1.0 / 3.0 + f * (-0.25 + f * (0.2 + f * (-1.0 / 6.0 + f * (1.0 / 7.0 + f * (-0.125 + f * (1.0 / 9.0 + f * -0.1)))))));
        let (s, e) = two_sum(f, -0.5 * q);
        return fast_two_sum(s, e - 0.5 * qe + poly);
    }
    let mut b = x.to_bits();
    let mut k = -1023;
    if (b >> 52) & 0x7FF == 0 {
        b = (x * pow2(54)).to_bits();
        k -= 54;
    }
    k += ((b >> 52) & 0x7FF) as i32;
    let m = f64::from_bits((b & ((1 << 52) - 1)) | (1023 << 52));
    let (inv_c, lc_hi, lc_lo) = LOG_TABLE[((b >> 45) & 127) as usize];
    let (p, pe) = two_prod(m, inv_c);
    let (r, rl) = fast_two_sum(p - 1.0, pe);
    let (q, qe) = two_prod(r, r);
    let poly = r * r * r * (1.0 / 3.0 + r * (-0.25 + r * (0.2 + r * (-1.0 / 6.0 + r * (1.0 / 7.0 + r * (-0.125 + r * (1.0 / 9.0)))))));
    let kf = f64::from(k);
    let (s1, e1) = two_sum(kf * LN2_HI, lc_hi);
    let (s2, e2) = two_sum(s1, r);
    let (s3, e3) = two_sum(s2, -0.5 * q);
    let lo = e1 + e2 + e3 + kf * LN2_LO + lc_lo + rl * (1.0 - r) - 0.5 * qe + poly;
    fast_two_sum(s3, lo)
}

/// The checks shared by the logarithms; Some(result) for special cases.
fn log_special(x: f64) -> Option<Out> {
    if is_nan(x) {
        Some(ok(quiet(x)))
    } else if x < 0.0 {
        Some((INVALID, Domain))
    } else if x == 0.0 {
        Some((f64::NEG_INFINITY, Pole))
    } else if x.is_infinite() {
        Some(ok(x))
    } else if x == 1.0 {
        Some(ok(0.0))
    } else {
        Option::None
    }
}

pub fn log(x: f64) -> Out {
    if let Some(r) = log_special(x) {
        return r;
    }
    let (h, l) = log_dd(x);
    ok(h + l)
}

pub fn log10(x: f64) -> Out {
    if let Some(r) = log_special(x) {
        return r;
    }
    let (h, l) = log_dd(x);
    let (p, pl) = dd_mul(h, l, INV_LN10.0, INV_LN10.1);
    ok(p + pl)
}

pub fn log2(x: f64) -> Out {
    if let Some(r) = log_special(x) {
        return r;
    }
    let (h, l) = log_dd(x);
    let (p, pl) = dd_mul(h, l, INV_LN2.0, INV_LN2.1);
    ok(p + pl)
}

/// ln(1 + x), accurate for small x. As the UCRT's: a NaN comes back
/// unchanged, and an argument below -1 gives +NaN.
pub fn log1p(x: f64) -> Out {
    if is_nan(x) {
        return ok(x);
    }
    if x < -1.0 {
        return (f64::NAN, Domain);
    }
    if x == -1.0 {
        return (f64::NEG_INFINITY, Pole);
    }
    if x.is_infinite() {
        return ok(x);
    }
    if fabs_(x) < pow2(-54) {
        return ok(x);
    }
    // 1 + x as a pair, then ln of it with the low part as a correction.
    let (u, ul) = two_sum(1.0, x);
    let (h, l) = log_dd(u);
    ok(h + (l + ul / u))
}

// ------------------------------------------------------------------ pow ----

/// Whether y (finite) is an integer, and if so whether it is odd.
fn int_kind(y: f64) -> Option<bool> {
    if trunc(y) != y {
        return Option::None;
    }
    // Every double of 2^53 or more is even.
    Some(fabs_(y) < 9007199254740992.0 && (y as i64) & 1 != 0)
}

/// x^y. NaNs as the UCRT's: a NaN x comes back quieted (with its sign
/// cleared when y is an odd integer), except that a quiet NaN to the
/// power 0 is 1; then y = 0 or x = 1 give 1, except that 1 to a
/// signalling NaN is that NaN quieted; then a NaN y comes back quieted.
pub fn pow(x: f64, y: f64) -> Out {
    if is_nan(x) {
        if y == 0.0 && !c99::is_snan(x) {
            return ok(1.0);
        }
        let odd = y.is_finite() && int_kind(y) == Some(true);
        return ok(if odd { fabs_(quiet(x)) } else { quiet(x) });
    }
    if y == 0.0 {
        return ok(1.0);
    }
    if is_nan(y) {
        return ok(if x == 1.0 && !c99::is_snan(y) { 1.0 } else { quiet(y) });
    }
    if x == 1.0 {
        return ok(1.0);
    }
    pow_numbers(x, y, true)
}

/// msvcrt.dll's pow: y = 0 or x = 1 give 1 even with NaNs; otherwise the
/// NaN argument comes back unchanged, a positive one first, x's first
/// unless it is the default NaN.
pub fn pow_ms(x: f64, y: f64) -> Out {
    if y == 0.0 || x == 1.0 {
        return ok(1.0);
    }
    if is_nan(x) || is_nan(y) {
        let pos = |v: f64| is_nan(v) && v.to_bits() & SIGN == 0;
        return ok(if pos(x) {
            x
        } else if pos(y) || (is_nan(y) && x.to_bits() == INVALID.to_bits()) {
            y
        } else {
            c99::nan_raw(x, y)
        });
    }
    pow_numbers(x, y, false)
}

/// pow for numbers (no NaNs), x != 1, y != 0. A zero result from finite
/// arguments is an underflow, except that the UCRT (`ucrt`) does not
/// report one when y ln|x| < -1024.
fn pow_numbers(x: f64, y: f64, ucrt: bool) -> Out {
    let kind = if y.is_finite() { int_kind(y) } else { Some(false) };
    let odd = kind == Some(true);
    if x == 0.0 {
        // 0^-inf: the UCRT reports no pole (msvcrt does).
        return if y == f64::NEG_INFINITY && ucrt {
            ok(f64::INFINITY)
        } else if y < 0.0 {
            (if odd { copysign_(f64::INFINITY, x) } else { f64::INFINITY }, Pole)
        } else {
            ok(if odd { x } else { 0.0 })
        };
    }
    if y.is_infinite() {
        let a = fabs_(x);
        return ok(if a == 1.0 {
            1.0
        } else if (a < 1.0) == (y < 0.0) {
            f64::INFINITY
        } else {
            0.0
        });
    }
    if x.is_infinite() {
        let r = if y < 0.0 { 0.0 } else { f64::INFINITY };
        return ok(if x < 0.0 && odd { -r } else { r });
    }
    let negative = x < 0.0;
    if negative && kind.is_none() {
        return (INVALID, Domain);
    }
    let sign = if negative && odd { -1.0 } else { 1.0 };
    let a = fabs_(x);
    if a == 1.0 {
        return ok(sign);
    }
    let tiny = if ucrt { None } else { Underflow };
    if fabs_(y) > pow2(900) {
        // |ln x| >= 2^-53, so |y ln x| > 2^800: certainly out of range.
        return if (a > 1.0) == (y > 0.0) { (sign * f64::INFINITY, Overflow) } else { (sign * 0.0, tiny) };
    }
    let (lh, ll) = log_dd(a);
    let (p, pe) = two_prod(y, lh);
    let (zh, zl) = fast_two_sum(p, pe + y * ll);
    if zh > EXP_MAX + 0.5 {
        return (sign * f64::INFINITY, Overflow);
    }
    if zh < EXP_MIN - 0.5 {
        return (sign * 0.0, if zh < -1024.0 { tiny } else { Underflow });
    }
    let (k, h, l) = exp_core(zh, zl);
    let r = scalbn(h + l, k);
    if r.is_infinite() {
        (sign * r, Overflow)
    } else if r == 0.0 {
        (sign * r, Underflow)
    } else {
        ok(sign * r)
    }
}

// ----------------------------------------------- trigonometric functions ----

/// x = n * pi/2 + (rh + rl) with |rh + rl| <= ~pi/4: (n mod 4, rh, rl).
fn reduce(x: f64) -> (u32, f64, f64) {
    let a = fabs_(x);
    if a <= PIO4.0 {
        return (0, x, 0.0);
    }
    if a < 1647099.0 {
        // n < 2^20: n times each 32-bit part of pi/2 is exact.
        let t = (x * TWO_OVER_PI + MAGIC) - MAGIC;
        let n = t as i64;
        let r1 = x - t * PIO2_1;
        let (r2, e2) = two_sum(r1, -t * PIO2_2);
        let (r3, e3) = two_sum(r2, -t * PIO2_3);
        let (p4, p4e) = two_prod(t, PIO2_4);
        let (r4, e4) = two_sum(r3, -p4);
        let (h, l) = fast_two_sum(r4, e2 + e3 + e4 - p4e);
        return ((n & 3) as u32, h, l);
    }
    reduce_large(x)
}

/// 64 bits of 2/pi starting at bit `i` (1 = the first bit after the point).
fn two_over_pi_bits(i: usize) -> u64 {
    let (q, r) = ((i - 1) / 64, (i - 1) % 64);
    let hi = TWO_OVER_PI_BITS[q] << r;
    if r == 0 { hi } else { hi | (TWO_OVER_PI_BITS[q + 1] >> (64 - r)) }
}

/// Reduction of a huge argument (|x| >= 2^20 pi/2) with the bits of 2/pi:
/// x * 2/pi modulo 4, with 128 bits of fraction.
fn reduce_large(x: f64) -> (u32, f64, f64) {
    let b = x.to_bits();
    let m = (b & ((1 << 52) - 1)) | (1 << 52);
    let e = ((b >> 52) & 0x7FF) as i32 - 1075; // |x| = m * 2^e
    // Bits of 2/pi whose products with m are multiples of 4 do not matter:
    // start the 192-bit window at bit e - 1.
    let s = (e - 1).max(1) as usize;
    let w = [two_over_pi_bits(s), two_over_pi_bits(s + 64), two_over_pi_bits(s + 128)];
    // m * w, 256 bits: (hi, lo) halves of 128 bits.
    let t2 = u128::from(m) * u128::from(w[2]);
    let t1 = u128::from(m) * u128::from(w[1]) + (t2 >> 64);
    let t0 = u128::from(m) * u128::from(w[0]) + (t1 >> 64);
    let lo = ((t1 as u64 as u128) << 64) | (t2 as u64 as u128);
    let hi = t0;
    // The product times 2^-sh is x * 2/pi (mod 4).
    let sh = (s as i32 + 191 - e) as u32;
    let shr = |k: u32| -> u128 {
        match k {
            0 => lo,
            1..=127 => (lo >> k) | (hi << (128 - k)),
            128 => hi,
            _ => hi >> (k - 128),
        }
    };
    let mut n = (shr(sh) & 3) as u32;
    let f = shr(sh - 128); // the top 128 bits of the fraction
    // Fraction in [-1/2, 1/2): (negative, magnitude * 2^-128).
    let (neg, mag) = if f >> 127 != 0 {
        n = (n + 1) & 3;
        (true, f.wrapping_neg())
    } else {
        (false, f)
    };
    let fh = mag as f64;
    let fl = (mag as i128 - fh as u128 as i128) as f64;
    let (fh, fl) = (fh * pow2(-128 + 60) * pow2(-60), fl * pow2(-128 + 60) * pow2(-60));
    let (rh, rl) = dd_mul(fh, fl, PIO2.0, PIO2.1);
    let (rh, rl) = if neg { (-rh, -rl) } else { (rh, rl) };
    if x < 0.0 { ((4 - n) & 3, -rh, -rl) } else { (n, rh, rl) }
}

/// -1/6 as a pair.
const MINUS_SIXTH: (f64, f64) = (-0.16666666666666666, -9.251858538542971e-18);

/// sin(h + l) for |h + l| <= ~pi/4, as a pair. The h^3/6 term, the only
/// large one, is computed exactly.
fn sin_k(h: f64, l: f64) -> (f64, f64) {
    let (z, ze) = two_prod(h, h);
    let (c, ce) = two_prod(z, h);
    let (t, tl) = dd_mul(c, ce + ze * h, MINUS_SIXTH.0, MINUS_SIXTH.1);
    let rest = c
        * z
        * (1.0 / 120.0
            + z * (-1.0 / 5040.0
                + z * (1.0 / 362880.0
                    + z * (-1.0 / 39916800.0
                        + z * (1.0 / 6227020800.0 + z * (-1.0 / 1307674368000.0 + z * (1.0 / 355687428096000.0 + z * (-1.0 / 121645100408832000.0))))))));
    let (s, se) = fast_two_sum(h, t);
    fast_two_sum(s, se + tl + rest + l * (1.0 - 0.5 * z))
}

/// cos(h + l) for |h + l| <= ~pi/4, as a pair. The h^2/2 term is exact.
fn cos_k(h: f64, l: f64) -> (f64, f64) {
    let (z, ze) = two_prod(h, h);
    let (hz, hze) = (0.5 * z, 0.5 * ze);
    let w = 1.0 - hz;
    let c = z
        * z
        * (1.0 / 24.0
            + z * (-1.0 / 720.0
                + z * (1.0 / 40320.0
                    + z * (-1.0 / 3628800.0
                        + z * (1.0 / 479001600.0
                            + z * (-1.0 / 87178291200.0 + z * (1.0 / 20922789888000.0 + z * (-1.0 / 6402373705728000.0 + z * (1.0 / 2432902008176640000.0)))))))));
    fast_two_sum(w, ((1.0 - w) - hz) - hze + (c - h * l))
}

fn trig_special(x: f64) -> Option<Out> {
    if is_nan(x) {
        Some(ok(quiet(x)))
    } else if x.is_infinite() {
        Some((INVALID, Domain))
    } else {
        Option::None
    }
}

pub fn sin(x: f64) -> Out {
    if let Some(r) = trig_special(x) {
        return r;
    }
    if fabs_(x) < pow2(-26) {
        return ok(x);
    }
    let (n, h, l) = reduce(x);
    let (a, b) = match n {
        0 => sin_k(h, l),
        1 => cos_k(h, l),
        2 => {
            let (a, b) = sin_k(h, l);
            (-a, -b)
        }
        _ => {
            let (a, b) = cos_k(h, l);
            (-a, -b)
        }
    };
    ok(a + b)
}

pub fn cos(x: f64) -> Out {
    if let Some(r) = trig_special(x) {
        return r;
    }
    let (n, h, l) = reduce(x);
    let (a, b) = match n {
        0 => cos_k(h, l),
        1 => {
            let (a, b) = sin_k(h, l);
            (-a, -b)
        }
        2 => {
            let (a, b) = cos_k(h, l);
            (-a, -b)
        }
        _ => sin_k(h, l),
    };
    ok(a + b)
}

pub fn tan(x: f64) -> Out {
    if let Some(r) = trig_special(x) {
        return r;
    }
    if fabs_(x) < pow2(-27) {
        return ok(x);
    }
    let (n, h, l) = reduce(x);
    let (s, sl) = sin_k(h, l);
    let (c, cl) = cos_k(h, l);
    let (q, ql) = if n & 1 == 0 { dd_div(s, sl, c, cl) } else { dd_div(-c, -cl, s, sl) };
    ok(q + ql)
}

// ---------------------------------------------- inverse trigonometric ----

/// atan(xh + xl) for 0 <= xh <= 1, as a pair.
fn atan_core(xh: f64, xl: f64) -> (f64, f64) {
    let k = (xh * 16.0 + 0.5) as usize;
    let (t, tl) = if k == 0 {
        (xh, xl)
    } else {
        // t = (x - c) / (1 + x c), |t| <= 1/32.
        let c = k as f64 / 16.0;
        let num = xh - c; // exact
        let (p, pe) = two_prod(xh, c);
        let (d, de) = fast_two_sum(1.0, p);
        dd_div(num, xl, d, de + pe + xl * c)
    };
    let t2 = t * t;
    let p = t * t2 * (-1.0 / 3.0 + t2 * (0.2 + t2 * (-1.0 / 7.0 + t2 * (1.0 / 9.0 + t2 * (-1.0 / 11.0 + t2 * (1.0 / 13.0 + t2 * (-1.0 / 15.0)))))));
    let (ah, al) = ATAN_K16[k];
    let (s, e) = two_sum(ah, t);
    fast_two_sum(s, e + al + tl * (1.0 - t2) + p)
}

/// atan((nh + nl) / (dh + dl)) in [0, pi/2] for nonnegative pairs, not
/// both zero, of moderate size (above 2^-900, below 2^900).
fn angle(nh: f64, nl: f64, dh: f64, dl: f64) -> (f64, f64) {
    if nh <= dh {
        let (q, ql) = dd_div(nh, nl, dh, dl);
        atan_core(q, ql)
    } else {
        let (q, ql) = dd_div(dh, dl, nh, nl);
        let (a, al) = atan_core(q, ql);
        let (s, e) = two_sum(PIO2.0, -a);
        fast_two_sum(s, e + PIO2.1 - al)
    }
}

pub fn atan(x: f64) -> Out {
    if is_nan(x) {
        return ok(quiet(x));
    }
    let a = fabs_(x);
    if a < pow2(-27) {
        return ok(x);
    }
    if a > pow2(60) {
        return ok(copysign_(PIO2.0, x));
    }
    let (h, l) = if a <= 1.0 { atan_core(a, 0.0) } else { angle(a, 0.0, 1.0, 0.0) };
    ok(copysign_(h + l, x))
}

pub fn atan2(y: f64, x: f64) -> Out {
    if is_nan(x) || is_nan(y) {
        return ok(c99::nan_of(x, y));
    }
    let left = x.to_bits() & SIGN != 0; // x < 0 or x = -0
    let (ay, ax) = (fabs_(y), fabs_(x));
    let r = if y == 0.0 {
        if left { PI.0 } else { 0.0 }
    } else if x == 0.0 {
        PIO2.0
    } else if y.is_infinite() {
        if x.is_infinite() {
            if left { 3.0 * PIO4.0 } else { PIO4.0 }
        } else {
            PIO2.0
        }
    } else if x.is_infinite() {
        if left { PI.0 } else { 0.0 }
    } else {
        // Scale so the larger is near 1 (the ratio is unchanged).
        let (_, ey) = frexp(ay);
        let (_, ex) = frexp(ax);
        if ey - ex > 60 {
            PIO2.0
        } else if ex - ey > 60 {
            // atan(ay/ax) ~ ay/ax.
            if left { PI.0 } else { ay / ax }
        } else {
            let k = -ey.max(ex);
            let (n, d) = (scalbn(ay, k), scalbn(ax, k));
            let (h, l) = angle(n, 0.0, d, 0.0);
            if left {
                let (s, e) = two_sum(PI.0, -h);
                s + (e + PI.1 - l)
            } else {
                h + l
            }
        }
    };
    // A tiny result is not reported (as on Windows).
    ok(copysign_(r, y))
}

/// sqrt(1 - x^2) for 0 <= x < 1, as a pair.
fn sqrt_one_minus_square(x: f64) -> (f64, f64) {
    let (p, pe) = two_prod(x, x);
    let (s, se) = two_sum(1.0, -p);
    let se = se - pe;
    let r = sqrt_(s);
    let (q, qe) = two_prod(r, r);
    fast_two_sum(r, ((s - q) - qe + se) / (2.0 * r))
}

pub fn asin(x: f64) -> Out {
    if is_nan(x) {
        return ok(quiet(x));
    }
    let a = fabs_(x);
    if a > 1.0 {
        return (INVALID, Domain);
    }
    if a == 1.0 {
        return ok(copysign_(PIO2.0, x));
    }
    if a < pow2(-26) {
        return ok(x);
    }
    let (r, rl) = sqrt_one_minus_square(a);
    let (h, l) = angle(a, 0.0, r, rl);
    ok(copysign_(h + l, x))
}

pub fn acos(x: f64) -> Out {
    if is_nan(x) {
        return ok(quiet(x));
    }
    let a = fabs_(x);
    if a > 1.0 {
        return (INVALID, Domain);
    }
    if x == 1.0 {
        return ok(0.0);
    }
    if x == -1.0 {
        return ok(PI.0);
    }
    if a < pow2(-57) {
        return ok(PIO2.0);
    }
    let (r, rl) = sqrt_one_minus_square(a);
    let (h, l) = angle(r, rl, a, 0.0);
    if x < 0.0 {
        let (s, e) = two_sum(PI.0, -h);
        ok(s + (e + PI.1 - l))
    } else {
        ok(h + l)
    }
}

// ----------------------------------------------------------- hyperbolic ----

/// 1/6 as a pair.
const SIXTH: (f64, f64) = (0.16666666666666666, 9.251858538542971e-18);

/// (sinh x, cosh x) as pairs for |x| < 1, from their series. The x^3/6 and
/// x^2/2 terms are computed exactly.
fn sinh_cosh_small(x: f64) -> ((f64, f64), (f64, f64)) {
    let (z, ze) = two_prod(x, x);
    let (c, ce) = two_prod(z, x);
    let (t, tl) = dd_mul(c, ce + ze * x, SIXTH.0, SIXTH.1);
    let rest = c
        * z
        * (1.0 / 120.0
            + z * (1.0 / 5040.0
                + z * (1.0 / 362880.0
                    + z * (1.0 / 39916800.0
                        + z * (1.0 / 6227020800.0 + z * (1.0 / 1307674368000.0 + z * (1.0 / 355687428096000.0 + z * (1.0 / 121645100408832000.0))))))));
    let (s, se) = fast_two_sum(x, t);
    let sinh = fast_two_sum(s, se + tl + rest);
    let rest_c = z
        * z
        * (1.0 / 24.0
            + z * (1.0 / 720.0
                + z * (1.0 / 40320.0
                    + z * (1.0 / 3628800.0
                        + z * (1.0 / 479001600.0 + z * (1.0 / 87178291200.0 + z * (1.0 / 20922789888000.0 + z * (1.0 / 6402373705728000.0 + z * (1.0 / 2432902008176640000.0)))))))));
    let (w, we) = fast_two_sum(1.0, 0.5 * z);
    let cosh = fast_two_sum(w, we + 0.5 * ze + rest_c);
    (sinh, cosh)
}

/// (e^a - e^-a, e^a + e^-a) as pairs for 1 <= a < 22.
fn exp_both(a: f64) -> ((f64, f64), (f64, f64)) {
    let (k, h, l) = exp_core(a, 0.0);
    let (eh, el) = (scalbn(h, k), scalbn(l, k));
    let (ih, il) = dd_div(1.0, 0.0, eh, el);
    let (d, de) = fast_two_sum(eh, -ih);
    let (s, se) = fast_two_sum(eh, ih);
    (fast_two_sum(d, de + el - il), fast_two_sum(s, se + el + il))
}

/// e^a / 2 for a >= 22, overflowing only if the result does.
fn half_exp(a: f64) -> Out {
    let (k, h, l) = exp_core(a.min(746.0), 0.0);
    let r = scalbn(h + l, k - 1);
    (r, if r.is_infinite() { Overflow } else { None })
}

pub fn sinh(x: f64) -> Out {
    if is_nan(x) {
        return ok(quiet(x));
    }
    let a = fabs_(x);
    if a < pow2(-27) || x.is_infinite() {
        return ok(x);
    }
    let (r, e) = if a < 1.0 {
        let ((h, l), _) = sinh_cosh_small(a);
        ok(h + l)
    } else if a < 22.0 {
        let ((h, l), _) = exp_both(a);
        ok(0.5 * (h + l))
    } else {
        half_exp(a)
    };
    (copysign_(r, x), e)
}

pub fn cosh(x: f64) -> Out {
    if is_nan(x) {
        return ok(quiet(x));
    }
    let a = fabs_(x);
    if a.is_infinite() {
        return ok(a);
    }
    if a < pow2(-27) {
        return ok(1.0);
    }
    if a < 1.0 {
        let (_, (h, l)) = sinh_cosh_small(a);
        ok(h + l)
    } else if a < 22.0 {
        let (_, (h, l)) = exp_both(a);
        ok(0.5 * (h + l))
    } else {
        half_exp(a)
    }
}

pub fn tanh(x: f64) -> Out {
    if is_nan(x) {
        return ok(quiet(x));
    }
    let a = fabs_(x);
    if a < pow2(-27) {
        return ok(x);
    }
    let r = if a < 22.0 {
        let ((sh, sl), (ch, cl)) = if a < 1.0 { sinh_cosh_small(a) } else { exp_both(a) };
        let (q, ql) = dd_div(sh, sl, ch, cl);
        q + ql
    } else {
        1.0
    };
    ok(copysign_(r, x))
}

// ---------------------------------------------------------------- small ----

pub fn fabs(x: f64) -> f64 {
    fabs_(x)
}

pub fn copysign(x: f64, s: f64) -> f64 {
    copysign_(x, s)
}

/// sqrt(x^2 + y^2) without undue overflow or underflow.
pub fn hypot(x: f64, y: f64) -> Out {
    if x.is_infinite() || y.is_infinite() {
        return ok(f64::INFINITY);
    }
    if is_nan(x) || is_nan(y) {
        return ok(c99::nan_of(x, y));
    }
    let (a, b) = if fabs_(x) >= fabs_(y) { (fabs_(x), fabs_(y)) } else { (fabs_(y), fabs_(x)) };
    if b == 0.0 {
        return ok(a);
    }
    let (_, e) = frexp(a);
    let (sa, sb) = (scalbn(a, -e), scalbn(b, -e));
    let (p, pe) = two_prod(sa, sa);
    let (q, qe) = two_prod(sb, sb);
    let (s, se) = two_sum(p, q);
    let sl = se + pe + qe;
    let r = sqrt_(s);
    let (rr, rre) = two_prod(r, r);
    let r = r + ((s - rr) - rre + sl) / (2.0 * r);
    let v = scalbn(r, e);
    (v, if v.is_infinite() { Overflow } else { None })
}
