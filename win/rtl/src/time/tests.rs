//! The calendar, the zones and `strftime` against the host's runtimes.

use super::format::Format;
use super::*;
use crate::host;
use crate::locale::{self, LOCALES};
use std::ffi::{CStr, CString};
use std::sync::{Mutex, MutexGuard};

const RUNTIMES: [(&str, bool); 2] = [("ucrtbase.dll", true), ("msvcrt.dll", false)];

/// `TZ` and the locale are the host runtimes' process-wide state.
static STATE: Mutex<()> = Mutex::new(());

fn state() -> MutexGuard<'static, ()> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

const ZONES: [&str; 17] = [
    "UTC0", "EST5EDT", "PST8PDT", "CET-1CEST", "XYZ-5:30", "NZST-12:45:30NZDT", "ABCD3EFGH", "A3", "AB3CD", "<X>5", "ABC25", "ABC-", "ABC 5",
    "abc5:61", "EST5:EDT", "EST05:07:09x", "XXX-14",
];

/// Sets the host runtime's `TZ` and gives our zone for it.
fn set_zone(dll: &str, ucrt: bool, tz: &str) -> Zone {
    let var = CString::new(format!("TZ={tz}")).unwrap();
    // SAFETY: the functions' signatures; a NUL-terminated string.
    unsafe {
        let putenv: extern "C" fn(*const i8) -> i32 = host::func(dll, "_putenv");
        let tzset: extern "C" fn() = host::func(dll, "_tzset");
        assert_eq!(putenv(var.as_ptr()), 0);
        tzset();
    }
    Zone::parse(tz.as_bytes(), ucrt)
}

/// The host's `_timezone`, `_daylight`, `_dstbias` and names.
fn host_zone(dll: &str, ucrt: bool) -> Zone {
    let at = |accessor: &str, variable: &str| -> usize {
        if ucrt {
            // SAFETY: the accessors take nothing and return a pointer.
            let f: extern "C" fn() -> usize = unsafe { host::func(dll, accessor) };
            f()
        } else {
            host::proc(dll, variable) as usize
        }
    };
    // SAFETY: the runtimes' variables, of these types.
    unsafe {
        let names = at("__tzname", "_tzname") as *const [*const i8; 2];
        Zone {
            offsets: Offsets {
                timezone: *(at("__timezone", "_timezone") as *const i32),
                daylight: *(at("__daylight", "_daylight") as *const i32),
                dstbias: *(at("__dstbias", "_dstbias") as *const i32),
            },
            names: (*names).map(|n| CStr::from_ptr(n).to_bytes().to_vec()),
        }
    }
}

#[test]
fn zones_as_the_host() {
    let _guard = state();
    for (dll, ucrt) in RUNTIMES {
        for tz in ZONES {
            assert_eq!(set_zone(dll, ucrt, tz), host_zone(dll, ucrt), "{dll} {tz}");
        }
    }
}

/// Times worth a look: the ends of every range, the days clocks change and
/// a walk through the centuries.
fn times() -> Vec<i64> {
    let mut v = vec![-1, 0, 1, 951_782_400, i64::from(i32::MAX), i64::MAX / 2];
    for edge in [GMTIME_MIN, 32_536_850_399, 32_536_799_999, 32_535_291_599, 32_535_244_799] {
        v.extend([edge - 1, edge, edge + 1]);
    }
    for year in [1970, 1986, 1987, 2006, 2007, 2023, 2024, 2100] {
        v.extend((0..366 * 24).map(|h| year_start(year) * DAY + h * 3600 - 1));
    }
    v.extend((0..20000).map(|i| i * 1_626_839));
    v
}

type GetTime = extern "C" fn(*const i64) -> *const Tm;
type MakeTime = extern "C" fn(*mut Tm) -> i64;

fn get(f: GetTime, t: i64) -> Option<Tm> {
    let p = f(&t);
    // SAFETY: null or the runtime's buffer for this thread.
    (!p.is_null()).then(|| unsafe { *p })
}

#[test]
fn calendar_as_the_host() {
    let _guard = state();
    for (dll, ucrt) in RUNTIMES {
        // SAFETY: the functions' signatures.
        let (gm, local): (GetTime, GetTime) = unsafe { (host::func(dll, "_gmtime64"), host::func(dll, "_localtime64")) };
        for tz in ["UTC0", "EST5EDT", "XXX-14", "XXX14", "CET-1CEST"] {
            let zone = set_zone(dll, ucrt, tz).offsets;
            for t in times() {
                assert_eq!(gmtime(t, ucrt), get(gm, t), "{dll} gmtime {t}");
                assert_eq!(localtime(t, &zone, ucrt), get(local, t), "{dll} {tz} localtime {t}");
            }
        }
    }
}

#[test]
fn mktime_as_the_host() {
    let _guard = state();
    let date = |year, mon, mday, hour, min, sec, isdst| Tm { sec, min, hour, mday, mon, year, wday: 0, yday: 0, isdst };
    let mut cases = vec![
        date(100, 13, 32, 25, -3, 75, -1),
        date(1102, 0, 1, 0, 0, 0, 0),
        date(1102, -24, 1, 0, 0, 0, 0),
        date(1101, 0, -800, 0, 0, 0, 0),
        date(68, 24, 1, 0, 0, 0, 0),
        date(69, 24, 1, 0, 0, 0, 0),
        date(69, 11, 31, 18, 0, 0, 0),
        date(100, i32::MAX, 1, 0, 0, 0, 0),
        date(100, i32::MIN, 1, 0, 0, 0, 0),
        date(i32::MAX, 0, 1, 0, 0, 0, 0),
        date(100, 0, i32::MIN, 0, 0, 0, 0),
        date(100, 0, 1, 0, i32::MAX, 0, 0),
        date(100, 0, 1, 0, 0, i32::MAX, 0),
        date(1101, 0, 1, 0, 0, -2_000_000_000, 0),
    ];
    for isdst in [-1, 0, 1] {
        for (mon, day) in [(2, 12), (10, 5), (6, 4), (0, 1)] {
            cases.extend((0..288).map(|i| date(123, mon, day, i / 12, i % 12 * 5, 0, isdst)));
        }
    }
    for (dll, ucrt) in RUNTIMES {
        // SAFETY: the functions' signatures.
        let (local, gm): (MakeTime, MakeTime) = unsafe { (host::func(dll, "_mktime64"), host::func(dll, "_mkgmtime64")) };
        let host = |f: MakeTime, tm: &Tm| {
            let mut tm = *tm;
            let t = f(&mut tm);
            (t, tm)
        };
        for tz in ["UTC0", "EST5EDT", "XXX-14"] {
            let zone = set_zone(dll, ucrt, tz).offsets;
            for tm in &cases {
                assert_eq!(mktime(tm, &zone, ucrt).unwrap_or((-1, failed(tm, ucrt))), host(local, tm), "{dll} {tz} mktime {tm:?}");
                assert_eq!(mkgmtime(tm, ucrt).unwrap_or((-1, failed(tm, ucrt))), host(gm, tm), "{dll} mkgmtime {tm:?}");
            }
        }
    }
}

#[test]
fn asctime_as_the_host() {
    for (dll, ucrt) in RUNTIMES {
        // SAFETY: the function's signature.
        let f: extern "C" fn(*mut u8, usize, *const Tm) -> i32 = unsafe { host::func(dll, "asctime_s") };
        for t in times().into_iter().filter_map(|t| gmtime(t, ucrt)) {
            let mut out = [0u8; 26];
            assert_eq!(f(out.as_mut_ptr(), 26, &t), 0);
            assert_eq!(asctime(&t, ucrt).as_ref().map(|a| &a[..]), Some(&out[..25]), "{dll} {t:?}");
        }
    }
}

type Strftime = extern "C" fn(*mut u8, usize, *const u8, *const Tm) -> usize;

/// Compares every conversion, plain and with `#`, for `tm`.
fn compare(dll: &str, ucrt: bool, zone: &Zone, info: Option<&locale::Info>, tm: &Tm) {
    // SAFETY: the function's signature.
    let host: Strftime = unsafe { host::func(dll, "strftime") };
    let wide: [Vec<u16>; 2] = zone.names.clone().map(|n| n.into_iter().map(u16::from).collect());
    let text = |s: &str| -> Vec<u16> { locale::narrow(s, 1252).into_iter().map(u16::from).collect() };
    let ours = Format { times: names::of(info), c_locale: info.is_none(), ucrt, offsets: zone.offsets, zone: [&wide[0], &wide[1]], text: &text };
    for c in b'A'..=b'z' {
        for flag in ["%", "%#", "%E", "%#O"] {
            let pattern = format!("{flag}{}|\0", c as char);
            let units: Vec<u16> = pattern.trim_end_matches('\0').encode_utf16().collect();
            let mut out = [0u8; 200];
            // The conversions the runtime refuses are left to the C test:
            // without a handler the UCRT ends the process.
            let Ok(expected) = ours.format(&units, Some(tm)) else { continue };
            let n = host(out.as_mut_ptr(), out.len(), pattern.as_ptr(), tm);
            let got: Vec<u16> = out[..n].iter().map(|&b| u16::from(b)).collect();
            assert_eq!(String::from_utf16_lossy(&expected), String::from_utf16_lossy(&got), "{dll} {info:?} {pattern:?} {tm:?}");
        }
    }
}

#[test]
fn strftime_as_the_host() {
    const LC_TIME: i32 = 5;
    let _guard = state();
    let days = [0, 1_230_865_445, 1_259_766_245, 946_684_799, 946_684_800, 1_262_520_000, 1_709_208_000, 1_104_537_600, 1_483_228_800];
    for (dll, ucrt) in RUNTIMES {
        // SAFETY: the function's signature.
        let setlocale: extern "C" fn(i32, *const i8) -> *const i8 = unsafe { host::func(dll, "setlocale") };
        for tz in ["UTC0", "EST5EDT", "XYZ-5:30"] {
            let zone = set_zone(dll, ucrt, tz);
            for t in days {
                compare(dll, ucrt, &zone, None, &localtime(t, &zone.offsets, ucrt).unwrap());
            }
        }
        let zone = set_zone(dll, ucrt, "UTC0");
        for t in (0..1500).map(|i| i * 86400 * 5) {
            compare(dll, ucrt, &zone, None, &gmtime(t, ucrt).unwrap());
        }
        for year in [-1900, -1000, 8099] {
            compare(dll, ucrt, &zone, None, &Tm { mday: 1, year, ..Tm::default() });
        }
        // The user's own locale (en-NL here) comes with the user's changes.
        // Only the times' part is set: other tests read numbers meanwhile.
        for info in LOCALES.iter().filter(|i| i.name != "en-NL") {
            let name = CString::new(format!("{}_{}.1252", info.language, info.country)).unwrap();
            assert!(!setlocale(LC_TIME, name.as_ptr()).is_null(), "{dll} {name:?}");
            for month in 0..12 {
                compare(dll, ucrt, &zone, Some(info), &gmtime(month * 86400 * 31 + 50_000, ucrt).unwrap());
            }
            setlocale(LC_TIME, c"C".as_ptr());
        }
    }
}
