//! Numbers from text and text from numbers: StrToInt, StrFormatByteSize,
//! StrFromTimeInterval.
//!
//! Measured on Windows 11: StrToInt takes no spaces and no `+`, StrToIntEx
//! both (space, tab, line feed); hexadecimal digits after `0x` make a
//! number that no `-` turns; what is too large loses its upper bits. Sizes
//! have three digits, cut and not rounded, and step to the next unit from
//! 1000 of one; times are rounded half up to seconds and to as many digits
//! as asked for.

use crate::sys::GetLocaleInfoW;
use crate::unit::{Unit, both, put_within};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use opos_shelltext::utf16;

/// STIF_SUPPORT_HEX.
const STIF_SUPPORT_HEX: i32 = 0x1;

const LOCALE_USER_DEFAULT: u32 = 0x400;
const LOCALE_SDECIMAL: u32 = 0xE;
const LOCALE_STHOUSAND: u32 = 0xF;

both! {
    StrToIntA StrToIntW = to_int(s: *const C) -> i32;
    StrToIntExA StrToIntExW = to_int_ex(s: *const C, flags: i32, out: *mut i32) -> i32;
    StrToInt64ExA StrToInt64ExW = to_int64_ex(s: *const C, flags: i32, out: *mut i64) -> i32;
    StrFormatKBSizeA StrFormatKBSizeW = format_kb(size: i64, to: *mut C, units: u32) -> *mut C;
    StrFromTimeIntervalA StrFromTimeIntervalW = from_time_interval(to: *mut C, units: u32, milliseconds: u32, digits: i32) -> i32;
}

/// A digit's value.
pub fn digit(c: u16) -> Option<u8> {
    u8::try_from(c).ok().filter(u8::is_ascii_digit).map(|c| c - b'0')
}

/// The decimal number at the start, with a `-` before it or not; 0 if there
/// is none.
pub fn leading(s: &[u16]) -> i64 {
    let (minus, digits) = match s.split_first() {
        Some((&c, rest)) if c == u16::from(b'-') => (true, rest),
        _ => (false, s),
    };
    let n = digits.iter().map_while(|&c| digit(c)).fold(0i64, |n, d| n.wrapping_mul(10).wrapping_add(i64::from(d)));
    if minus { n.wrapping_neg() } else { n }
}

/// StrToIntEx's number: None if there is no digit.
fn parsed(s: &[u16], flags: i32) -> Option<i64> {
    let is = |c: u16, set: &[u8]| u8::try_from(c).is_ok_and(|c| set.contains(&c));
    let s = &s[s.iter().take_while(|&&c| is(c, b" \t\n")).count()..];
    let digits = match s {
        [sign, rest @ ..] if is(*sign, b"+-") => rest,
        _ => s,
    };
    if let [zero, x, hex @ ..] = digits
        && flags & STIF_SUPPORT_HEX != 0
        && *zero == u16::from(b'0')
        && is(*x, b"xX")
    {
        let value = |&c: &u16| char::from_u32(c.into()).and_then(|c| c.to_digit(16));
        value(hex.first()?)?;
        return Some(hex.iter().map_while(value).fold(0i64, |n, d| n.wrapping_mul(16).wrapping_add(i64::from(d))));
    }
    digit(*digits.first()?)?;
    let n = leading(digits);
    Some(if is(s[0], b"-") { n.wrapping_neg() } else { n })
}

unsafe fn to_int<C: Unit>(s: *const C) -> i32 {
    // SAFETY: the caller's string.
    leading(&unsafe { C::text(s) }) as i32
}

/// 0 is written where there is no number.
unsafe fn to_int_ex<C: Unit>(s: *const C, flags: i32, out: *mut i32) -> i32 {
    // SAFETY: the caller's string and pointer.
    unsafe {
        let n = parsed(&C::text(s), flags);
        if !out.is_null() {
            out.write(n.unwrap_or(0) as i32);
        }
        i32::from(n.is_some())
    }
}

unsafe fn to_int64_ex<C: Unit>(s: *const C, flags: i32, out: *mut i64) -> i32 {
    // SAFETY: the caller's string and pointer.
    unsafe {
        let n = parsed(&C::text(s), flags);
        if !out.is_null() {
            out.write(n.unwrap_or(0));
        }
        i32::from(n.is_some())
    }
}

/// A separator of the user's number format.
fn separator(which: u32) -> Vec<u16> {
    let mut buffer = [0u16; 8];
    // SAFETY: a buffer of eight units.
    let n = unsafe { GetLocaleInfoW(LOCALE_USER_DEFAULT, which, buffer.as_mut_ptr(), buffer.len() as i32) };
    buffer[..usize::try_from(n - 1).unwrap_or(0)].to_vec()
}

/// A size in its unit, with three digits: `1.21 KB`.
fn byte_size(size: i64) -> Vec<u16> {
    const UNITS: [&str; 6] = ["KB", "MB", "GB", "TB", "PB", "EB"];
    if size < 1024 {
        return utf16(&format!("{size} bytes"));
    }
    let (mut whole, mut unit) = (size, 0);
    let rest = loop {
        let rest = whole % 1024;
        whole /= 1024;
        if whole < 1000 || unit == UNITS.len() - 1 {
            break rest;
        }
        unit += 1;
    };
    let (digits, scale) = match whole {
        0..=9 => (2, 100),
        10..=99 => (1, 10),
        _ => (0, 1),
    };
    let mut out = utf16(&whole.to_string());
    if digits != 0 {
        out.extend(separator(LOCALE_SDECIMAL));
        out.extend(utf16(&format!("{:0digits$}", rest * scale / 1024)));
    }
    out.extend(utf16(&format!(" {}", UNITS[unit])));
    out
}

/// StrFormatByteSizeW: a size as `532 bytes`, `1.21 KB`, `230 KB`, `2.28 MB`.
/// What does not fit is cut off.
///
/// # Safety
/// `to` is null or takes `units` units.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrFormatByteSizeW(size: i64, to: *mut u16, units: u32) -> *mut u16 {
    // SAFETY: the caller's buffer.
    unsafe { put_within(to, units as usize, &byte_size(size)) };
    to
}

/// StrFormatByteSize64A: as StrFormatByteSizeW.
///
/// # Safety
/// `to` is null or takes `units` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrFormatByteSize64A(size: i64, to: *mut u8, units: u32) -> *mut u8 {
    // SAFETY: the caller's buffer.
    unsafe { put_within(to, units as usize, &byte_size(size)) };
    to
}

/// StrFormatByteSizeA: as StrFormatByteSizeW, for sizes of 32 bits.
///
/// # Safety
/// `to` is null or takes `units` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrFormatByteSizeA(size: u32, to: *mut u8, units: u32) -> *mut u8 {
    // SAFETY: the caller's buffer.
    unsafe { StrFormatByteSize64A(size.into(), to, units) }
}

/// A size in kilobytes, rounded up, its digits in groups: `2,344 KB`.
unsafe fn format_kb<C: Unit>(size: i64, to: *mut C, units: u32) -> *mut C {
    let kilobytes = size.max(0).unsigned_abs().div_ceil(1024).to_string();
    let thousand = separator(LOCALE_STHOUSAND);
    let mut out = Vec::new();
    for (i, digit) in kilobytes.bytes().enumerate() {
        if i != 0 && (kilobytes.len() - i) % 3 == 0 {
            out.extend(&thousand);
        }
        out.push(digit.into());
    }
    out.extend(utf16(" KB"));
    // SAFETY: the caller's buffer.
    unsafe { put_within(to, units as usize, &out) };
    to
}

/// A time as ` 1 hr 10 min 5 sec`, `digits` digits of it and zeros after
/// them. The text's length.
unsafe fn from_time_interval<C: Unit>(to: *mut C, units: u32, milliseconds: u32, digits: i32) -> i32 {
    let seconds = (u64::from(milliseconds) + 500) / 1000;
    let mut out = String::new();
    let mut left = digits;
    let parts = [(seconds / 3600, " hr"), (seconds / 60 % 60, " min"), (seconds % 60, " sec")];
    for (i, &(value, name)) in parts.iter().enumerate() {
        // Hours and minutes that are not there are left out.
        if left <= 0 || value == 0 && i < 2 {
            continue;
        }
        let text = value.to_string();
        let zeros = 10u64.pow((text.len() as u32).saturating_sub(left as u32));
        out += &format!(" {}{name}", value / zeros * zeros);
        left -= text.len() as i32;
    }
    // SAFETY: the caller's buffer.
    unsafe { put_within(to, units as usize, &utf16(&out)) };
    out.len() as i32
}
