//! `<math.h>`: [`opos_rtl::math`] with `errno` and the `_matherr` hook.
//!
//! An argument outside a function's domain sets EDOM; poles, overflow and
//! underflow set ERANGE. A program that registered a handler with
//! `__setusermatherr` gets called first with the `_exception` record; when
//! it returns non-zero errno is left alone, and its `retval` is the result
//! either way.

use crate::state::{self, EDOM, ERANGE};
use opos_rtl::math::{self as m, MathError};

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

/// Reports an error of function `name` (NUL-terminated) and returns the
/// result to give the caller.
fn report(name: &'static [u8], a: f64, b: f64, (v, e): m::Out) -> f64 {
    let (kind, errno) = match e {
        MathError::None => return v,
        MathError::Domain => (1, EDOM),
        MathError::Pole => (2, ERANGE),
        MathError::Overflow => (3, ERANGE),
        MathError::Underflow => (4, ERANGE),
    };
    // SAFETY: the handler the program registered.
    if let Some(h) = unsafe { USER_MATHERR } {
        let mut x = Exception { kind, name: name.as_ptr(), arg1: a, arg2: b, retval: v };
        // SAFETY: as above.
        if unsafe { h(&mut x) } == 0 {
            state::set_errno(errno);
        }
        return x.retval;
    }
    state::set_errno(errno);
    v
}

macro_rules! unary {
    ($($name:ident = $f:path;)*) => {$(
        #[unsafe(no_mangle)]
        pub extern "C" fn $name(x: f64) -> f64 {
            report(concat!(stringify!($name), "\0").as_bytes(), x, 0.0, $f(x))
        }
    )*};
}

unary! {
    sqrt = m::sqrt;
    exp = m::exp;
    expm1 = m::expm1;
    log = m::log;
    log10 = m::log10;
    log2 = m::log2;
    log1p = m::log1p;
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

#[unsafe(no_mangle)]
pub extern "C" fn pow(x: f64, y: f64) -> f64 {
    report(b"pow\0", x, y, m::pow(x, y))
}

#[unsafe(no_mangle)]
pub extern "C" fn atan2(y: f64, x: f64) -> f64 {
    report(b"atan2\0", y, x, m::atan2(y, x))
}

#[unsafe(no_mangle)]
pub extern "C" fn fmod(x: f64, y: f64) -> f64 {
    let r = if state::ucrt() { m::fmod_ucrt(x, y) } else { m::fmod(x, y) };
    report(b"fmod\0", x, y, r)
}

#[unsafe(no_mangle)]
pub extern "C" fn hypot(x: f64, y: f64) -> f64 {
    report(b"hypot\0", x, y, m::hypot(x, y))
}

#[unsafe(no_mangle)]
pub extern "C" fn _hypot(x: f64, y: f64) -> f64 {
    hypot(x, y)
}

#[unsafe(no_mangle)]
pub extern "C" fn ldexp(x: f64, n: i32) -> f64 {
    report(b"ldexp\0", x, f64::from(n), m::ldexp(x, n))
}

#[unsafe(no_mangle)]
pub extern "C" fn scalbn(x: f64, n: i32) -> f64 {
    m::scalbn(x, n)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn frexp(x: f64, e: *mut i32) -> f64 {
    let (v, n) = m::frexp(x);
    if !e.is_null() {
        // SAFETY: the caller's out pointer.
        unsafe { *e = n };
    }
    v
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn modf(x: f64, ip: *mut f64) -> f64 {
    let (frac, int) = m::modf(x);
    if !ip.is_null() {
        // SAFETY: the caller's out pointer.
        unsafe { *ip = int };
    }
    frac
}

macro_rules! exact {
    ($($name:ident = $f:path;)*) => {$(
        #[unsafe(no_mangle)]
        pub extern "C" fn $name(x: f64) -> f64 {
            $f(x)
        }
    )*};
}

exact! {
    floor = m::floor;
    ceil = m::ceil;
    fabs = m::fabs;
    trunc = m::trunc;
    round = m::round;
    rint = m::rint;
    nearbyint = m::rint;
}

#[unsafe(no_mangle)]
pub extern "C" fn copysign(x: f64, s: f64) -> f64 {
    m::copysign(x, s)
}

#[unsafe(no_mangle)]
pub extern "C" fn _copysign(x: f64, s: f64) -> f64 {
    m::copysign(x, s)
}

#[unsafe(no_mangle)]
pub extern "C" fn _chgsign(x: f64) -> f64 {
    -x
}

#[unsafe(no_mangle)]
pub extern "C" fn _isnan(x: f64) -> i32 {
    i32::from(x.is_nan())
}

#[unsafe(no_mangle)]
pub extern "C" fn _finite(x: f64) -> i32 {
    i32::from(x.is_finite())
}
