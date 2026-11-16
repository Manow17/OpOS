//! The C99 additions to `<math.h>` on doubles (the `long double` forms are
//! the same functions: `long double` is `double` on Windows), and the
//! Microsoft variants of some of them (`_logb`, `_nextafter`, `_scalb`).
//!
//! Special values and errors follow the UCRT (`ucrtbase.dll`), which the
//! host tests compare with. Some of its choices are not what C99 asks for:
//! a NaN argument of most of these functions comes back unchanged even if
//! signalling, `ldexp` and `exp2` report no underflow while `scalbn` does,
//! `ilogb(0)` sets no `errno`, `nan()` ignores its argument, and the
//! integer conversions (`lround`, `llrint`, ...) accept 2^63 and return
//! the "integer indefinite" value for it.

use super::*;

// ------------------------------------------------------------- helpers ----

/// sqrt(h + l) as a pair, for h + l > 0.
pub(super) fn sqrt_dd(h: f64, l: f64) -> (f64, f64) {
    let r = sqrt_(h);
    let (q, qe) = two_prod(r, r);
    fast_two_sum(r, ((h - q) - qe + l) / (2.0 * r))
}

/// ln(1 + h + l) as a pair, for h + l > -1.
pub(super) fn log1p_dd(h: f64, l: f64) -> (f64, f64) {
    let (u, ul) = two_sum(1.0, h);
    let (a, b) = log_dd(u);
    fast_two_sum(a, b + (ul + l) / u)
}

/// (ah + al) + (bh + bl) as a pair.
pub(super) fn dd_add(ah: f64, al: f64, bh: f64, bl: f64) -> (f64, f64) {
    let (s, e) = two_sum(ah, bh);
    fast_two_sum(s, e + al + bl)
}

/// ln 2 as a pair.
pub(super) const LN2: (f64, f64) = (0.6931471805599453, 2.3190468138462996e-17);

/// The binary exponent of a finite nonzero x (x = m * 2^e, 1 <= |m| < 2).
fn exponent(x: f64) -> i32 {
    let b = x.to_bits();
    let e = ((b >> 52) & 0x7FF) as i32;
    if e == 0 {
        // Subnormal: the position of the leading bit.
        let m = b & ((1 << 52) - 1);
        -1011 - m.leading_zeros() as i32
    } else {
        e - 1023
    }
}

/// x = mantissa * 2^exponent with an integer mantissa below 2^53 (x finite,
/// nonzero): (negative, mantissa, exponent).
pub(super) fn parts(x: f64) -> (bool, u64, i32) {
    let b = x.to_bits();
    let e = ((b >> 52) & 0x7FF) as i32;
    let m = b & ((1 << 52) - 1);
    if e == 0 { (b >> 63 != 0, m, -1074) } else { (b >> 63 != 0, m | (1 << 52), e - 1075) }
}

/// As [`parts`] with the mantissa normalized to [2^52, 2^53) (the exponent
/// going below -1074 for subnormals).
fn norm_parts(x: f64) -> (u64, i32) {
    let (_, m, e) = parts(x);
    let lz = m.leading_zeros() as i32 - 11;
    (m << lz, e - lz)
}

/// The NaN an SSE arithmetic instruction gives for operands `a` (first)
/// and `b`, one of them a NaN: `a` if it is a NaN, else `b`, quieted.
pub(super) fn nan_of(a: f64, b: f64) -> f64 {
    quiet(if is_nan(a) { a } else { b })
}

/// `a` if it is a NaN, else `b` (one of them a NaN), unchanged.
pub(super) fn nan_raw(a: f64, b: f64) -> f64 {
    if is_nan(a) { a } else { b }
}

pub(super) fn is_snan(x: f64) -> bool {
    is_nan(x) && x.to_bits() & (1 << 51) == 0
}

/// m * 2^e rounded to nearest (ties to even) to `prec` significant bits,
/// with no bit below 2^lsb_min (the format's smallest subnormal): (q, k)
/// for the value q * 2^k, q <= 2^prec.
pub(super) fn round_bits(m: u128, e: i32, prec: u32, lsb_min: i32) -> (u64, i32) {
    if m == 0 {
        return (0, e);
    }
    let n = 128 - m.leading_zeros();
    let mut shift = n as i32 - prec as i32;
    if e + shift < lsb_min {
        shift = lsb_min - e;
    }
    if shift <= 0 {
        return (m as u64, e);
    }
    let s = shift as u32;
    if s > 128 {
        return (0, e + shift);
    }
    let (q, rest) = if s == 128 { (0, m) } else { (m >> s, m & ((1u128 << s) - 1)) };
    let half = 1u128 << (s - 1);
    let up = rest > half || (rest == half && q & 1 != 0);
    ((q + u128::from(up)) as u64, e + shift)
}

// ------------------------------------------------------------------ exp2 ----

/// 2^x.
pub fn exp2(x: f64) -> Out {
    if is_nan(x) {
        return ok(quiet(x));
    }
    if x >= 1024.0 {
        return (f64::INFINITY, if x.is_infinite() { None } else { Overflow });
    }
    if x < -1100.0 {
        return ok(0.0);
    }
    let n = rint(x);
    let r = x - n; // exact, |r| <= 1/2
    if r == 0.0 {
        return ok(scalbn(1.0, n as i32));
    }
    // e^(r ln 2), with r ln 2 as a pair.
    let (p, pe) = two_prod(r, LN2.0);
    let (h, l) = fast_two_sum(p, pe + r * LN2.1);
    let (k, eh, el) = exp_core(h, l);
    ok(scalbn(eh + el, k + n as i32))
}

// ------------------------------------------------------------------ cbrt ----

/// The cube root, correctly rounded (to within 2^-100 before rounding).
pub fn cbrt(x: f64) -> f64 {
    if x == 0.0 || !x.is_finite() {
        return x;
    }
    let (m, e) = frexp(fabs_(x));
    // |x| = m * 2^(3q + r): the root of m * 2^r (in [0.5, 4)) times 2^q.
    let q = e.div_euclid(3);
    let m = m * pow2(e.rem_euclid(3));
    // A first guess from the exponent bits divided by three (within 7%),
    // then Newton's iteration, each step squaring the relative error.
    let mut y = f64::from_bits(m.to_bits() / 3 + (682 << 52));
    for _ in 0..4 {
        y -= (y * y * y - m) / (3.0 * y * y);
    }
    // A last step with the residual y^3 - m computed exactly.
    let (s, se) = two_prod(y, y);
    let (c, ce) = two_prod(s, y);
    let res = (c - m) + ce + se * y;
    let y = y - res / (3.0 * s);
    copysign_(scalbn(y, q), x)
}

// ----------------------------------------------- inverse hyperbolic ----

pub fn asinh(x: f64) -> Out {
    if is_nan(x) || x.is_infinite() {
        return ok(x);
    }
    let a = fabs_(x);
    if a < pow2(-26) {
        return ok(x);
    }
    let r = if a > pow2(28) {
        // ln(2a)
        let (h, l) = log_dd(a);
        let (s, e) = two_sum(h, LN2.0);
        s + (e + l + LN2.1)
    } else {
        // ln(a + sqrt(a^2 + 1)) = log1p(a + a^2 / (1 + sqrt(1 + a^2)))
        let (q, qe) = two_prod(a, a);
        let (s, se) = two_sum(1.0, q);
        let (r, rl) = sqrt_dd(s, se + qe);
        let (d, dl) = two_sum(1.0, r);
        let (f, fl) = dd_div(q, qe, d, dl + rl);
        let (v, vl) = two_sum(a, f);
        let (h, l) = log1p_dd(v, vl + fl);
        h + l
    };
    ok(copysign_(r, x))
}

pub fn acosh(x: f64) -> Out {
    if is_nan(x) {
        return ok(x);
    }
    if x < 1.0 {
        return (f64::NAN, Domain);
    }
    if x == 1.0 || x.is_infinite() {
        return ok(if x == 1.0 { 0.0 } else { x });
    }
    if x > pow2(28) {
        let (h, l) = log_dd(x);
        let (s, e) = two_sum(h, LN2.0);
        return ok(s + (e + l + LN2.1));
    }
    if x < 2.0 {
        // log1p(t + sqrt(2t + t^2)) with t = x - 1 (exact).
        let t = x - 1.0;
        let (q, qe) = two_prod(t, t);
        let (s, se) = two_sum(2.0 * t, q);
        let (r, rl) = sqrt_dd(s, se + qe);
        let (v, vl) = two_sum(t, r);
        let (h, l) = log1p_dd(v, vl + rl);
        return ok(h + l);
    }
    // ln(x + sqrt(x^2 - 1))
    let (q, qe) = two_prod(x, x);
    let (s, se) = fast_two_sum(q, -1.0);
    let (r, rl) = sqrt_dd(s, se + qe);
    let (v, vl) = two_sum(x, r);
    let (h, l) = log_dd(v);
    ok(h + (l + (vl + rl) / v))
}

pub fn atanh(x: f64) -> Out {
    if is_nan(x) {
        return ok(x);
    }
    let a = fabs_(x);
    if a > 1.0 {
        return (f64::NAN, Domain);
    }
    if a == 1.0 {
        return (copysign_(f64::INFINITY, x), Pole);
    }
    if a < pow2(-28) {
        return ok(x);
    }
    // log1p(2a / (1 - a)) / 2
    let (d, dl) = two_sum(1.0, -a);
    let (q, ql) = dd_div(2.0 * a, 0.0, d, dl);
    let (h, l) = log1p_dd(q, ql);
    ok(copysign_(0.5 * (h + l), x))
}

// ------------------------------------------------- remainder, remquo ----

/// The IEEE remainder x - n*y, n the integer nearest x/y (ties to even),
/// with the low 31 bits of n carrying the sign of x/y. As the UCRT's
/// `remquo`, the comparison that rounds n is with |y| * 0.5 as a double
/// (rounded for a subnormal y with an odd last bit), and an exact
/// division is not rounded.
pub fn remquo(x: f64, y: f64) -> (f64, i32, MathError) {
    remquo_with(x, y, Some(fabs_(y) * 0.5))
}

/// `remquo` with the rounding comparison against `half` if given, else
/// exact.
pub(super) fn remquo_with(x: f64, y: f64, half: Option<f64>) -> (f64, i32, MathError) {
    if is_nan(x) || is_nan(y) {
        return (nan_raw(x, y), 0, None);
    }
    if y == 0.0 || x.is_infinite() {
        return (f64::NAN, 0, Domain);
    }
    if y.is_infinite() || x == 0.0 {
        return (x, 0, None);
    }
    let negq = (x < 0.0) != (y < 0.0);
    let (ax, ay) = (fabs_(x), fabs_(y));
    let signed = |n: u64| -> i32 {
        let n = (n & 0x7FFF_FFFF) as i32;
        if negq { -n } else { n }
    };
    if ax < ay {
        // n is 0 or 1.
        let more_than_half = match half {
            Some(h) => ax > h,
            Option::None => if ax > pow2(1022) { ax > 0.5 * ay } else { 2.0 * ax > ay },
        };
        return if more_than_half { (copysign_(ay - ax, -x), signed(1), None) } else { (x, 0, None) };
    }
    // Long division on the integer mantissas (as fmod), keeping n's bits.
    let (mut m, mut e) = norm_parts(ax);
    let (my, ey) = norm_parts(ay);
    let mut q: u64 = 0;
    while e > ey {
        if m >= my {
            m -= my;
            q |= 1;
        }
        m <<= 1;
        q <<= 1;
        e -= 1;
    }
    if m >= my {
        m -= my;
        q |= 1;
    }
    // m * 2^ey is now x mod y; round the quotient to nearest.
    let mut neg = x < 0.0;
    let mut r = scalbn(m as f64, ey);
    let up = match half {
        Some(h) => r != 0.0 && (r > h || (r == h && q & 1 != 0)),
        Option::None => 2 * m > my || (2 * m == my && q & 1 != 0),
    };
    if up {
        r = ay - r;
        q = q.wrapping_add(1);
        neg = !neg;
    }
    (if neg { -r } else { r }, signed(q), None)
}

/// The UCRT's `remainder`, whose NaN handling differs from `remquo`'s: an
/// infinite x is a domain error whatever y is (a NaN with x's sign); if
/// either argument is a
/// signalling NaN, the result is y's bits with 0x7FF0000000000001 set, a
/// domain error; otherwise a quiet NaN comes back unchanged, y's first.
pub fn remainder(x: f64, y: f64) -> Out {
    if x.is_infinite() {
        return (copysign_(f64::NAN, x), Domain);
    }
    if is_snan(x) || is_snan(y) {
        return (f64::from_bits(y.to_bits() | 0x7FF0_0000_0000_0001), Domain);
    }
    if is_nan(x) || is_nan(y) {
        return ok(nan_raw(y, x));
    }
    let (r, _, e) = remquo_with(x, y, Option::None);
    (r, e)
}

/// `remainderl`, which handles NaNs as `remquo` does (x's first,
/// unchanged).
pub fn remainderl(x: f64, y: f64) -> Out {
    let (r, _, e) = remquo_with(x, y, Option::None);
    (r, e)
}

/// `log2l`: the UCRT's long double form (unlike its `log2`) returns a NaN
/// argument unchanged and +NaN for a negative one.
pub fn log2l(x: f64) -> Out {
    if is_nan(x) {
        return ok(x);
    }
    match log2(x) {
        (_, Domain) => (f64::NAN, Domain),
        r => r,
    }
}

// ------------------------------------------------------------------- fma ----

/// x * y + z exactly, rounded once to `prec` bits (the smallest subnormal
/// being 2^lsb_min), for finite nonzero x, y and finite z.
pub(super) fn fma_round(x: f64, y: f64, z: f64, prec: u32, lsb_min: i32) -> f64 {
    let (nx, mx, ex) = parts(x);
    let (ny, my, ey) = parts(y);
    let p = u128::from(mx) * u128::from(my);
    let ep = ex + ey;
    let np = nx != ny;
    let (neg, s, l) = if z == 0.0 {
        (np, p, ep)
    } else {
        let (nz, mz, ez) = parts(z);
        let mz = u128::from(mz);
        // A 128-bit window whose bit 125 is the larger operand's leading
        // bit; bits shifted out below it only matter as a sticky bit (when
        // they are shifted out, the operands are too far apart to cancel).
        let top = |m: u128, e: i32| e + (127 - m.leading_zeros() as i32);
        let l = top(p, ep).max(top(mz, ez)) - 125;
        let align = |m: u128, e: i32| -> u128 {
            let sh = e - l;
            if sh >= 0 {
                m << sh
            } else if -sh >= 128 {
                1
            } else {
                let s = (-sh) as u32;
                (m >> s) | u128::from(m & ((1u128 << s) - 1) != 0)
            }
        };
        let (a, b) = (align(p, ep), align(mz, ez));
        if np == nz {
            (np, a + b, l)
        } else if a >= b {
            (np, a - b, l)
        } else {
            (nz, b - a, l)
        }
    };
    if s == 0 {
        return 0.0;
    }
    let (q, k) = round_bits(s, l, prec, lsb_min);
    let v = scalbn(q as f64, k);
    if neg { -v } else { v }
}

/// The NaN and infinity rules of the UCRT's fused multiply-add: the first
/// NaN of y, x and z (in that order), quieted; 0 * inf and inf - inf give
/// the default NaN unless z is a NaN. None for finite nonzero x, y and
/// finite z.
pub(super) fn fma_special(x: f64, y: f64, z: f64) -> Option<f64> {
    if let Some(&n) = [y, x, z].iter().find(|v| is_nan(**v)) {
        return Some(quiet(n));
    }
    if x.is_infinite() || y.is_infinite() || x == 0.0 || y == 0.0 {
        return Some(x * y + z);
    }
    if z.is_infinite() {
        return Some(z);
    }
    Option::None
}

/// x * y + z with one rounding.
pub fn fma(x: f64, y: f64, z: f64) -> f64 {
    fma_special(x, y, z).unwrap_or_else(|| fma_round(x, y, z, 53, -1074))
}

// ------------------------------------------------- neighbours, exponents ----

/// The next double after x toward y; ERANGE when the result is infinite
/// (from a finite x), subnormal or zero (from a nonzero x).
pub fn nextafter(x: f64, y: f64) -> Out {
    if is_nan(x) || is_nan(y) {
        return ok(if is_nan(x) { x } else { y });
    }
    if x == y {
        return ok(y);
    }
    let r = if x == 0.0 {
        copysign_(f64::from_bits(1), y)
    } else {
        let b = x.to_bits();
        f64::from_bits(if (x < y) == (x > 0.0) { b + 1 } else { b - 1 })
    };
    if r.is_infinite() {
        (r, Overflow)
    } else if fabs_(r) < pow2(-1022) {
        (r, Underflow)
    } else {
        ok(r)
    }
}

/// msvcrt.dll's `_nextafter`: equal bits come back as they are, other NaNs
/// quieted (its C runtime reports them as domain errors), and a zero x
/// steps to the smallest subnormal toward y, negative unless y > 0 (so
/// even toward the other zero); a result that is subnormal or zero is
/// reported to `_matherr` only (Underflow).
pub fn nextafter_ms(x: f64, y: f64) -> Out {
    if x.to_bits() == y.to_bits() {
        return ok(y);
    }
    if is_nan(x) || is_nan(y) {
        return ok(nan_of(x, y));
    }
    if x == 0.0 {
        return (f64::from_bits(if y > 0.0 { 1 } else { SIGN | 1 }), Underflow);
    }
    nextafter(x, y)
}

/// The exponent of x as an int: FP_ILOGB0 (INT_MIN) for 0, INT_MAX for
/// infinities and NaNs; no errors (the UCRT sets no errno).
pub fn ilogb(x: f64) -> i32 {
    if x == 0.0 {
        i32::MIN
    } else if !x.is_finite() {
        i32::MAX
    } else {
        exponent(x)
    }
}

/// The exponent of x as a double: -inf (pole) for 0, +inf for infinities.
pub fn logb(x: f64) -> Out {
    if is_nan(x) {
        return ok(x);
    }
    if x == 0.0 {
        return (f64::NEG_INFINITY, Pole);
    }
    if x.is_infinite() {
        return ok(f64::INFINITY);
    }
    ok(f64::from(exponent(x)))
}

/// `_logb`: as [`logb`], but -inf for -inf and NaNs quieted; msvcrt also
/// reports a NaN argument as a domain error.
pub fn logb_ms(x: f64, msvcrt: bool) -> Out {
    if is_nan(x) {
        return (quiet(x), if msvcrt { Domain } else { None });
    }
    if x == f64::NEG_INFINITY {
        return ok(x);
    }
    logb(x)
}

/// x * 2^n, reporting overflow and underflow to zero (but not subnormal
/// results) as range errors, as the UCRT's `scalbn` does.
pub fn scalbn_err(x: f64, n: i64) -> Out {
    if is_nan(x) {
        return ok(x);
    }
    let r = scalbn(x, n.clamp(-5000, 5000) as i32);
    if r.is_infinite() && x.is_finite() {
        (r, Overflow)
    } else if r == 0.0 && x != 0.0 {
        (r, Underflow)
    } else {
        ok(r)
    }
}

/// `_scalb` and `_scalbf` work on the fields of the number: the biased
/// exponent E plus n. A new exponent of 1 or more is exact; exactly 0
/// keeps the fraction field as it is (dropping the leading bit); below 0
/// the mantissa is shifted right by 1 - E, truncating. A subnormal x is
/// scaled exactly for n > 0, and for n < 0 its fraction is shifted right
/// by 1 - n. Overflow is a range error, underflow not reported. The
/// format has `frac_bits` fraction bits and `exp_bits` exponent bits.
fn scalb_fields(b: u64, n: i64, frac_bits: u32, exp_bits: u32) -> (u64, MathError) {
    let sign = b & (1 << (frac_bits + exp_bits));
    let emax = (1i64 << exp_bits) - 1;
    let e = ((b >> frac_bits) as i64) & emax;
    let f = b & ((1 << frac_bits) - 1);
    let n = n.clamp(-100_000, 100_000);
    if n == 0 {
        return (b, None);
    }
    if e == 0 {
        if n < 0 {
            let s = 1 - n;
            return (sign | if s >= 64 { 0 } else { f >> s }, None);
        }
        // Normalize, then scale as a normal number.
        let lz = i64::from(f.leading_zeros()) - (63 - i64::from(frac_bits));
        let k = 1 - lz + n;
        let f = (f << lz) & ((1 << frac_bits) - 1);
        if k >= emax {
            return (sign | ((emax as u64) << frac_bits), Overflow);
        }
        return (sign | if k >= 1 { ((k as u64) << frac_bits) | f } else { (f | (1 << frac_bits)) >> (1 - k) }, None);
    }
    let m = f | (1 << frac_bits);
    let k = e + n;
    let r = if k >= emax {
        return (sign | ((emax as u64) << frac_bits), Overflow);
    } else if k >= 1 {
        ((k as u64) << frac_bits) | f
    } else if k == 0 {
        f
    } else {
        let s = 1 - k;
        if s >= 64 { 0 } else { m >> s }
    };
    (sign | r, None)
}

/// `_scalb`: x * 2^n by [`scalb_fields`].
pub fn scalb_ms(x: f64, n: i64) -> Out {
    if is_nan(x) || x == 0.0 || x.is_infinite() {
        return ok(if is_nan(x) { quiet(x) } else { x });
    }
    let (b, e) = scalb_fields(x.to_bits(), n, 52, 11);
    (f64::from_bits(b), e)
}

/// `_scalbf`: as [`scalb_ms`] for a float; a NaN is a domain error. The
/// sum of the exponent and n wraps at 2^31 (so n near INT_MAX scales
/// down).
pub fn scalb_msf(x: f32, n: i64) -> (f32, MathError) {
    if x.is_nan() {
        return (f32::from_bits(x.to_bits() | 0x0040_0000), Domain);
    }
    if x == 0.0 || x.is_infinite() {
        return (x, None);
    }
    let e = i64::from((x.to_bits() >> 23) & 0xFF);
    let n = if e + n >= 1 << 31 { n - (1 << 31) } else { n };
    let (b, e) = scalb_fields(u64::from(x.to_bits()), n, 23, 8);
    (f32::from_bits(b as u32), e)
}

// ------------------------------------------------- differences, extrema ----

/// The positive difference; a NaN argument comes back unchanged (x's
/// first).
pub fn fdim(x: f64, y: f64) -> f64 {
    if is_nan(x) || is_nan(y) {
        nan_raw(x, y)
    } else if x > y {
        x - y
    } else {
        0.0
    }
}

/// The larger of x and y, ignoring a NaN (y, unchanged, if both are); +0
/// is larger than -0.
pub fn fmax(x: f64, y: f64) -> f64 {
    match (is_nan(x), is_nan(y)) {
        (true, _) => y,
        (false, true) => x,
        _ if x == y => if x.to_bits() & SIGN == 0 { x } else { y },
        _ => if x > y { x } else { y },
    }
}

/// The smaller of x and y, as [`fmax`]; -0 is smaller than +0.
pub fn fmin(x: f64, y: f64) -> f64 {
    match (is_nan(x), is_nan(y)) {
        (true, _) => y,
        (false, true) => x,
        _ if x == y => if x.to_bits() & SIGN != 0 { x } else { y },
        _ => if x < y { x } else { y },
    }
}

/// `nan(tag)`: the UCRT ignores the tag.
pub fn nan() -> f64 {
    f64::NAN
}

// ------------------------------------------------- integer conversions ----

/// lround, llround, lrint, llrint and their float forms: x rounded to an
/// integer (`even`: ties to even, else away from zero) that must lie in
/// [-2^(bits-1), 2^(bits-1)); a domain error with 0 otherwise. The UCRT's
/// 64-bit forms and its float forms (`inclusive_top`) also take exactly
/// 2^(bits-1) and return the "integer indefinite" -2^(bits-1) for it.
pub fn to_integer(x: f64, even: bool, bits: u32, inclusive_top: bool) -> (i64, MathError) {
    if is_nan(x) {
        return (0, Domain);
    }
    let r = if even { rint(x) } else { round(x) };
    let limit = pow2(bits as i32 - 1);
    let in_range = r >= -limit && (r < limit || (inclusive_top && r == limit));
    if !in_range {
        return (0, Domain);
    }
    // 2^(bits-1) itself, where accepted, converts to the minimum.
    if r == limit {
        return (if bits == 32 { i64::from(i32::MIN) } else { i64::MIN }, None);
    }
    (r as i64, None)
}

// ------------------------------------------------------- classification ----

/// `_dclass`: FP_NAN (2), FP_INFINITE (1), FP_ZERO (0), FP_SUBNORMAL (-2)
/// or FP_NORMAL (-1).
pub fn classify(x: f64) -> i16 {
    match x.to_bits() & !SIGN {
        0 => 0,
        b if b > 0x7FF0_0000_0000_0000 => 2,
        0x7FF0_0000_0000_0000 => 1,
        b if b < 0x0010_0000_0000_0000 => -2,
        _ => -1,
    }
}

/// `_dpcomp`: _FP_LT (1), _FP_EQ (2) or _FP_GT (4), 0 if unordered.
pub fn compare(x: f64, y: f64) -> i32 {
    if x < y {
        1
    } else if x == y {
        2
    } else if x > y {
        4
    } else {
        0
    }
}

/// `_fpclass`: _FPCLASS_SNAN (1), QNAN (2), NINF (4), NN (8), ND (16), NZ
/// (32), PZ (64), PD (128), PN (256), PINF (512).
pub fn fpclass(x: f64) -> i32 {
    let neg = x.to_bits() & SIGN != 0;
    let pick = |n: i32, p: i32| if neg { n } else { p };
    match classify(x) {
        2 => if x.to_bits() & (1 << 51) != 0 { 2 } else { 1 },
        1 => pick(4, 512),
        0 => pick(32, 64),
        -2 => pick(16, 128),
        _ => pick(8, 256),
    }
}
