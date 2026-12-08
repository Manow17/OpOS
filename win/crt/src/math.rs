//! `<math.h>`: [`opos_rtl::math`] with `errno` and the `_matherr` hook.
//!
//! An argument outside a function's domain sets EDOM; poles and overflow
//! set ERANGE. How the rest is reported follows Windows, measured function
//! by function (opos_rtl's math host tests):
//!
//! - The C89 functions, their float forms, `log2`, `expm1`, `remainder`,
//!   `_logb`, `ldexp` and `_hypot` go through `_matherr`: a program that
//!   registered a handler with `__setusermatherr` is called first with the
//!   `_exception` record; when it returns non-zero errno is left alone, and
//!   its `retval` is the result either way. Underflow (only of a zero
//!   result) is reported to the handler but sets no errno.
//! - The other C99 functions (and the UCRT's `pow`) set errno directly,
//!   underflow included where the function reports it.
//! - msvcrt.dll also reports a NaN argument that gives a NaN result as a
//!   domain error (through `_matherr`), and its `pow`, `fmod`, `fabs` and
//!   `_nextafter` treat NaNs and underflow its own way.
//!
//! `long double` is `double` on Windows, so the `*l` forms are the double
//! functions (with the UCRT's own NaN rules where its `*l` differs).

use crate::state::{self, EDOM, ERANGE};
use opos_rtl::math::{self as m, MathError, OutF};

/// The `_exception` record passed to `_matherr`.
#[repr(C)]
pub struct Exception {
    pub kind: i32,
    pub name: *const u8,
    pub arg1: f64,
    pub arg2: f64,
    pub retval: f64,
}

type MathErr = unsafe extern "C" fn(*mut Exception) -> i32;

static mut USER_MATHERR: Option<MathErr> = None;

#[unsafe(no_mangle)]
pub extern "C" fn __setusermatherr(f: Option<MathErr>) {
    // SAFETY: a plain store at start-up.
    unsafe { USER_MATHERR = f };
}

/// Reports an error of function `name` (NUL-terminated) through `_matherr`
/// and returns the result to give the caller.
fn report(name: &'static [u8], a: f64, b: f64, (v, e): m::Out) -> f64 {
    let (kind, errno) = match e {
        MathError::None => return v,
        MathError::Domain => (1, EDOM),
        MathError::Pole => (2, ERANGE),
        MathError::Overflow => (3, ERANGE),
        MathError::Underflow => (4, 0),
    };
    // SAFETY: the handler the program registered.
    if let Some(h) = unsafe { USER_MATHERR } {
        let mut x = Exception { kind, name: name.as_ptr(), arg1: a, arg2: b, retval: v };
        // SAFETY: as above.
        if unsafe { h(&mut x) } == 0 && errno != 0 {
            state::set_errno(errno);
        }
        return x.retval;
    }
    if errno != 0 {
        state::set_errno(errno);
    }
    v
}

/// [`report`] for a float function (a result without error is returned
/// as it is: widening would quiet a signalling NaN).
fn reportf(name: &'static [u8], a: f32, b: f32, (v, e): OutF) -> f32 {
    if e == MathError::None {
        return v;
    }
    report(name, f64::from(a), f64::from(b), (f64::from(v), e)) as f32
}

/// Reports an error of a C99 function: errno only.
fn direct((v, e): m::Out) -> f64 {
    match e {
        MathError::None => {}
        MathError::Domain => state::set_errno(EDOM),
        _ => state::set_errno(ERANGE),
    }
    v
}

fn directf((v, e): OutF) -> f32 {
    direct((0.0, e));
    v
}

/// msvcrt.dll's rule: a NaN argument that gives a NaN result is a domain
/// error.
fn msvcrt_nan(nan_arg: bool, (v, e): m::Out) -> m::Out {
    if nan_arg && v.is_nan() && !state::ucrt() { (v, MathError::Domain) } else { (v, e) }
}

fn msvcrt_nanf(nan_arg: bool, (v, e): OutF) -> OutF {
    if nan_arg && v.is_nan() && !state::ucrt() { (v, MathError::Domain) } else { (v, e) }
}

// ----------------------------------------------------------------- C89 ----

macro_rules! c89 {
    ($($name:ident = $f:path;)*) => {$(
        #[unsafe(no_mangle)]
        pub extern "C" fn $name(x: f64) -> f64 {
            report(concat!(stringify!($name), "\0").as_bytes(), x, 0.0, msvcrt_nan(x.is_nan(), $f(x)))
        }
    )*};
}

c89! {
    sqrt = m::sqrt;
    exp = m::exp;
    log = m::log;
    log10 = m::log10;
    sin = m::sin;
    cos = m::cos;
    tan = m::tan;
    asin = m::asin;
    acos = m::acos;
    atan = m::atan;
    sinh = m::sinh;
    cosh = m::cosh;
    tanh = m::tanh;
}

macro_rules! c89f {
    ($($name:ident = $f:path;)*) => {$(
        #[unsafe(no_mangle)]
        pub extern "C" fn $name(x: f32) -> f32 {
            reportf(concat!(stringify!($name), "\0").as_bytes(), x, 0.0, msvcrt_nanf(x.is_nan(), $f(x)))
        }
    )*};
}

c89f! {
    sqrtf = m::sqrtf;
    logf = m::logf;
    log10f = m::log10f;
    sinf = m::sinf;
    cosf = m::cosf;
    tanf = m::tanf;
    asinf = m::asinf;
    acosf = m::acosf;
    atanf = m::atanf;
    sinhf = m::sinhf;
    coshf = m::coshf;
    tanhf = m::tanhf;
}

/// expf: the UCRT passes |x| in the `_matherr` record.
#[unsafe(no_mangle)]
pub extern "C" fn expf(x: f32) -> f32 {
    let a = if state::ucrt() { x.abs() } else { x };
    reportf(b"expf\0", a, 0.0, msvcrt_nanf(x.is_nan(), m::expf(x)))
}

#[unsafe(no_mangle)]
pub extern "C" fn pow(x: f64, y: f64) -> f64 {
    if state::ucrt() {
        direct(m::pow(x, y))
    } else {
        report(b"pow\0", x, y, msvcrt_nan(x.is_nan() || y.is_nan(), m::pow_ms(x, y)))
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn powf(x: f32, y: f32) -> f32 {
    reportf(b"powf\0", x, y, msvcrt_nanf(x.is_nan() || y.is_nan(), m::powf(x, y)))
}

#[unsafe(no_mangle)]
pub extern "C" fn atan2(y: f64, x: f64) -> f64 {
    let r = m::atan2(y, x);
    if !state::ucrt() && (x.is_nan() || y.is_nan()) {
        // msvcrt's record has x first here.
        return report(b"atan2\0", x, y, (r.0, MathError::Domain));
    }
    report(b"atan2\0", y, x, r)
}

#[unsafe(no_mangle)]
pub extern "C" fn atan2f(y: f32, x: f32) -> f32 {
    let r = m::atan2f(y, x);
    if !state::ucrt() && (x.is_nan() || y.is_nan()) {
        return reportf(b"atan2f\0", x, y, (r.0, MathError::Domain));
    }
    reportf(b"atan2f\0", y, x, r)
}

#[unsafe(no_mangle)]
pub extern "C" fn fmod(x: f64, y: f64) -> f64 {
    let r = if state::ucrt() { m::fmod_ucrt(x, y) } else { m::fmod(x, y) };
    report(b"fmod\0", x, y, msvcrt_nan(x.is_nan() || y.is_nan(), r))
}

#[unsafe(no_mangle)]
pub extern "C" fn fmodf(x: f32, y: f32) -> f32 {
    reportf(b"fmodf\0", x, y, msvcrt_nanf(x.is_nan() || y.is_nan(), m::fmodf(x, y)))
}

#[unsafe(no_mangle)]
pub extern "C" fn hypot(x: f64, y: f64) -> f64 {
    report(b"_hypot\0", x, y, m::hypot(x, y))
}

#[unsafe(no_mangle)]
pub extern "C" fn _hypot(x: f64, y: f64) -> f64 {
    hypot(x, y)
}

#[unsafe(no_mangle)]
pub extern "C" fn _hypotf(x: f32, y: f32) -> f32 {
    reportf(b"_hypotf\0", x, y, m::hypotf(x, y))
}

#[unsafe(no_mangle)]
pub extern "C" fn ldexp(x: f64, n: i32) -> f64 {
    report(b"ldexp\0", x, f64::from(n), m::ldexp(x, n))
}

/// frexp: an infinity or NaN gives the exponent -1; each runtime reports
/// its own cases through `_matherr` (see [`m::frexp_rt`]).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn frexp(x: f64, e: *mut i32) -> f64 {
    let (v, n, err) = m::frexp_rt(x, !state::ucrt());
    if !e.is_null() {
        // SAFETY: the caller's out pointer.
        unsafe { *e = n };
    }
    report(b"frexp\0", x, 0.0, (v, err))
}

/// modf (and modff): no errors; msvcrt gives the fraction of a negative
/// integer as +0.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn modf(x: f64, ip: *mut f64) -> f64 {
    let (frac, int) = if state::ucrt() { m::modf(x) } else { m::modf_ms(x) };
    if !ip.is_null() {
        // SAFETY: the caller's out pointer.
        unsafe { *ip = int };
    }
    frac
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn modff(x: f32, ip: *mut f32) -> f32 {
    let (frac, int) = if state::ucrt() { m::modff(x) } else { m::modff_ms(x) };
    if !ip.is_null() {
        // SAFETY: the caller's out pointer.
        unsafe { *ip = int };
    }
    frac
}

/// floor, ceil and their float forms: exact; msvcrt reports a NaN as a
/// domain error.
macro_rules! rounding {
    ($($name:ident = $f:path, $ff:ident = $fff:path;)*) => {$(
        #[unsafe(no_mangle)]
        pub extern "C" fn $name(x: f64) -> f64 {
            report(concat!(stringify!($name), "\0").as_bytes(), x, 0.0, msvcrt_nan(x.is_nan(), ($f(x), MathError::None)))
        }
        #[unsafe(no_mangle)]
        pub extern "C" fn $ff(x: f32) -> f32 {
            reportf(concat!(stringify!($ff), "\0").as_bytes(), x, 0.0, msvcrt_nanf(x.is_nan(), ($fff(x), MathError::None)))
        }
    )*};
}

rounding! {
    floor = m::floor, floorf = m::floorf;
    ceil = m::ceil, ceilf = m::ceilf;
}

/// fabs: msvcrt reports a NaN as a domain error and returns it unchanged.
#[unsafe(no_mangle)]
pub extern "C" fn fabs(x: f64) -> f64 {
    if x.is_nan() && !state::ucrt() {
        return report(b"fabs\0", x, 0.0, (x, MathError::Domain));
    }
    m::fabs(x)
}

// ----------------------------------------------- C99 through _matherr ----

#[unsafe(no_mangle)]
pub extern "C" fn log2(x: f64) -> f64 {
    report(b"log2\0", x, 0.0, m::log2(x))
}

/// expm1 reports overflow as `exp`'s, the float form as `expf`'s.
#[unsafe(no_mangle)]
pub extern "C" fn expm1(x: f64) -> f64 {
    report(b"exp\0", x, 0.0, m::expm1(x))
}

#[unsafe(no_mangle)]
pub extern "C" fn expm1f(x: f32) -> f32 {
    reportf(b"expf\0", x, 0.0, m::expm1f(x))
}

#[unsafe(no_mangle)]
pub extern "C" fn expm1l(x: f64) -> f64 {
    expm1(x)
}

#[unsafe(no_mangle)]
pub extern "C" fn remainder(x: f64, y: f64) -> f64 {
    report(b"remainder\0", x, y, m::remainder(x, y))
}

#[unsafe(no_mangle)]
pub extern "C" fn remainderf(x: f32, y: f32) -> f32 {
    reportf(b"remainderf\0", x, y, m::remainderf(x, y))
}

#[unsafe(no_mangle)]
pub extern "C" fn _logb(x: f64) -> f64 {
    report(b"_logb\0", x, 0.0, m::logb_ms(x, !state::ucrt()))
}

#[unsafe(no_mangle)]
pub extern "C" fn _logbf(x: f32) -> f32 {
    reportf(b"_logbf\0", x, 0.0, m::logb_msf(x, !state::ucrt()))
}

// ------------------------------------------------- C99, errno directly ----

macro_rules! c99 {
    ($($name:ident, $l:ident = $f:path;)*) => {$(
        #[unsafe(no_mangle)]
        pub extern "C" fn $name(x: f64) -> f64 {
            direct($f(x))
        }
        #[unsafe(no_mangle)]
        pub extern "C" fn $l(x: f64) -> f64 {
            direct($f(x))
        }
    )*};
}

c99! {
    log1p, log1pl = m::log1p;
    exp2, exp2l = m::exp2;
    acosh, acoshl = m::acosh;
    asinh, asinhl = m::asinh;
    atanh, atanhl = m::atanh;
    erf, erfl = m::erf;
    erfc, erfcl = m::erfc;
    tgamma, tgammal = m::tgamma;
    lgamma, lgammal = m::lgamma;
    logb, logbl = m::logb;
}

/// `log2l`, unlike `log2`, sets errno directly (and gives +NaN).
#[unsafe(no_mangle)]
pub extern "C" fn log2l(x: f64) -> f64 {
    direct(m::log2l(x))
}

macro_rules! c99f {
    ($($name:ident = $f:path;)*) => {$(
        #[unsafe(no_mangle)]
        pub extern "C" fn $name(x: f32) -> f32 {
            directf($f(x))
        }
    )*};
}

c99f! {
    log1pf = m::log1pf;
    log2f = m::log2f;
    exp2f = m::exp2f;
    acoshf = m::acoshf;
    asinhf = m::asinhf;
    atanhf = m::atanhf;
    erff = m::erff;
    erfcf = m::erfcf;
    tgammaf = m::tgammaf;
    lgammaf = m::lgammaf;
    logbf = m::logbf;
}

/// Exact functions without errors, double and long double.
macro_rules! exact {
    ($($name:ident, $l:ident = $f:path;)*) => {$(
        #[unsafe(no_mangle)]
        pub extern "C" fn $name(x: f64) -> f64 {
            $f(x)
        }
        #[unsafe(no_mangle)]
        pub extern "C" fn $l(x: f64) -> f64 {
            $f(x)
        }
    )*};
}

exact! {
    trunc, truncl = m::trunc;
    round, roundl = m::round;
    rint, rintl = m::rint;
    nearbyint, nearbyintl = m::rint;
    cbrt, cbrtl = m::cbrt;
}

macro_rules! exactf {
    ($($name:ident = $f:path;)*) => {$(
        #[unsafe(no_mangle)]
        pub extern "C" fn $name(x: f32) -> f32 {
            $f(x)
        }
    )*};
}

exactf! {
    truncf = m::truncf;
    roundf = m::roundf;
    rintf = m::rintf;
    nearbyintf = m::rintf;
    cbrtf = m::cbrtf;
    _chgsignf = chgsignf_;
}

fn chgsignf_(x: f32) -> f32 {
    f32::from_bits(x.to_bits() ^ 0x8000_0000)
}

macro_rules! exact2 {
    ($($name:ident, $l:ident = $f:path;)*) => {$(
        #[unsafe(no_mangle)]
        pub extern "C" fn $name(x: f64, y: f64) -> f64 {
            $f(x, y)
        }
        #[unsafe(no_mangle)]
        pub extern "C" fn $l(x: f64, y: f64) -> f64 {
            $f(x, y)
        }
    )*};
}

exact2! {
    copysign, copysignl = m::copysign;
    fdim, fdiml = m::fdim;
    fmax, fmaxl = m::fmax;
    fmin, fminl = m::fmin;
}

#[unsafe(no_mangle)]
pub extern "C" fn _copysign(x: f64, s: f64) -> f64 {
    m::copysign(x, s)
}

macro_rules! exact2f {
    ($($name:ident = $f:path;)*) => {$(
        #[unsafe(no_mangle)]
        pub extern "C" fn $name(x: f32, y: f32) -> f32 {
            $f(x, y)
        }
    )*};
}

exact2f! {
    copysignf = copysignf_;
    _copysignf = copysignf_;
    fdimf = m::fdimf;
    fmaxf = m::fmaxf;
    fminf = m::fminf;
}

fn copysignf_(x: f32, s: f32) -> f32 {
    f32::from_bits((x.to_bits() & 0x7FFF_FFFF) | (s.to_bits() & 0x8000_0000))
}

#[unsafe(no_mangle)]
pub extern "C" fn _chgsign(x: f64) -> f64 {
    -x
}

#[unsafe(no_mangle)]
pub extern "C" fn fma(x: f64, y: f64, z: f64) -> f64 {
    m::fma(x, y, z)
}

#[unsafe(no_mangle)]
pub extern "C" fn fmal(x: f64, y: f64, z: f64) -> f64 {
    m::fma(x, y, z)
}

#[unsafe(no_mangle)]
pub extern "C" fn fmaf(x: f32, y: f32, z: f32) -> f32 {
    m::fmaf(x, y, z)
}

#[unsafe(no_mangle)]
pub extern "C" fn remainderl(x: f64, y: f64) -> f64 {
    direct(m::remainderl(x, y))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn remquo(x: f64, y: f64, q: *mut i32) -> f64 {
    let (r, n, e) = m::remquo(x, y);
    if !q.is_null() {
        // SAFETY: the caller's out pointer.
        unsafe { *q = n };
    }
    direct((r, e))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn remquol(x: f64, y: f64, q: *mut i32) -> f64 {
    // SAFETY: the caller's contract.
    unsafe { remquo(x, y, q) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn remquof(x: f32, y: f32, q: *mut i32) -> f32 {
    let (r, n, e) = m::remquof(x, y);
    if !q.is_null() {
        // SAFETY: the caller's out pointer.
        unsafe { *q = n };
    }
    directf((r, e))
}

// --------------------------------------------------- neighbours, scaling ----

#[unsafe(no_mangle)]
pub extern "C" fn nextafter(x: f64, y: f64) -> f64 {
    direct(m::nextafter(x, y))
}

#[unsafe(no_mangle)]
pub extern "C" fn nextafterl(x: f64, y: f64) -> f64 {
    nextafter(x, y)
}

#[unsafe(no_mangle)]
pub extern "C" fn nexttoward(x: f64, y: f64) -> f64 {
    nextafter(x, y)
}

#[unsafe(no_mangle)]
pub extern "C" fn nexttowardl(x: f64, y: f64) -> f64 {
    nextafter(x, y)
}

/// `_nextafter`: the UCRT's is `nextafter`; msvcrt's reports NaNs as
/// domain errors and underflow to `_matherr` only.
#[unsafe(no_mangle)]
pub extern "C" fn _nextafter(x: f64, y: f64) -> f64 {
    if state::ucrt() {
        nextafter(x, y)
    } else {
        // Equal bits come back before NaNs are looked at.
        let nan_arg = (x.is_nan() || y.is_nan()) && x.to_bits() != y.to_bits();
        report(b"_nextafter\0", x, y, msvcrt_nan(nan_arg, m::nextafter_ms(x, y)))
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn nextafterf(x: f32, y: f32) -> f32 {
    directf(m::nextafterf(x, y))
}

#[unsafe(no_mangle)]
pub extern "C" fn nexttowardf(x: f32, y: f64) -> f32 {
    directf(m::nexttowardf(x, y))
}

#[unsafe(no_mangle)]
pub extern "C" fn _nextafterf(x: f32, y: f32) -> f32 {
    if state::ucrt() {
        nextafterf(x, y)
    } else {
        let r = if x.to_bits() == y.to_bits() {
            (y, MathError::None)
        } else if x == 0.0 && !y.is_nan() {
            (f32::from_bits(if y > 0.0 { 1 } else { 0x8000_0001 }), MathError::Underflow)
        } else {
            m::nextafterf(x, y)
        };
        let nan_arg = (x.is_nan() || y.is_nan()) && x.to_bits() != y.to_bits();
        reportf(b"_nextafterf\0", x, y, msvcrt_nanf(nan_arg, r))
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn scalbn(x: f64, n: i32) -> f64 {
    direct(m::scalbn_err(x, i64::from(n)))
}

#[unsafe(no_mangle)]
pub extern "C" fn scalbnl(x: f64, n: i32) -> f64 {
    scalbn(x, n)
}

/// scalbln: `long` is 32 bits on Windows.
#[unsafe(no_mangle)]
pub extern "C" fn scalbln(x: f64, n: i32) -> f64 {
    scalbn(x, n)
}

#[unsafe(no_mangle)]
pub extern "C" fn scalblnl(x: f64, n: i32) -> f64 {
    scalbn(x, n)
}

#[unsafe(no_mangle)]
pub extern "C" fn scalbnf(x: f32, n: i32) -> f32 {
    directf(m::scalbnf(x, i64::from(n)))
}

#[unsafe(no_mangle)]
pub extern "C" fn scalblnf(x: f32, n: i32) -> f32 {
    scalbnf(x, n)
}

#[unsafe(no_mangle)]
pub extern "C" fn _scalb(x: f64, n: i32) -> f64 {
    report(b"_scalb\0", x, f64::from(n), m::scalb_ms(x, i64::from(n)))
}

#[unsafe(no_mangle)]
pub extern "C" fn _scalbf(x: f32, n: i32) -> f32 {
    reportf(b"_scalbf\0", x, n as f32, m::scalb_msf(x, i64::from(n)))
}

#[unsafe(no_mangle)]
pub extern "C" fn ilogb(x: f64) -> i32 {
    m::ilogb(x)
}

#[unsafe(no_mangle)]
pub extern "C" fn ilogbl(x: f64) -> i32 {
    m::ilogb(x)
}

#[unsafe(no_mangle)]
pub extern "C" fn ilogbf(x: f32) -> i32 {
    m::ilogbf(x)
}

// -------------------------------------------------- integer conversions ----

/// `lround` and friends (`long` is 32 bits on Windows).
macro_rules! to_int {
    ($($name:ident: $arg:ty => $ret:ty = ($even:expr, $bits:expr, $top:expr);)*) => {$(
        #[unsafe(no_mangle)]
        pub extern "C" fn $name(x: $arg) -> $ret {
            let (v, e) = m::to_integer(f64::from(x), $even, $bits, $top);
            direct((0.0, e));
            v as $ret
        }
    )*};
}

to_int! {
    lround: f64 => i32 = (false, 32, false);
    lroundl: f64 => i32 = (false, 32, false);
    llround: f64 => i64 = (false, 64, true);
    llroundl: f64 => i64 = (false, 64, true);
    lrint: f64 => i32 = (true, 32, false);
    lrintl: f64 => i32 = (true, 32, false);
    llrint: f64 => i64 = (true, 64, true);
    llrintl: f64 => i64 = (true, 64, true);
    lroundf: f32 => i32 = (false, 32, true);
    llroundf: f32 => i64 = (false, 64, true);
    lrintf: f32 => i32 = (true, 32, true);
    llrintf: f32 => i64 = (true, 64, true);
}

// ----------------------------------------------------------------- NaNs ----

/// `nan(tag)`: the UCRT ignores the tag.
#[unsafe(no_mangle)]
pub extern "C" fn nan(_tag: *const u8) -> f64 {
    m::nan()
}

#[unsafe(no_mangle)]
pub extern "C" fn nanl(_tag: *const u8) -> f64 {
    m::nan()
}

#[unsafe(no_mangle)]
pub extern "C" fn nanf(_tag: *const u8) -> f32 {
    m::nan() as f32
}

// ------------------------------------------------------- classification ----

#[unsafe(no_mangle)]
pub extern "C" fn _isnan(x: f64) -> i32 {
    i32::from(x.is_nan())
}

#[unsafe(no_mangle)]
pub extern "C" fn _isnanf(x: f32) -> i32 {
    i32::from(x.is_nan())
}

#[unsafe(no_mangle)]
pub extern "C" fn _finite(x: f64) -> i32 {
    i32::from(x.is_finite())
}

#[unsafe(no_mangle)]
pub extern "C" fn _finitef(x: f32) -> i32 {
    i32::from(x.is_finite())
}

/// `_fpclass`: the `_FPCLASS_*` bit of x.
#[unsafe(no_mangle)]
pub extern "C" fn _fpclass(x: f64) -> i32 {
    m::fpclass(x)
}

#[unsafe(no_mangle)]
pub extern "C" fn _fpclassf(x: f32) -> i32 {
    m::fpclassf(x)
}

/// `_dclass` (what `fpclassify` calls in C): FP_NAN (2), FP_INFINITE (1),
/// FP_ZERO (0), FP_SUBNORMAL (-2) or FP_NORMAL (-1).
#[unsafe(no_mangle)]
pub extern "C" fn _dclass(x: f64) -> i16 {
    m::classify(x)
}

#[unsafe(no_mangle)]
pub extern "C" fn _ldclass(x: f64) -> i16 {
    m::classify(x)
}

#[unsafe(no_mangle)]
pub extern "C" fn _fdclass(x: f32) -> i16 {
    m::classifyf(x)
}

/// `_dtest` (what `fpclassify` calls in C++): as `_dclass`, by pointer.
///
/// # Safety
/// `x` points to a double.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _dtest(x: *const f64) -> i16 {
    // SAFETY: the caller's contract.
    m::classify(unsafe { *x })
}

/// # Safety
/// As for [`_dtest`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _ldtest(x: *const f64) -> i16 {
    // SAFETY: the caller's contract.
    m::classify(unsafe { *x })
}

/// # Safety
/// `x` points to a float.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _fdtest(x: *const f32) -> i16 {
    // SAFETY: the caller's contract.
    m::classifyf(unsafe { *x })
}

/// `_dsign` (`signbit`): 1 for a negative sign bit, else 0.
#[unsafe(no_mangle)]
pub extern "C" fn _dsign(x: f64) -> i32 {
    i32::from(x.is_sign_negative())
}

#[unsafe(no_mangle)]
pub extern "C" fn _ldsign(x: f64) -> i32 {
    i32::from(x.is_sign_negative())
}

#[unsafe(no_mangle)]
pub extern "C" fn _fdsign(x: f32) -> i32 {
    i32::from(x.is_sign_negative())
}

/// `_dpcomp` (`isgreater` and the other comparison macros): _FP_LT (1),
/// _FP_EQ (2) or _FP_GT (4), 0 if unordered.
#[unsafe(no_mangle)]
pub extern "C" fn _dpcomp(x: f64, y: f64) -> i32 {
    m::compare(x, y)
}

#[unsafe(no_mangle)]
pub extern "C" fn _ldpcomp(x: f64, y: f64) -> i32 {
    m::compare(x, y)
}

#[unsafe(no_mangle)]
pub extern "C" fn _fdpcomp(x: f32, y: f32) -> i32 {
    m::compare(f64::from(x), f64::from(y))
}
