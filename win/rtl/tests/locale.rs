//! Differential tests of `opos_rtl::locale` against the real runtimes:
//! the names `setlocale` gives, `localeconv`, and the character tables.
//! The host's user locale takes the place of OpOS's: what `""` and a bare
//! code page mean depends on it.
//!
//! These change the real runtimes' process-wide locale, so they live in a
//! test program of their own (other tests compare formatting with the same
//! DLLs and need the C locale) and run one at a time.

use opos_rtl::locale::*;
use std::ffi::{CStr, c_char, c_void};
use std::sync::Mutex;

static LOCK: Mutex<()> = Mutex::new(());

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn LoadLibraryA(name: *const u8) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
}

/// `dll!name` as a function pointer of type `F` (its real signature).
unsafe fn func<F: Copy>(dll: &str, name: &str) -> F {
    let (d, n) = (format!("{dll}\0"), format!("{name}\0"));
    // SAFETY: NUL-terminated names of system DLLs.
    let p = unsafe { GetProcAddress(LoadLibraryA(d.as_ptr()), n.as_ptr()) };
    assert!(!p.is_null(), "{dll}!{name} not found");
    // SAFETY: the caller's contract.
    unsafe { std::mem::transmute_copy(&p) }
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetUserDefaultLocaleName(buf: *mut u16, n: i32) -> i32;
    fn GetACP() -> u32;
}

type SetLocale = unsafe extern "C" fn(i32, *const c_char) -> *const c_char;

/// The host's user locale (it must be one OpOS knows for these tests).
fn host_user() -> &'static Info {
    let mut buf = [0u16; 85];
    // SAFETY: a valid buffer.
    let n = unsafe { GetUserDefaultLocaleName(buf.as_mut_ptr(), buf.len() as i32) };
    let name = &buf[..(n.max(1) - 1) as usize];
    by_name(name).unwrap_or_else(|| panic!("the host's user locale {} is not in LOCALES", String::from_utf16_lossy(name)))
}

fn real_setlocale(dll: &str, cat: i32, name: &str) -> Option<String> {
    // SAFETY: the real signature.
    let f: SetLocale = unsafe { func(dll, "setlocale") };
    let n = format!("{name}\0");
    // SAFETY: a NUL-terminated name.
    let r = unsafe { f(cat, n.as_ptr().cast()) };
    // SAFETY: the runtime's string.
    (!r.is_null()).then(|| unsafe { CStr::from_ptr(r) }.to_string_lossy().into_owned())
}

fn ours(name: &str, flavour: Flavour) -> Option<String> {
    // SAFETY: GetACP has no preconditions.
    let acp = unsafe { GetACP() };
    let w: Vec<u16> = name.encode_utf16().collect();
    resolve(&w, flavour, host_user(), acp).map(|r| String::from_utf16_lossy(&r.name))
}

/// Names whose results OpOS reproduces (UTF-8 and unknown locales aside).
const NAMES: &[&str] = &[
    "C", "", "c", "POSIX", "English_United States.1252", "English", "English_United States", "english-us", "american", "American English",
    "american-english", "english-american", "usa", "us", "enu", "ENU", "English_USA", "english_us", "English_America", "english_united states.1252",
    "ENGLISH", ".1252", ".437", ".ACP", ".acp", ".OCP", "English_United States.ACP", "English_United States.OCP", "French", "French_France.1252",
    "fra", "French_France.OCP", "German", "German_Germany.1252", "deu", "Spanish", "Spanish_Spain.1252", "esn", "spanish-modern", "Italian",
    "Italian_Italy", "ita", "Dutch", "Dutch_Netherlands.1252", "Dutch_Holland", "nld", "Portuguese", "Portuguese_Brazil.1252", "ptb",
    "portuguese-brazilian", "Swedish", "Swedish_Sweden.1252", "sve", "English_United Kingdom.1252", "english-uk", "uk", "eng", "English_Britain",
    "English_England", "English_Great Britain", "English_united-kingdom", "English_GBR", "English_UK", "German_Switzerland.1252", "swiss",
    "german-swiss", "des", "English_Netherlands", "Klingon", "x", "-", "English_", "_United States", "English_United States.",
    "English_United States.0", ".0", ".", ".01252", ". 1252", ".+1252", ".1252 ", ".1252x", ".0x4e4", ".850", "English_United States.1252.1252",
    "English_United States .1252", " English", "English ", "English_Mars", "en-US", "en_US", "en", "fr", "fr-FR", "de-DE",
    "sv-SE", "en-GB", "EN-US", "pt", "en-US.1252", "en--US", "en-USA", "LC_ALL=C", "English_United States.65000", ".1200", ".42", ".99999",
    ".20127", ".28591",
];

#[test]
fn setlocale_names_match_both_runtimes() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut bad = Vec::new();
    for (dll, flavour) in [("msvcrt", Flavour::Msvcrt), ("ucrtbase", Flavour::Ucrt)] {
        for &name in NAMES {
            let theirs = real_setlocale(dll, 0, name);
            real_setlocale(dll, 0, "C");
            // UTF-8 locales are not supported.
            if theirs.as_deref().is_some_and(|t| t.ends_with(".utf8")) {
                continue;
            }
            let mine = ours(name, flavour);
            if mine != theirs {
                bad.push(format!("{dll} {name:?}: windows {theirs:?}, ours {mine:?}"));
            }
        }
    }
    assert!(bad.is_empty(), "{} differences:\n{}", bad.len(), bad.join("\n"));
}

#[test]
fn composite_strings_split() {
    let w = |s: &str| -> Vec<u16> { s.encode_utf16().collect() };
    let s = w("LC_COLLATE=C;LC_CTYPE=German_Germany.1252;LC_FOO=x;LC_TIME=;");
    let c = composite(&s).unwrap();
    assert_eq!(c[1], Some(w("C").as_slice()));
    assert_eq!(c[2], Some(w("German_Germany.1252").as_slice()));
    assert_eq!(c[3], None);
    assert_eq!(c[5], Some(&[][..]));
    assert!(composite(&w("LC_CTYPE")).is_none());
    assert!(composite(&w("English")).is_none());
}

#[repr(C)]
struct RawLconv {
    narrow: [*const c_char; 10],
    chars: [i8; 8],
    wide: [*const u16; 8],
}

fn c_bytes(p: *const c_char) -> Vec<u8> {
    // SAFETY: the runtime's string.
    unsafe { CStr::from_ptr(p) }.to_bytes().to_vec()
}

fn w_units(p: *const u16) -> Vec<u16> {
    let mut v = Vec::new();
    // SAFETY: the runtime's NUL-terminated string.
    unsafe {
        let mut q = p;
        while *q != 0 {
            v.push(*q);
            q = q.add(1);
        }
    }
    v
}

/// `localeconv` of every locale (both runtimes have the wide fields).
#[test]
fn localeconv_matches_both_runtimes() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut bad = Vec::new();
    for dll in ["msvcrt", "ucrtbase"] {
        // SAFETY: the real signature.
        let lc: unsafe extern "C" fn() -> *const RawLconv = unsafe { func(dll, "localeconv") };
        for info in LOCALES.iter().filter(|l| l.ansi_cp != 0) {
            let name = format!("{}_{}.1252", info.language, info.country);
            assert!(real_setlocale(dll, 0, &name).is_some(), "{dll} {name}");
            // SAFETY: the runtime's lconv.
            let l = unsafe { &*lc() };
            let n = &info.numeric;
            let m = &info.monetary;
            let fields = [n.decimal_point, n.thousands_sep, "", m.int_curr_symbol, m.currency_symbol, m.mon_decimal_point, m.mon_thousands_sep, "", m.positive_sign, m.negative_sign];
            for (i, f) in fields.iter().enumerate() {
                let want = match i {
                    2 => n.grouping.to_vec(),
                    7 => m.mon_grouping.to_vec(),
                    _ => narrow(f, 1252),
                };
                let got = c_bytes(l.narrow[i]);
                if got != want {
                    bad.push(format!("{dll} {name} narrow field {i}: windows {got:02x?}, ours {want:02x?}"));
                }
            }
            let chars = [m.int_frac_digits, m.frac_digits, m.signs[0], m.signs[1], m.signs[2], m.signs[3], m.signs[4], m.signs[5]];
            if l.chars.map(|c| c as u8) != chars {
                bad.push(format!("{dll} {name} char fields: windows {:?}, ours {chars:?}", l.chars));
            }
            let wide = [n.decimal_point, n.thousands_sep, m.int_curr_symbol, m.currency_symbol, m.mon_decimal_point, m.mon_thousands_sep, m.positive_sign, m.negative_sign];
            for (i, f) in wide.iter().enumerate() {
                let got = w_units(l.wide[i]);
                let want: Vec<u16> = f.encode_utf16().collect();
                if got != want {
                    bad.push(format!("{dll} {name} wide field {i}: windows {got:04x?}, ours {want:04x?}"));
                }
            }
        }
        real_setlocale(dll, 0, "C");
    }
    assert!(bad.is_empty(), "{} differences:\n{}", bad.len(), bad.join("\n"));
}

/// `_pctype`, `toupper` and `tolower` in a 1252 locale.
#[test]
fn character_tables_match_both_runtimes() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut bad = Vec::new();
    for dll in ["msvcrt", "ucrtbase"] {
        assert!(real_setlocale(dll, 0, "English_United States.1252").is_some());
        // SAFETY: the real signatures.
        let (pctype, up, low): (unsafe extern "C" fn() -> *const u16, unsafe extern "C" fn(i32) -> i32, unsafe extern "C" fn(i32) -> i32) =
            unsafe { (func(dll, "__pctype_func"), func(dll, "toupper"), func(dll, "tolower")) };
        let t = ctype_table(1252);
        let (mu, ml) = (case_map(1252, true), case_map(1252, false));
        for c in 0..256usize {
            // SAFETY: the table has 256 entries from its start.
            let real = unsafe { *pctype().add(c) };
            if real != t[c] {
                bad.push(format!("{dll} _pctype[{c:#04x}]: windows {real:#05x}, ours {:#05x}", t[c]));
            }
            // SAFETY: plain calls.
            let (u, l) = unsafe { (up(c as i32), low(c as i32)) };
            if u != i32::from(mu[c]) || l != i32::from(ml[c]) {
                bad.push(format!("{dll} case of {c:#04x}: windows {u:#04x}/{l:#04x}, ours {:#04x}/{:#04x}", mu[c], ml[c]));
            }
        }
        real_setlocale(dll, 0, "C");
    }
    assert!(bad.is_empty(), "{} differences:\n{}", bad.len(), bad.join("\n"));
}
