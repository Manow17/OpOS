//! The languages programs show their texts in (MUI), and the user's region.
//!
//! OpOS speaks English (United States) only. The languages a program sets for
//! itself or a thread are kept and given back, for programs that choose their
//! texts by them; the loader's own search for resources does not look at them.
//!
//! Measured on Windows 11 (k32lang.c): lists are of names, or with
//! MUI_LANGUAGE_ID of four hexadecimal digits, and end in two NULs, also when
//! empty; a list too short is ERROR_INSUFFICIENT_BUFFER with the size needed.
//! A process has no languages until it sets some.

use crate::culture;
use crate::error::{ERROR_INVALID_PARAMETER, SetLastError};
use crate::file::wide_z;
use crate::nls::to_ansi;
use crate::nt::{self, teb};
use crate::out::{ERROR_INSUFFICIENT_BUFFER, counted};
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::cell::UnsafeCell;

const MUI_LANGUAGE_ID: u32 = 0x4;
const MUI_LANGUAGE_NAME: u32 = 0x8;
const MUI_MERGE_SYSTEM_FALLBACK: u32 = 0x10;
const MUI_MERGE_USER_FALLBACK: u32 = 0x20;
const MUI_THREAD_LANGUAGES: u32 = 0x40;
const MUI_CONSOLE_FILTER: u32 = 0x100;
const MUI_COMPLEX_SCRIPT_FILTER: u32 = 0x200;
/// A process or thread keeps at most this many.
const MAX_LANGUAGES: usize = 5;
const LANG_EN_US: u16 = 0x0409;

/// The TEB's PreferredLanguages: the thread's own list, a `Box<Names>`.
const TEB_PREFERRED_LANGUAGES: usize = 0x17A8;

type Names = Vec<&'static opos_rtl::locale::Info>;

struct Shared {
    lock: UnsafeCell<[usize; 5]>,
    process: UnsafeCell<Names>,
}
// SAFETY: `process` is guarded by the critical section in `lock`.
unsafe impl Sync for Shared {}

static STATE: Shared = Shared { lock: UnsafeCell::new([usize::MAX, u32::MAX as usize, 0, 0, 0]), process: UnsafeCell::new(Vec::new()) };

fn with_process<R>(f: impl FnOnce(&mut Names) -> R) -> R {
    // SAFETY: the critical section serialises access; its initial words are
    // those of an initialised RTL_CRITICAL_SECTION.
    unsafe {
        let cs = STATE.lock.get() as usize;
        nt::RtlEnterCriticalSection(cs);
        let r = f(&mut *STATE.process.get());
        nt::RtlLeaveCriticalSection(cs);
        r
    }
}

fn thread_slot() -> *mut *mut Names {
    // SAFETY: a field of this thread's TEB.
    unsafe { teb().add(TEB_PREFERRED_LANGUAGES) as *mut *mut Names }
}

fn thread_languages() -> Names {
    // SAFETY: the slot is null or this thread's box.
    unsafe { thread_slot().read().as_ref() }.cloned().unwrap_or_default()
}

fn set_thread_languages(names: Names) {
    let new = if names.is_empty() { core::ptr::null_mut() } else { Box::into_raw(Box::new(names)) };
    // SAFETY: the slot is null or this thread's box, which nothing else holds.
    unsafe {
        let old = thread_slot().replace(new);
        if !old.is_null() {
            drop(Box::from_raw(old));
        }
    }
}

/// Frees what the exiting thread set.
pub fn thread_detach() {
    set_thread_languages(Names::new());
}

/// Names as MUI lists give them, without repeats.
fn text(names: &[&str], ids: bool) -> Vec<Vec<u16>> {
    let mut out: Vec<Vec<u16>> = Vec::new();
    for name in names {
        let name: Vec<u16> = name.encode_utf16().collect();
        let entry = if ids { id_text(&name) } else { name };
        if !out.contains(&entry) {
            out.push(entry);
        }
    }
    out
}

/// The four hexadecimal digits of a name's language.
fn id_text(name: &[u16]) -> Vec<u16> {
    // The neutral language is the low ten bits.
    let id = opos_rtl::locale::by_name(name).map_or(0, |l| if name.len() == 2 { l.lcid & 0x3FF } else { l.lcid });
    (0..4).rev().map(|i| u16::from(b"0123456789ABCDEF"[(id >> (4 * i) & 0xF) as usize])).collect()
}

/// Gives a list to the caller.
///
/// # Safety
/// `count` and `size` are null or writable, and `buf` is null or has `*size`
/// units.
unsafe fn give(list: &[Vec<u16>], count: *mut u32, buf: *mut u16, size: *mut u32) -> i32 {
    if size.is_null() || count.is_null() {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let mut units: Vec<u16> = list.iter().flat_map(|s| s.iter().copied().chain([0])).collect();
    units.push(0);
    if list.is_empty() {
        units.push(0);
    }
    // SAFETY: the caller's contract.
    unsafe {
        let have = size.read_unaligned() as usize;
        size.write_unaligned(units.len() as u32);
        count.write_unaligned(list.len() as u32);
        // A null buffer with size 0 asks for the size.
        if buf.is_null() && have == 0 {
            return 1;
        }
        if buf.is_null() || have < units.len() {
            SetLastError(if buf.is_null() { ERROR_INVALID_PARAMETER } else { ERROR_INSUFFICIENT_BUFFER });
            return 0;
        }
        core::ptr::copy_nonoverlapping(units.as_ptr(), buf, units.len());
    }
    1
}

/// Whether `flags` has none but `known`, and not both forms of a language.
fn flags_good(flags: u32, known: u32) -> bool {
    let both = MUI_LANGUAGE_ID | MUI_LANGUAGE_NAME;
    let good = flags & !(both | known) == 0 && flags & both != both;
    if !good {
        SetLastError(ERROR_INVALID_PARAMETER);
    }
    good
}

/// # Safety
/// `count` and `size` are writable; `buf` is null or has `*size` units.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetUserPreferredUILanguages(flags: u32, count: *mut u32, buf: *mut u16, size: *mut u32) -> i32 {
    if !flags_good(flags, 0) {
        return 0;
    }
    // SAFETY: the caller's contract.
    unsafe { give(&text(&["en-US"], flags & MUI_LANGUAGE_ID != 0), count, buf, size) }
}

/// # Safety
/// As [`GetUserPreferredUILanguages`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSystemPreferredUILanguages(flags: u32, count: *mut u32, buf: *mut u16, size: *mut u32) -> i32 {
    // SAFETY: the caller's contract. The system's language is the user's.
    unsafe { GetUserPreferredUILanguages(flags, count, buf, size) }
}

/// # Safety
/// As [`GetUserPreferredUILanguages`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetProcessPreferredUILanguages(flags: u32, count: *mut u32, buf: *mut u16, size: *mut u32) -> i32 {
    if !flags_good(flags, 0) {
        return 0;
    }
    let own = with_process(|p| p.clone());
    let names: Vec<&str> = own.iter().map(|l| l.name).collect();
    // SAFETY: the caller's contract.
    unsafe { give(&text(&names, flags & MUI_LANGUAGE_ID != 0), count, buf, size) }
}

/// The thread's languages, then the process's, then what Windows falls back
/// to: the user's, and with a merge flag each one's neutral language.
///
/// # Safety
/// As [`GetUserPreferredUILanguages`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetThreadPreferredUILanguages(flags: u32, count: *mut u32, buf: *mut u16, size: *mut u32) -> i32 {
    let merge = MUI_MERGE_SYSTEM_FALLBACK | MUI_MERGE_USER_FALLBACK;
    if !flags_good(flags, merge | MUI_THREAD_LANGUAGES | MUI_CONSOLE_FILTER) {
        return 0;
    }
    let mut names: Vec<&str> = Vec::new();
    let mut add = |own: Names| {
        for l in own {
            names.push(l.name);
            if flags & merge != 0 {
                names.push(&l.name[..2]);
            }
        }
    };
    add(thread_languages());
    if flags & MUI_THREAD_LANGUAGES == 0 {
        add(with_process(|p| p.clone()));
        names.extend(["en-US", "en"]);
    }
    // SAFETY: the caller's contract.
    unsafe { give(&text(&names, flags & MUI_LANGUAGE_ID != 0), count, buf, size) }
}

/// The languages of a list; those that are not known are left out.
fn parse(list: *const u16, ids: bool) -> Names {
    let mut out = Names::new();
    let mut p = list;
    while !p.is_null() && out.len() < MAX_LANGUAGES {
        let s = wide_z(p);
        if s.is_empty() {
            break;
        }
        let known = if ids { hex(s).and_then(opos_rtl::locale::by_lcid) } else { opos_rtl::locale::by_name(s) };
        if let Some(l) = known.filter(|l| !out.iter().any(|o| o.lcid == l.lcid)) {
            out.push(l);
        }
        p = p.wrapping_add(s.len() + 1);
    }
    out
}

fn hex(s: &[u16]) -> Option<u32> {
    s.iter().try_fold(0u32, |n, &c| Some(n << 4 | char::from_u32(u32::from(c))?.to_digit(16)?))
}

/// The list of a Set function; None, with the last error set, if it has none
/// that OpOS knows.
fn new_languages(flags: u32, list: *const u16) -> Option<Names> {
    let names = parse(list, flags & MUI_LANGUAGE_ID != 0);
    let asked = !list.is_null() && !wide_z(list).is_empty();
    if asked && names.is_empty() {
        SetLastError(ERROR_INVALID_PARAMETER);
        return None;
    }
    Some(names)
}

/// Null or an empty list takes the languages back.
///
/// # Safety
/// `list` is null or NUL-terminated strings that end in an empty one; `count`
/// is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetProcessPreferredUILanguages(flags: u32, list: *const u16, count: *mut u32) -> i32 {
    if !flags_good(flags, 0) {
        return 0;
    }
    let Some(names) = new_languages(flags, list) else { return 0 };
    if !count.is_null() {
        // SAFETY: the caller's contract.
        unsafe { count.write_unaligned(names.len() as u32) };
    }
    with_process(|p| *p = names);
    1
}

/// Null or an empty list takes the languages back. The filters for what a
/// console can show leave English as it is.
///
/// # Safety
/// As [`SetProcessPreferredUILanguages`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetThreadPreferredUILanguages(flags: u32, list: *const u16, count: *mut u32) -> i32 {
    let filters = MUI_CONSOLE_FILTER | MUI_COMPLEX_SCRIPT_FILTER;
    if !flags_good(flags, filters) {
        return 0;
    }
    let Some(names) = new_languages(flags, list) else { return 0 };
    if !count.is_null() {
        // SAFETY: the caller's contract.
        unsafe { count.write_unaligned(names.len() as u32) };
    }
    if flags & filters == 0 {
        set_thread_languages(names);
    }
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn GetThreadUILanguage() -> u16 {
    thread_languages().first().map_or(LANG_EN_US, |l| l.lcid as u16)
}

/// Returns the language that is now the thread's: a language OpOS does not
/// know changes nothing. 0 takes the language back.
#[unsafe(no_mangle)]
pub extern "system" fn SetThreadUILanguage(language: u16) -> u16 {
    if language == 0 {
        set_thread_languages(Names::new());
    } else if let Some(l) = opos_rtl::locale::by_lcid(u32::from(language)) {
        set_thread_languages(alloc::vec![l]);
    }
    GetThreadUILanguage()
}

const GEOCLASS_NATION: u32 = 16;
const GEOCLASS_REGION: u32 = 14;
const GEOID_NOT_AVAILABLE: i32 = -1;
const GEOID_UNITED_STATES: i32 = 244;
const GEOID_WORLD: i32 = 39070;
const ERROR_INVALID_FLAGS: u32 = 1004;
/// GEO_RFC1766 and GEO_LCID, which GetGeoInfoEx has not.
const GEO_BY_LANGUAGE: [u32; 2] = [6, 7];

/// What GEOTYPE `kind` says about the United States: the empty ones Windows
/// has no answer for either.
fn united_states(kind: u32) -> Option<&'static str> {
    Some(match kind {
        1 | 18 => "244",       // GEO_NATION, GEO_ID
        2 => "39.450",         // GEO_LATITUDE
        3 => "-98.908",        // GEO_LONGITUDE
        4 | 17 => "US",        // GEO_ISO2, GEO_NAME
        5 => "USA",            // GEO_ISO3
        6 => "en-us",          // GEO_RFC1766
        7 => "00000409",       // GEO_LCID
        8 => "United States",  // GEO_FRIENDLYNAME
        9 => "United States of America", // GEO_OFFICIALNAME
        10 | 11 => "",         // GEO_TIMEZONES, GEO_OFFICIALLANGUAGES
        12 => "840",           // GEO_ISO_UN_NUMBER
        13 => "23581",         // GEO_PARENT
        14 => "1",             // GEO_DIALINGCODE
        15 => "USD",           // GEO_CURRENCYCODE
        16 => "$",             // GEO_CURRENCYSYMBOL
        _ => return None,
    })
}

/// The user's nation, United States as the locale says; no other class of
/// region is known.
#[unsafe(no_mangle)]
pub extern "system" fn GetUserGeoID(class: u32) -> i32 {
    match class {
        GEOCLASS_NATION => GEOID_UNITED_STATES,
        GEOCLASS_REGION => GEOID_WORLD,
        _ => GEOID_NOT_AVAILABLE,
    }
}

/// OpOS knows the United States only; others fail as an unknown GEOID does.
fn geo_info(known: bool, kind: u32) -> Option<Vec<u16>> {
    let value = united_states(kind);
    if !known || value.is_none() {
        SetLastError(if known { ERROR_INVALID_FLAGS } else { ERROR_INVALID_PARAMETER });
        return None;
    }
    value.filter(|v| !v.is_empty()).map(|v| v.encode_utf16().collect())
}

/// # Safety
/// `buf` has `size` units.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetGeoInfoW(location: i32, kind: u32, buf: *mut u16, size: i32, _language: u16) -> i32 {
    // SAFETY: the caller's contract.
    geo_info(location == GEOID_UNITED_STATES, kind).map_or(0, |v| unsafe { counted(&v, buf, size) })
}

/// # Safety
/// `buf` has `size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetGeoInfoA(location: i32, kind: u32, buf: *mut u8, size: i32, _language: u16) -> i32 {
    // SAFETY: the caller's contract.
    geo_info(location == GEOID_UNITED_STATES, kind).map_or(0, |v| unsafe { counted(&to_ansi(&v), buf, size) })
}

/// # Safety
/// `location` is NUL-terminated; `buf` has `size` units.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetGeoInfoEx(location: *const u16, kind: u32, buf: *mut u16, size: i32) -> i32 {
    if kind == 1 || GEO_BY_LANGUAGE.contains(&kind) {
        SetLastError(ERROR_INVALID_FLAGS);
        return 0;
    }
    // SAFETY: the caller's contract.
    geo_info(culture::is(wide_z(location), "US"), kind).map_or(0, |v| unsafe { counted(&v, buf, size) })
}

/// # Safety
/// `buf` has `size` units.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetUserDefaultGeoName(buf: *mut u16, size: i32) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { counted(&[u16::from(b'U'), u16::from(b'S')], buf, size) }
}

/// The locale a name stands for. One without a locale in OpOS gives an empty
/// name, as one Windows does not know; one that cannot be a name fails.
///
/// # Safety
/// `name` is null or NUL-terminated; `buf` has `size` units.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ResolveLocaleName(name: *const u16, buf: *mut u16, size: i32) -> i32 {
    const MAX_NAME: usize = 84;
    let s = wide_z(name);
    let default = name.is_null() || culture::is(s, "!x-sys-default-locale");
    let part_of_name = |&c: &u16| u8::try_from(c).is_ok_and(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_');
    if !default && (s.len() > MAX_NAME || !s.iter().all(part_of_name)) {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let language = s.split(|&c| c == u16::from(b'-') || c == u16::from(b'_')).next().unwrap_or_default();
    let found = if default || culture::is(language, "en") { "en-US" } else { "" };
    let found: Vec<u16> = found.encode_utf16().collect();
    // SAFETY: the caller's contract.
    unsafe { counted(&found, buf, size) }
}
