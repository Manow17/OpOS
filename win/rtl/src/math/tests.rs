//! Differential tests against the host's `ucrtbase.dll`: random arguments
//! over each function's whole range plus the special values. Exact
//! functions must match bit for bit; the others must be within one unit in
//! the last place, and identical in all but a measured fraction of cases.
//!
//! That fraction is Windows's, not ours: checked against 80-digit values
//! (during development, with the `dump` test below), nearly every
//! disagreement is a case where OpOS's result is the correctly rounded one
//! and the UCRT's is one unit off (from 0.1% of `pow` results to 10% of
//! `asin` results).

use super::*;

type F1 = unsafe extern "C" fn(f64) -> f64;
type F2 = unsafe extern "C" fn(f64, f64) -> f64;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    /// Uniform in [lo, hi).
    fn uniform(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * ((self.next() >> 11) as f64 / (1u64 << 53) as f64)
    }
    /// Random sign and magnitude 2^e for e uniform in [lo, hi).
    fn log_uniform(&mut self, lo: i32, hi: i32) -> f64 {
        let e = lo + (self.next() % (hi - lo) as u64) as i32;
        let m = 1.0 + (self.next() >> 12) as f64 / (1u64 << 52) as f64;
        let v = scalbn(m, e);
        if self.next() & 1 == 0 { v } else { -v }
    }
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

const SPECIAL: [f64; 16] = [
    0.0,
    -0.0,
    1.0,
    -1.0,
    0.5,
    -0.5,
    2.0,
    f64::INFINITY,
    f64::NEG_INFINITY,
    f64::NAN,
    f64::MIN_POSITIVE,
    5e-324,
    -5e-324,
    f64::MAX,
    -f64::MAX,
    1e300,
];

struct Stats {
    name: &'static str,
    n: usize,
    differ: usize,
    max: u64,
    worst: (f64, f64, f64, f64),
}

impl Stats {
    fn new(name: &'static str) -> Self {
        Stats { name, n: 0, differ: 0, max: 0, worst: (0.0, 0.0, 0.0, 0.0) }
    }
    fn add(&mut self, x: f64, y: f64, ours: f64, theirs: f64) {
        self.n += 1;
        let u = ulps(ours, theirs);
        if ours.to_bits() != theirs.to_bits() && !(ours.is_nan() && theirs.is_nan() && ours.to_bits() >> 63 == theirs.to_bits() >> 63) {
            self.differ += 1;
            if u > self.max || self.max == 0 {
                self.max = self.max.max(u.max(1));
                self.worst = (x, y, ours, theirs);
            }
        }
    }
    /// At most `max_ulps` apart anywhere, and identical in all but
    /// `max_differ_per_million` of the cases.
    fn check(&self, max_ulps: u64, max_differ_per_million: usize) {
        let (x, y, o, t) = self.worst;
        println!("{}: {} of {} differ, at most {} ulp (worst: f({x:e}, {y:e}) = {o:e} vs {t:e})", self.name, self.differ, self.n, self.max);
        if std::env::var_os("OPOS_MATH_REPORT").is_some() {
            return;
        }
        assert!(self.max <= max_ulps, "{}: {} ulp at f({x:e}, {y:e}): ours {o:e} ({:#x}), Windows {t:e} ({:#x})", self.name, self.max, o.to_bits(), t.to_bits());
        assert!(self.differ * 1_000_000 <= max_differ_per_million * self.n, "{}: {} of {} differ", self.name, self.differ, self.n);
    }
}

fn host1(name: &str) -> F1 {
    // SAFETY: the C signature double f(double).
    unsafe { crate::host::func("ucrtbase.dll", name) }
}

fn host2(name: &str) -> F2 {
    // SAFETY: the C signature double f(double, double).
    unsafe { crate::host::func("ucrtbase.dll", name) }
}

fn compare1(name: &'static str, ours: fn(f64) -> f64, inputs: &[f64]) -> Stats {
    let theirs = host1(name);
    let mut st = Stats::new(name);
    for &x in SPECIAL.iter().chain(inputs) {
        // SAFETY: a plain math function.
        st.add(x, 0.0, ours(x), unsafe { theirs(x) });
    }
    st
}

fn compare2(name: &'static str, ours: fn(f64, f64) -> f64, inputs: &[(f64, f64)]) -> Stats {
    let theirs = host2(name);
    let mut st = Stats::new(name);
    let special = SPECIAL.iter().flat_map(|&a| SPECIAL.iter().map(move |&b| (a, b)));
    for (x, y) in special.chain(inputs.iter().copied()) {
        // SAFETY: a plain math function.
        st.add(x, y, ours(x, y), unsafe { theirs(x, y) });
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
fn exact_functions_match_bit_for_bit() {
    let mut rng = Rng(0x1234_5678_9ABC_DEF1);
    let xs = mixed(&mut rng, &[(-10.0, 10.0), (-1e6, 1e6), (-1.0, 1.0)], (-1074, 1024));
    compare1("floor", floor, &xs).check(0, 0);
    compare1("ceil", ceil, &xs).check(0, 0);
    compare1("trunc", trunc, &xs).check(0, 0);
    compare1("round", round, &xs).check(0, 0);
    compare1("rint", rint, &xs).check(0, 0);
    compare1("sqrt", |x| sqrt(x).0, &xs).check(0, 0);
    let pairs: Vec<(f64, f64)> = (0..N).map(|i| (xs[i], rng.log_uniform(-1074, 1024) * if i % 2 == 0 { 1.0 } else { 1e-3 })).collect();
    // The UCRT returns +NaN for an invalid fmod (msvcrt the default -NaN).
    compare2("fmod", |x, y| fmod_ucrt(x, y).0, &pairs).check(0, 0);
    // SAFETY: the C signatures.
    let (h_frexp, h_ldexp, h_modf): (unsafe extern "C" fn(f64, *mut i32) -> f64, unsafe extern "C" fn(f64, i32) -> f64, unsafe extern "C" fn(f64, *mut f64) -> f64) =
        unsafe { (crate::host::func("ucrtbase.dll", "frexp"), crate::host::func("ucrtbase.dll", "ldexp"), crate::host::func("ucrtbase.dll", "modf")) };
    for &x in SPECIAL.iter().chain(&xs) {
        let mut e = 0;
        let mut ip = 0.0;
        // SAFETY: valid out pointers.
        let (m, f) = unsafe { (h_frexp(x, &mut e), h_modf(x, &mut ip)) };
        let (om, oe) = frexp(x);
        assert!(om.to_bits() == m.to_bits() && (oe == e || !x.is_finite()), "frexp({x:e})");
        let (of, oi) = modf(x);
        assert!(of.to_bits() == f.to_bits() || (of.is_nan() && f.is_nan()), "modf({x:e}) fraction {of:e} vs {f:e}");
        assert!(oi.to_bits() == ip.to_bits() || (oi.is_nan() && ip.is_nan()), "modf({x:e}) integer");
        for n in [-2000, -1100, -1074, -60, -1, 0, 1, 60, 1100, 2000] {
            // SAFETY: plain call.
            let t = unsafe { h_ldexp(x, n) };
            let o = ldexp(x, n).0;
            assert!(o.to_bits() == t.to_bits() || (o.is_nan() && t.is_nan()), "ldexp({x:e}, {n}): {o:e} vs {t:e}");
        }
    }
}

#[test]
fn exp_and_log_match_windows() {
    let mut rng = Rng(0x2468_ACE0_1357_9BDF);
    let xs = mixed(&mut rng, &[(-745.2, 709.8), (-1.0, 1.0), (-40.0, 40.0)], (-60, 10));
    compare1("exp", |x| exp(x).0, &xs).check(1, 10_000);
    // The UCRT's expm1 is up to 2 units off (ours is correctly rounded in
    // every disagreement checked).
    compare1("expm1", |x| expm1(x).0, &xs).check(2, 300_000);
    let pos: Vec<f64> = (0..N)
        .map(|i| match i % 4 {
            0 => rng.log_uniform(-1074, 1024).abs(),
            1 => 1.0 + rng.uniform(-0.01, 0.01),
            2 => rng.uniform(0.0, 10.0),
            _ => rng.uniform(0.5, 2.0),
        })
        .collect();
    compare1("log", |x| log(x).0, &pos).check(1, 3000);
    compare1("log10", |x| log10(x).0, &pos).check(1, 3000);
    compare1("log2", |x| log2(x).0, &pos).check(1, 5000);
    let small: Vec<f64> = pos.iter().map(|x| x - 1.0).collect();
    compare1("log1p", |x| log1p(x).0, &small).check(1, 3000);
    for k in -300..=300 {
        let p: f64 = format!("1e{k}").parse().unwrap();
        if p == 10f64.powi(k) {
            assert_eq!(log10(p).0, f64::from(k), "log10(1e{k})");
        }
    }
}

#[test]
fn pow_matches_windows() {
    let mut rng = Rng(0x0F1E_2D3C_4B5A_6978);
    let pairs: Vec<(f64, f64)> = (0..N)
        .map(|i| match i % 5 {
            0 => (rng.log_uniform(-20, 20).abs(), rng.uniform(-50.0, 50.0)),
            1 => (rng.uniform(-100.0, 100.0), (rng.next() % 41) as f64 - 20.0),
            2 => (1.0 + rng.uniform(-1e-6, 1e-6), rng.uniform(-1e7, 1e7)),
            3 => (rng.log_uniform(-1074, 1024).abs(), rng.uniform(-2.0, 2.0)),
            _ => (rng.uniform(0.0, 3.0), rng.log_uniform(-10, 10)),
        })
        .collect();
    compare2("pow", |x, y| pow(x, y).0, &pairs).check(1, 2000);
    assert_eq!(pow(2.0, 10.0).0, 1024.0);
    assert_eq!(pow(10.0, -2.0).0, 0.01);
    assert_eq!(pow(-2.0, 3.0).0, -8.0);
}

#[test]
fn trigonometric_functions_match_windows() {
    let mut rng = Rng(0x1357_2468_9BDF_ACE0);
    let mut xs = mixed(&mut rng, &[(-10.0, 10.0), (-1e6, 1e6), (-4.0, 4.0)], (-40, 1024));
    // Near multiples of pi/2, where reduction loses the most.
    for k in 1..5000 {
        let m = f64::from(k) * PIO2.0;
        xs.push(m);
        xs.push(f64::from_bits(m.to_bits() + 1));
        xs.push(f64::from_bits(m.to_bits() - 1));
    }
    xs.push(6381956970095103.0 * scalbn(1.0, 797));
    compare1("sin", |x| sin(x).0, &xs).check(1, 40_000);
    compare1("cos", |x| cos(x).0, &xs).check(1, 40_000);
    compare1("tan", |x| tan(x).0, &xs).check(1, 60_000);
}

#[test]
fn inverse_trigonometric_functions_match_windows() {
    let mut rng = Rng(0x9BDF_ACE0_1357_2468);
    let xs = mixed(&mut rng, &[(-1.0, 1.0), (-0.01, 0.01), (0.99, 1.0), (-1.0, -0.99)], (-60, 1));
    compare1("asin", |x| asin(x).0, &xs).check(1, 120_000);
    compare1("acos", |x| acos(x).0, &xs).check(1, 25_000);
    let ys = mixed(&mut rng, &[(-10.0, 10.0), (-1e3, 1e3)], (-1074, 1024));
    compare1("atan", |x| atan(x).0, &ys).check(1, 30_000);
    let pairs: Vec<(f64, f64)> = (0..N).map(|i| if i % 2 == 0 { (ys[i], ys[(i * 7 + 3) % N]) } else { (rng.uniform(-5.0, 5.0), rng.uniform(-5.0, 5.0)) }).collect();
    compare2("atan2", |y, x| atan2(y, x).0, &pairs).check(1, 2000);
}

#[test]
fn hyperbolic_functions_are_close_to_windows() {
    let mut rng = Rng(0xACE0_1357_2468_9BDF);
    let xs = mixed(&mut rng, &[(-30.0, 30.0), (-1.0, 1.0), (-711.0, 711.0)], (-40, 10));
    compare1("sinh", |x| sinh(x).0, &xs).check(1, 30_000);
    compare1("cosh", |x| cosh(x).0, &xs).check(1, 45_000);
    compare1("tanh", |x| tanh(x).0, &xs).check(1, 35_000);
    let pairs: Vec<(f64, f64)> = (0..N).map(|_| (rng.log_uniform(-1074, 1024), rng.log_uniform(-1074, 1024))).collect();
    compare2("hypot", |x, y| hypot(x, y).0, &pairs).check(1, 8000);
}

#[test]
fn errors_are_reported() {
    assert_eq!(log(0.0), (f64::NEG_INFINITY, MathError::Pole));
    assert_eq!(log(-1.0).1, MathError::Domain);
    assert_eq!(log(-1.0).0.to_bits(), INVALID.to_bits());
    assert_eq!(exp(1000.0), (f64::INFINITY, MathError::Overflow));
    assert_eq!(exp(-1000.0), (0.0, MathError::Underflow));
    assert_eq!(pow(0.0, -1.0), (f64::INFINITY, MathError::Pole));
    assert_eq!(pow(-2.0, 0.5).1, MathError::Domain);
    assert_eq!(pow(10.0, 400.0), (f64::INFINITY, MathError::Overflow));
    assert_eq!(sqrt(-1.0).1, MathError::Domain);
    assert_eq!(asin(2.0).1, MathError::Domain);
    assert_eq!(sin(f64::INFINITY).1, MathError::Domain);
    assert_eq!(fmod(1.0, 0.0).1, MathError::Domain);
}

/// Prints disagreements with Windows (function, arguments, ours, theirs as
/// bits) for checking against high-precision values: run with
/// `cargo test -p opos-rtl math::tests::dump -- --ignored --nocapture`.
#[test]
#[ignore]
fn dump() {
    let mut rng = Rng(0x5555_AAAA_3333_CCCC);
    let one: &[(&str, fn(f64) -> f64, f64, f64)] = &[
        ("expm1", |x| expm1(x).0, -0.5, 0.5),
        ("sin", |x| sin(x).0, -10.0, 10.0),
        ("asin", |x| asin(x).0, -1.0, 1.0),
        ("atan", |x| atan(x).0, -10.0, 10.0),
        ("exp", |x| exp(x).0, -700.0, 700.0),
        ("log", |x| log(x).0, 0.0, 100.0),
        ("tan", |x| tan(x).0, -10.0, 10.0),
        ("acos", |x| acos(x).0, -1.0, 1.0),
        ("cos", |x| cos(x).0, -10.0, 10.0),
    ];
    for &(name, f, lo, hi) in one {
        let theirs = host1(name);
        let mut shown = 0;
        for _ in 0..200_000 {
            let x = rng.uniform(lo, hi);
            let (o, t) = (f(x), unsafe { theirs(x) });
            if o.to_bits() != t.to_bits() && shown < 40 {
                println!("{name} {:016x} 0 {:016x} {:016x}", x.to_bits(), o.to_bits(), t.to_bits());
                shown += 1;
            }
        }
    }
    let theirs = host2("pow");
    let mut shown = 0;
    for _ in 0..200_000 {
        let (x, y) = (rng.uniform(0.0, 10.0), rng.uniform(-30.0, 30.0));
        let (o, t) = (pow(x, y).0, unsafe { theirs(x, y) });
        if o.to_bits() != t.to_bits() && shown < 40 {
            println!("pow {:016x} {:016x} {:016x} {:016x}", x.to_bits(), y.to_bits(), o.to_bits(), t.to_bits());
            shown += 1;
        }
    }
}

/// The NaN each runtime returns for invalid operations.
#[test]
#[ignore]
fn dump_nans() {
    for dll in ["ucrtbase.dll", "msvcrt.dll"] {
        let one = |n: &str, x: f64| {
            // SAFETY: double f(double).
            let f: F1 = unsafe { crate::host::func(dll, n) };
            println!("{dll} {n}({x}) = {:016x}", unsafe { f(x) }.to_bits());
        };
        let two = |n: &str, x: f64, y: f64| {
            // SAFETY: double f(double, double).
            let f: F2 = unsafe { crate::host::func(dll, n) };
            println!("{dll} {n}({x}, {y}) = {:016x}", unsafe { f(x, y) }.to_bits());
        };
        for (n, x) in [("log", -1.0), ("log10", -1.0), ("sqrt", -1.0), ("asin", 2.0), ("acos", 2.0), ("sin", f64::INFINITY), ("cos", f64::INFINITY), ("tan", f64::INFINITY), ("log", f64::NAN), ("sin", -f64::NAN), ("exp", f64::NAN), ("floor", -f64::NAN), ("log", 0.0), ("exp", 1000.0)] {
            one(n, x);
        }
        for (n, x, y) in [("fmod", 1.0, 0.0), ("fmod", f64::INFINITY, 1.0), ("pow", -2.0, 0.5), ("atan2", f64::NAN, 1.0), ("pow", f64::NAN, 1.0), ("fmod", -f64::NAN, 1.0), ("pow", 0.0, -1.0), ("pow", -0.0, -1.0)] {
            two(n, x, y);
        }
    }
}
