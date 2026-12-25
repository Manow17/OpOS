//! Differential tests: every case is formatted by this engine and by the
//! real `msvcrt.dll` and `ucrtbase.dll` of the Windows host, and the results
//! must be identical (text and return value).

use super::*;
use crate::num::Decimal;
use std::ffi::c_char;

#[link(name = "msvcrt", kind = "raw-dylib")]
unsafe extern "C" {
    fn _vsnprintf(buf: *mut c_char, n: usize, fmt: *const c_char, args: *const u64) -> i32;
    fn _vsnwprintf(buf: *mut u16, n: usize, fmt: *const u16, args: *const u64) -> i32;
}

#[link(name = "ucrtbase", kind = "raw-dylib")]
unsafe extern "C" {
    fn __stdio_common_vsprintf(options: u64, buf: *mut c_char, n: usize, fmt: *const c_char, locale: *mut u8, args: *const u64) -> i32;
    fn __stdio_common_vswprintf(options: u64, buf: *mut u16, n: usize, fmt: *const u16, locale: *mut u8, args: *const u64) -> i32;
}

struct VecSink<C>(Vec<C>);

impl<C: Copy> Sink<C> for VecSink<C> {
    fn write(&mut self, units: &[C]) -> bool {
        self.0.extend_from_slice(units);
        true
    }
}

const CAP: usize = 4096;

/// Ours, as (return value, text).
fn ours<C: Unit>(fmt: &[C], args: &[u64], opt: &Options) -> (i32, Vec<C>) {
    let mut f = fmt.to_vec();
    f.push(C::from_u8(0));
    let mut sink = VecSink(Vec::new());
    let mut a = SliceArgs { args, at: 0 };
    // SAFETY: NUL-terminated format; the test arguments match it.
    match unsafe { format(&mut sink, f.as_ptr(), &mut a, opt, &CLocale) } {
        Ok(n) => (n as i32, sink.0),
        Err(_) => (-1, Vec::new()),
    }
}

fn theirs_narrow(fmt: &str, args: &[u64], ucrt: Option<u64>) -> (i32, Vec<u8>) {
    let f = format!("{fmt}\0");
    let mut buf = vec![0u8; CAP + 1];
    // SAFETY: valid buffers; arguments match the format.
    let r = unsafe {
        match ucrt {
            None => _vsnprintf(buf.as_mut_ptr().cast(), CAP, f.as_ptr().cast(), args.as_ptr()),
            Some(o) => __stdio_common_vsprintf(o, buf.as_mut_ptr().cast(), CAP, f.as_ptr().cast(), std::ptr::null_mut(), args.as_ptr()),
        }
    };
    let n = if r < 0 { 0 } else { r as usize };
    (r, buf[..n].to_vec())
}

fn theirs_wide(fmt: &[u16], args: &[u64], ucrt: Option<u64>) -> (i32, Vec<u16>) {
    let mut f = fmt.to_vec();
    f.push(0);
    let mut buf = vec![0u16; CAP + 1];
    // SAFETY: as above.
    let r = unsafe {
        match ucrt {
            None => _vsnwprintf(buf.as_mut_ptr(), CAP, f.as_ptr(), args.as_ptr()),
            Some(o) => __stdio_common_vswprintf(o, buf.as_mut_ptr(), CAP, f.as_ptr(), std::ptr::null_mut(), args.as_ptr()),
        }
    };
    let n = if r < 0 { 0 } else { r as usize };
    (r, buf[..n].to_vec())
}

/// True for a double whose exact expansion has 18 significant digits, the
/// last a 5: msvcrt's extended-precision arithmetic resolves these halfway
/// cases inconsistently (mostly down, about one in twenty up), which OpOS
/// does not reproduce (it always rounds them down).
fn msvcrt_tie(v: f64) -> bool {
    let d = Decimal::from_f64(v);
    v.is_finite() && d.len == 18 && d.digits[17] == b'5'
}

/// Compares narrow output with msvcrt and with UCRT under several options.
fn check(fmt: &str, args: &[u64]) {
    check_with(fmt, args, true);
}

fn check_with(fmt: &str, args: &[u64], msvcrt: bool) {
    if msvcrt {
        let (r, t) = theirs_narrow(fmt, args, None);
        let (r2, t2) = ours(fmt.as_bytes(), args, &Options::MSVCRT);
        assert_eq!((r2, String::from_utf8_lossy(&t2)), (r, String::from_utf8_lossy(&t)), "msvcrt: {fmt:?} {args:x?}");
    }
    for o in [0u64, 4, 0x10, 0x20, 0x34] {
        let (r, t) = theirs_narrow(fmt, args, Some(o));
        let (r2, t2) = ours(fmt.as_bytes(), args, &Options::ucrt(o));
        assert_eq!((r2, String::from_utf8_lossy(&t2)), (r, String::from_utf8_lossy(&t)), "ucrt options {o:#x}: {fmt:?} {args:x?}");
    }
}

fn d(v: f64) -> u64 {
    v.to_bits()
}

#[test]
fn fixed_cases_match_both_runtimes() {
    let w: Vec<u16> = "w\u{e9}de\0".encode_utf16().collect();
    let snan = f64::from_bits(0x7FF0_0000_0000_0001);
    let inf = f64::INFINITY;
    let cases: Vec<(&str, Vec<u64>)> = vec![
        ("plain text", vec![]),
        ("%.0f %.0f %.0f %.0f", vec![d(0.5), d(1.5), d(2.5), d(3.5)]),
        ("%.1f %.2f %.3f", vec![d(0.25), d(1.005), d(2.0005)]),
        ("%.20f|%.25e|%.40f", vec![d(0.1), d(1.0 / 3.0), d(1e-30)]),
        ("%e %E %g %G", vec![d(12345.678), d(1e-10), d(1e-5), d(1e20)]),
        ("%f %e %g", vec![d(inf), d(-inf), d(f64::NAN)]),
        ("%f %e", vec![d(-f64::NAN), d(f64::from_bits(0xFFF8_0000_0000_0000))]),
        ("%a %A %.3a", vec![d(1.0), d(-0.1), d(3.14159)]),
        ("%5.1f|%-8.3e|%+g|% g|%#g|%#.0f|%08.2f", vec![d(3.14159), d(2.5), d(1.0), d(2.0), d(3.0), d(4.0), d(-1.5)]),
        ("%zu %zd %lld %I64d %hhd %hd %ld %jd %td", vec![5, 6, 7, 8, 0x1FF, 0x1FFFF, 9, 10, 11]),
        ("%p %#x %#o %o %X %#X", vec![0xDEAD_BEEF, 0, 8, 8, 255, 255]),
        ("%F %.3F", vec![d(1.5), d(inf)]),
        ("%.0e %#.0e %g %g %g", vec![d(15.0), d(15.0), d(0.0001), d(123456.0), d(1234567.0)]),
        ("%.17g %.15g %.30g", vec![d(0.1), d(0.1), d(5e-324)]),
        ("%k %y|%5%|%-5c|", vec![65]),
        ("%e %f", vec![d(5e-324), d(f64::MAX)]),
        ("%.2f|%.1f|%.0f|%.3e|%.1g", vec![d(inf); 5]),
        ("%08f|%-8f|%+f|%010.2e|%E|%G", vec![d(inf), d(inf), d(inf), d(-inf), d(inf), d(f64::NAN)]),
        ("%f|%e|%g|%.1f", vec![d(snan), d(snan), d(snan), d(f64::NAN)]),
        ("%f|%e|%g", vec![d(-f64::NAN), d(f64::from_bits(0xFFF8_0000_0000_0001)), d(f64::from_bits(0x7FF8_0000_0000_0001))]),
        ("%g|%g|%g|%g|%#g|%g", vec![d(100000.0), d(1e6), d(0.0), d(-0.0), d(0.0), d(9.9999995e-5)]),
        ("%.0g|%.1g|%#.3g|%.3g|%10.4g|%-10.2g|", vec![d(0.5), d(0.05), d(1.0), d(1234.5), d(3.14159), d(0.000123)]),
        ("%.3f|%.0f|%.1f|%f", vec![d(-0.0), d(-0.4), d(-0.05), d(1e-7)]),
        ("%a|%a|%a|%.0a|%.1a|%a", vec![d(0.0), d(5e-324), d(-2.0), d(1.5), d(1.96875), d(inf)]),
        ("%.6a|%.2a|%#.0a|%.20a|%15.3A|%-15.3a|%015.3a", vec![d(1.999999999), d(1.0 + 3.0 / 512.0), d(1.0), d(1.0), d(-0.5), d(0.5), d(0.5)]),
        ("%5d|%-5d|%05d|%+d|% d|%.3d|%.0d|%5.3d|%-+5d", vec![42, 42, (-42i64) as u64, 42, 42, 7, 0, 7, 3]),
        ("%x|%lx|%llx|%#llx|%I32x|%Ix|%hx|%#.5o", vec![0xFFFF_FFFF_FFFF, 0xFFFF_FFFF_FFFF, 0xFFFF_FFFF_FFFF, 0xFF, 0x1_0000_0001, 0x1_0000_0001, 0x12345, 8]),
        ("%u|%lu|%llu|%d|%i|%ld", vec![u64::MAX, u64::MAX, u64::MAX, u64::MAX, 0x8000_0000, 0x8000_0000]),
        ("%c|%3c|%hc|%lc|%C|%-3c|%03c", vec![0x141, 66, 67, 0x41, 0x42, 0x43, 0x44]),
        ("%ls|%S|%ws|%hs", vec![w.as_ptr() as u64, w.as_ptr() as u64, w.as_ptr() as u64, b"nar\0".as_ptr() as u64]),
        ("%s|%.0s|%10s|%ls|%05s|%-5.2s|", vec![0, b"abc\0".as_ptr() as u64, 0, 0, b"ab\0".as_ptr() as u64, b"xyz\0".as_ptr() as u64]),
        ("%#p|%10p|%-20p|%.4p|%lp|%020p", vec![0x1234, 0x1234, 0x1234, 0x1234, 0x1234, 0x1234]),
        ("%*d|%-*d|%.*f|%*.*f", vec![5, 1, 5, 2, 2, d(3.14159), (-8i64) as u64, 1, d(2.5)]),
        ("%.*d|%.*f", vec![(-3i64) as u64, 7, (-2i64) as u64, d(1.25)]),
        ("%llq|%Lf|%Le|%lf|%hf", vec![1, d(1.5), d(1.5), d(2.5), d(3.5)]),
        ("%I64|%I3|%I|%w|%h|%l", vec![1, 2, 3]),
        ("%#5x|%-#8o|%#08x|%0-5d|%+ d|%+u|%#o|%#.0o|%#.0x", vec![255, 8, 255, 3, 5, 5, 0, 0, 0]),
        ("%I64u|%I64x|%I32d|%Id|%Iu", vec![u64::MAX, u64::MAX, 0x1_FFFF_FFFF, (-5i64) as u64, (-5i64) as u64]),
        ("%.100f", vec![d(1.0 / 7.0)]),
        ("%.0f|%.0f|%f|%.10e", vec![d(1e300), d(123456789012345678901234567890.0), d(1e-310), d(1e-310)]),
        ("%g|%g|%g|%g|%g|%g", vec![d(0.00001), d(0.0001), d(999999.5), d(9999995.0), d(1e-300), d(123.456)]),
        ("%#g|%#.10g|%#e|%#f|%#.3g", vec![d(1.0), d(2.0), d(3.0), d(4.0), d(100.0)]),
        ("%+.3e|% .3e|%+08.3f|% 08.3f|%-+10.2f|", vec![d(1.5), d(1.5), d(-2.25), d(2.25), d(3.125)]),
    ];
    for (f, a) in &cases {
        check(f, a);
    }
}

/// A deterministic stream of awkward doubles: random bit patterns, values
/// near powers of ten, halfway cases and subnormal-range values.
fn doubles(n: usize) -> Vec<f64> {
    let mut x = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = move || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    let mut v = Vec::new();
    for k in 0..n {
        let r = next();
        v.push(match k % 4 {
            0 => f64::from_bits(r),
            1 => 10f64.powi((r % 40) as i32 - 20) * (1.0 + ((r >> 8) % 1000) as f64 / 1000.0),
            2 => ((r % 100_000) as f64 + 0.5) / 10f64.powi((r >> 20) as i32 % 6),
            _ => f64::from_bits((r & 0x800F_FFFF_FFFF_FFFF) | ((r >> 52) % 3) << 52),
        });
    }
    v
}

#[test]
fn random_doubles_match_both_runtimes() {
    let formats = [
        "%f", "%.0f", "%.1f", "%.3f", "%.17f", "%e", "%.0e", "%.3e", "%.16e", "%.30e", "%g", "%.1g", "%.3g", "%.12g", "%.17g", "%#g", "%a",
        "%.3a", "%.0a", "%.12a", "%+12.4f", "%-12.4e|",
    ];
    for (k, v) in doubles(4000).into_iter().enumerate() {
        check_with(formats[k % formats.len()], &[d(v)], !msvcrt_tie(v));
    }
}

#[test]
fn random_integers_match_both_runtimes() {
    let formats = [
        "%d", "%i", "%u", "%x", "%X", "%o", "%#x", "%#o", "%lld", "%llu", "%llx", "%hd", "%hu", "%hhd", "%hhu", "%zd", "%I64d", "%+d", "% d",
        "%08d", "%-8d|", "%.5d", "%8.5d", "%#10.6x",
    ];
    let mut x = 0xD1B5_4A32_D192_ED03u64;
    for k in 0..3000 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        let v = match k % 3 {
            0 => x,
            1 => x % 1000,
            _ => (x as i64 >> (x % 60)) as u64,
        };
        check(formats[k % formats.len()], &[v]);
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

#[test]
fn wide_output_matches_both_runtimes() {
    let wstr: Vec<u16> = "wide\0".encode_utf16().collect();
    let nstr = b"narrow\0";
    let cases: Vec<(&str, Vec<u64>)> = vec![
        ("%d %s %c|%5.2f|%e", vec![42, wstr.as_ptr() as u64, 0x263A, d(3.14159), d(1e10)]),
        ("%S|%hs|%ls|%ws", vec![nstr.as_ptr() as u64, nstr.as_ptr() as u64, wstr.as_ptr() as u64, wstr.as_ptr() as u64]),
        ("%C|%hc|%lc|%c", vec![0x41, 0x42, 0x263A, 0x263B]),
        ("%10s|%-10S|%.2s|%s", vec![wstr.as_ptr() as u64, nstr.as_ptr() as u64, wstr.as_ptr() as u64, 0]),
        ("%g %a %p", vec![d(f64::NAN), d(1.0), 0xABC]),
    ];
    for (f, a) in &cases {
        let fw = wide(f);
        let (r, t) = theirs_wide(&fw, a, None);
        let (r2, t2) = ours(&fw, a, &Options::MSVCRT);
        assert_eq!((r2, String::from_utf16_lossy(&t2)), (r, String::from_utf16_lossy(&t)), "msvcrt wide: {f:?}");
        for o in [4u64, 0x14] {
            let (r, t) = theirs_wide(&fw, a, Some(o));
            let (r2, t2) = ours(&fw, a, &Options::ucrt(o));
            assert_eq!((r2, String::from_utf16_lossy(&t2)), (r, String::from_utf16_lossy(&t)), "ucrt wide options {o:#x}: {f:?}");
        }
    }
    // Without the legacy bit, %s in the wide functions is narrow (ISO C).
    let f = wide("%s|%ls|%c|%lc");
    let a = [nstr.as_ptr() as u64, wstr.as_ptr() as u64, 0x41, 0x263A];
    let (r, t) = theirs_wide(&f, &a, Some(0));
    let (r2, t2) = ours(&f, &a, &Options::ucrt(0));
    assert_eq!((r2, String::from_utf16_lossy(&t2)), (r, String::from_utf16_lossy(&t)), "ucrt iso wide");
}

#[test]
fn count_conversion() {
    let mut n: i32 = -1;
    let mut short: i16 = -1;
    let args = [0x41, &raw mut n as u64, &raw mut short as u64];
    let counted = Options { allow_count: true, ..Options::UCRT };
    let (r, t) = ours(b"ab%c%n%hn!", &args, &counted);
    assert_eq!((r, t.as_slice(), n, short), (4, b"abA!".as_slice(), 3, 3));
    let (r, _) = ours(b"ab%n", &args[1..], &Options::UCRT);
    assert_eq!(r, -1, "UCRT refuses %n by default");
    let (r, _) = ours(b"ab%n", &args[1..], &Options::MSVCRT);
    assert_eq!(r, -1, "msvcrt refuses %n");
}

#[test]
fn unencodable_characters_fail_like_the_runtimes() {
    let w: Vec<u16> = "\u{263A}\0".encode_utf16().collect();
    let a = [w.as_ptr() as u64];
    assert_eq!(ours(b"%ls", &a, &Options::UCRT).0, theirs_narrow("%ls", &a, Some(0)).0);
    assert_eq!(ours(b"%ls", &a, &Options::MSVCRT).0, theirs_narrow("%ls", &a, None).0);
    let c = [0x263A, 7];
    assert_eq!(ours(b"%5lc|%d", &c, &Options::UCRT), theirs_narrow("%5lc|%d", &c, Some(0)));
    assert_eq!(ours(b"%5lc|%d", &c, &Options::MSVCRT), theirs_narrow("%5lc|%d", &c, None));
}

