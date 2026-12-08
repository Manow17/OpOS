//! Differential tests: every case is scanned by this engine and by the real
//! `msvcrt.dll` and `ucrtbase.dll` of the Windows host; the return value,
//! errno and every byte of every argument buffer must be identical. (No
//! case makes the UCRT report an invalid parameter: bad formats only end
//! the scan.)

use super::*;
use crate::fmt::SliceArgs;
use std::ffi::c_char;
use std::sync::Mutex;

type Narrow = unsafe extern "C" fn(*const c_char, *const c_char, ...) -> i32;
type Wide = unsafe extern "C" fn(*const u16, *const u16, ...) -> i32;

#[link(name = "msvcrt", kind = "raw-dylib")]
unsafe extern "C" {
    fn sscanf(s: *const c_char, f: *const c_char, ...) -> i32;
    fn sscanf_s(s: *const c_char, f: *const c_char, ...) -> i32;
    fn swscanf(s: *const u16, f: *const u16, ...) -> i32;
    fn swscanf_s(s: *const u16, f: *const u16, ...) -> i32;
    fn _snscanf(s: *const c_char, n: usize, f: *const c_char, ...) -> i32;
}

#[link(name = "ucrtbase", kind = "raw-dylib")]
unsafe extern "C" {
    fn __stdio_common_vsscanf(options: u64, s: *const c_char, n: usize, f: *const c_char, locale: *mut u8, va: *const u64) -> i32;
    fn __stdio_common_vswscanf(options: u64, s: *const u16, n: usize, f: *const u16, locale: *mut u8, va: *const u64) -> i32;
}

/// The runtimes' errno is per thread, but some cases could share one
/// thread's state: one case at a time.
static LOCK: Mutex<()> = Mutex::new(());

/// An argument: a buffer of `n` bytes (its address is the slot) or a value.
#[derive(Clone, Copy, Debug)]
enum A {
    B(usize),
    V(u64),
}
use A::*;

const SLOTS: usize = 12;
const FILL: u8 = 0xCC;

/// The buffers of one call and the slots pointing at them.
struct Frame {
    bufs: Vec<Vec<u8>>,
    slots: [u64; SLOTS],
}

impl Frame {
    fn new(spec: &[A]) -> Frame {
        let mut bufs = Vec::new();
        let mut slots = [0u64; SLOTS];
        for (i, a) in spec.iter().enumerate() {
            match *a {
                B(n) => {
                    bufs.push(vec![FILL; n]);
                    slots[i] = bufs.last().unwrap().as_ptr() as u64;
                }
                V(v) => slots[i] = v,
            }
        }
        Frame { bufs, slots }
    }
}

/// What one call did.
#[derive(PartialEq, Clone)]
struct Seen {
    ret: i32,
    errno: i32,
    invalid: bool,
    bufs: Vec<String>,
}

impl std::fmt::Debug for Seen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let n = self.bufs.iter().rposition(|b| !b.is_empty()).map_or(0, |p| p + 1);
        write!(f, "ret {} errno {}{} [{}]", self.ret, self.errno, if self.invalid { " INVALID" } else { "" }, self.bufs[..n].join(" | "))
    }
}

fn hex(b: &[u8]) -> String {
    // Trailing fill bytes are left out for readability.
    let end = b.iter().rposition(|&x| x != FILL).map_or(0, |p| p + 1);
    b[..end].iter().map(|x| format!("{x:02x}")).collect::<Vec<_>>().join(" ")
}

fn seen(ret: i32, errno: i32, invalid: bool, f: &Frame) -> Seen {
    Seen { ret, errno, invalid, bufs: f.bufs.iter().map(|b| hex(b)).collect() }
}

fn default_args() -> Vec<A> {
    vec![B(64); 10]
}

/// Runs the real function with errno cleared and the handler flag reset.
fn real(dll: &str, call: impl FnOnce(&Frame) -> i32, spec: &[A]) -> Seen {
    let f = Frame::new(spec);
    let e = crate::host::errno(dll);
    // SAFETY: the runtime's errno.
    unsafe { *e = 0 };
    let r = call(&f);
    // SAFETY: as above.
    let errno = unsafe { *e };
    seen(r, errno, false, &f)
}

fn ours<C: Unit>(input: &[C], len: usize, fmt: &[C], spec: &[A], opt: &Options) -> Seen {
    ours_counted(input, len, true, fmt, spec, opt)
}

fn ours_counted<C: Unit>(input: &[C], len: usize, nul_ends: bool, fmt: &[C], spec: &[A], opt: &Options) -> Seen {
    let f = Frame::new(spec);
    let mut inp = StrInput { p: input.as_ptr(), len, at: 0, nul_ends };
    let mut args = SliceArgs { args: &f.slots, at: 0 };
    let space = WideSpace { loc: &CLocale, msvcrt: opt.msvcrt };
    let loc: &dyn Locale = if C::WIDE { &space } else { &CLocale };
    // SAFETY: NUL-terminated format; buffers of 64 bytes for the cases.
    let o = unsafe { scan(&mut inp, fmt.as_ptr(), &mut args, opt, loc) };
    let errno = match o.error {
        Some(Error::BufferTooSmall) => 12,
        None if o.ilseq => 42,
        None if o.range => 34,
        None => 0,
    };
    seen(o.value, errno, false, &f)
}

fn z(b: &[u8]) -> Vec<u8> {
    let mut v = b.to_vec();
    v.push(0);
    v
}

fn w(b: &[u8]) -> Vec<u16> {
    // Bytes are Latin-1 characters.
    let mut v: Vec<u16> = b.iter().map(|&x| u16::from(x)).collect();
    v.push(0);
    v
}

/// UCRT option sets compared for narrow and wide cases (secure ones add 1).
const UCRT_OPTIONS: [u64; 4] = [0, 2, 4, 6];

/// Differences of one case, grouped: (Windows, ours) -> the variants.
#[derive(Default)]
struct Report(Vec<(String, Seen, Seen, Vec<String>)>, bool);

impl Report {
    fn add(&mut self, case: &str, variant: String, theirs: Seen, mine: Seen) {
        if theirs == mine && !self.1 {
            return;
        }
        match self.0.iter_mut().find(|(c, t, m, _)| c == case && *t == theirs && *m == mine) {
            Some(e) => e.3.push(variant),
            None => self.0.push((case.to_string(), theirs, mine, vec![variant])),
        }
    }
    fn check(self) {
        if self.0.is_empty() {
            return;
        }
        let lines: Vec<String> =
            self.0.iter().map(|(c, t, m, v)| format!("{c} [{}]
    windows {t:?}
    ours    {m:?}", v.join(","))).collect();
        panic!("{} differences:
{}", lines.len(), lines.join("
"));
    }
}

fn show(input: &[u8]) -> String {
    input.iter().map(|&b| if (0x20..0x7F).contains(&b) { (b as char).to_string() } else { format!("<{b:02x}>") }).collect()
}

/// Compares one narrow case with both runtimes.
fn narrow_case(rep: &mut Report, input: &[u8], fmt: &str, spec: &[A], secure: bool) {
    let case = format!("{:?} {fmt:?}", show(input));
    let (s, f) = (z(input), z(fmt.as_bytes()));
    let call: Narrow = if secure { sscanf_s } else { sscanf };
    let theirs = real(
        "msvcrt",
        |fr| {
            let a = fr.slots;
            // SAFETY: valid strings; the buffers cover what the format writes.
            unsafe { call(s.as_ptr().cast(), f.as_ptr().cast(), a[0], a[1], a[2], a[3], a[4], a[5], a[6], a[7], a[8], a[9], a[10], a[11]) }
        },
        spec,
    );
    let mine = ours(&s, usize::MAX, &f, spec, &Options { secure, ..Options::MSVCRT });
    rep.add(&case, "ms".into(), theirs, mine);
    for o in UCRT_OPTIONS {
        let o = o | u64::from(secure);
        // SAFETY: as above.
        let theirs = real(
            "ucrtbase",
            |fr| unsafe { __stdio_common_vsscanf(o, s.as_ptr().cast(), usize::MAX, f.as_ptr().cast(), std::ptr::null_mut(), fr.slots.as_ptr()) },
            spec,
        );
        let mine = ours(&s, usize::MAX, &f, spec, &Options::ucrt(o));
        rep.add(&case, format!("u{o}"), theirs, mine);
    }
}

fn wide_case(rep: &mut Report, input: &[u8], fmt: &str, spec: &[A], secure: bool) {
    let case = format!("{:?} {fmt:?}", show(input));
    let (s, f) = (w(input), w(fmt.as_bytes()));
    let call: Wide = if secure { swscanf_s } else { swscanf };
    let theirs = real(
        "msvcrt",
        |fr| {
            let a = fr.slots;
            // SAFETY: as in `narrow_case`.
            unsafe { call(s.as_ptr(), f.as_ptr(), a[0], a[1], a[2], a[3], a[4], a[5], a[6], a[7], a[8], a[9], a[10], a[11]) }
        },
        spec,
    );
    let mine = ours(&s, usize::MAX, &f, spec, &Options { secure, ..Options::MSVCRT });
    rep.add(&case, "msW".into(), theirs, mine);
    for o in UCRT_OPTIONS {
        let o = o | u64::from(secure);
        // SAFETY: as above.
        let theirs = real(
            "ucrtbase",
            |fr| unsafe { __stdio_common_vswscanf(o, s.as_ptr(), usize::MAX, f.as_ptr(), std::ptr::null_mut(), fr.slots.as_ptr()) },
            spec,
        );
        let mine = ours(&s, usize::MAX, &f, spec, &Options::ucrt(o));
        rep.add(&case, format!("u{o}W"), theirs, mine);
    }
}

fn run_cases(cases: &[(&[u8], &str)], wide_too: bool) {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut rep = Report::default();
    for &(input, fmt) in cases {
        narrow_case(&mut rep, input, fmt, &default_args(), false);
        if wide_too {
            wide_case(&mut rep, input, fmt, &default_args(), false);
        }
    }
    rep.check();
}

#[test]
fn integers() {
    let cases: &[(&[u8], &str)] = &[
        (b"123", "%d"),
        (b"-123", "%d"),
        (b"+7", "%d"),
        (b"  42  ", "%d"),
        (b"4294967296", "%d"),
        (b"99999999999999999999", "%d"),
        (b"99999999999999999999", "%lld"),
        (b"-2147483649", "%d"),
        (b"0x1A", "%x"),
        (b"0X1a", "%X"),
        (b"1A", "%x"),
        (b"0x", "%x%n"),
        (b"0xg", "%x%n%s"),
        (b"0x", "%i%n"),
        (b"012", "%i"),
        (b"0x12", "%i"),
        (b"09", "%i%n"),
        (b"08", "%o%n"),
        (b"-0x10", "%i"),
        (b"123", "%2d%d"),
        (b"-5", "%1d%n"),
        (b"+", "%d"),
        (b"-", "%d"),
        (b"- 5", "%d"),
        (b"x", "%d"),
        (b"", "%d"),
        (b"   ", "%d"),
        (b"12 34", "%d %d"),
        (b"12,34", "%d,%d"),
        (b"12 ,34", "%d,%d"),
        (b"12", "%d%d"),
        (b"12 ", "%d%d"),
        (b"5", "%*d%d"),
        (b"5 6", "%*d%d"),
        (b"300", "%hhd"),
        (b"70000", "%hd"),
        (b"5000000000", "%lld"),
        (b"5000000000", "%I64d"),
        (b"5000000000", "%I32d"),
        (b"5000000000", "%Id"),
        (b"5000000000 5000000000", "%jd %zd"),
        (b"5000000000", "%td"),
        (b"5000000000", "%ld"),
        (b"5000000000", "%Ld"),
        (b"5000000000", "%hhhd"),
        (b"5000000000", "%lu"),
        (b"-1", "%u"),
        (b"-1", "%llu"),
        (b"123abc", "%d%s"),
        (b"ff", "%p"),
        (b"0x10", "%p"),
        (b"-0x10", "%p"),
        (b"12345678", "%3d%3d%3d"),
        (b"1 2 3 4 5 6 7 8 9 10", "%d %d %d %d %d %d %d %d %d %d"),
        (b"077", "%o"),
        (b"1e5", "%d%n"),
        (b"12", "%0d"),
        (b"12", "%n"),
        (b"", "%n"),
        (b"12", "%hn%d%hhn%lln"),
        (b"ab", "a%nb%n"),
        (b"12", "%*n%d"),
        (b"fF", "%2x"),
        (b"z", "%x"),
        (b"Zz", "%i"),
        (b"0", "%x"),
        (b"0", "%i"),
        (b"00x5", "%i%s"),
        (b"0x0x5", "%x%s"),
        (b"0b101", "%i%s"),
        (b"12", "%I"),
        (b"12", "%I6d"),
        (b"12", "%w"),
        (b"12", "%wd"),
        (b"18446744073709551616", "%llu"),
        (b"  \t\n\x0b\x0c\r12", "%d"),
        (b"\xa012", "%d"),
        (b"0x10", "%I"),
        (b"10", "%Ix"),
        (b"12", "%I3d"),
        (b"12z5", "%Iz%d"),
        (b"12", "%Iy"),
        (b"12", "%I32"),
        (b"12", "%I64"),
        (b"12", "%hld"),
        (b"12", "%lhd"),
        (b"12", "%Fd"),
        (b"12", "%Nd"),
        (b"12 34", "%lp %hp"),
        (b"12", "%llp"),
        (b"9223372036854775808", "%lld"),
        (b"-9223372036854775808", "%lld"),
        (b"-9223372036854775809", "%lld"),
        (b"18446744073709551615", "%llu"),
        (b"-18446744073709551615", "%llu"),
        (b"-18446744073709551616", "%llu"),
        (b"0x8000000000000000", "%lli"),
        (b"ffffffffffffffffff", "%llx"),
        (b"99999999999", "%u"),
        (b"-99999999999", "%d"),
        (b"77777777777777777777777", "%llo"),
        (b"0x5", "%2x"),
        (b"0x", "%2x%n"),
        (b"-x", "%d%s"),
        (b"12", "%D%n"),
        (b"12", "%lD"),
        (b"-", "%1d"),
        (b"0x", "%2i%n"),
        (b"0x", "%3x%n"),
        (b"0x5", "%1x%n"),
        (b"0x5", "%2x%n"),
        (b"0x5", "%1i%n"),
        (b"0x5", "%3i%n"),
        (b"-0x5", "%2x%n"),
        (b"-0x5", "%3x%n"),
        (b"-0", "%2x%n"),
        (b"0", "%1d%n"),
    ];
    run_cases(cases, true);
}

#[test]
fn literals_and_directives() {
    let cases: &[(&[u8], &str)] = &[
        (b"abc", "abc"),
        (b"abc", "abd"),
        (b"ab", "abc"),
        (b"", "abc"),
        (b"", ""),
        (b"", " "),
        (b"a b", "a b"),
        (b"ab", "a b"),
        (b"a  b", "ab"),
        (b"%5", "%%%d"),
        (b" %5", "%%%d"),
        (b" %5", " %%%d"),
        (b"5%", "%d%%"),
        (b"5 %", "%d%%"),
        (b"5", "%d%%"),
        (b"x", "x%d"),
        (b"x5", "x%d"),
        (b"", "%%"),
        (b"5", "%"),
        (b"5", "%5"),
        (b"5", "%*"),
        (b"5", "%l"),
        (b"x", "%y"),
        (b"5x", "%d%y"),
        (b"5 x", "%d %y"),
        (b"5", "%d%y"),
        (b"5", "%Z"),
        (b"5", "%D"),
        (b"5", "%U"),
        (b"5", "%O"),
        (b"5 6", "%d\t%d"),
        (b"5\n6", "%d%d"),
        (b"5", "%d "),
        (b"5", "%*d"),
        (b"5", "%*d "),
        (b"", "%*d"),
        (b"5", "%*d%n"),
        (b"a", "%*d"),
        (b"abc", "%S %n"),
        (b"5", "%d %n"),
        (b"5", "%d%n %n"),
        (b"5 ", "%d %n"),
        (b"5", "%dx%n"),
        (b"", " %n"),
        (b"", "%n%d%n"),
    ];
    run_cases(cases, true);
}

#[test]
fn floats() {
    let long_digits = format!("0.{}1", "0".repeat(40));
    let many = "1".repeat(55);
    let cases: Vec<(&[u8], &str)> = vec![
        (b"1.5", "%f"),
        (b"1.5", "%lf"),
        (b"-1.5e3", "%lf"),
        (b"1e", "%lf%n"),
        (b"1e+", "%lf%n"),
        (b"1e-x", "%lf%n%s"),
        (b"1e5x", "%lf%s"),
        (b".5", "%lf"),
        (b".", "%lf%n"),
        (b"-.", "%lf%n"),
        (b"5.", "%lf%n"),
        (b"inf", "%lf"),
        (b"INF", "%f"),
        (b"-infinity", "%lf"),
        (b"infx", "%lf%s"),
        (b"infinite", "%lf%s"),
        (b"in", "%lf%n"),
        (b"ix", "%lf%n%s"),
        (b"nan", "%lf"),
        (b"nan", "%f"),
        (b"-nan", "%lf"),
        (b"nan(123)", "%lf%n"),
        (b"nan(", "%lf%n"),
        (b"nan(ind)", "%lf"),
        (b"nan(snan)", "%lf"),
        (b"NaN(abc_9)x", "%lf%s"),
        (b"nan()", "%lf%n"),
        (b"0x1.8p3", "%lf"),
        (b"0x1.8p3", "%f"),
        (b"0X1P-2", "%lf"),
        (b"0x", "%lf%n"),
        (b"0x.p1", "%lf%n"),
        (b"0xg", "%lf%s"),
        (b"0x1p", "%lf%n"),
        (b"0x1.", "%lf%n"),
        (b"0x.8", "%lf%n"),
        (b"0x1e3", "%lf"),
        (b"1.5", "%3lf%n"),
        (b"123456", "%3lf%lf"),
        (b"1e400", "%lf"),
        (b"1e-400", "%lf"),
        (b"1e40", "%f"),
        (b"3.4028235677973366e38", "%f"),
        (b"0.1", "%f"),
        (b"1.00000005960464477539062501", "%f"),
        (b"1.000000059604644775390625", "%f"),
        (b"1.5", "%Lf"),
        (b"1.5 2.5 3.5 4.5 5.5 6.5 7.5 8.5", "%e %g %a %E %F %G %A %le"),
        (long_digits.as_bytes(), "%lf"),
        (many.as_bytes(), "%lf"),
        (b"1,5", "%lf%s"),
        (b"+-1", "%lf"),
        (b"-", "%lf"),
        (b"+", "%lf%n"),
        (b"e5", "%lf%n"),
        (b"1.2.3", "%lf%lf"),
        (b"-0", "%lf"),
        (b"00012.5000", "%lf"),
        (b"1e0005", "%lf"),
        (b"1E5", "%lf"),
        (b"2.5e-3", "%2lf%lf"),
        (b"1e5", "%2lf%n"),
        (b"-1", "%1lf%n"),
        (b"4.9e-324", "%lf"),
        (b"2.4703282292062327e-324", "%lf"),
        (b"1.17549435e-38", "%f"),
        (b"7e-46", "%f"),
        (b"1e-50", "%f"),
        (b"1.5", "%llf"),
        (b"1.5", "%hf"),
        (b"1.5", "%hhf"),
        (b"1.5", "%I64f"),
        (b"1.5", "%wf"),
        (b"1.5", "%E"),
        (b"1.5", "%F"),
        (b"1.5", "%G"),
        (b"1.5", "%A"),
        (b"1.5", "%a"),
        (b"3.40282356e38", "%f"),
        (b"3.4028236e38", "%f"),
        (b"3.40282357e38", "%f"),
        (b"-3.4028235677973366e38", "%f"),
        (b"1.000000178813934326171875", "%f"),
        (b"1.0000000894069671630859375", "%f"),
        (b"3.4028235677973362e38", "%f"),
        (b"nan(snan)", "%f"),
        (b"nan(ind)", "%f"),
        (b"-nan(ind)", "%lf"),
        (b"-nan(snan)", "%lf"),
        (b"nan(SNAN)", "%lf"),
        (b"nan(IND)", "%lf"),
        (b"-nan(x)", "%lf"),
        (b"nan(inde)", "%lf"),
        (b"1e", "%2lf%n"),
        (b"+", "%1lf"),
        (b"-", "%1lf%n"),
        (b"nan(", "%3lf"),
        (b"in", "%2lf"),
        (b"0x", "%2lf"),
        (b"0x1p", "%4lf"),
        (b"-1", "%1lf%n"),
        (b"12", "%1lf%n"),
        (b"1.", "%2lf%n"),
        (b"1e5", "%2lf%n%d"),
        (b"1.0000001788139343261718751", "%f"),
        (b"1.00000017881393432617187500001", "%f"),
        (b"1.4012984643248170709e-45", "%f"),
        (b"2.1019476964872256064e-45", "%f"),
        (b"7.00649232162408535461e-46", "%f"),
        (b"7.006492321624085354619e-46", "%f"),
    ];
    run_cases(&cases, true);
}

#[test]
fn strings_and_sets() {
    let cases: &[(&[u8], &str)] = &[
        (b"hello world", "%s %s"),
        (b"hello", "%3s%s"),
        (b"  x", "%c"),
        (b"  x", " %c"),
        (b"abc", "%2c%c"),
        (b"ab", "%5c%n"),
        (b"", "%c"),
        (b"", "%s"),
        (b"abc", "%[abc]"),
        (b"abcd", "%[a-c]%s"),
        (b"xyz", "%[^y]%s"),
        (b"]a", "%[]a]"),
        (b"]a", "%[^]]%s"),
        (b"a-b", "%[a-]%s"),
        (b"-a", "%[-a]"),
        (b"c", "%[z-a]"),
        (b"b-", "%[a-c-]%n"),
        (b"abc", "%2[abc]%s"),
        (b"x", "%[a]"),
        (b"", "%[a]"),
        (b"abc", "%*s%n"),
        (b"abc", "%*[a-z]%n"),
        (b"abc", "%*c%n"),
        (b"\xe9t\xe9 x", "%s"),
        (b"\xe9t\xe9", "%[^ -~]"),
        (b"abc", "%ls"),
        (b"abc", "%lc"),
        (b"abc", "%S"),
        (b"abc", "%C"),
        (b"abc", "%hs"),
        (b"abc", "%hc"),
        (b"abc", "%ws"),
        (b"abc", "%wc"),
        (b"abc", "%hS"),
        (b"abc", "%lS"),
        (b"abc", "%hhs"),
        (b"abc", "%lls"),
        (b"abc", "%Ls"),
        (b"abc", "%I64s"),
        (b"ab", "%l[ab]"),
        (b"ab", "%h[ab]"),
        (b"a\tb", "%s%s"),
        (b"a b", "%c%c%c"),
        (b"abc", "%0c"),
        (b"abc", "%0s"),
        (b"\xe9", "%lc"),
        (b"\x80\x81", "%ls"),
        (b"ab cd", "%[^ ] %[^\n]"),
        (b"x", "%1[x]%n"),
        (b"abc", "%I32s"),
        (b"abc", "%Lc"),
        (b"abc", "%L[a-c]"),
        (b"abc", "%ll[a-c]"),
        (b"abc", "%hh[a-c]"),
        (b"abc", "%w[a-c]"),
        (b"abc", "%I64c"),
        (b"abc", "%hlc"),
        (b"abc", "%lhs"),
        (b"ab", "%5c"),
        (b"ab", "%*5c%n"),
        (b"abc", "%Is"),
        // A `]` first and a hyphen after it: a range in msvcrt only.
        (b"^", "%[]-a]"),
        (b"_", "%[]-a]%n"),
        (b"-a]", "%[]-a]%n"),
        (b"b", "%[]-a-c]%n"),
        (b"^", "%[^]-a]%n"),
    ];
    run_cases(cases, true);
}

#[test]
fn secure_buffers() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let b = B(64);
    let cases: Vec<(&[u8], &str, Vec<A>)> = vec![
        (b"hello", "%s", vec![b, V(10)]),
        (b"hello", "%s", vec![b, V(5)]),
        (b"hello", "%s", vec![b, V(6)]),
        (b"hello", "%s", vec![b, V(1)]),
        (b"hello", "%s%n", vec![b, V(3), b]),
        (b"abc", "%c", vec![b, V(1)]),
        (b"abc", "%2c", vec![b, V(1)]),
        (b"abc", "%2c", vec![b, V(2)]),
        (b"abc", "%2c%c", vec![b, V(2), b, V(1)]),
        (b"abc", "%[a-z]", vec![b, V(3)]),
        (b"abc", "%[a-z]", vec![b, V(4)]),
        (b"abc def", "%*s %s", vec![b, V(4)]),
        (b"5 abc", "%d %s", vec![b, b, V(2)]),
        (b"abc", "%ls", vec![b, V(3)]),
        (b"abc", "%ls", vec![b, V(4)]),
        (b"abc", "%s", vec![b, V(0x1_0000_0004)]),
        (b"abc", "%d", vec![b, V(1)]),
        (b"abc", "%lc", vec![b, V(1)]),
        // A size of 0.
        (b"abc", "%s", vec![b, V(0)]),
        (b"abc", "%c", vec![b, V(0)]),
        (b"abc", "%[a-z]", vec![b, V(0)]),
        (b"a", "%c", vec![b, V(0)]),
        (b"", "%c", vec![b, V(0)]),
        (b"abc", "%*s%n", vec![b, V(0)]),
        (b"xyz", "%[a-c]", vec![b, V(0)]),
        (b" a", "%c", vec![b, V(0)]),
        (b"  ", "%s", vec![b, V(0)]),
        (b"ab", "%c%c", vec![b, V(1), b, V(0)]),
    ];
    let mut rep = Report::default();
    for (input, fmt, spec) in &cases {
        narrow_case(&mut rep, input, fmt, spec, true);
        wide_case(&mut rep, input, fmt, spec, true);
    }
    rep.check();
}

/// `_snscanf` reads `count` bytes (msvcrt: NULs included); the UCRT gets
/// the count directly and still stops at a NUL.
#[test]
fn counted_input() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut rep = Report::default();
    let cases: &[(&[u8], usize, &str)] =
        &[(b"12345", 3, "%d%n"), (b"12 45", 3, "%d %d"), (b"abc", 0, "%s"), (b"abc", 2, "%s%n"), (b"ab\0cd", 5, "%s%n"), (b"ab\0cd", 5, "%c%c%c%c")];
    for &(input, n, fmt) in cases {
        let case = format!("{:?} {n} {fmt:?}", show(input));
        let (s, f) = (z(input), z(fmt.as_bytes()));
        let spec = default_args();
        let theirs = real(
            "msvcrt",
            |fr| {
                let a = fr.slots;
                // SAFETY: valid strings and buffers.
                unsafe { _snscanf(s.as_ptr().cast(), n, f.as_ptr().cast(), a[0], a[1], a[2], a[3], a[4], a[5], a[6], a[7], a[8], a[9]) }
            },
            &spec,
        );
        let mine = ours_counted(&s, n, false, &f, &spec, &Options::MSVCRT);
        rep.add(&case, "ms".into(), theirs, mine);
        // SAFETY: as above.
        let theirs = real(
            "ucrtbase",
            |fr| unsafe { __stdio_common_vsscanf(0, s.as_ptr().cast(), n, f.as_ptr().cast(), std::ptr::null_mut(), fr.slots.as_ptr()) },
            &spec,
        );
        let mine = ours_counted(&s, n, true, &f, &spec, &Options::UCRT);
        rep.add(&case, "u0".into(), theirs, mine);
    }
    rep.check();
}

/// Wide input that has no narrow form, stored narrow (`%hs`, and `%s` in
/// the ISO mode of the UCRT's wide functions); with the `_s` functions'
/// sizes, the 64-byte buffers show any byte written past them.
#[test]
fn wide_to_narrow() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut rep = Report(Vec::new(), false);
    let b = B(64);
    let d = default_args();
    let cases: Vec<(&[u16], &str, Vec<A>, bool)> = vec![
        (&[0x61, 0x100, 0x62, 0], "%hs%n", d.clone(), false),
        (&[0x61, 0x100, 0x62, 0], "%s%n", d.clone(), false),
        (&[0x20AC, 0], "%hc%n", d.clone(), false),
        (&[0xFF, 0x41, 0], "%hs", d.clone(), false),
        (&[0x61, 0x100, 0x62, 0], "%h[^b]%n", d.clone(), false),
        (&[0x100, 0x20, 0x31, 0], "%*hs%d", d.clone(), false),
        // msvcrt: a field stores at least one byte or fails.
        (&[0x4E00, 0], "%hs", d.clone(), false),
        (&[0x61, 0x4E00, 0], "%hs", d.clone(), false),
        (&[0x4E00, 0x61, 0], "%hs", d.clone(), false),
        (&[0x4E00, 0x20, 0x35, 0], "%hs %d", d.clone(), false),
        (&[0x78, 0x4E00, 0], "%2hc", d.clone(), false),
        (&[0x4E00, 0x78, 0], "%2hc", d.clone(), false),
        (&[0x4E00, 0x4E00, 0], "%2hc", d.clone(), false),
        (&[0x4E00, 0x2C, 0], "%h[^,]", d.clone(), false),
        (&[0x4E00, 0x2C, 0], "%h[^,]%n", d.clone(), false),
        // msvcrt's iswspace(U+0085) is 0, the UCRT's 1.
        (&[0x85, 0x35, 0], "%d", d.clone(), false),
        (&[0xA0, 0x35, 0], "%d", d.clone(), false),
        (&[0x35, 0x85, 0x36, 0], "%d %d", d.clone(), false),
        // The `_s` sizes: no byte past them.
        (&[0x4E00, 0], "%hc", vec![b, V(1)], true),
        (&[0x4E00, 0x78, 0], "%2hc", vec![b, V(2)], true),
        (&[0x61, 0x4E00, 0], "%2hc", vec![b, V(1)], true),
        (&[0x61, 0x4E00, 0x62, 0], "%3hc", vec![b, V(2)], true),
        (&[0x4E00, 0], "%hs", vec![b, V(3)], true),
        (&[0x4E00, 0], "%hs", vec![b, V(1)], true),
        (&[0x61, 0x62, 0x4E00, 0], "%hs", vec![b, V(3)], true),
        (&[0x61, 0x62, 0x4E00, 0], "%hs", vec![b, V(4)], true),
        (&[0x61, 0x4E00, 0x62, 0], "%hs", vec![b, V(3)], true),
    ];
    for (input, fmt, spec, secure) in &cases {
        let (input, spec, secure) = (*input, spec.as_slice(), *secure);
        let case = if secure { format!("{input:x?} {fmt:?} {spec:?}") } else { format!("{input:x?} {fmt:?}") };
        let f = w(fmt.as_bytes());
        let call: Wide = if secure { swscanf_s } else { swscanf };
        let theirs = real(
            "msvcrt",
            |fr| {
                let a = fr.slots;
                // SAFETY: valid strings and buffers.
                unsafe { call(input.as_ptr(), f.as_ptr(), a[0], a[1], a[2], a[3], a[4], a[5], a[6], a[7], a[8], a[9], a[10], a[11]) }
            },
            spec,
        );
        let mine = ours(input, usize::MAX, &f, spec, &Options { secure, ..Options::MSVCRT });
        rep.add(&case, "msW".into(), theirs, mine);
        for o in UCRT_OPTIONS {
            let o = o | u64::from(secure);
            // SAFETY: as above.
            let theirs = real(
                "ucrtbase",
                |fr| unsafe { __stdio_common_vswscanf(o, input.as_ptr(), usize::MAX, f.as_ptr(), std::ptr::null_mut(), fr.slots.as_ptr()) },
                spec,
            );
            let mine = ours(input, usize::MAX, &f, spec, &Options::ucrt(o));
            rep.add(&case, format!("u{o}W"), theirs, mine);
        }
    }
    rep.check();
}

/// Prints what the real runtimes do for `OPOS_SCAN_PROBE` cases
/// (`input|format;input|format...`); a tool for finding their rules.
#[test]
#[ignore]
fn probe() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let list = std::env::var("OPOS_SCAN_PROBE").unwrap_or_default();
    for case in list.split(';').filter(|c| !c.is_empty()) {
        let (input, fmt) = case.split_once('|').unwrap();
        let mut rep = Report(Vec::new(), true);
        narrow_case(&mut rep, input.as_bytes(), fmt, &default_args(), false);
        wide_case(&mut rep, input.as_bytes(), fmt, &default_args(), false);
        let mut seen: Vec<(Seen, Vec<String>)> = Vec::new();
        for (_, t, _, v) in rep.0 {
            match seen.iter_mut().find(|(s, _)| *s == t) {
                Some(e) => e.1.extend(v),
                None => seen.push((t, v)),
            }
        }
        println!("{input:?} {fmt:?}");
        for (s, v) in seen {
            println!("    {s:?}  [{}]", v.join(","));
        }
    }
}
