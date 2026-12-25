//! Code pages and locales (the Win32 NLS API) on `opos_rtl::nls`.
//!
//! The user's and system's locale is English (United States), LCID 0x0409,
//! with the ANSI code page 1252 and the OEM code page 437, as a US-English
//! Windows; the locale queries answer for it. String comparison and sort
//! keys are Windows's (`opos_rtl::nls::collate`: weights measured for
//! Latin-1, Latin Extended-A and code page 1252), with the French, Spanish
//! and Swedish orders for those locales' LCIDs and names.

use crate::error::SetLastError;
use alloc::vec::Vec;
use opos_rtl::nls::collate::{self, Flags, Table};
use opos_rtl::nls::{self as N, NlsError};

const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_INVALID_FLAGS: u32 = 1004;
const ERROR_NO_UNICODE_TRANSLATION: u32 = 1113;

const CP_ACP: u32 = 0;
const CP_OEMCP: u32 = 1;
const CP_MACCP: u32 = 2;
const CP_THREAD_ACP: u32 = 3;

/// The real code page behind CP_ACP and friends.
pub fn resolve_cp(cp: u32) -> u32 {
    match cp {
        CP_ACP | CP_THREAD_ACP => N::ANSI,
        CP_OEMCP => N::OEM,
        CP_MACCP => 10000,
        c => c,
    }
}

/// UTF-16 to the ANSI code page (unmappable characters become '?').
pub fn to_ansi(w: &[u16]) -> Vec<u8> {
    let mut v = Vec::with_capacity(w.len());
    let _ = N::encode(N::ANSI, w, 0, None, |b| v.push(b));
    v
}

/// ANSI code page bytes to UTF-16.
pub fn from_ansi(b: &[u8]) -> Vec<u16> {
    let mut v = Vec::with_capacity(b.len());
    let _ = N::decode(N::ANSI, b, 0, |u| v.push(u));
    v
}

#[unsafe(no_mangle)]
pub extern "system" fn GetACP() -> u32 {
    N::ANSI
}

#[unsafe(no_mangle)]
pub extern "system" fn GetOEMCP() -> u32 {
    N::OEM
}

/// File-name functions use the ANSI code page (SetFileApisToOEM is not
/// supported).
#[unsafe(no_mangle)]
pub extern "system" fn AreFileApisANSI() -> i32 {
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn IsValidCodePage(cp: u32) -> i32 {
    i32::from(N::supported(cp))
}

/// CPINFO.
#[repr(C)]
pub struct CpInfo {
    max_char_size: u32,
    default_char: [u8; 2],
    lead_byte: [u8; 12],
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCPInfo(cp: u32, info: *mut CpInfo) -> i32 {
    let cp = resolve_cp(cp);
    if !N::supported(cp) || info.is_null() {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: the caller's CPINFO.
    unsafe { info.write(CpInfo { max_char_size: if cp == N::UTF8 { 4 } else { 1 }, default_char: [b'?', 0], lead_byte: [0; 12] }) };
    1
}

/// Whether `byte` begins a two-byte character in the ANSI code page: never,
/// since the code pages OpOS has are single-byte (or UTF-8, which has no
/// DBCS lead bytes). MinGW's start-up code for `WinMain` asks while it
/// skips the program's name in the command line.
#[unsafe(no_mangle)]
pub extern "system" fn IsDBCSLeadByte(_byte: u8) -> i32 {
    0
}

/// [`IsDBCSLeadByte`] for code page `cp`.
#[unsafe(no_mangle)]
pub extern "system" fn IsDBCSLeadByteEx(cp: u32, _byte: u8) -> i32 {
    if !N::supported(resolve_cp(cp)) {
        SetLastError(ERROR_INVALID_PARAMETER);
    }
    0
}

/// CPINFOEXW.
#[repr(C)]
pub struct CpInfoEx {
    max_char_size: u32,
    default_char: [u8; 2],
    lead_byte: [u8; 12],
    unicode_default_char: u16,
    code_page: u32,
    name: [u16; 260],
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCPInfoExW(cp: u32, _flags: u32, info: *mut CpInfoEx) -> i32 {
    let cp = resolve_cp(cp);
    if !N::supported(cp) || info.is_null() {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let name: &str = match cp {
        1252 => "1252  (ANSI - Latin I)",
        437 => "437   (OEM - United States)",
        850 => "850   (OEM - Multilingual Latin I)",
        20127 => "20127 (US-ASCII)",
        28591 => "28591 (ISO 8859-1 Latin I)",
        _ => "65001 (UTF-8)",
    };
    let mut n = [0u16; 260];
    for (d, s) in n.iter_mut().zip(name.encode_utf16()) {
        *d = s;
    }
    // SAFETY: the caller's CPINFOEXW.
    unsafe {
        info.write(CpInfoEx {
            max_char_size: if cp == N::UTF8 { 4 } else { 1 },
            default_char: [b'?', 0],
            lead_byte: [0; 12],
            unicode_default_char: if cp == N::UTF8 { 0xFFFD } else { u16::from(b'?') },
            code_page: cp,
            name: n,
        });
    }
    1
}

/// The `len` units at `p`, or up to and including the NUL when `len` is -1.
///
/// # Safety
/// `p` must be readable for that many units.
unsafe fn input<T: Copy + PartialEq + Default>(p: *const T, len: i32) -> Option<&'static [T]> {
    if p.is_null() || len < -1 {
        return None;
    }
    let n = if len == -1 {
        let mut n = 0;
        // SAFETY: the caller's NUL-terminated string.
        while unsafe { p.add(n).read() } != T::default() {
            n += 1;
        }
        n + 1
    } else {
        len as usize
    };
    // SAFETY: as above.
    Some(unsafe { core::slice::from_raw_parts(p, n) })
}

fn nls_fail(e: NlsError) -> i32 {
    SetLastError(match e {
        NlsError::InvalidParameter => ERROR_INVALID_PARAMETER,
        NlsError::NoTranslation => ERROR_NO_UNICODE_TRANSLATION,
    });
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MultiByteToWideChar(cp: u32, flags: u32, src: *const u8, len: i32, dst: *mut u16, size: i32) -> i32 {
    let cp = resolve_cp(cp);
    // SAFETY: the caller's input.
    let Some(src) = (unsafe { input(src, len) }) else {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    };
    if len == 0 || size < 0 || (size > 0 && dst.is_null()) {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    }
    // MB_PRECOMPOSED 1, MB_COMPOSITE 2, MB_USEGLYPHCHARS 4, MB_ERR_INVALID_CHARS 8.
    if flags & !0xF != 0 || (cp == N::UTF8 && flags & !N::ERR_INVALID_CHARS != 0) {
        SetLastError(ERROR_INVALID_FLAGS);
        return 0;
    }
    let cap = size as usize;
    let mut n = 0usize;
    let mut overflow = false;
    let r = N::decode(cp, src, flags, |u| {
        if cap != 0 {
            if n < cap {
                // SAFETY: the caller's buffer of `size` units.
                unsafe { dst.add(n).write(u) };
            } else {
                overflow = true;
            }
        }
        n += 1;
    });
    match r {
        Err(e) => nls_fail(e),
        Ok(_) if overflow => {
            SetLastError(ERROR_INSUFFICIENT_BUFFER);
            0
        }
        Ok(_) => n as i32,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WideCharToMultiByte(cp: u32, flags: u32, src: *const u16, len: i32, dst: *mut u8, size: i32, default: *const u8, used: *mut i32) -> i32 {
    let cp = resolve_cp(cp);
    // SAFETY: the caller's input.
    let Some(src) = (unsafe { input(src, len) }) else {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    };
    if len == 0 || size < 0 || (size > 0 && dst.is_null()) {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    }
    // UTF-8 takes neither a default character nor the used flag.
    if cp == N::UTF8 && (!default.is_null() || !used.is_null()) {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: the caller's default character.
    let def = if default.is_null() { None } else { Some(unsafe { default.read() }) };
    let cap = size as usize;
    let mut n = 0usize;
    let mut overflow = false;
    let r = N::encode(cp, src, flags, def, |b| {
        if cap != 0 {
            if n < cap {
                // SAFETY: the caller's buffer of `size` bytes.
                unsafe { dst.add(n).write(b) };
            } else {
                overflow = true;
            }
        }
        n += 1;
    });
    match r {
        Err(e) => nls_fail(e),
        Ok(_) if overflow => {
            SetLastError(ERROR_INSUFFICIENT_BUFFER);
            0
        }
        Ok((_, used_default)) => {
            if !used.is_null() {
                // SAFETY: the caller's out pointer.
                unsafe { used.write(i32::from(used_default)) };
            }
            n as i32
        }
    }
}

const CT_CTYPE1: u32 = 1;
const CT_CTYPE2: u32 = 2;
const CT_CTYPE3: u32 = 4;

fn ctype2(c: u16) -> u16 {
    // C2_LEFTTORIGHT 1, C2_EUROPENUMBER 3, C2_EUROPESEPARATOR 4,
    // C2_EUROPETERMINATOR 5, C2_COMMONSEPARATOR 7, C2_SEGMENTSEPARATOR 9,
    // C2_WHITESPACE 10, C2_OTHERNEUTRAL 11, C2_NOTAPPLICABLE 0.
    let t = N::ctype1(c);
    if c == 9 || c == 0x0B || c == 0x1F {
        9
    } else if t & N::C1_DIGIT != 0 && c < 0x80 {
        3
    } else if matches!(c, 0x2B | 0x2D) {
        4
    } else if matches!(c, 0x23..=0x25 | 0xA2..=0xA5 | 0xB0 | 0xB1) {
        5
    } else if matches!(c, 0x2C | 0x2E | 0x2F | 0x3A) {
        7
    } else if t & N::C1_SPACE != 0 {
        10
    } else if t & N::C1_ALPHA != 0 {
        1
    } else if t & N::C1_CNTRL != 0 {
        0
    } else {
        11
    }
}

fn ctype3(c: u16) -> u16 {
    // C3_SYMBOL 8, C3_ALPHA 0x8000, C3_LEXICAL 0x400, C3_HIGHSURROGATE
    // 0x800, C3_LOWSURROGATE 0x1000.
    let t = N::ctype1(c);
    let mut r = 0;
    if t & N::C1_ALPHA != 0 {
        r |= 0x8000;
    }
    if t & N::C1_PUNCT != 0 {
        r |= 8;
    }
    if (0xD800..0xDC00).contains(&c) {
        r |= 0x800;
    } else if (0xDC00..0xE000).contains(&c) {
        r |= 0x1000;
    }
    r
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetStringTypeW(kind: u32, src: *const u16, len: i32, out: *mut u16) -> i32 {
    // SAFETY: the caller's input.
    let Some(src) = (unsafe { input(src, len) }) else {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    };
    let f: fn(u16) -> u16 = match kind {
        CT_CTYPE1 => N::ctype1,
        CT_CTYPE2 => ctype2,
        CT_CTYPE3 => ctype3,
        _ => {
            SetLastError(ERROR_INVALID_FLAGS);
            return 0;
        }
    };
    for (i, &c) in src.iter().enumerate() {
        // SAFETY: the caller's array of as many words.
        unsafe { out.add(i).write(f(c)) };
    }
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetStringTypeExW(_lcid: u32, kind: u32, src: *const u16, len: i32, out: *mut u16) -> i32 {
    // SAFETY: forwarded.
    unsafe { GetStringTypeW(kind, src, len, out) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetStringTypeA(_lcid: u32, kind: u32, src: *const u8, len: i32, out: *mut u16) -> i32 {
    // SAFETY: the caller's input.
    let Some(src) = (unsafe { input(src, len) }) else {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    };
    let w = from_ansi(src);
    // SAFETY: one output word per input byte (single-byte code page).
    unsafe { GetStringTypeW(kind, w.as_ptr(), w.len() as i32, out) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetStringTypeExA(lcid: u32, kind: u32, src: *const u8, len: i32, out: *mut u16) -> i32 {
    // SAFETY: forwarded.
    unsafe { GetStringTypeA(lcid, kind, src, len, out) }
}

const LCMAP_LOWERCASE: u32 = 0x100;
const LCMAP_UPPERCASE: u32 = 0x200;
const LCMAP_SORTKEY: u32 = 0x400;
const LCMAP_BYTEREV: u32 = 0x800;
const LCMAP_LINGUISTIC_CASING: u32 = 0x0100_0000;
const NORM_IGNORECASE: u32 = 0x1;
const NORM_IGNORENONSPACE: u32 = 0x2;
const NORM_IGNORESYMBOLS: u32 = 0x4;
const LINGUISTIC_IGNORECASE: u32 = 0x10;
const NORM_IGNOREKANATYPE: u32 = 0x10000;
const NORM_IGNOREWIDTH: u32 = 0x20000;
const SORT_STRINGSORT: u32 = 0x1000;
const SORT_DIGITSASNUMBERS: u32 = 0x8;
const NORM_LINGUISTIC_CASING: u32 = 0x0800_0000;

/// The sort table of a locale (LCID; 0 and the default LCIDs are the
/// user's, English).
fn table_of_lcid(lcid: u32) -> Table {
    opos_rtl::locale::by_lcid(lcid).map_or(Table::Default, |l| l.table)
}

/// The sort table of a locale name (null or empty: the user's).
///
/// # Safety
/// `name` is null or a NUL-terminated string.
unsafe fn table_of_name(name: *const u16) -> Table {
    if name.is_null() {
        return Table::Default;
    }
    let mut n = 0;
    // SAFETY: the caller's string.
    while unsafe { *name.add(n) } != 0 {
        n += 1;
    }
    // SAFETY: as above.
    let s = unsafe { core::slice::from_raw_parts(name, n) };
    opos_rtl::locale::by_name(s).map_or(Table::Default, |l| l.table)
}

/// The sort key of `s` (Windows's layout: primary, diacritic, case and
/// special weights; see `opos_rtl::nls::collate`). NORM_IGNORESYMBOLS
/// leaves out symbols and spaces, NORM_IGNORENONSPACE the diacritic
/// weights. With SORT_DIGITSASNUMBERS the order is Windows's; the key's
/// bytes are not.
fn sort_key(s: &[u16], flags: u32, table: Table) -> Vec<u8> {
    let f = Flags { string_sort: flags & SORT_STRINGSORT != 0, ignore_case: flags & (NORM_IGNORECASE | LINGUISTIC_IGNORECASE) != 0 };
    let numbers;
    let s = if flags & SORT_DIGITSASNUMBERS != 0 {
        numbers = opos_rtl::nls::numbers::counted(s);
        &numbers[..]
    } else {
        s
    };
    let mut k = Vec::new();
    if flags & NORM_IGNORESYMBOLS != 0 {
        let kept: Vec<u16> = s.iter().copied().filter(|&c| N::ctype1(c) & (N::C1_PUNCT | N::C1_SPACE) == 0).collect();
        collate::sort_key(&kept, table, f, &mut k);
    } else {
        collate::sort_key(s, table, f, &mut k);
    }
    if flags & NORM_IGNORENONSPACE != 0 {
        if let Some(p) = k.iter().position(|&b| b == 1) {
            if let Some(q) = k[p + 1..].iter().position(|&b| b == 1) {
                k.drain(p + 1..p + 1 + q);
            }
        }
    }
    k
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LCMapStringW(lcid: u32, flags: u32, src: *const u16, len: i32, dst: *mut u16, size: i32) -> i32 {
    // SAFETY: forwarded.
    unsafe { map_string(table_of_lcid(lcid), flags, src, len, dst, size) }
}

/// LCMapString with the locale's sort table.
///
/// # Safety
/// As for `LCMapStringW`.
unsafe fn map_string(table: Table, flags: u32, src: *const u16, len: i32, dst: *mut u16, size: i32) -> i32 {
    // SAFETY: the caller's input.
    let Some(src) = (unsafe { input(src, len) }) else {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    };
    if size < 0 || (size > 0 && dst.is_null()) {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    }
    if flags & LCMAP_SORTKEY != 0 {
        // The terminator of a -1 length is not part of the string.
        let src = if len == -1 { &src[..src.len().saturating_sub(1)] } else { src };
        let k = sort_key(src, flags, table);
        if size == 0 {
            return k.len() as i32;
        }
        if (size as usize) < k.len() {
            SetLastError(ERROR_INSUFFICIENT_BUFFER);
            return 0;
        }
        // SAFETY: the caller's buffer of `size` bytes (sort keys are bytes).
        unsafe { core::ptr::copy_nonoverlapping(k.as_ptr(), dst as *mut u8, k.len()) };
        return k.len() as i32;
    }
    if flags & LCMAP_LOWERCASE != 0 && flags & LCMAP_UPPERCASE != 0 {
        SetLastError(ERROR_INVALID_FLAGS);
        return 0;
    }
    if size == 0 {
        return src.len() as i32;
    }
    if (size as usize) < src.len() {
        SetLastError(ERROR_INSUFFICIENT_BUFFER);
        return 0;
    }
    for (i, &c) in src.iter().enumerate() {
        let mut m = if flags & LCMAP_UPPERCASE != 0 {
            N::upper(c)
        } else if flags & LCMAP_LOWERCASE != 0 {
            N::lower(c)
        } else {
            c
        };
        if flags & LCMAP_BYTEREV != 0 {
            m = m.swap_bytes();
        }
        let _ = LCMAP_LINGUISTIC_CASING;
        // SAFETY: the caller's buffer of `size` units.
        unsafe { dst.add(i).write(m) };
    }
    src.len() as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LCMapStringEx(name: *const u16, flags: u32, src: *const u16, len: i32, dst: *mut u16, size: i32, _v: usize, _r: usize, _s: usize) -> i32 {
    // SAFETY: forwarded.
    unsafe { map_string(table_of_name(name), flags, src, len, dst, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LCMapStringA(lcid: u32, flags: u32, src: *const u8, len: i32, dst: *mut u8, size: i32) -> i32 {
    // SAFETY: the caller's input.
    let Some(src) = (unsafe { input(src, len) }) else {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    };
    let w = from_ansi(src);
    if flags & LCMAP_SORTKEY != 0 {
        // SAFETY: forwarded; sort keys are bytes.
        return unsafe { LCMapStringW(lcid, flags, w.as_ptr(), w.len() as i32, dst as *mut u16, size) };
    }
    let mut out = alloc::vec![0u16; w.len()];
    // SAFETY: buffers of the right sizes.
    let n = unsafe { LCMapStringW(lcid, flags, w.as_ptr(), w.len() as i32, out.as_mut_ptr(), out.len() as i32) };
    if n == 0 {
        return 0;
    }
    let a = to_ansi(&out);
    if size == 0 {
        return a.len() as i32;
    }
    if (size as usize) < a.len() {
        SetLastError(ERROR_INSUFFICIENT_BUFFER);
        return 0;
    }
    // SAFETY: the caller's buffer.
    unsafe { core::ptr::copy_nonoverlapping(a.as_ptr(), dst, a.len()) };
    a.len() as i32
}

const CSTR_LESS_THAN: i32 = 1;
const CSTR_EQUAL: i32 = 2;
const CSTR_GREATER_THAN: i32 = 3;

fn compare(a: &[u16], b: &[u16], flags: u32, table: Table) -> i32 {
    let strip = |s: &[u16]| -> Vec<u16> {
        let mut v: Vec<u16> = s.iter().copied().filter(|&c| c != 0 || flags & 0 != 0).collect();
        while v.last() == Some(&0) {
            v.pop();
        }
        v
    };
    let (a, b) = (strip(a), strip(b));
    let ka = sort_key(&a, flags, table);
    let kb = sort_key(&b, flags, table);
    match ka.cmp(&kb) {
        core::cmp::Ordering::Less => CSTR_LESS_THAN,
        core::cmp::Ordering::Equal => CSTR_EQUAL,
        core::cmp::Ordering::Greater => CSTR_GREATER_THAN,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CompareStringW(lcid: u32, flags: u32, a: *const u16, la: i32, b: *const u16, lb: i32) -> i32 {
    // SAFETY: forwarded.
    unsafe { compare_strings(table_of_lcid(lcid), flags, a, la, b, lb) }
}

/// CompareString with the locale's sort table.
///
/// # Safety
/// As for `CompareStringW`.
unsafe fn compare_strings(table: Table, flags: u32, a: *const u16, la: i32, b: *const u16, lb: i32) -> i32 {
    let known = NORM_IGNORECASE | NORM_IGNORENONSPACE | NORM_IGNORESYMBOLS | LINGUISTIC_IGNORECASE | NORM_IGNOREKANATYPE | NORM_IGNOREWIDTH | SORT_STRINGSORT | SORT_DIGITSASNUMBERS | NORM_LINGUISTIC_CASING | 0x2 | 0x8;
    if flags & !known != 0 {
        SetLastError(ERROR_INVALID_FLAGS);
        return 0;
    }
    // SAFETY: the caller's inputs.
    let (Some(a), Some(b)) = (unsafe { input(a, la) }, unsafe { input(b, lb) }) else {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    };
    compare(a, b, flags, table)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CompareStringEx(name: *const u16, flags: u32, a: *const u16, la: i32, b: *const u16, lb: i32, _v: usize, _r: usize, _p: usize) -> i32 {
    // SAFETY: forwarded.
    unsafe { compare_strings(table_of_name(name), flags, a, la, b, lb) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CompareStringA(lcid: u32, flags: u32, a: *const u8, la: i32, b: *const u8, lb: i32) -> i32 {
    // SAFETY: the caller's inputs.
    let (Some(a), Some(b)) = (unsafe { input(a, la) }, unsafe { input(b, lb) }) else {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    };
    let (wa, wb) = (from_ansi(a), from_ansi(b));
    // SAFETY: forwarded with our buffers.
    unsafe { CompareStringW(lcid, flags, wa.as_ptr(), wa.len() as i32, wb.as_ptr(), wb.len() as i32) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CompareStringOrdinal(a: *const u16, la: i32, b: *const u16, lb: i32, ignore_case: i32) -> i32 {
    // SAFETY: the caller's inputs.
    let (Some(mut a), Some(mut b)) = (unsafe { input(a, la) }, unsafe { input(b, lb) }) else {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    };
    if la == -1 {
        a = &a[..a.len() - 1];
    }
    if lb == -1 {
        b = &b[..b.len() - 1];
    }
    let fold = |c: u16| if ignore_case != 0 { N::upper(c) } else { c };
    match a.iter().map(|&c| fold(c)).cmp(b.iter().map(|&c| fold(c))) {
        core::cmp::Ordering::Less => CSTR_LESS_THAN,
        core::cmp::Ordering::Equal => CSTR_EQUAL,
        core::cmp::Ordering::Greater => CSTR_GREATER_THAN,
    }
}

// --------------------------------------------------------------- locales ----

const LOCALE_EN_US: u32 = 0x0409;
const LOCALE_USER_DEFAULT: u32 = 0x0400;
const LOCALE_SYSTEM_DEFAULT: u32 = 0x0800;
const LOCALE_INVARIANT: u32 = 0x007F;
const LOCALE_NEUTRAL: u32 = 0x0000;
const LOCALE_CUSTOM_DEFAULT: u32 = 0x0C00;
const LOCALE_NOUSEROVERRIDE: u32 = 0x8000_0000;
const LOCALE_RETURN_NUMBER: u32 = 0x2000_0000;
const LOCALE_USE_CP_ACP: u32 = 0x4000_0000;

fn known_lcid(lcid: u32) -> bool {
    matches!(lcid, LOCALE_EN_US | LOCALE_USER_DEFAULT | LOCALE_SYSTEM_DEFAULT | LOCALE_INVARIANT | LOCALE_NEUTRAL | LOCALE_CUSTOM_DEFAULT | 0x0009)
}

/// The value of LCTYPE `t` for English (United States).
pub(crate) fn locale_value(t: u32) -> Option<&'static str> {
    const DAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
    const SDAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    const MONTHS: [&str; 13] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December", ""];
    const SMONTHS: [&str; 13] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec", ""];
    Some(match t {
        0x0001 => "0409",                // LOCALE_ILANGUAGE
        0x0002 => "English (United States)", // LOCALE_SLANGUAGE
        0x0003 => "ENU",                 // LOCALE_SABBREVLANGNAME
        0x0004 => "English",             // LOCALE_SNATIVELANGNAME
        0x0005 => "1",                   // LOCALE_ICOUNTRY
        0x0006 => "United States",       // LOCALE_SCOUNTRY
        0x0007 => "USA",                 // LOCALE_SABBREVCTRYNAME
        0x0008 => "United States",       // LOCALE_SNATIVECTRYNAME
        0x0009 => "0409",                // LOCALE_IDEFAULTLANGUAGE
        0x000A => "1",                   // LOCALE_IDEFAULTCOUNTRY
        0x000B => "437",                 // LOCALE_IDEFAULTCODEPAGE
        0x000C => ",",                   // LOCALE_SLIST
        0x000D => "1",                   // LOCALE_IMEASURE (U.S.)
        0x000E => ".",                   // LOCALE_SDECIMAL
        0x000F => ",",                   // LOCALE_STHOUSAND
        0x0010 => "3;0",                 // LOCALE_SGROUPING
        0x0011 => "2",                   // LOCALE_IDIGITS
        0x0012 => "1",                   // LOCALE_ILZERO
        0x0013 => "0123456789",          // LOCALE_SNATIVEDIGITS
        0x0014 => "$",                   // LOCALE_SCURRENCY
        0x0015 => "USD",                 // LOCALE_SINTLSYMBOL
        0x0016 => ".",                   // LOCALE_SMONDECIMALSEP
        0x0017 => ",",                   // LOCALE_SMONTHOUSANDSEP
        0x0018 => "3;0",                 // LOCALE_SMONGROUPING
        0x0019 => "2",                   // LOCALE_ICURRDIGITS
        0x001A => "2",                   // LOCALE_IINTLCURRDIGITS
        0x001B => "0",                   // LOCALE_ICURRENCY
        0x001C => "0",                   // LOCALE_INEGCURR
        0x001D => "/",                   // LOCALE_SDATE
        0x001E => ":",                   // LOCALE_STIME
        0x001F => "M/d/yyyy",            // LOCALE_SSHORTDATE
        0x0020 => "dddd, MMMM d, yyyy",  // LOCALE_SLONGDATE
        0x0021 => "0",                   // LOCALE_IDATE
        0x0022 => "0",                   // LOCALE_ILDATE
        0x0023 => "0",                   // LOCALE_ITIME
        0x0025 => "0",                   // LOCALE_ICENTURY
        0x0026 => "0",                   // LOCALE_ITLZERO
        0x0027 => "0",                   // LOCALE_IDAYLZERO
        0x0028 => "AM",                  // LOCALE_S1159
        0x0029 => "PM",                  // LOCALE_S2359
        0x002A..=0x0030 => DAYS[(t - 0x2A) as usize],
        0x0031..=0x0037 => SDAYS[(t - 0x31) as usize],
        0x0038..=0x0043 => MONTHS[(t - 0x38) as usize],
        0x0044..=0x004F => SMONTHS[(t - 0x44) as usize],
        0x0050 => "",                    // LOCALE_SPOSITIVESIGN
        0x0051 => "-",                   // LOCALE_SNEGATIVESIGN
        0x0052 => "3",                   // LOCALE_IPOSSIGNPOSN
        0x0053 => "0",                   // LOCALE_INEGSIGNPOSN
        0x0054 => "1",                   // LOCALE_IPOSSYMPRECEDES
        0x0055 => "0",                   // LOCALE_IPOSSEPBYSPACE
        0x0056 => "1",                   // LOCALE_INEGSYMPRECEDES
        0x0057 => "0",                   // LOCALE_INEGSEPBYSPACE
        0x0059 => "en",                  // LOCALE_SISO639LANGNAME
        0x005A => "US",                  // LOCALE_SISO3166CTRYNAME
        0x005C => "en-US",               // LOCALE_SNAME
        0x0067 => "en",                  // LOCALE_SISO639LANGNAME2 (three-letter is "eng")
        0x0068 => "USA",                 // LOCALE_SISO3166CTRYNAME2
        0x006D => "en",                  // LOCALE_SPARENT
        0x0072 => "English (United States)", // LOCALE_SENGLISHDISPLAYNAME
        0x0073 => "English (United States)", // LOCALE_SNATIVEDISPLAYNAME
        0x1001 => "English",             // LOCALE_SENGLANGUAGE
        0x1002 => "United States",       // LOCALE_SENGCOUNTRY
        0x1003 => "h:mm:ss tt",          // LOCALE_STIMEFORMAT
        0x1004 => "1252",                // LOCALE_IDEFAULTANSICODEPAGE
        0x1009 => "1",                   // LOCALE_IOPTIONALCALENDAR
        0x100C => "6",                   // LOCALE_IFIRSTDAYOFWEEK (Sunday)
        0x100D => "0",                   // LOCALE_IFIRSTWEEKOFYEAR
        0x1007 => "US Dollar",           // LOCALE_SENGCURRNAME
        0x1008 => "US Dollar",           // LOCALE_SNATIVECURRNAME
        0x1010 => "1",                   // LOCALE_INEGNUMBER
        0x1011 => "10000",               // LOCALE_IDEFAULTMACCODEPAGE
        0x1012 => "037",                 // LOCALE_IDEFAULTEBCDICCODEPAGE
        0x1014 => "0",                   // LOCALE_IDIGITSUBSTITUTION
        0x1019 => "M/d/yyyy",            // LOCALE_SYEARMONTH-ish fallbacks
        _ => return None,
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetLocaleInfoW(lcid: u32, lctype: u32, buf: *mut u16, size: i32) -> i32 {
    if !known_lcid(lcid) || size < 0 || (size > 0 && buf.is_null()) {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let t = lctype & !(LOCALE_NOUSEROVERRIDE | LOCALE_RETURN_NUMBER | LOCALE_USE_CP_ACP);
    let Some(v) = locale_value(t) else {
        SetLastError(ERROR_INVALID_FLAGS);
        return 0;
    };
    if lctype & LOCALE_RETURN_NUMBER != 0 {
        // The value as a DWORD (2 WCHARs).
        let n: u32 = v.parse().unwrap_or(0);
        if size == 0 {
            return 2;
        }
        if size < 2 {
            SetLastError(ERROR_INSUFFICIENT_BUFFER);
            return 0;
        }
        // SAFETY: the caller's buffer of at least 2 units.
        unsafe { (buf as *mut u32).write_unaligned(n) };
        return 2;
    }
    let w: Vec<u16> = v.encode_utf16().chain([0]).collect();
    if size == 0 {
        return w.len() as i32;
    }
    if (size as usize) < w.len() {
        SetLastError(ERROR_INSUFFICIENT_BUFFER);
        return 0;
    }
    // SAFETY: the caller's buffer of `size` units.
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len()) };
    w.len() as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetLocaleInfoEx(_name: *const u16, lctype: u32, buf: *mut u16, size: i32) -> i32 {
    // SAFETY: forwarded.
    unsafe { GetLocaleInfoW(LOCALE_EN_US, lctype, buf, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetLocaleInfoA(lcid: u32, lctype: u32, buf: *mut u8, size: i32) -> i32 {
    if !known_lcid(lcid) || size < 0 || (size > 0 && buf.is_null()) {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let t = lctype & !(LOCALE_NOUSEROVERRIDE | LOCALE_RETURN_NUMBER | LOCALE_USE_CP_ACP);
    let Some(v) = locale_value(t) else {
        SetLastError(ERROR_INVALID_FLAGS);
        return 0;
    };
    if lctype & LOCALE_RETURN_NUMBER != 0 {
        // SAFETY: forwarded (the number is 4 bytes either way).
        return unsafe { GetLocaleInfoW(lcid, lctype, buf as *mut u16, size / 2) } * 2;
    }
    let need = v.len() + 1;
    if size == 0 {
        return need as i32;
    }
    if (size as usize) < need {
        SetLastError(ERROR_INSUFFICIENT_BUFFER);
        return 0;
    }
    // SAFETY: the caller's buffer of `size` bytes; the values are ASCII.
    unsafe {
        core::ptr::copy_nonoverlapping(v.as_ptr(), buf, v.len());
        buf.add(v.len()).write(0);
    }
    need as i32
}

#[unsafe(no_mangle)]
pub extern "system" fn GetUserDefaultLCID() -> u32 {
    LOCALE_EN_US
}

#[unsafe(no_mangle)]
pub extern "system" fn GetSystemDefaultLCID() -> u32 {
    LOCALE_EN_US
}

#[unsafe(no_mangle)]
pub extern "system" fn GetThreadLocale() -> u32 {
    LOCALE_EN_US
}

#[unsafe(no_mangle)]
pub extern "system" fn SetThreadLocale(lcid: u32) -> i32 {
    i32::from(known_lcid(lcid))
}

#[unsafe(no_mangle)]
pub extern "system" fn GetUserDefaultLangID() -> u16 {
    LOCALE_EN_US as u16
}

#[unsafe(no_mangle)]
pub extern "system" fn GetSystemDefaultLangID() -> u16 {
    LOCALE_EN_US as u16
}

#[unsafe(no_mangle)]
pub extern "system" fn GetUserDefaultUILanguage() -> u16 {
    LOCALE_EN_US as u16
}

#[unsafe(no_mangle)]
pub extern "system" fn GetSystemDefaultUILanguage() -> u16 {
    LOCALE_EN_US as u16
}

#[unsafe(no_mangle)]
pub extern "system" fn IsValidLocale(lcid: u32, _flags: u32) -> i32 {
    i32::from(lcid == LOCALE_EN_US || lcid == LOCALE_INVARIANT)
}

fn copy_name(buf: *mut u16, size: i32, name: &str) -> i32 {
    let w: Vec<u16> = name.encode_utf16().chain([0]).collect();
    if size == 0 {
        return w.len() as i32;
    }
    if size < 0 || (size as usize) < w.len() || buf.is_null() {
        SetLastError(ERROR_INSUFFICIENT_BUFFER);
        return 0;
    }
    // SAFETY: the caller's buffer of `size` units.
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len()) };
    w.len() as i32
}

#[unsafe(no_mangle)]
pub extern "system" fn GetUserDefaultLocaleName(buf: *mut u16, size: i32) -> i32 {
    copy_name(buf, size, "en-US")
}

#[unsafe(no_mangle)]
pub extern "system" fn GetSystemDefaultLocaleName(buf: *mut u16, size: i32) -> i32 {
    copy_name(buf, size, "en-US")
}

#[unsafe(no_mangle)]
pub extern "system" fn LCIDToLocaleName(lcid: u32, buf: *mut u16, size: i32, _flags: u32) -> i32 {
    match lcid {
        LOCALE_EN_US | LOCALE_USER_DEFAULT | LOCALE_SYSTEM_DEFAULT => copy_name(buf, size, "en-US"),
        LOCALE_INVARIANT => copy_name(buf, size, ""),
        _ => {
            SetLastError(ERROR_INVALID_PARAMETER);
            0
        }
    }
}

fn is_en_us(name: *const u16) -> Option<bool> {
    if name.is_null() {
        return Some(true);
    }
    let mut v = Vec::new();
    let mut i = 0;
    loop {
        // SAFETY: the caller's NUL-terminated name.
        let c = unsafe { name.add(i).read() };
        if c == 0 {
            break;
        }
        v.push(N::lower(c));
        i += 1;
        if i > 85 {
            return None;
        }
    }
    let s: alloc::string::String = char::decode_utf16(v).map(|c| c.unwrap_or('?')).collect();
    match s.as_str() {
        "en-us" | "en_us" | "en" => Some(true),
        "" | "!x-sys-default-locale" => Some(true),
        _ => Some(false),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn LocaleNameToLCID(name: *const u16, _flags: u32) -> u32 {
    match is_en_us(name) {
        Some(true) => LOCALE_EN_US,
        _ => {
            SetLastError(ERROR_INVALID_PARAMETER);
            0
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn IsValidLocaleName(name: *const u16) -> i32 {
    i32::from(is_en_us(name) == Some(true))
}

type EnumLocalesW = unsafe extern "system" fn(*const u16) -> i32;
type EnumLocalesA = unsafe extern "system" fn(*const u8) -> i32;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumSystemLocalesW(f: Option<EnumLocalesW>, _flags: u32) -> i32 {
    let Some(f) = f else {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    };
    let id: Vec<u16> = "00000409".encode_utf16().chain([0]).collect();
    // SAFETY: the program's callback.
    unsafe { f(id.as_ptr()) };
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumSystemLocalesA(f: Option<EnumLocalesA>, _flags: u32) -> i32 {
    let Some(f) = f else {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    };
    // SAFETY: the program's callback.
    unsafe { f(b"00000409\0".as_ptr()) };
    1
}

type EnumLocalesEx = unsafe extern "system" fn(*const u16, u32, usize) -> i32;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumSystemLocalesEx(f: Option<EnumLocalesEx>, _flags: u32, param: usize, _reserved: usize) -> i32 {
    let Some(f) = f else {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    };
    let name: Vec<u16> = "en-US".encode_utf16().chain([0]).collect();
    // SAFETY: the program's callback. LOCALE_SPECIFICDATA = 2.
    unsafe { f(name.as_ptr(), 2, param) };
    1
}

// ------------------------------------------------------------ lstr* ----

/// The length of a NUL-terminated string (0 for null).
unsafe fn len_z<T: Copy + Default + PartialEq>(p: *const T) -> usize {
    if p.is_null() {
        return 0;
    }
    let mut n = 0;
    // SAFETY: the caller's terminated string.
    while unsafe { p.add(n).read() } != T::default() {
        n += 1;
    }
    n
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn lstrlenW(s: *const u16) -> i32 {
    // SAFETY: the caller's string.
    unsafe { len_z(s) as i32 }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn lstrlenA(s: *const u8) -> i32 {
    // SAFETY: the caller's string.
    unsafe { len_z(s) as i32 }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn lstrcpyW(d: *mut u16, s: *const u16) -> *mut u16 {
    if d.is_null() || s.is_null() {
        return core::ptr::null_mut();
    }
    // SAFETY: the caller's buffers; the terminator copied too.
    unsafe { core::ptr::copy(s, d, len_z(s) + 1) };
    d
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn lstrcpyA(d: *mut u8, s: *const u8) -> *mut u8 {
    if d.is_null() || s.is_null() {
        return core::ptr::null_mut();
    }
    // SAFETY: as above.
    unsafe { core::ptr::copy(s, d, len_z(s) + 1) };
    d
}

/// Whether the page holding `addr` can be read (committed, and neither
/// PAGE_NOACCESS nor a guard page).
fn page_readable(addr: usize) -> bool {
    let mut m = crate::remote::MemoryBasicInformation::default();
    let mut written = 0usize;
    // SAFETY: a query into a local structure of its size.
    let s = unsafe {
        crate::nt::NtQueryVirtualMemory(usize::MAX, addr, 0, (&raw mut m).cast(), core::mem::size_of_val(&m), &mut written)
    };
    const MEM_COMMIT: u32 = 0x1000;
    const PAGE_NOACCESS: u32 = 0x1;
    const PAGE_GUARD: u32 = 0x100;
    s >= 0 && m.state == MEM_COMMIT && m.protect & (PAGE_NOACCESS | PAGE_GUARD) == 0 && m.protect != 0
}

/// lstrcpyn's copy (measured on Windows 11 with a source that ends at an
/// unreadable page): up to n units are copied one by one, the NUL with
/// them when it comes; when n units were copied without one, the last is
/// made the NUL. So the source is read as far as its n-th unit. Windows
/// catches an access violation in the lstr* functions: the copy stops
/// where the source could not be read, with what was copied left
/// unterminated, and the answer is NULL. Here the page the source goes on
/// into is checked at each page boundary, also one inside a unit (a wide
/// source at an odd address; the first page is taken as readable, as the
/// caller's pointer).
unsafe fn copy_n<T: Copy + Default + PartialEq>(d: *mut T, s: *const T, n: i32) -> *mut T {
    if d.is_null() || s.is_null() || n <= 0 {
        return d;
    }
    let n = n as usize;
    let size = core::mem::size_of::<T>();
    for k in 0..n {
        let at = s as usize + k * size;
        // The unit's last byte, and whether a page starts within the unit
        // (after its first byte, or at it after the first unit).
        let last = at + size - 1;
        let new_page = last % 4096 < size && (k > 0 || at % 4096 != 0);
        if new_page && !page_readable(last) {
            return core::ptr::null_mut();
        }
        // SAFETY: the caller's source, read no further than n units and
        // only on readable pages; the destination holds n units.
        unsafe {
            let c = s.add(k).read();
            d.add(k).write(c);
            if c == T::default() {
                return d;
            }
        }
    }
    // SAFETY: the destination holds n units.
    unsafe { d.add(n - 1).write(T::default()) };
    d
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn lstrcpynW(d: *mut u16, s: *const u16, n: i32) -> *mut u16 {
    // SAFETY: the caller's buffers.
    unsafe { copy_n(d, s, n) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn lstrcpynA(d: *mut u8, s: *const u8, n: i32) -> *mut u8 {
    // SAFETY: the caller's buffers.
    unsafe { copy_n(d, s, n) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn lstrcatW(d: *mut u16, s: *const u16) -> *mut u16 {
    if d.is_null() || s.is_null() {
        return core::ptr::null_mut();
    }
    // SAFETY: the caller's buffers.
    unsafe { core::ptr::copy(s, d.add(len_z(d)), len_z(s) + 1) };
    d
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn lstrcatA(d: *mut u8, s: *const u8) -> *mut u8 {
    if d.is_null() || s.is_null() {
        return core::ptr::null_mut();
    }
    // SAFETY: as above.
    unsafe { core::ptr::copy(s, d.add(len_z(d)), len_z(s) + 1) };
    d
}

/// lstrcmp and lstrcmpi: CompareString in the user's locale, as -1, 0, 1.
unsafe fn lstr_compare_w(a: *const u16, b: *const u16, flags: u32) -> i32 {
    let e: [u16; 1] = [0];
    let (a, b) = (if a.is_null() { e.as_ptr() } else { a }, if b.is_null() { e.as_ptr() } else { b });
    // SAFETY: two terminated strings.
    unsafe { CompareStringW(0x0400, flags, a, -1, b, -1) - 2 }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn lstrcmpW(a: *const u16, b: *const u16) -> i32 {
    // SAFETY: forwarded.
    unsafe { lstr_compare_w(a, b, 0) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn lstrcmpiW(a: *const u16, b: *const u16) -> i32 {
    // SAFETY: forwarded.
    unsafe { lstr_compare_w(a, b, NORM_IGNORECASE) }
}

unsafe fn lstr_compare_a(a: *const u8, b: *const u8, flags: u32) -> i32 {
    let e: [u8; 1] = [0];
    let (a, b) = (if a.is_null() { e.as_ptr() } else { a }, if b.is_null() { e.as_ptr() } else { b });
    // SAFETY: two terminated strings.
    unsafe { CompareStringA(0x0400, flags, a, -1, b, -1) - 2 }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn lstrcmpA(a: *const u8, b: *const u8) -> i32 {
    // SAFETY: forwarded.
    unsafe { lstr_compare_a(a, b, 0) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn lstrcmpiA(a: *const u8, b: *const u8) -> i32 {
    // SAFETY: forwarded.
    unsafe { lstr_compare_a(a, b, NORM_IGNORECASE) }
}
