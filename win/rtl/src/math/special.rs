//! The error function and the gamma function, carried in double-double
//! arithmetic like the rest of the library.
//!
//! erf: the series erf x = 2/sqrt(pi) e^(-x^2) sum 2^n x^(2n+1) / (2n+1)!!
//! (positive terms, no cancellation) below 1.5; above, erfc from the
//! even part of Laplace's continued fraction, erfc x = e^(-x^2)/sqrt(pi)
//! x / (x^2 + 1/2 - (1*2/4) / (x^2 + 5/2 - (3*4/4) / (x^2 + 9/2 - ...))),
//! evaluated from the bottom at a depth that grows as 1/x^2.
//!
//! lgamma: the Taylor series of lgamma(2 + z) for |z| <= 1/2 (its
//! coefficients are (-1)^k (zeta(k) - 1) / k), reached from (0, 10) by
//! the recurrence Gamma(x + 1) = x Gamma(x); Stirling's series above 10;
//! the reflection formula Gamma(x) Gamma(1 - x) = pi / sin(pi x) below 0.
//! tgamma: the same pieces without the logarithm where the product is
//! short, else e^lgamma.

use super::c99::{dd_add, log1p_dd};
use super::*;

// ------------------------------------------------------------------ erf ----

/// e^-(zh + zl) as (k, h, l): 2^k (h + l).
fn exp_neg(zh: f64, zl: f64) -> (i32, f64, f64) {
    exp_core(-zh, -zl)
}

/// erf x for 0 < x < 1.5 as a pair, from the positive series.
fn erf_series(x: f64) -> (f64, f64) {
    let (z, ze) = two_prod(x, x);
    let (z2, z2e) = (2.0 * z, 2.0 * ze);
    // term_n = term_(n-1) * 2x^2 / (2n + 1)
    let (mut th, mut tl) = (x, 0.0);
    let (mut sh, mut sl) = (x, 0.0);
    let mut n = 1.0;
    loop {
        let (ph, pl) = dd_mul(th, tl, z2, z2e);
        let d = 2.0 * n + 1.0;
        let q = ph / d;
        let (qp, qpe) = two_prod(q, d);
        let r = (((ph - qp) - qpe) + pl) / d;
        let (h, l) = fast_two_sum(q, r);
        th = h;
        tl = l;
        let (s, e) = two_sum(sh, th);
        let (a, b) = fast_two_sum(s, e + sl + tl);
        sh = a;
        sl = b;
        if th < sh * pow2(-75) {
            break;
        }
        n += 1.0;
    }
    let (k, eh, el) = exp_neg(z, ze);
    let (eh, el) = (scalbn(eh, k), scalbn(el, k));
    let (ph, pl) = dd_mul(sh, sl, eh, el);
    dd_mul(ph, pl, TWO_OVER_SQRT_PI.0, TWO_OVER_SQRT_PI.1)
}

/// erfc x for x >= 1.5 as 2^k (h + l), from the continued fraction.
fn erfc_fraction(x: f64) -> (i32, f64, f64) {
    let (z, ze) = two_prod(x, x);
    let depth = (200.0 / z) as i32 + 10;
    // t = c_j / (z + (4j + 1)/2 - t), j = depth .. 1, c_j = (2j-1)(2j)/4
    let (mut th, mut tl) = (0.0, 0.0);
    for j in (1..=depth).rev() {
        let j = f64::from(j);
        let (dh, dl) = dd_add(z, ze, (4.0 * j + 1.0) * 0.5, 0.0);
        let (dh, dl) = dd_add(dh, dl, -th, -tl);
        let c = (2.0 * j - 1.0) * (2.0 * j) * 0.25;
        let (h, l) = dd_div(c, 0.0, dh, dl);
        th = h;
        tl = l;
    }
    let (dh, dl) = dd_add(z, ze, 0.5, 0.0);
    let (dh, dl) = dd_add(dh, dl, -th, -tl);
    let (fh, fl) = dd_div(x, 0.0, dh, dl);
    let (fh, fl) = dd_mul(fh, fl, INV_SQRT_PI.0, INV_SQRT_PI.1);
    let (k, eh, el) = exp_neg(z, ze);
    let (h, l) = dd_mul(eh, el, fh, fl);
    (k, h, l)
}

pub fn erf(x: f64) -> Out {
    if is_nan(x) {
        return ok(x);
    }
    let a = fabs_(x);
    let r = if a < pow2(-28) {
        // 2x/sqrt(pi), the x^3 term being below half an ulp.
        if a < pow2(-1000) {
            a * TWO_OVER_SQRT_PI.0
        } else {
            let (p, pe) = two_prod(a, TWO_OVER_SQRT_PI.0);
            p + (pe + a * TWO_OVER_SQRT_PI.1)
        }
    } else if a < 1.5 {
        let (h, l) = erf_series(a);
        h + l
    } else if a < 6.0 {
        let (k, h, l) = erfc_fraction(a);
        let (s, e) = two_sum(1.0, -scalbn(h, k));
        s + (e - scalbn(l, k))
    } else {
        1.0
    };
    ok(copysign_(r, x))
}

pub fn erfc(x: f64) -> Out {
    if is_nan(x) {
        return ok(x);
    }
    let a = fabs_(x);
    if a < pow2(-56) {
        return ok(1.0);
    }
    if x < 0.0 {
        let r = if a < 1.5 {
            let (h, l) = erf_series(a);
            let (s, e) = two_sum(1.0, h);
            s + (e + l)
        } else if a < 6.0 {
            let (k, h, l) = erfc_fraction(a);
            let (s, e) = two_sum(2.0, -scalbn(h, k));
            s + (e - scalbn(l, k))
        } else {
            2.0
        };
        return ok(r);
    }
    if a < 1.5 {
        let (h, l) = erf_series(a);
        let (s, e) = two_sum(1.0, -h);
        return ok(s + (e - l));
    }
    // The UCRT reports underflow from this cutoff on (not where the result
    // first rounds to zero, a little earlier), and not for infinity.
    if a >= 27.254 {
        return (0.0, if a.is_infinite() { None } else { Underflow });
    }
    let (k, h, l) = erfc_fraction(a);
    ok(scalbn(h + l, k))
}

// --------------------------------------------------------------- lgamma ----

/// lgamma(2 + z) for |z| <= 1/2 as a pair.
fn lgamma2(z: f64) -> (f64, f64) {
    let n = LGAMMA2.len();
    let (mut h, mut l) = LGAMMA2[n - 1];
    for &(ch, cl) in LGAMMA2[..n - 1].iter().rev() {
        let (ph, pl) = dd_mul(h, l, z, 0.0);
        let (s, e) = dd_add(ph, pl, ch, cl);
        h = s;
        l = e;
    }
    dd_mul(h, l, z, 0.0)
}

/// Stirling's series for lgamma x, x >= 10, as a pair:
/// (x - 1/2) ln x - x + ln(2 pi)/2 + sum B_2k / (2k (2k-1) x^(2k-1)).
fn stirling(x: f64) -> (f64, f64) {
    let (lh, ll) = log_dd(x);
    // (x - 1/2) ln x - x, scaled down for huge x so the products cannot
    // overflow before the result does.
    let big = x > pow2(900);
    let s = if big { pow2(-60) } else { 1.0 };
    // x - 1/2 as a pair (exact below 2^52).
    let (ah, al) = if x < pow2(52) { (x - 0.5, 0.0) } else { (x, -0.5) };
    let (ph, pl) = dd_mul(ah * s, al * s, lh, ll);
    let (mh, ml) = dd_add(ph, pl, -x * s, 0.0);
    if big {
        return (mh * pow2(60), ml * pow2(60));
    }
    let (mut h, mut l) = dd_add(mh, ml, HALF_LN_2PI.0, HALF_LN_2PI.1);
    if x < pow2(60) {
        // sum of c_k / x^(2k-1) by Horner in 1/x^2.
        let (ih, il) = dd_div(1.0, 0.0, x, 0.0);
        let (wh, wl) = dd_mul(ih, il, ih, il);
        let k = if x > 1e8 { 3 } else { STIRLING.len() };
        let (mut sh, mut sl) = STIRLING[k - 1];
        for &(ch, cl) in STIRLING[..k - 1].iter().rev() {
            let (a, b) = dd_mul(sh, sl, wh, wl);
            let (a, b) = dd_add(a, b, ch, cl);
            sh = a;
            sl = b;
        }
        let (a, b) = dd_mul(sh, sl, ih, il);
        let (c, d) = dd_add(h, l, a, b);
        h = c;
        l = d;
    }
    (h, l)
}

/// ln|Gamma x| for 0 < |x| < 1/2 as a pair:
/// lgamma(2 + x) - ln(1 + x) - ln|x|.
fn lgamma_small(x: f64) -> (f64, f64) {
    let (gh, gl) = lgamma2(x);
    let (ph, pl) = log1p_dd(x, 0.0);
    let (lh, ll) = log_dd(fabs_(x));
    let (a, b) = dd_add(gh, gl, -ph, -pl);
    dd_add(a, b, -lh, -ll)
}

/// ln|Gamma x| for x > 0 as a pair.
fn lgamma_pos(x: f64) -> (f64, f64) {
    if x >= 10.0 {
        return stirling(x);
    }
    if x < 0.5 {
        return lgamma_small(x);
    }
    if x < 1.5 {
        // lgamma(2 + z) - ln(1 + z), z = x - 1
        let z = x - 1.0;
        let (gh, gl) = lgamma2(z);
        let (ph, pl) = log1p_dd(z, 0.0);
        return dd_add(gh, gl, -ph, -pl);
    }
    // x = y + n with y in [1.5, 2.5): ln((x-1)(x-2)...(x-n)) + lgamma(y)
    let mut y = x;
    let (mut ph, mut pl) = (1.0, 0.0);
    while y >= 2.5 {
        y -= 1.0;
        let (a, b) = dd_mul(ph, pl, y, 0.0);
        ph = a;
        pl = b;
    }
    let (gh, gl) = lgamma2(y - 2.0);
    if ph == 1.0 {
        return (gh, gl);
    }
    let (lh, ll) = log_dd(ph);
    let (lh, ll) = fast_two_sum(lh, ll + pl / ph);
    dd_add(lh, ll, gh, gl)
}

/// |sin(pi x)| as a pair to about 2^-100, for x not an integer (the
/// gamma functions need it near their zeros and poles, where the terms of
/// the reflection formula cancel): the Taylor series of sin or cos of
/// u = pi t, |u| <= pi/4, in the nested form 1 - u^2/(k(k+1)) (1 - ...),
/// all in double-double.
fn sinpi_abs(x: f64) -> (f64, f64) {
    let r = fabs_(x - rint(x)); // exact, in (0, 1/2]
    let (t, sine) = if r <= 0.25 { (r, true) } else { (0.5 - r, false) };
    let (p, pe) = two_prod(t, PI.0);
    let (uh, ul) = fast_two_sum(p, pe + t * PI.1);
    let (wh, wl) = dd_mul(uh, ul, uh, ul);
    let (mut sh, mut sl) = (1.0, 0.0);
    for k in (1..=14).rev() {
        let k = f64::from(k);
        let d = if sine { (2.0 * k) * (2.0 * k + 1.0) } else { (2.0 * k - 1.0) * (2.0 * k) };
        let (ph, pl) = dd_mul(wh, wl, sh, sl);
        let (qh, ql) = dd_div(ph, pl, d, 0.0);
        let (a, b) = dd_add(1.0, 0.0, -qh, -ql);
        sh = a;
        sl = b;
    }
    if sine { dd_mul(uh, ul, sh, sl) } else { (sh, sl) }
}

/// ln|Gamma x| for x < 0, not an integer, as a pair:
/// ln(pi / |x sin(pi x)|) - lgamma(-x).
fn lgamma_neg(x: f64) -> (f64, f64) {
    let a = -x;
    let (sh, sl) = sinpi_abs(x);
    let (dh, dl) = dd_mul(sh, sl, a, 0.0);
    let (qh, ql) = dd_div(PI.0, PI.1, dh, dl);
    let (lh, ll) = log_dd(qh);
    let (lh, ll) = fast_two_sum(lh, ll + ql / qh);
    let (gh, gl) = lgamma_pos(a);
    dd_add(lh, ll, -gh, -gl)
}

/// The largest x with lgamma(x) finite.
const LGAMMA_MAX: f64 = 2.5563755491847538e305;

pub fn lgamma(x: f64) -> Out {
    if is_nan(x) {
        return ok(x);
    }
    if x.is_infinite() {
        return ok(f64::INFINITY);
    }
    if x <= 0.0 && rint(x) == x {
        return (f64::INFINITY, Pole);
    }
    if x > LGAMMA_MAX {
        return (f64::INFINITY, Overflow);
    }
    if x == 1.0 || x == 2.0 {
        return ok(0.0);
    }
    let (h, l) = if x > 0.0 {
        lgamma_pos(x)
    } else if x > -0.5 {
        lgamma_small(x)
    } else {
        lgamma_neg(x)
    };
    let r = h + l;
    (r, if r.is_infinite() { Overflow } else { None })
}

// --------------------------------------------------------------- tgamma ----

/// The largest x with Gamma(x) finite.
const TGAMMA_MAX: f64 = 171.62437695630272;

/// Gamma(x) for -1/2 < x <= TGAMMA_MAX, |x| >= 2^-1020, as 2^k (h + l).
fn tgamma_pos(x: f64) -> (i32, f64, f64) {
    if x >= 12.0 {
        let (h, l) = stirling(x);
        return exp_core(h, l);
    }
    let lg = |gh: f64, gl: f64| -> (f64, f64) {
        let (k, eh, el) = exp_core(gh, gl);
        (scalbn(eh, k), scalbn(el, k))
    };
    if x < 0.5 {
        // Gamma(1 + x) / x, lgamma(1 + x) = lgamma(2 + x) - ln(1 + x)
        let (gh, gl) = lgamma2(x);
        let (ph, pl) = log1p_dd(x, 0.0);
        let (s, e) = dd_add(gh, gl, -ph, -pl);
        let (eh, el) = lg(s, e);
        let (h, l) = dd_div(eh, el, x, 0.0);
        return (0, h, l);
    }
    if x < 1.5 {
        let z = x - 1.0;
        let (gh, gl) = lgamma2(z);
        let (ph, pl) = log1p_dd(z, 0.0);
        let (s, e) = dd_add(gh, gl, -ph, -pl);
        let (h, l) = lg(s, e);
        return (0, h, l);
    }
    // (x-1)(x-2)...(x-n) Gamma(y), y = x - n in [1.5, 2.5) (exact).
    let mut y = x;
    let (mut ph, mut pl) = (1.0, 0.0);
    while y >= 2.5 {
        y -= 1.0;
        let (a, b) = dd_mul(ph, pl, y, 0.0);
        ph = a;
        pl = b;
    }
    let (gh, gl) = lgamma2(y - 2.0);
    let (eh, el) = lg(gh, gl);
    let (h, l) = dd_mul(eh, el, ph, pl);
    (0, h, l)
}

pub fn tgamma(x: f64) -> Out {
    if is_nan(x) {
        return ok(x);
    }
    if x == f64::INFINITY {
        return ok(x);
    }
    if x == 0.0 {
        return (copysign_(f64::INFINITY, x), Pole);
    }
    if x < 0.0 && rint(x) == x {
        return (f64::NAN, Domain);
    }
    if x > TGAMMA_MAX {
        return (f64::INFINITY, Overflow);
    }
    if x < -174.0 {
        // The UCRT's cutoff: +0 and a range error (the results between
        // -174 and about -184 would be subnormals).
        return (0.0, Underflow);
    }
    if x > -0.5 {
        if fabs_(x) < pow2(-1020) {
            // 1/x overflows exactly when Gamma does.
            let r = 1.0 / x;
            return (r, if r.is_infinite() { Overflow } else { None });
        }
        let (k, h, l) = tgamma_pos(x);
        return ok(scalbn(h + l, k));
    }
    // Gamma(x) = -pi / (x sin(pi x) Gamma(-x)); the sign of sin(pi x) is
    // that of (-1)^floor(x), and Gamma(-x) > 0.
    let a = -x;
    let f = floor(x);
    let neg = f - 2.0 * floor(0.5 * f) != 0.0;
    let (sh, sl) = sinpi_abs(x);
    let (dh, dl) = dd_mul(sh, sl, a, 0.0);
    let (qh, ql) = dd_div(PI.0, PI.1, dh, dl);
    let (k, h, l) = if a <= 165.0 {
        let (k, gh, gl) = tgamma_pos(a);
        let (h, l) = dd_div(qh, ql, gh, gl);
        (-k, h, l)
    } else {
        // e^(ln(pi / |x sin(pi x)|) - lgamma(-x))
        let (lh, ll) = log_dd(qh);
        let (lh, ll) = fast_two_sum(lh, ll + ql / qh);
        let (gh, gl) = lgamma_pos(a);
        let (eh, el) = dd_add(lh, ll, -gh, -gl);
        if eh < -746.0 {
            return (0.0, Underflow);
        }
        exp_core(eh, el)
    };
    let r = scalbn(h + l, k);
    let r = if neg { -r } else { r };
    (r, if r == 0.0 { Underflow } else { None })
}
