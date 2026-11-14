//! Differential tests of the number parsers against the host's
//! `msvcrt.dll` and `ucrtbase.dll`.

use super::*;
use crate::host::{errno, func};
use std::ffi::c_char;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

type Strtod = unsafe extern "C" fn(*const c_char, *mut *mut c_char) -> f64;
type Strtol = unsafe extern "C" fn(*const c_char, *mut *mut c_char, i32) -> i32;
type Strtoul = unsafe extern "C" fn(*const c_char, *mut *mut c_char, i32) -> u32;
type Strtoi64 = unsafe extern "C" fn(*const c_char, *mut *mut c_char, i32) -> i64;
type Strtoui64 = unsafe extern "C" fn(*const c_char, *mut *mut c_char, i32) -> u64;
type Handler = unsafe extern "C" fn(*const u16, *const u16, *const u16, u32, usize);
type SetHandler = unsafe extern "C" fn(Handler) -> usize;

const DLLS: [(&str, bool); 2] = [("msvcrt.dll", false), ("ucrtbase.dll", true)];

fn at(s: &[u8]) -> impl Fn(usize) -> u32 + '_ {
    move |i| u32::from(s.get(i).copied().unwrap_or(0))
}

/// The runtime's strtod: (bits, used, ERANGE).
fn theirs(dll: &str, s: &str) -> (u64, usize, bool) {
    let z = format!("{s}\0");
    // SAFETY: the real signature.
    let f: Strtod = unsafe { func(dll, "strtod") };
    // SAFETY: NUL-terminated input.
    unsafe {
        *errno(dll) = 0;
        let mut end = std::ptr::null_mut();
        let v = f(z.as_ptr().cast(), &mut end);
        (v.to_bits(), end as usize - z.as_ptr() as usize, *errno(dll) == 34)
    }
}

static MSVCRT_OFF: AtomicUsize = AtomicUsize::new(0);

/// UCRT must match exactly. msvcrt's strtod is not always correctly
/// rounded (e.g. "8.422e21" comes out one unit low) while OpOS's is: its
/// end pointer and range error must match, and its value may be one unit
/// in the last place off (counted in MSVCRT_OFF).
fn check(s: &str) {
    for (dll, ucrt) in DLLS {
        let p = parse_float(at(s.as_bytes()), ucrt, b'.');
        let mine = (p.value.to_bits(), p.used, p.range);
        let real = theirs(dll, s);
        if ucrt || mine == real {
            assert_eq!(mine, real, "{dll} strtod({s:?})");
        } else {
            assert_eq!((mine.1, mine.2), (real.1, real.2), "{dll} strtod({s:?}) end or range");
            assert!(mine.0.abs_diff(real.0) <= 1, "{dll} strtod({s:?}): {:e} vs {:e}", f64::from_bits(mine.0), f64::from_bits(real.0));
            MSVCRT_OFF.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// Only UCRT.
fn check_ucrt(s: &str) {
    let p = parse_float(at(s.as_bytes()), true, b'.');
    assert_eq!((p.value.to_bits(), p.used, p.range), theirs("ucrtbase.dll", s), "ucrtbase strtod({s:?})");
}

#[test]
fn fixed_float_inputs_match() {
    for s in [
        "", " ", "  1.5x", "0x1.8p3", "0X1P-2", "0x.8", "0x1p", "0x", "0xg", "inf", "-INFINITY", "infinit", "nan", "-nan", "NaN(123)", "nan(12x", "-nan(ind)",
        "nan(snan)", "nan()", "1e400", "1e-400", "4e-320", "2.4703282292062327e-324", "1e", "1e+", "1e-", ".", ".5", "5.", "+.e1", "-.5e-1", "1,5",
        "1.7976931348623157e308", "1.7976931348623158e308", "1.7976931348623159e308", "1.#INF", "  -0", "-0.0e999", "000000000000000000001", "0.1",
        "123456789012345678901234567890e-10", "0.000000000000000000000000000000000000000001e40", "9007199254740993", "9007199254740992.5",
        "1e23", "8.98846567431158e307", "2.2250738585072011e-308", "2.2250738585072012e-308", "4.9406564584124654e-324", "1e-310",
        "0x1.fffffffffffff8p1023", "0x0.0000000000001p-1022", "0x1p-1075", "0x1.0000000000001p-1075", "0x123456789abcdef123p0", "1e9999999999999",
        "1e-9999999999999", "\t\n+7e-2z", "3.14159265358979323846264338327950288419716939937510",
    ] {
        check(s);
    }
    // The smallest subnormal's halfway point (msvcrt rounds it wrongly to 0).
    check_ucrt("2.4703282292062328e-324");
}

/// The exact decimal text of the midpoint between `a` and the next double,
/// as "0.DDD...e±X".
fn midpoint_text(a: f64) -> String {
    let lo = crate::num::Decimal::from_f64(a);
    let hi = crate::num::Decimal::from_f64(f64::from_bits(a.to_bits() + 1));
    let (lo_d, lo_e) = (&lo.digits[..lo.len], lo.exp);
    let (hi_d, hi_e) = (&hi.digits[..hi.len], hi.exp);
    // Align both expansions under a common leading position `top`.
    let top = lo_e.max(hi_e);
    let len = (top - lo_e + lo_d.len() as i32).max(top - hi_e + hi_d.len() as i32) as usize;
    let digit = |d: &[u8], e: i32, k: usize| -> u32 {
        let pos = k as i32 - (top - e);
        if pos < 0 || pos as usize >= d.len() { 0 } else { u32::from(d[pos as usize] - b'0') }
    };
    // sum[0] is a carry position above `top`.
    let mut sum = vec![0u32; len + 1];
    for k in 0..len {
        sum[k + 1] = digit(lo_d, lo_e, k) + digit(hi_d, hi_e, k);
    }
    for k in (1..=len).rev() {
        let c = sum[k] / 10;
        sum[k] %= 10;
        sum[k - 1] += c;
    }
    let mut half = vec![0u32; len + 2];
    let mut rem = 0;
    for k in 0..=len {
        let v = rem * 10 + sum[k];
        half[k] = v / 2;
        rem = v % 2;
    }
    half[len + 1] = rem * 5;
    let s: String = half.iter().map(|&d| char::from(b'0' + d as u8)).collect();
    format!("0.{}e{}", s, top + 1)
}

/// Adds `delta` to the last significant digit of a "0.DDDe±X" string.
fn bump(s: &str, delta: i32) -> String {
    let (mant, exp) = s.split_once('e').unwrap();
    let mut d: Vec<u8> = mant[2..].trim_end_matches('0').bytes().collect();
    let last = d.len() - 1;
    let v = i32::from(d[last] - b'0') + delta;
    if !(0..=9).contains(&v) {
        return s.to_string();
    }
    d[last] = b'0' + v as u8;
    format!("0.{}e{exp}", String::from_utf8(d).unwrap())
}

#[test]
fn halfway_cases_match_ucrt() {
    let mut x = 0x2545_F491_4F6C_DD1Du64;
    for _ in 0..2000 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        let a = f64::from_bits(x & 0x7FEF_FFFF_FFFF_FFFF);
        let exact = midpoint_text(a);
        check_ucrt(&exact);
        check_ucrt(&bump(&exact, 1));
        check_ucrt(&bump(&exact, -1));
    }
}

#[test]
fn random_floats_match_both_runtimes() {
    let mut x = 0x5851_F42D_4C95_7F2Du64;
    let mut n = 0;
    for k in 0..20000 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        let v = f64::from_bits(x);
        if !v.is_finite() {
            continue;
        }
        let s = match k % 5 {
            0 => format!("{v:e}"),
            1 => format!("{v:.17e}"),
            2 => format!("{v:.25e}"),
            3 => format!("{}", (x % 1_000_000_007) as f64 / 1000.0),
            _ => format!("{:.3}e{}", (x % 100_000) as f64 / 1000.0, (x >> 40) as i64 % 330),
        };
        check(&s);
        n += 1;
    }
    println!("msvcrt strtod one unit off in {} of {n} inputs", MSVCRT_OFF.load(Ordering::Relaxed));
}

static INVALID: AtomicBool = AtomicBool::new(false);

unsafe extern "C" fn on_invalid(_: *const u16, _: *const u16, _: *const u16, _: u32, _: usize) {
    INVALID.store(true, Ordering::SeqCst);
}

#[test]
fn integers_match_both_runtimes() {
    let cases: &[(&str, i32)] = &[
        ("  -123abc", 10), ("0x1F", 0), ("0x1F", 16), ("017", 0), ("0x", 16), ("0x", 0), ("0xg", 16), ("2147483648", 10), ("-2147483649", 10),
        ("4294967296", 10), ("-1", 10), ("zz", 36), ("ZZ", 36), ("  +", 10), ("12", 1), ("12", 37), ("12", -1), ("0b101", 0), ("-4294967295", 10),
        ("-4294967296", 10), ("9223372036854775807", 10), ("9223372036854775808", 10), ("-9223372036854775808", 10), ("-9223372036854775809", 10),
        ("18446744073709551615", 10), ("18446744073709551616", 10), ("-18446744073709551615", 10), ("99999999999999999999999", 10), ("0X7fffffff", 0),
        ("077777777777", 0), ("+0", 8), ("- 5", 10), ("0x-5", 16), ("", 10), ("\t\n42", 10), ("1010", 2), ("777", 8), ("-0x80000000", 16),
    ];
    // UCRT reports a bad base as an invalid parameter (by default that ends
    // the process); msvcrt only sets EINVAL. Catch the report to see it.
    // SAFETY: the real signature.
    unsafe { func::<SetHandler>("ucrtbase.dll", "_set_invalid_parameter_handler")(on_invalid) };
    for &(s, base) in cases {
        let z = format!("{s}\0");
        let p = parse_int(at(s.as_bytes()), base);
        let errno_of = |range: bool| if p.bad_base { 22 } else if range { 34 } else { 0 };
        for (dll, ucrt) in DLLS {
            // SAFETY: the real signatures; NUL-terminated input.
            let call = |f: &dyn Fn(*mut *mut c_char) -> i128| unsafe {
                *errno(dll) = 0;
                INVALID.store(false, Ordering::SeqCst);
                let mut end = std::ptr::null_mut();
                let v = f(&mut end);
                let used = if end.is_null() { 0 } else { end as usize - z.as_ptr() as usize };
                assert_eq!(INVALID.load(Ordering::SeqCst), ucrt && p.bad_base, "{dll} invalid-parameter report for {s:?} base {base}");
                (v, used, *errno(dll))
            };
            // SAFETY: the real signatures.
            let (sl, su, s64, u64f): (Strtol, Strtoul, Strtoi64, Strtoui64) =
                unsafe { (func(dll, "strtol"), func(dll, "strtoul"), func(dll, "_strtoi64"), func(dll, "_strtoui64")) };
            let zp = z.as_ptr().cast();
            let (v, r) = p.signed(32);
            assert_eq!(call(&|e| i128::from(unsafe { sl(zp, e, base) })), (i128::from(v), p.used, errno_of(r)), "{dll} strtol({s:?}, {base})");
            let (v, r) = p.unsigned(32, ucrt);
            assert_eq!(call(&|e| i128::from(unsafe { su(zp, e, base) })), (i128::from(v), p.used, errno_of(r)), "{dll} strtoul({s:?}, {base})");
            let (v, r) = p.signed(64);
            assert_eq!(call(&|e| i128::from(unsafe { s64(zp, e, base) })), (i128::from(v), p.used, errno_of(r)), "{dll} _strtoi64({s:?}, {base})");
            let (v, r) = p.unsigned(64, ucrt);
            assert_eq!(call(&|e| i128::from(unsafe { u64f(zp, e, base) })), (i128::from(v), p.used, errno_of(r)), "{dll} _strtoui64({s:?}, {base})");
        }
    }
}

type Strtof = unsafe extern "C" fn(*const c_char, *mut *mut c_char) -> f32;

/// UCRT's strtof: (bits, used, ERANGE).
fn theirs_f32(s: &str) -> (u32, usize, bool) {
    let z = format!("{s}\0");
    // SAFETY: the real signature.
    let f: Strtof = unsafe { func("ucrtbase.dll", "strtof") };
    // SAFETY: NUL-terminated input.
    unsafe {
        *errno("ucrtbase.dll") = 0;
        let mut end = std::ptr::null_mut();
        let v = f(z.as_ptr().cast(), &mut end);
        (v.to_bits(), end as usize - z.as_ptr() as usize, *errno("ucrtbase.dll") == 34)
    }
}

fn check_f32(s: &str) {
    let (v, used, range) = parse_float32(at(s.as_bytes()), true, b'.');
    assert_eq!((v.to_bits(), used, range), theirs_f32(s), "ucrtbase strtof({s:?})");
}

/// The exact decimal text of a double, as "0.DDD...e±X".
fn exact_text(v: f64) -> String {
    let d = crate::num::Decimal::from_f64(v);
    format!("0.{}e{}", core::str::from_utf8(&d.digits[..d.len]).unwrap(), d.exp + 1)
}

/// strtof rounds once, straight to float: halfway points between floats
/// and the values just above and below them, and the edges of the range.
#[test]
fn strtof_rounds_once_like_ucrt() {
    for s in [
        "1.0000000596046447753906250001", "1.00000005960464477539062500", "1.0000000596046447753906249", "1e-50", "1e-46",
        "7.006492321624085e-46", "7.006492321624086e-46", "1.4e-45", "1e-40", "1.1754943e-38", "3.4028235e38", "3.4028235677973366e38",
        "3.4028236e38", "3.5e38", "1e39", "0x1.000001p0", "0x1.0000011p0", "0x1.fffffefp127", "0x1.ffffffp127", "-0", "inf", "nan", "", "x",
        "1e400", "1e-400", "  -2.5e-3x",
    ] {
        check_f32(s);
    }
    let mut x = 0x2545_F491u32;
    for _ in 0..3000 {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        let a = f32::from_bits(x % 0x7F80_0000);
        let b = f32::from_bits(a.to_bits() + 1);
        if b.is_infinite() {
            continue;
        }
        let exact = exact_text((f64::from(a) + f64::from(b)) / 2.0);
        check_f32(&exact);
        check_f32(&bump(&exact, 1));
        check_f32(&bump(&exact, -1));
        check_f32(&format!("{a:e}"));
    }
}
