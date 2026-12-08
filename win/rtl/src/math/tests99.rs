//! Differential tests of the C99 functions and the float forms against the
//! host's `ucrtbase.dll` (and `msvcrt.dll` where it has the function):
//! results bit for bit and `errno` at special arguments (zeros, infinities,
//! quiet and signalling NaNs with payloads, subnormals, the edges of each
//! function's range), and accuracy over random arguments.
//!
//! Accuracy policy (as in tests.rs): where the UCRT is exact or correctly
//! rounded, OpOS must match it bit for bit; elsewhere OpOS is (nearly)
//! correctly rounded, so the bound is the UCRT's own error: at most the
//! stated number of units in the last place apart, and identical in all
//! but the stated fraction of cases.

use super::*;
use std::fmt::Write;

const EDOM: i32 = 33;
const ERANGE: i32 = 34;

/// The errno a C99-style function sets: EDOM for domain errors, ERANGE for
/// the others.
fn errno_of(e: MathError) -> i32 {
    match e {
        MathError::None => 0,
        MathError::Domain => EDOM,
        _ => ERANGE,
    }
}

/// The errno function `name` of `dll` sets for `e`: as [`errno_of`],
/// except that the functions that report underflow to `_matherr` leave
/// errno alone for it (as the crate's C runtime wrappers do).
fn errno_for(dll: &str, name: &str, e: MathError) -> i32 {
    let quiet_underflow = ["exp", "expf", "ldexp"].contains(&name) || (dll == "msvcrt.dll" && (name.starts_with("_nextafter") || name == "pow"));
    if e == MathError::Underflow && quiet_underflow { 0 } else { errno_of(e) }
}

/// msvcrt.dll reports a NaN argument that gives a NaN result as a domain
/// error (most functions; not `_hypot`).
fn msvcrt_nan(dll: &str, name: &str, nan_arg: bool, (v, e): Out) -> Out {
    if dll == "msvcrt.dll" && nan_arg && v.is_nan() && !name.starts_with("_hypot") { (v, MathError::Domain) } else { (v, e) }
}

/// Calls `f` with the runtime's errno cleared; returns its result and the
/// errno it left.
fn with_errno<T>(dll: &str, f: impl FnOnce() -> T) -> (T, i32) {
    let p = crate::host::errno(dll);
    // SAFETY: the calling thread's errno.
    unsafe { *p = 0 };
    let r = f();
    // SAFETY: as above.
    (r, unsafe { *p })
}

fn func<F: Copy>(dll: &str, name: &str) -> F {
    // SAFETY: each caller names the function's real C signature.
    unsafe { crate::host::func(dll, name) }
}

pub(super) struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    pub fn uniform(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * ((self.next() >> 11) as f64 / (1u64 << 53) as f64)
    }
    /// Random sign and magnitude 2^e for e uniform in [lo, hi).
    pub fn log_uniform(&mut self, lo: i32, hi: i32) -> f64 {
        let e = lo + (self.next() % (hi - lo) as u64) as i32;
        let m = 1.0 + (self.next() >> 12) as f64 / (1u64 << 52) as f64;
        let v = scalbn(m, e);
        if self.next() & 1 == 0 { v } else { -v }
    }
}

fn d(b: u64) -> f64 {
    f64::from_bits(b)
}

/// Special doubles: signed zeros, subnormals, normals at the edges,
/// infinities, quiet and signalling NaNs of both signs with payloads.
fn special_doubles() -> Vec<f64> {
    let mut v = vec![
        0.0,
        -0.0,
        d(1),
        d(0x8000_0000_0000_0001),
        d(0x000F_FFFF_FFFF_FFFF),
        d(0x0008_0000_0000_0000),
        f64::MIN_POSITIVE,
        -f64::MIN_POSITIVE,
        f64::MAX,
        -f64::MAX,
        f64::INFINITY,
        f64::NEG_INFINITY,
        d(0x7FF8_0000_0000_0000),
        d(0xFFF8_0000_0000_0000),
        d(0x7FF8_0000_0000_1234),
        d(0xFFF8_0000_0000_5678),
        d(0x7FF0_0000_0000_0001),
        d(0xFFF4_0000_0000_0000),
        1e-300,
        -1e-300,
        1e300,
        -1e300,
        pow2(-1022) * 3.0,
        pow2(-30),
        -pow2(-30),
        pow2(-60),
        pow2(52),
        pow2(52) + 0.5,
        pow2(53),
        pow2(63),
        -pow2(63),
        pow2(64),
        2147483647.5,
        -2147483648.5,
        2147483648.0,
        4294967296.0,
        0.1,
        -0.1,
        0.49999999999999994,
    ];
    for k in -12..=12 {
        v.push(f64::from(k) * 0.5);
    }
    for x in [6.0, 10.0, 25.0, 27.0, 27.25, 28.0, 30.0, 100.0, 170.5, 171.5, 171.7, 172.0, 180.5, 200.0, 709.0, 710.0, 745.0, 1000.0, 1023.0, 1024.0, 1074.0, 1075.0, 1076.0, 1e10, 2.6e305] {
        v.push(x);
        v.push(-x);
    }
    for x in [1.0 - pow2(-53), 1.0 + pow2(-52), 2.0 - pow2(-52), 2.0 + pow2(-51), 0.9999, 1.0001] {
        v.push(x);
        v.push(-x);
    }
    v
}

fn special_floats() -> Vec<f32> {
    let f = f32::from_bits;
    let mut v = vec![
        0.0,
        -0.0,
        f(1),
        f(0x8000_0001),
        f(0x007F_FFFF),
        f32::MIN_POSITIVE,
        f32::MAX,
        -f32::MAX,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f(0x7FC0_0000),
        f(0xFFC0_0000),
        f(0x7FC0_1234),
        f(0x7F80_0001),
        f(0xFF80_1000),
        1e-30,
        1e30,
        -1e30,
        2147483648.0,
        -2147483648.0,
        9.223372e18,
        -9.223372e18,
        1.8446744e19,
        16777216.0,
        8388608.5,
    ];
    for k in -12..=12 {
        v.push(k as f32 * 0.5);
    }
    for x in [6.0f32, 10.0, 9.0, 9.5, 10.5, 15.0, 30.0, 34.0, 35.0, 35.1, 36.0, 40.0, 88.0, 88.8, 89.0, 104.0, 128.0, 149.0, 150.0, 151.0, 1e10] {
        v.push(x);
        v.push(-x);
    }
    v
}

/// Distance in representable doubles (0 if both are NaN).
fn ulps(a: f64, b: f64) -> u64 {
    if a.is_nan() && b.is_nan() {
        return 0;
    }
    let key = |x: f64| -> i64 {
        let b = x.to_bits() as i64;
        if b < 0 { i64::MIN - b } else { b }
    };
    key(a).abs_diff(key(b))
}

fn ulpsf(a: f32, b: f32) -> u64 {
    if a.is_nan() && b.is_nan() {
        return 0;
    }
    let key = |x: f32| -> i64 {
        let b = i64::from(x.to_bits() as i32);
        if b < 0 { i64::from(i32::MIN) - b } else { b }
    };
    key(a).abs_diff(key(b))
}

/// Mismatches collected by a test, reported together (the first few of
/// each function).
#[derive(Default)]
struct Report(Vec<(String, usize, Vec<String>)>);

impl Report {
    fn add(&mut self, key: &str, s: String) {
        if let Some(e) = self.0.iter_mut().find(|e| e.0 == key) {
            e.1 += 1;
            if e.2.len() < 6 {
                e.2.push(s);
            }
        } else {
            self.0.push((key.to_string(), 1, vec![s]));
        }
    }
    fn finish(self, what: &str) {
        if !self.0.is_empty() {
            let total: usize = self.0.iter().map(|e| e.1).sum();
            let mut msg = format!("{what}: {total} mismatches\n");
            for (k, n, v) in &self.0 {
                let _ = writeln!(msg, " {k}: {n}");
                for s in v {
                    let _ = writeln!(msg, "   {s}");
                }
            }
            panic!("{msg}");
        }
    }
}

type H1 = unsafe extern "C" fn(f64) -> f64;
type H2 = unsafe extern "C" fn(f64, f64) -> f64;
type H1f = unsafe extern "C" fn(f32) -> f32;
type H2f = unsafe extern "C" fn(f32, f32) -> f32;

/// The units in the last place a function may differ from the UCRT at a
/// special argument where both results are numbers: 0 for the exact
/// functions, the UCRT's own error bound for those it rounds less well
/// than OpOS (see the accuracy tests), else 1.
fn tolerance(name: &str) -> u64 {
    const EXACT: &[&str] = &[
        "rint", "nearbyint", "round", "trunc", "floor", "ceil", "logb", "_logb", "remainder", "nextafter", "_nextafter", "nexttoward", "fdim", "fmax", "fmin", "copysign", "_copysign", "fmod", "sqrt", "_chgsign",
    ];
    const LOOSE: &[&str] = &["erf", "erfc", "lgamma", "tgamma"];
    let base = name.strip_suffix('l').filter(|b| EXACT.contains(b) || LOOSE.contains(b)).or_else(|| name.strip_suffix('f')).unwrap_or(name);
    if EXACT.contains(&base) || EXACT.contains(&name) {
        0
    } else if LOOSE.contains(&base) || LOOSE.contains(&name) {
        2
    } else {
        1
    }
}

/// Whether a result and errno match the runtime's: the same bits, or
/// numbers within the function's tolerance, and the same errno.
fn same(name: &str, t: f64, te: i32, o: f64, oe: i32) -> bool {
    te == oe && (t.to_bits() == o.to_bits() || (!t.is_nan() && !o.is_nan() && ulps(t, o) <= tolerance(name)))
}

fn samef(name: &str, t: f32, te: i32, o: f32, oe: i32) -> bool {
    te == oe && (t.to_bits() == o.to_bits() || (!t.is_nan() && !o.is_nan() && ulpsf(t, o) <= tolerance(name)))
}

/// Bits and errno of a unary double function at every special argument.
fn special1(rep: &mut Report, dll: &str, name: &str, ours: impl Fn(f64) -> Out, xs: &[f64]) {
    let h: H1 = func(dll, name);
    for &x in xs {
        // SAFETY: a plain math function.
        let (t, te) = with_errno(dll, || unsafe { h(x) });
        let (o, oe) = msvcrt_nan(dll, name, x.is_nan(), ours(x));
        let oe = errno_for(dll, name, oe);
        if !same(name, t, te, o, oe) {
            rep.add(name, format!("{dll} {name}({x:e} {:#018x}): Windows {t:e} {:#018x} errno {te}, ours {o:e} {:#018x} errno {oe}", x.to_bits(), t.to_bits(), o.to_bits()));
        }
    }
}

fn special2(rep: &mut Report, dll: &str, name: &str, ours: impl Fn(f64, f64) -> Out, xs: &[f64]) {
    let h: H2 = func(dll, name);
    for &x in xs {
        for &y in xs {
            // SAFETY: a plain math function.
            let (t, te) = with_errno(dll, || unsafe { h(x, y) });
            // msvcrt's _nextafter returns equal bits before looking at NaNs.
            let nan_arg = (x.is_nan() || y.is_nan()) && !(name == "_nextafter" && x.to_bits() == y.to_bits());
            let (o, oe) = msvcrt_nan(dll, name, nan_arg, ours(x, y));
            let oe = errno_for(dll, name, oe);
            if !same(name, t, te, o, oe) {
                rep.add(name, format!("{dll} {name}({x:e} {:#x}, {y:e} {:#x}): Windows {t:e} {:#018x} errno {te}, ours {o:e} {:#018x} errno {oe}", x.to_bits(), y.to_bits(), t.to_bits(), o.to_bits()));
            }
        }
    }
}

fn special1f(rep: &mut Report, dll: &str, name: &str, ours: impl Fn(f32) -> OutF, xs: &[f32]) {
    let h: H1f = func(dll, name);
    for &x in xs {
        // SAFETY: a plain math function.
        let (t, te) = with_errno(dll, || unsafe { h(x) });
        let (o, oe) = ours(x);
        let oe = errno_for(dll, name, msvcrt_nan(dll, name, x.is_nan(), (f64::from(o), oe)).1);
        if !samef(name, t, te, o, oe) {
            rep.add(name, format!("{dll} {name}({x:e} {:#010x}): Windows {t:e} {:#010x} errno {te}, ours {o:e} {:#010x} errno {oe}", x.to_bits(), t.to_bits(), o.to_bits()));
        }
    }
}

fn special2f(rep: &mut Report, dll: &str, name: &str, ours: impl Fn(f32, f32) -> OutF, xs: &[f32]) {
    let h: H2f = func(dll, name);
    for &x in xs {
        for &y in xs {
            // SAFETY: a plain math function.
            let (t, te) = with_errno(dll, || unsafe { h(x, y) });
            let (o, oe) = ours(x, y);
            let oe = errno_for(dll, name, msvcrt_nan(dll, name, x.is_nan() || y.is_nan(), (f64::from(o), oe)).1);
            if !samef(name, t, te, o, oe) {
                rep.add(name, format!("{dll} {name}({x:e} {:#x}, {y:e} {:#x}): Windows {t:e} {:#010x} errno {te}, ours {o:e} {:#010x} errno {oe}", x.to_bits(), y.to_bits(), t.to_bits(), o.to_bits()));
            }
        }
    }
}

/// Every few special doubles, with the NaNs and some ordinary numbers.
fn few_doubles() -> Vec<f64> {
    let mut v: Vec<f64> = special_doubles().into_iter().step_by(3).collect();
    v.extend([d(0x7FF0_0000_0000_0001), d(0xFFF4_0000_0000_0000), d(0x7FF8_0000_0000_0000), d(0xFFF8_0000_0000_5678), 1.5, -2.5, 3.0, 7.0, 0.3]);
    v.extend([0.0, -0.0, 1.0, -1.0, f64::INFINITY, f64::NEG_INFINITY, f64::MAX, -f64::MAX, d(1), d(0x8000_0000_0000_0001), f64::MIN_POSITIVE, -0.5, 2.0, d(0xFFF8_0000_0000_0000)]);
    v
}

fn few_floats() -> Vec<f32> {
    let mut v: Vec<f32> = special_floats().into_iter().step_by(2).collect();
    v.extend([f32::from_bits(0x7F80_0001), f32::from_bits(0xFF80_1000), f32::from_bits(0x7FC0_0000), f32::from_bits(0xFFC0_1234), 1.5, -2.5, 3.0, 7.0, 0.3]);
    v.extend([0.0f32, -0.0, 1.0, -1.0, f32::INFINITY, f32::NEG_INFINITY, f32::MAX, -f32::MAX, f32::from_bits(1), f32::from_bits(0x8000_0001), f32::MIN_POSITIVE, -0.5, 2.0, f32::from_bits(0xFFC0_0000)]);
    v
}

fn plain(f: fn(f64) -> f64) -> impl Fn(f64) -> Out {
    move |x| (f(x), MathError::None)
}

fn plain2(f: fn(f64, f64) -> f64) -> impl Fn(f64, f64) -> Out {
    move |x, y| (f(x, y), MathError::None)
}

fn plainf(f: fn(f32) -> f32) -> impl Fn(f32) -> OutF {
    move |x| (f(x), MathError::None)
}

fn plain2f(f: fn(f32, f32) -> f32) -> impl Fn(f32, f32) -> OutF {
    move |x, y| (f(x, y), MathError::None)
}

/// The C89 functions both runtimes have, with errno.
#[test]
fn c89_special_values_match() {
    let xs = special_doubles();
    let few = few_doubles();
    let mut rep = Report::default();
    for dll in ["ucrtbase.dll", "msvcrt.dll"] {
        for (name, f) in [
            ("sin", sin as fn(f64) -> Out),
            ("cos", cos),
            ("tan", tan),
            ("asin", asin),
            ("acos", acos),
            ("atan", atan),
            ("sinh", sinh),
            ("cosh", cosh),
            ("tanh", tanh),
            ("exp", exp),
            ("log", log),
            ("log10", log10),
            ("sqrt", sqrt),
        ] {
            special1(&mut rep, dll, name, f, &xs);
        }
        let fabs_ms: fn(f64) -> f64 = if dll == "msvcrt.dll" { |x| if x.is_nan() { x } else { fabs(x) } } else { fabs };
        for (name, f) in [("floor", floor as fn(f64) -> f64), ("ceil", ceil), ("fabs", fabs_ms)] {
            special1(&mut rep, dll, name, plain(f), &xs);
        }
        special2(&mut rep, dll, "atan2", atan2, &few);
        special2(&mut rep, dll, "pow", if dll == "msvcrt.dll" { pow_ms } else { pow }, &few);
        special2(&mut rep, dll, "fmod", if dll == "msvcrt.dll" { fmod } else { fmod_ucrt }, &few);
        special2(&mut rep, dll, "_hypot", hypot, &few);
    }
    rep.finish("C89 special values");
}

#[test]
fn c99_special_values_match_ucrt() {
    let xs = special_doubles();
    let mut rep = Report::default();
    let u = "ucrtbase.dll";
    for (name, f) in [
        ("exp2", exp2 as fn(f64) -> Out),
        ("expm1", expm1),
        ("log2", log2),
        ("log1p", log1p),
        ("acosh", acosh),
        ("asinh", asinh),
        ("atanh", atanh),
        ("erf", erf),
        ("erfc", erfc),
        ("lgamma", lgamma),
        ("tgamma", tgamma),
        ("logb", logb),
    ] {
        special1(&mut rep, u, name, f, &xs);
    }
    special1(&mut rep, u, "_logb", |x| logb_ms(x, false), &xs);
    for (name, f) in [("cbrt", cbrt as fn(f64) -> f64), ("rint", rint), ("nearbyint", rint), ("round", round), ("trunc", trunc), ("floor", floor), ("ceil", ceil)] {
        special1(&mut rep, u, name, plain(f), &xs);
    }
    let few = few_doubles();
    special2(&mut rep, u, "remainder", remainder, &few);
    special2(&mut rep, u, "nextafter", nextafter, &few);
    special2(&mut rep, u, "_nextafter", nextafter, &few);
    special2(&mut rep, u, "nexttoward", nextafter, &few);
    for (name, f) in [("fdim", fdim as fn(f64, f64) -> f64), ("fmax", fmax), ("fmin", fmin), ("copysign", copysign)] {
        special2(&mut rep, u, name, plain2(f), &few);
    }
    // The long double forms are the same functions.
    for (name, f) in [("exp2l", exp2 as fn(f64) -> Out), ("expm1l", expm1), ("log2l", log2l), ("log1pl", log1p), ("acoshl", acosh), ("asinhl", asinh), ("atanhl", atanh), ("erfl", erf), ("erfcl", erfc), ("lgammal", lgamma), ("tgammal", tgamma), ("logbl", logb)] {
        special1(&mut rep, u, name, f, &xs);
    }
    for (name, f) in [("cbrtl", cbrt as fn(f64) -> f64), ("rintl", rint), ("nearbyintl", rint), ("roundl", round), ("truncl", trunc)] {
        special1(&mut rep, u, name, plain(f), &xs);
    }
    for (name, f) in [("fdiml", fdim as fn(f64, f64) -> f64), ("fmaxl", fmax), ("fminl", fmin), ("copysignl", copysign)] {
        special2(&mut rep, u, name, plain2(f), &few);
    }
    special2(&mut rep, u, "remainderl", remainderl, &few);
    special2(&mut rep, u, "nextafterl", nextafter, &few);
    special2(&mut rep, u, "nexttowardl", nextafter, &few);
    rep.finish("C99 special values");
}

#[test]
fn float_special_values_match_ucrt() {
    let xs = special_floats();
    let mut rep = Report::default();
    let u = "ucrtbase.dll";
    for (name, f) in [
        ("sinf", sinf as fn(f32) -> OutF),
        ("cosf", cosf),
        ("tanf", tanf),
        ("asinf", asinf),
        ("acosf", acosf),
        ("atanf", atanf),
        ("sinhf", sinhf),
        ("coshf", coshf),
        ("tanhf", tanhf),
        ("expf", expf),
        ("expm1f", expm1f),
        ("exp2f", exp2f),
        ("logf", logf),
        ("log10f", log10f),
        ("log2f", log2f),
        ("log1pf", log1pf),
        ("sqrtf", sqrtf),
        ("asinhf", asinhf),
        ("acoshf", acoshf),
        ("atanhf", atanhf),
        ("erff", erff),
        ("erfcf", erfcf),
        ("lgammaf", lgammaf),
        ("tgammaf", tgammaf),
        ("logbf", logbf),
    ] {
        special1f(&mut rep, u, name, f, &xs);
    }
    special1f(&mut rep, u, "_logbf", |x| logb_msf(x, false), &xs);
    for (name, f) in [("cbrtf", cbrtf as fn(f32) -> f32), ("floorf", floorf), ("ceilf", ceilf), ("truncf", truncf), ("roundf", roundf), ("rintf", rintf), ("nearbyintf", rintf), ("_chgsignf", |x: f32| -x)] {
        special1f(&mut rep, u, name, plainf(f), &xs);
    }
    let few = few_floats();
    special2f(&mut rep, u, "powf", powf, &few);
    special2f(&mut rep, u, "atan2f", atan2f, &few);
    special2f(&mut rep, u, "_hypotf", hypotf, &few);
    special2f(&mut rep, u, "fmodf", |x, y| fmodf(x, y), &few);
    special2f(&mut rep, u, "remainderf", remainderf, &few);
    special2f(&mut rep, u, "nextafterf", |x, y| nextafterf(x, y), &few);
    special2f(&mut rep, u, "_nextafterf", |x, y| nextafterf(x, y), &few);
    for (name, f) in [("fdimf", fdimf as fn(f32, f32) -> f32), ("fmaxf", fmaxf), ("fminf", fminf), ("copysignf", |x: f32, y: f32| x.copysign(y)), ("_copysignf", |x: f32, y: f32| x.copysign(y))] {
        special2f(&mut rep, u, name, plain2f(f), &few);
    }
    rep.finish("float special values");
}

/// The functions with integer arguments or results, at special values and
/// around the edges of the integer ranges.
#[test]
fn integer_functions_match_ucrt() {
    let u = "ucrtbase.dll";
    let mut rep = Report::default();
    let mut xs = special_doubles();
    for e in [31, 32, 62, 63, 64] {
        let p = pow2(e);
        for k in -3..=3 {
            for x in [p, -p] {
                let b = x.to_bits() as i64 + k;
                xs.push(f64::from_bits(b as u64));
            }
        }
        for x in [p - 0.5, p + 0.5, -p - 0.5, -p + 0.5, p - 1.0, -p - 1.0, p - 1.5, -p + 1.5] {
            xs.push(x);
        }
    }
    let l: unsafe extern "C" fn(f64) -> i32 = func(u, "lround");
    let ll: unsafe extern "C" fn(f64) -> i64 = func(u, "llround");
    let r: unsafe extern "C" fn(f64) -> i32 = func(u, "lrint");
    let rr: unsafe extern "C" fn(f64) -> i64 = func(u, "llrint");
    let ilb: unsafe extern "C" fn(f64) -> i32 = func(u, "ilogb");
    for &x in &xs {
        // SAFETY: plain calls.
        let got = [
            with_errno(u, || i64::from(unsafe { l(x) })),
            with_errno(u, || unsafe { ll(x) }),
            with_errno(u, || i64::from(unsafe { r(x) })),
            with_errno(u, || unsafe { rr(x) }),
            with_errno(u, || i64::from(unsafe { ilb(x) })),
        ];
        let ours = [to_integer(x, false, 32, false), to_integer(x, false, 64, true), to_integer(x, true, 32, false), to_integer(x, true, 64, true), (i64::from(ilogb(x)), MathError::None)];
        for (i, name) in ["lround", "llround", "lrint", "llrint", "ilogb"].iter().enumerate() {
            let (o, oe) = ours[i];
            if got[i] != (o, errno_of(oe)) {
                rep.add(name, format!("{name}({x:e} {:#x}): Windows {:?}, ours ({o}, {})", x.to_bits(), got[i], errno_of(oe)));
            }
        }
    }
    let mut fs = special_floats();
    for e in [31, 32, 62, 63, 64] {
        let p = 2f32.powi(e);
        for k in -3..=3 {
            for x in [p, -p] {
                fs.push(f32::from_bits((x.to_bits() as i32 + k) as u32));
            }
        }
    }
    let lf: unsafe extern "C" fn(f32) -> i32 = func(u, "lroundf");
    let llf: unsafe extern "C" fn(f32) -> i64 = func(u, "llroundf");
    let rf: unsafe extern "C" fn(f32) -> i32 = func(u, "lrintf");
    let rrf: unsafe extern "C" fn(f32) -> i64 = func(u, "llrintf");
    let ilbf: unsafe extern "C" fn(f32) -> i32 = func(u, "ilogbf");
    for &x in &fs {
        let xd = f64::from(x);
        // SAFETY: plain calls.
        let got = [
            with_errno(u, || i64::from(unsafe { lf(x) })),
            with_errno(u, || unsafe { llf(x) }),
            with_errno(u, || i64::from(unsafe { rf(x) })),
            with_errno(u, || unsafe { rrf(x) }),
            with_errno(u, || i64::from(unsafe { ilbf(x) })),
        ];
        let ours = [to_integer(xd, false, 32, true), to_integer(xd, false, 64, true), to_integer(xd, true, 32, true), to_integer(xd, true, 64, true), (i64::from(ilogbf(x)), MathError::None)];
        for (i, name) in ["lroundf", "llroundf", "lrintf", "llrintf", "ilogbf"].iter().enumerate() {
            let (o, oe) = ours[i];
            if got[i] != (o, errno_of(oe)) {
                rep.add(name, format!("{name}({x:e} {:#x}): Windows {:?}, ours ({o}, {})", x.to_bits(), got[i], errno_of(oe)));
            }
        }
    }
    // scalbn, scalbln (long is 32 bits), ldexp, _scalb and the float forms.
    let sn: unsafe extern "C" fn(f64, i32) -> f64 = func(u, "scalbn");
    let sln: unsafe extern "C" fn(f64, i32) -> f64 = func(u, "scalbln");
    let sb: unsafe extern "C" fn(f64, i32) -> f64 = func(u, "_scalb");
    let ldx: unsafe extern "C" fn(f64, i32) -> f64 = func(u, "ldexp");
    let snf: unsafe extern "C" fn(f32, i32) -> f32 = func(u, "scalbnf");
    let sbf: unsafe extern "C" fn(f32, i32) -> f32 = func(u, "_scalbf");
    let ns = [i32::MIN, -100_000, -2200, -1100, -1080, -1075, -1074, -1060, -1023, -200, -150, -149, -140, -127, -1, 0, 1, 127, 128, 1023, 1024, 2100, 100_000, i32::MAX];
    let mut sx = special_doubles();
    let mut rng = Rng(0x0123_4567_89AB_CDEF);
    for _ in 0..300 {
        sx.push(rng.log_uniform(-1074, 1024));
    }
    for &x in &sx {
        for &n in &ns {
            // SAFETY: plain calls.
            let checks = [
                ("scalbn", with_errno(u, || unsafe { sn(x, n) }), scalbn_err(x, i64::from(n))),
                ("scalbln", with_errno(u, || unsafe { sln(x, n) }), scalbn_err(x, i64::from(n))),
                ("_scalb", with_errno(u, || unsafe { sb(x, n) }), scalb_ms(x, i64::from(n))),
                ("ldexp", with_errno(u, || unsafe { ldx(x, n) }), ldexp(x, n)),
            ];
            for (name, (t, te), (o, oe)) in checks {
                if t.to_bits() != o.to_bits() || te != errno_for(u, name, oe) {
                    rep.add(name, format!("{name}({x:e} {:#x}, {n}): Windows {:#x} errno {te}, ours {:#x} errno {}", x.to_bits(), t.to_bits(), o.to_bits(), errno_of(oe)));
                }
            }
            let xf = x as f32;
            // SAFETY: plain calls.
            let checks = [("scalbnf", with_errno(u, || unsafe { snf(xf, n) }), scalbnf(xf, i64::from(n))), ("_scalbf", with_errno(u, || unsafe { sbf(xf, n) }), scalb_msf(xf, i64::from(n)))];
            for (name, (t, te), (o, oe)) in checks {
                if t.to_bits() != o.to_bits() || te != errno_of(oe) {
                    rep.add(name, format!("{name}({xf:e} {:#x}, {n}): Windows {:#x} errno {te}, ours {:#x} errno {}", xf.to_bits(), t.to_bits(), o.to_bits(), errno_of(oe)));
                }
            }
        }
    }
    // remquo's quotient.
    let rq: unsafe extern "C" fn(f64, f64, *mut i32) -> f64 = func(u, "remquo");
    let rqf: unsafe extern "C" fn(f32, f32, *mut i32) -> f32 = func(u, "remquof");
    let mut pairs: Vec<(f64, f64)> = Vec::new();
    for &x in special_doubles().iter().step_by(2) {
        for &y in special_doubles().iter().step_by(3) {
            pairs.push((x, y));
        }
    }
    for _ in 0..20000 {
        let x = rng.log_uniform(-1074, 1024);
        let y = if rng.next() & 1 == 0 { rng.log_uniform(-1074, 1024) } else { x * rng.uniform(-1e-12, 1e-12) };
        pairs.push((x, y));
        pairs.push((rng.uniform(-100.0, 100.0), rng.uniform(-3.0, 3.0)));
    }
    for &(x, y) in &pairs {
        let mut q = 12345;
        // SAFETY: a valid out pointer.
        let (t, te) = with_errno(u, || unsafe { rq(x, y, &mut q) });
        let (o, oq, oe) = remquo(x, y);
        if t.to_bits() != o.to_bits() || te != errno_of(oe) || q != oq {
            rep.add("remquo", format!("remquo({x:e} {:#x}, {y:e} {:#x}): Windows {:#x} q {q} errno {te}, ours {:#x} q {oq} errno {}", x.to_bits(), y.to_bits(), t.to_bits(), o.to_bits(), errno_of(oe)));
        }
        let (xf, yf) = (x as f32, y as f32);
        let mut q = 12345;
        // SAFETY: a valid out pointer.
        let (t, te) = with_errno(u, || unsafe { rqf(xf, yf, &mut q) });
        let (o, oq, oe) = remquof(xf, yf);
        if t.to_bits() != o.to_bits() || te != errno_of(oe) || q != oq {
            rep.add("remquof", format!("remquof({xf:e}, {yf:e}): Windows {:#x} q {q} errno {te}, ours {:#x} q {oq} errno {}", t.to_bits(), o.to_bits(), errno_of(oe)));
        }
    }
    rep.finish("integer functions");
}


#[test]
fn fma_is_exact() {
    let u = "ucrtbase.dll";
    let h: unsafe extern "C" fn(f64, f64, f64) -> f64 = func(u, "fma");
    let hf: unsafe extern "C" fn(f32, f32, f32) -> f32 = func(u, "fmaf");
    let mut rep = Report::default();
    let sp: Vec<f64> = special_doubles().into_iter().step_by(4).collect();
    let mut rng = Rng(0x7777_1234_ABCD_0001);
    let mut triples = Vec::new();
    for &x in &sp {
        for &y in &sp {
            for &z in &sp {
                triples.push((x, y, z));
            }
        }
    }
    for _ in 0..300_000 {
        let x = rng.log_uniform(-1074, 1024);
        let y = rng.log_uniform(-1074, 1024);
        // z near -x*y half the time, for cancellation.
        let z = match rng.next() % 4 {
            0 => -(x * y) * (1.0 + rng.uniform(-1e-15, 1e-15)),
            1 => rng.log_uniform(-1074, 1024),
            2 => -(x * y),
            _ => rng.uniform(-1.0, 1.0) * x * y * pow2(-((rng.next() % 120) as i32)),
        };
        triples.push((x, y, if z.is_finite() { z } else { 1.0 }));
        let (a, b) = (rng.uniform(-2.0, 2.0), rng.uniform(-2.0, 2.0));
        triples.push((a, b, -(a * b)));
    }
    for &(x, y, z) in &triples {
        // SAFETY: a plain math function.
        let (t, te) = with_errno(u, || unsafe { h(x, y, z) });
        let o = fma(x, y, z);
        if t.to_bits() != o.to_bits() || te != 0 {
            rep.add("fma", format!("fma({x:e} {:#x}, {y:e} {:#x}, {z:e} {:#x}): Windows {:#x} errno {te}, ours {:#x}", x.to_bits(), y.to_bits(), z.to_bits(), t.to_bits(), o.to_bits()));
        }
        let (xf, yf, zf) = (x as f32, y as f32, z as f32);
        // SAFETY: as above.
        let (t, te) = with_errno(u, || unsafe { hf(xf, yf, zf) });
        let o = fmaf(xf, yf, zf);
        if t.to_bits() != o.to_bits() || te != 0 {
            rep.add("fmaf", format!("fmaf({xf:e}, {yf:e}, {zf:e}): Windows {:#x} errno {te}, ours {:#x}", t.to_bits(), o.to_bits()));
        }
    }
    rep.finish("fma");
}

#[test]
fn nan_and_classification_match_ucrt() {
    let u = "ucrtbase.dll";
    let mut rep = Report::default();
    let nan: unsafe extern "C" fn(*const u8) -> f64 = func(u, "nan");
    let nanf: unsafe extern "C" fn(*const u8) -> f32 = func(u, "nanf");
    for s in ["", "1", "0x7ff", "abc"] {
        let c = format!("{s}\0");
        // SAFETY: NUL-terminated strings.
        let (t, tf) = unsafe { (nan(c.as_ptr()), nanf(c.as_ptr())) };
        assert_eq!(t.to_bits(), super::nan().to_bits(), "nan({s})");
        assert_eq!(tf.to_bits(), (super::nan() as f32).to_bits(), "nanf({s})");
    }
    let dclass: unsafe extern "C" fn(f64) -> i16 = func(u, "_dclass");
    let ldclass: unsafe extern "C" fn(f64) -> i16 = func(u, "_ldclass");
    let fdclass: unsafe extern "C" fn(f32) -> i16 = func(u, "_fdclass");
    let dtest: unsafe extern "C" fn(*mut f64) -> i16 = func(u, "_dtest");
    let fdtest: unsafe extern "C" fn(*mut f32) -> i16 = func(u, "_fdtest");
    let dsign: unsafe extern "C" fn(f64) -> i32 = func(u, "_dsign");
    let fdsign: unsafe extern "C" fn(f32) -> i32 = func(u, "_fdsign");
    let dpcomp: unsafe extern "C" fn(f64, f64) -> i32 = func(u, "_dpcomp");
    let fdpcomp: unsafe extern "C" fn(f32, f32) -> i32 = func(u, "_fdpcomp");
    let h_fpclass: unsafe extern "C" fn(f64) -> i32 = func(u, "_fpclass");
    let h_fpclassf: unsafe extern "C" fn(f32) -> i32 = func(u, "_fpclassf");
    let finitef: unsafe extern "C" fn(f32) -> i32 = func(u, "_finitef");
    let isnanf: unsafe extern "C" fn(f32) -> i32 = func(u, "_isnanf");
    let xs = special_doubles();
    for &x in &xs {
        let mut xm = x;
        let xf = x as f32;
        let mut xfm = xf;
        // SAFETY: plain calls; valid pointers.
        let t = unsafe { [i32::from(dclass(x)), i32::from(ldclass(x)), i32::from(dtest(&mut xm)), dsign(x), h_fpclass(x), i32::from(fdclass(xf)), i32::from(fdtest(&mut xfm)), fdsign(xf), h_fpclassf(xf), finitef(xf), isnanf(xf)] };
        let sign = |neg: bool| i32::from(neg);
        let o = [
            i32::from(classify(x)),
            i32::from(classify(x)),
            i32::from(classify(x)),
            sign(x.is_sign_negative()),
            fpclass(x),
            i32::from(classifyf(xf)),
            i32::from(classifyf(xf)),
            sign(xf.is_sign_negative()),
            fpclassf(xf),
            i32::from(xf.is_finite()),
            i32::from(xf.is_nan()),
        ];
        if t != o {
            rep.add("classification", format!("classification of {x:e} {:#x}: Windows {t:?}, ours {o:?}", x.to_bits()));
        }
        for &y in xs.iter().step_by(5) {
            // SAFETY: plain calls.
            let t = unsafe { [dpcomp(x, y), fdpcomp(xf, y as f32)] };
            let o = [compare(x, y), compare(f64::from(xf), f64::from(y as f32))];
            if t != o {
                rep.add("_dpcomp", format!("_dpcomp({x:e}, {y:e}): Windows {t:?}, ours {o:?}"));
            }
        }
    }
    rep.finish("classification");
}

// ------------------------------------------------------------ accuracy ----

struct Stats {
    name: String,
    n: usize,
    differ: usize,
    max: u64,
    worst: String,
}

impl Stats {
    fn new(name: &str) -> Self {
        Stats { name: name.into(), n: 0, differ: 0, max: 0, worst: String::new() }
    }
    fn add(&mut self, args: impl FnOnce() -> String, u: u64, same: bool) {
        self.n += 1;
        if !same {
            self.differ += 1;
            if u >= self.max {
                self.max = u.max(1);
                self.worst = args();
            }
        }
    }
    fn check(&self, max_ulps: u64, max_differ_per_million: usize) {
        println!("{}: {} of {} differ, at most {} ulp (worst: {})", self.name, self.differ, self.n, self.max, self.worst);
        if std::env::var_os("OPOS_MATH_REPORT").is_some() {
            return;
        }
        assert!(self.max <= max_ulps, "{}: {} ulp at {}", self.name, self.max, self.worst);
        assert!(self.differ * 1_000_000 <= max_differ_per_million * self.n, "{}: {} of {} differ", self.name, self.differ, self.n);
    }
}

fn accuracy1(name: &str, ours: impl Fn(f64) -> f64, xs: &[f64]) -> Stats {
    let h: H1 = func("ucrtbase.dll", name);
    let mut st = Stats::new(name);
    for &x in xs {
        // SAFETY: a plain math function.
        let t = unsafe { h(x) };
        let o = ours(x);
        st.add(|| format!("{name}({x:e} {:#x}) = ours {o:e} {:#x}, Windows {t:e} {:#x}", x.to_bits(), o.to_bits(), t.to_bits()), ulps(o, t), o.to_bits() == t.to_bits() || (o.is_nan() && t.is_nan()));
    }
    st
}

fn accuracy1f(name: &str, ours: impl Fn(f32) -> f32, xs: impl Iterator<Item = f32>) -> Stats {
    let h: H1f = func("ucrtbase.dll", name);
    let mut st = Stats::new(name);
    for x in xs {
        // SAFETY: a plain math function.
        let t = unsafe { h(x) };
        let o = ours(x);
        st.add(|| format!("{name}({x:e} {:#x}) = ours {o:e} {:#x}, Windows {t:e} {:#x}", x.to_bits(), o.to_bits(), t.to_bits()), ulpsf(o, t), o.to_bits() == t.to_bits() || (o.is_nan() && t.is_nan()));
    }
    st
}

fn accuracy2f(name: &str, ours: impl Fn(f32, f32) -> f32, xs: &[(f32, f32)]) -> Stats {
    let h: H2f = func("ucrtbase.dll", name);
    let mut st = Stats::new(name);
    for &(x, y) in xs {
        // SAFETY: a plain math function.
        let t = unsafe { h(x, y) };
        let o = ours(x, y);
        st.add(|| format!("{name}({x:e}, {y:e}) = ours {o:e} {:#x}, Windows {t:e} {:#x}", o.to_bits(), t.to_bits()), ulpsf(o, t), o.to_bits() == t.to_bits() || (o.is_nan() && t.is_nan()));
    }
    st
}

const N: usize = 200_000;

fn mixed(rng: &mut Rng, ranges: &[(f64, f64)], log_range: (i32, i32)) -> Vec<f64> {
    (0..N)
        .map(|i| {
            if i % 3 == 0 {
                rng.log_uniform(log_range.0, log_range.1)
            } else {
                let (lo, hi) = ranges[i % ranges.len()];
                rng.uniform(lo, hi)
            }
        })
        .collect()
}

#[test]
fn c99_functions_are_close_to_ucrt() {
    let mut rng = Rng(0x3141_5926_5358_9793);
    let xs = mixed(&mut rng, &[(-1100.0, 1030.0), (-2.0, 2.0), (-60.0, 60.0)], (-60, 11));
    accuracy1("exp2", |x| exp2(x).0, &xs).check(1, 2000);
    let xs = mixed(&mut rng, &[(-1e6, 1e6), (-2.0, 2.0), (-30.0, 30.0)], (-1074, 1024));
    accuracy1("cbrt", cbrt, &xs).check(2, 350_000);
    accuracy1("asinh", |x| asinh(x).0, &xs).check(2, 200_000);
    let pos: Vec<f64> = xs.iter().map(|x| 1.0 + x.abs()).chain(xs.iter().map(|x| 1.0 + x.abs() * 1e-9)).collect();
    accuracy1("acosh", |x| acosh(x).0, &pos).check(2, 300_000);
    let unit = mixed(&mut rng, &[(-1.0, 1.0), (0.9, 1.0), (-1.0, -0.99)], (-60, 0));
    accuracy1("atanh", |x| atanh(x).0, &unit).check(2, 200_000);
    let e = mixed(&mut rng, &[(-6.0, 6.0), (-1.5, 1.5), (-30.0, 30.0)], (-60, 3));
    accuracy1("erf", |x| erf(x).0, &e).check(3, 350_000);
    accuracy1("erfc", |x| erfc(x).0, &e).check(4, 300_000);
    // The UCRT's gamma functions lose accuracy near the poles and zeros
    // of negative arguments (thousands of units in tgamma, tens in
    // lgamma), where OpOS stays correctly rounded: bounded separately.
    let g = mixed(&mut rng, &[(-180.0, 180.0), (0.0, 3.0), (-3.0, 0.0), (0.0, 30.0)], (-60, 9));
    let (gp, gn): (Vec<f64>, Vec<f64>) = g.iter().partition(|x| **x > 0.0);
    for (name, f, xs, ulp, ppm) in [
        ("tgamma", tgamma as fn(f64) -> Out, &gp, 8, 500_000),
        ("tgamma", tgamma, &gn, 17_000, 500_000),
        ("lgamma", lgamma, &gp, 4, 400_000),
        ("lgamma", lgamma, &gn, 40, 400_000),
    ] {
        let mut st = accuracy1(name, |x| f(x).0, xs);
        st.name = format!("{name} (x {} 0)", if xs[0] > 0.0 { ">" } else { "<" });
        st.check(ulp, ppm);
    }
}

/// Every 2^k-th float (k small), and all floats near 1.
fn float_sweep(step: u32) -> impl Iterator<Item = f32> {
    (0..=u32::MAX / step).map(move |i| f32::from_bits(i * step)).chain((0..0x20000u32).map(|i| f32::from_bits(0x3F70_0000 + i)))
}

#[test]
fn float_functions_are_close_to_ucrt() {
    const STEP: u32 = 1021;
    for (name, f, ulp, ppm) in [
        ("sinf", sinf as fn(f32) -> OutF, 1, 1000),
        ("cosf", cosf, 1, 1000),
        ("tanf", tanf, 1, 300),
        ("asinf", asinf, 1, 6000),
        ("acosf", acosf, 1, 500),
        ("atanf", atanf, 1, 10),
        // The UCRT's sinhf and coshf round the double function, as OpOS.
        ("sinhf", sinhf, 0, 0),
        ("coshf", coshf, 0, 0),
        ("tanhf", tanhf, 1, 8000),
        ("expf", expf, 1, 20),
        ("expm1f", expm1f, 2, 70_000),
        ("exp2f", exp2f, 1, 100),
        ("logf", logf, 1, 1000),
        ("log10f", log10f, 1, 2000),
        ("log2f", log2f, 1, 500),
        ("log1pf", log1pf, 1, 40_000),
        ("sqrtf", sqrtf, 0, 0),
        ("asinhf", asinhf, 2, 200_000),
        ("acoshf", acoshf, 2, 80_000),
        ("atanhf", atanhf, 2, 50_000),
        ("erff", erff, 4, 400_000),
        ("erfcf", erfcf, 5, 30_000),
    ] {
        accuracy1f(name, |x| f(x).0, float_sweep(STEP)).check(ulp, ppm);
    }
    for (name, f, positive, ulp, ppm) in [
        ("lgammaf", lgammaf as fn(f32) -> OutF, true, 4, 300_000),
        ("lgammaf", lgammaf, false, 40, 200_000),
        ("tgammaf", tgammaf, true, 8, 70_000),
        ("tgammaf", tgammaf, false, 600, 50_000),
    ] {
        let mut st = accuracy1f(name, |x| f(x).0, float_sweep(STEP).filter(|x| (*x > 0.0) == positive));
        st.name = format!("{name} (x {} 0)", if positive { ">" } else { "<=" });
        st.check(ulp, ppm);
    }
    accuracy1f("cbrtf", cbrtf, float_sweep(STEP)).check(2, 350_000);
    let mut rng = Rng(0x2718_2818_2845_9045);
    let pairs: Vec<(f32, f32)> = (0..N)
        .map(|i| match i % 3 {
            0 => (f32::from_bits(rng.next() as u32), f32::from_bits(rng.next() as u32)),
            1 => (rng.uniform(0.0, 10.0) as f32, rng.uniform(-30.0, 30.0) as f32),
            _ => (rng.uniform(-5.0, 5.0) as f32, rng.uniform(-5.0, 5.0) as f32),
        })
        .collect();
    accuracy2f("powf", |x, y| powf(x, y).0, &pairs).check(1, 300);
    accuracy2f("atan2f", |x, y| atan2f(x, y).0, &pairs).check(1, 100);
    accuracy2f("_hypotf", |x, y| hypotf(x, y).0, &pairs).check(0, 0);
    accuracy2f("fmodf", |x, y| fmodf(x, y).0, &pairs).check(0, 0);
    accuracy2f("remainderf", |x, y| remainderf(x, y).0, &pairs).check(0, 0);
    accuracy2f("fdimf", fdimf, &pairs).check(0, 0);
}

/// Exact functions over random arguments.
#[test]
fn exact_c99_functions_match_ucrt() {
    let mut rng = Rng(0x1618_0339_8874_9894);
    let xs = mixed(&mut rng, &[(-10.0, 10.0), (-1e6, 1e6), (-1.0, 1.0)], (-1074, 1024));
    for (name, f) in [("rint", rint as fn(f64) -> f64), ("nearbyint", rint), ("round", round), ("trunc", trunc), ("cbrt", cbrt)] {
        let st = accuracy1(name, f, &xs);
        if name != "cbrt" {
            st.check(0, 0);
        }
    }
    let lb: H1 = func("ucrtbase.dll", "logb");
    for &x in &xs {
        // SAFETY: a plain math function.
        assert_eq!(unsafe { lb(x) }.to_bits(), logb(x).0.to_bits(), "logb({x:e})");
    }
    let h: H2 = func("ucrtbase.dll", "remainder");
    for i in 0..N {
        let (x, y) = (xs[i], xs[(i * 7 + 1) % N] * if i % 2 == 0 { 1.0 } else { 1e-6 });
        // SAFETY: a plain math function.
        let t = unsafe { h(x, y) };
        assert_eq!(t.to_bits(), remainder(x, y).0.to_bits(), "remainder({x:e}, {y:e})");
    }
}

/// msvcrt.dll's float functions and Microsoft extras.
#[test]
fn msvcrt_extras_match() {
    let m = "msvcrt.dll";
    let mut rep = Report::default();
    let xs = special_doubles();
    special1(&mut rep, m, "_logb", |x| logb_ms(x, true), &xs);
    let fs = special_floats();
    special1f(&mut rep, m, "_logbf", |x| logb_msf(x, true), &fs);
    let few = few_floats();
    special2f(&mut rep, m, "fmodf", |x, y| fmodf(x, y), &few);
    special2f(&mut rep, m, "_hypotf", hypotf, &few);
    for (name, f) in [("sqrtf", sqrtf as fn(f32) -> OutF), ("expf", expf), ("logf", logf), ("sinf", sinf), ("atanf", atanf)] {
        special1f(&mut rep, m, name, f, &fs);
    }
    special2(&mut rep, m, "_nextafter", nextafter_ms, &few_doubles());
    rep.finish("msvcrt extras");
}

/// frexp (the exponent too), modf and modff at every special argument, in
/// both runtimes: bits and errno.
#[test]
fn frexp_and_modf_match_both_runtimes() {
    type Fr = unsafe extern "C" fn(f64, *mut i32) -> f64;
    type Mf = unsafe extern "C" fn(f64, *mut f64) -> f64;
    type Mff = unsafe extern "C" fn(f32, *mut f32) -> f32;
    for dll in ["ucrtbase.dll", "msvcrt.dll"] {
        let (fr, mf, mff): (Fr, Mf, Mff) = (func(dll, "frexp"), func(dll, "modf"), func(dll, "modff"));
        // Negative integers on both sides of the size where every value is
        // one.
        let ints = [-6.0, -1.0, -2.5, -4503599627370496.0, -4503599627370497.0, -9007199254740991.0, -9007199254740992.0, -1e16];
        let intsf = [-6.0f32, -1.0, -2.5, -8388607.0, -8388608.0, -16777215.0, -16777216.0, -1e10];
        for &x in special_doubles().iter().chain(&ints) {
            let mut e = 12345;
            // SAFETY: a valid out pointer.
            let (t, te) = with_errno(dll, || unsafe { fr(x, &mut e) });
            let (o, oe, err) = frexp_rt(x, dll == "msvcrt.dll");
            assert_eq!((t.to_bits(), e, te), (o.to_bits(), oe, errno_of(err)), "{dll} frexp({x:e} {:#018x})", x.to_bits());
            let mut ip = 7.0;
            // SAFETY: as above.
            let (t, te) = with_errno(dll, || unsafe { mf(x, &mut ip) });
            let (of, oi) = if dll == "msvcrt.dll" { modf_ms(x) } else { modf(x) };
            assert_eq!((t.to_bits(), ip.to_bits(), te), (of.to_bits(), oi.to_bits(), 0), "{dll} modf({x:e} {:#018x})", x.to_bits());
        }
        for &x in special_floats().iter().chain(&intsf) {
            let mut ip = 7.0f32;
            // SAFETY: as above.
            let (t, te) = with_errno(dll, || unsafe { mff(x, &mut ip) });
            let (of, oi) = if dll == "msvcrt.dll" { modff_ms(x) } else { modff(x) };
            assert_eq!((t.to_bits(), ip.to_bits(), te), (of.to_bits(), oi.to_bits(), 0), "{dll} modff({x:e} {:#010x})", x.to_bits());
        }
    }
}

#[repr(C)]
struct Exception {
    kind: i32,
    name: *const u8,
    arg1: f64,
    arg2: f64,
    retval: f64,
}

thread_local! {
    static SEEN: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

extern "C" fn record_matherr(e: *mut Exception) -> i32 {
    // SAFETY: the runtime passes a valid record.
    let e = unsafe { &*e };
    // SAFETY: a NUL-terminated name.
    let name = unsafe { std::ffi::CStr::from_ptr(e.name.cast()) }.to_string_lossy().into_owned();
    SEEN.with(|s| s.borrow_mut().push(format!("type {} {name}({:e}, {:e}) retval {:e}", e.kind, e.arg1, e.arg2, e.retval)));
    0
}

/// Which functions call the `_matherr` hook, with what: prints a table.
#[test]
#[ignore]
fn dump_matherr() {
    for dll in ["ucrtbase.dll", "msvcrt.dll"] {
        let set: unsafe extern "C" fn(extern "C" fn(*mut Exception) -> i32) = func(dll, "__setusermatherr");
        // SAFETY: a valid handler.
        unsafe { set(record_matherr) };
        let calls: &[(&str, f64)] = &[
            ("exp", -1000.0),
            ("exp", 1000.0),
            ("log", 0.0),
            ("log", -1.0),
            ("sqrt", -1.0),
            ("sinh", 1000.0),
            ("acosh", 0.5),
            ("atanh", 1.0),
            ("log1p", -1.0),
            ("log1p", -2.0),
            ("log2", 0.0),
            ("log2", -1.0),
            ("expm1", 1000.0),
            ("exp2", 2000.0),
            ("exp2", -2000.0),
            ("erfc", 30.0),
            ("tgamma", 0.0),
            ("tgamma", -1.0),
            ("tgamma", 200.0),
            ("tgamma", -200.5),
            ("lgamma", 0.0),
            ("lgamma", 1e306),
            ("logb", 0.0),
            ("_logb", 0.0),
            ("cbrt", 8.0),
            ("sin", f64::INFINITY),
            ("_y0", -1.0),
            ("sin", f64::NAN),
            ("floor", f64::NAN),
            ("fabs", f64::NAN),
            ("exp", -708.5),
            ("exp", f64::NAN),
            ("_logb", f64::NAN),
            ("atan", 1e-310),
            ("asin", 1e-310),
            ("sinh", 1e-310),
            ("tanh", 1e-310),
        ];
        for &(n, x) in calls {
            let Some(f) = (n.starts_with('_') || dll == "ucrtbase.dll" || ["exp", "log", "sqrt", "sinh", "sin", "floor", "fabs", "atan", "asin", "tanh"].contains(&n)).then(|| func::<H1>(dll, n)) else { continue };
            SEEN.with(|s| s.borrow_mut().clear());
            // SAFETY: a plain math function.
            let (r, e) = with_errno(dll, || unsafe { f(x) });
            println!("{dll} {n}({x:e}) = {r:e} errno {e}: {:?}", SEEN.with(|s| s.borrow().clone()));
        }
        let calls2: &[(&str, f64, f64)] = &[("pow", 2.0, -2000.0), ("pow", 2.0, 2000.0), ("pow", 0.0, -1.0), ("pow", -2.0, 0.5), ("atan2", 1e-300, 1e300), ("fmod", 1.0, 0.0), ("remainder", 1.0, 0.0), ("nextafter", 0.0, 1.0), ("_nextafter", 0.0, 1.0), ("hypot", 1e308, 1e308), ("_hypot", 1e308, 1e308), ("fdim", 1e308, -1e308), ("atan2", 1e-310, 1.0), ("atan2", f64::NAN, 1.0), ("pow", f64::NAN, 1.0), ("pow", f64::NAN, 0.0), ("_nextafter", 1.0, f64::NAN), ("fmod", f64::NAN, 1.0), ("_hypot", f64::NAN, 1.0), ("pow", 1e-300, 1.5)];
        for &(n, x, y) in calls2 {
            if dll == "msvcrt.dll" && !["pow", "atan2", "fmod", "_nextafter", "_hypot"].contains(&n) {
                continue;
            }
            let f: H2 = func(dll, n);
            SEEN.with(|s| s.borrow_mut().clear());
            // SAFETY: a plain math function.
            let (r, e) = with_errno(dll, || unsafe { f(x, y) });
            println!("{dll} {n}({x:e}, {y:e}) = {r:e} errno {e}: {:?}", SEEN.with(|s| s.borrow().clone()));
        }
        let ldx: unsafe extern "C" fn(f64, i32) -> f64 = func(dll, "ldexp");
        for n in [-2000, 2000] {
            SEEN.with(|s| s.borrow_mut().clear());
            // SAFETY: a plain math function.
            let (r, e) = with_errno(dll, || unsafe { ldx(1.0, n) });
            println!("{dll} ldexp(1, {n}) = {r:e} errno {e}: {:?}", SEEN.with(|s| s.borrow().clone()));
        }
        let fs: &[(&str, f32)] = &[
            ("expf", -200.0),
            ("expf", 200.0),
            ("logf", 0.0),
            ("logf", -1.0),
            ("sinhf", 200.0),
            ("sqrtf", -1.0),
            ("tgammaf", -88.8),
            ("lgammaf", 0.0),
            ("erfcf", 20.0),
            ("log2f", 0.0),
            ("expm1f", 200.0),
            ("log10f", -1.0),
            ("acosf", 2.0),
            ("_logbf", 0.0),
            ("sinf", f32::INFINITY),
            ("sinf", f32::NAN),
            ("coshf", 200.0),
        ];
        for &(n, x) in fs {
            if dll == "msvcrt.dll" && !["expf", "logf", "sinhf", "sqrtf", "log10f", "acosf", "_logbf", "sinf", "coshf"].contains(&n) {
                continue;
            }
            let f: H1f = func(dll, n);
            SEEN.with(|s| s.borrow_mut().clear());
            // SAFETY: a plain math function.
            let (r, e) = with_errno(dll, || unsafe { f(x) });
            println!("{dll} {n}({x:e}) = {r:e} errno {e}: {:?}", SEEN.with(|s| s.borrow().clone()));
        }
        let fs2: &[(&str, f32, f32)] = &[("powf", 10.0, 50.0), ("powf", -2.0, 0.5), ("atan2f", f32::NAN, 1.0), ("fmodf", 1.0, 0.0), ("_hypotf", 3e38, 3e38), ("remainderf", 1.0, 0.0), ("_nextafterf", 0.0, 1.0)];
        for &(n, x, y) in fs2 {
            if dll == "msvcrt.dll" && !["powf", "atan2f", "fmodf", "_hypotf", "_nextafterf"].contains(&n) {
                continue;
            }
            let f: H2f = func(dll, n);
            SEEN.with(|s| s.borrow_mut().clear());
            // SAFETY: a plain math function.
            let (r, e) = with_errno(dll, || unsafe { f(x, y) });
            println!("{dll} {n}({x:e}, {y:e}) = {r:e} errno {e}: {:?}", SEEN.with(|s| s.borrow().clone()));
        }
        if dll == "ucrtbase.dll" {
            for &(n, x, y) in &[("remainderl", 1.0, 0.0), ("hypot", 1e308, 1e308), ("_hypot", 1.7e308, 1.7e308), ("hypot", 1.7e308, 1.7e308)] {
                let f: H2 = func(dll, n);
                SEEN.with(|s| s.borrow_mut().clear());
                // SAFETY: a plain math function.
                let (r, e) = with_errno(dll, || unsafe { f(x, y) });
                println!("{dll} {n}({x:e}, {y:e}) = {r:e} errno {e}: {:?}", SEEN.with(|s| s.borrow().clone()));
            }
            for &(n, x) in &[("log2l", 0.0), ("expm1l", 1000.0), ("exp2", 2000.0), ("acosh", 0.0)] {
                let f: H1 = func(dll, n);
                SEEN.with(|s| s.borrow_mut().clear());
                // SAFETY: a plain math function.
                let (r, e) = with_errno(dll, || unsafe { f(x) });
                println!("{dll} {n}({x:e}) = {r:e} errno {e}: {:?}", SEEN.with(|s| s.borrow().clone()));
            }
        }
    }
}

/// Prints disagreements with Windows (function, argument, ours, theirs as
/// bits) for checking against high-precision values (done during
/// development with 90-digit Decimal references: in every disagreement
/// checked, OpOS's result is the correctly rounded one): `cargo test -p
/// opos-rtl --release tests99::dump99 -- --ignored --nocapture`.
#[test]
#[ignore]
fn dump99() {
    let mut rng = Rng(0x5555_AAAA_3333_CCCC);
    let one: &[(&str, fn(f64) -> f64, f64, f64)] = &[
        ("cbrt", cbrt, -10.0, 10.0),
        ("erf", |x| erf(x).0, -3.0, 3.0),
        ("erfc", |x| erfc(x).0, -1.0, 10.0),
        ("tgamma", |x| tgamma(x).0, -10.0, 30.0),
        ("lgamma", |x| lgamma(x).0, -10.0, 30.0),
        ("asinh", |x| asinh(x).0, -10.0, 10.0),
        ("acosh", |x| acosh(x).0, 1.0, 10.0),
        ("atanh", |x| atanh(x).0, -1.0, 1.0),
        ("exp2", |x| exp2(x).0, -100.0, 100.0),
    ];
    for &(name, f, lo, hi) in one {
        let theirs: H1 = func("ucrtbase.dll", name);
        let mut shown = 0;
        for _ in 0..200_000 {
            let x = rng.uniform(lo, hi);
            // SAFETY: a plain math function.
            let (o, t) = (f(x), unsafe { theirs(x) });
            if o.to_bits() != t.to_bits() && shown < 30 {
                println!("{name} {:016x} {:016x} {:016x}", x.to_bits(), o.to_bits(), t.to_bits());
                shown += 1;
            }
        }
    }
}
