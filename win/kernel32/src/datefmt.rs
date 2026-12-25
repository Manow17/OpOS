//! Dates and times as text: GetDateFormat and GetTimeFormat.
//!
//! Measured on Windows 11 (k32date.c): letters that mean nothing in a picture
//! stand for themselves, text in quotes too, and `''` inside quotes is one
//! quote. The day of the week is worked out from the date. A part that a flag
//! leaves out takes the text before it along, up to the part before, and what
//! follows it up to the next part (minutes and seconds: up to a blank). With
//! TIME_FORCE24HOURFORMAT `h` counts as `H` and the marker stays.

use crate::calendar::{self, SystemTime};
use crate::culture::{self, Culture};
use crate::error::{ERROR_INVALID_PARAMETER, SetLastError};
use crate::file::{ansi_arg, wide_z};
use crate::nls::to_ansi;
use crate::out::counted;
use alloc::vec::Vec;

const ERROR_INVALID_FLAGS: u32 = 1004;

const LOCALE_NOUSEROVERRIDE: u32 = 0x8000_0000;
const LOCALE_USE_CP_ACP: u32 = 0x4000_0000;
const DATE_SHORTDATE: u32 = 0x1;
const DATE_LONGDATE: u32 = 0x2;
const DATE_USE_ALT_CALENDAR: u32 = 0x4;
const DATE_YEARMONTH: u32 = 0x8;
const DATE_LTRREADING: u32 = 0x10;
const DATE_RTLREADING: u32 = 0x20;
const DATE_AUTOLAYOUT: u32 = 0x40;
const TIME_NOMINUTESORSECONDS: u32 = 0x1;
const TIME_NOSECONDS: u32 = 0x2;
const TIME_NOTIMEMARKER: u32 = 0x4;
const TIME_FORCE24HOURFORMAT: u32 = 0x8;

const LTR_MARK: u16 = 0x200E;
const RTL_MARK: u16 = 0x200F;

/// The first LCTYPEs of the names.
const DAY_NAMES: u32 = 0x2A;
const SHORT_DAY_NAMES: u32 = 0x31;
const MONTH_NAMES: u32 = 0x38;
const SHORT_MONTH_NAMES: u32 = 0x44;
const MARKERS: u32 = 0x28;

/// A piece of a picture.
enum Piece<'a> {
    /// A letter that means something, and how often it stands there.
    Part(u8, usize),
    Quoted(Vec<u16>),
    Plain(&'a [u16]),
}

/// Splits a picture whose parts are the letters `letters`.
fn pieces<'a>(mut s: &'a [u16], letters: &[u8]) -> Vec<Piece<'a>> {
    let letter = |c: u16| u8::try_from(c).ok().filter(|b| letters.contains(b));
    let quote = u16::from(b'\'');
    let mut out = Vec::new();
    while let Some(&c) = s.first() {
        let n;
        if let Some(b) = letter(c) {
            n = s.iter().take_while(|&&x| x == c).count();
            out.push(Piece::Part(b, n));
        } else if c == quote {
            let (text, used) = quoted(&s[1..]);
            n = used + 1;
            out.push(Piece::Quoted(text));
        } else {
            n = s.iter().take_while(|&&x| x != quote && letter(x).is_none()).count();
            out.push(Piece::Plain(&s[..n]));
        }
        s = &s[n..];
    }
    out
}

/// The text up to the closing quote (or the end), and how much of `s` it took.
fn quoted(s: &[u16]) -> (Vec<u16>, usize) {
    let quote = u16::from(b'\'');
    let mut text = Vec::new();
    let mut i = 0;
    while i < s.len() {
        if s[i] == quote {
            if s.get(i + 1) != Some(&quote) {
                return (text, i + 1);
            }
            i += 1;
        }
        text.push(s[i]);
        i += 1;
    }
    (text, i)
}

/// `v` in decimal with at least `width` digits.
fn number(v: u16, width: usize) -> Vec<u16> {
    let mut digits = Vec::new();
    crate::child::decimal(u64::from(v), &mut digits);
    let mut out = alloc::vec![u16::from(b'0'); width.saturating_sub(digits.len())];
    out.append(&mut digits);
    out
}

fn date_text(picture: &[u16], t: &SystemTime, mark: Option<u16>) -> Vec<u16> {
    let mut out = Vec::new();
    for piece in pieces(picture, b"dMyg") {
        if !matches!(piece, Piece::Plain(_)) {
            out.extend(mark);
        }
        match piece {
            Piece::Plain(s) => out.extend_from_slice(s),
            Piece::Quoted(s) => out.extend(s),
            // The names start with Monday, the days of the week with Sunday.
            Piece::Part(b'd', 3) => out.extend(culture::name(SHORT_DAY_NAMES, (t.day_of_week + 6) % 7)),
            Piece::Part(b'd', 4..) => out.extend(culture::name(DAY_NAMES, (t.day_of_week + 6) % 7)),
            Piece::Part(b'd', n) => out.extend(number(t.day, n)),
            Piece::Part(b'M', 3) => out.extend(culture::name(SHORT_MONTH_NAMES, t.month - 1)),
            Piece::Part(b'M', 4..) => out.extend(culture::name(MONTH_NAMES, t.month - 1)),
            Piece::Part(b'M', n) => out.extend(number(t.month, n)),
            Piece::Part(b'y', n @ (1 | 2)) => out.extend(number(t.year % 100, n)),
            Piece::Part(b'y', _) => out.extend(number(t.year, 1)),
            Piece::Part(..) => out.extend("A.D.".encode_utf16()),
        }
    }
    out
}

fn time_text(picture: &[u16], t: &SystemTime, flags: u32) -> Vec<u16> {
    let mut out: Vec<u16> = Vec::new();
    // Where the plain text since the last part begins.
    let mut plain = 0;
    // The part before was left out: what follows goes too, all of it or up
    // to a blank.
    let mut skip: Option<bool> = None;
    for piece in pieces(picture, b"hHmst") {
        let left_out = match piece {
            Piece::Part(b's', _) => flags & (TIME_NOSECONDS | TIME_NOMINUTESORSECONDS) != 0,
            Piece::Part(b'm', _) => flags & TIME_NOMINUTESORSECONDS != 0,
            Piece::Part(b't', _) => flags & TIME_NOTIMEMARKER != 0,
            _ => false,
        };
        if left_out {
            out.truncate(plain);
            skip = Some(matches!(piece, Piece::Part(b't', _)));
            continue;
        }
        match piece {
            Piece::Plain(s) => {
                let from = match skip {
                    None => 0,
                    Some(true) => s.len(),
                    Some(false) => s.iter().position(|&c| c == u16::from(b' ')).unwrap_or(s.len()),
                };
                out.extend_from_slice(&s[from..]);
                continue;
            }
            Piece::Quoted(s) => out.extend(s),
            Piece::Part(b'h', n) if flags & TIME_FORCE24HOURFORMAT == 0 => out.extend(number((t.hour + 11) % 12 + 1, n.min(2))),
            Piece::Part(b'h' | b'H', n) => out.extend(number(t.hour, n.min(2))),
            Piece::Part(b'm', n) => out.extend(number(t.minute, n.min(2))),
            Piece::Part(b's', n) => out.extend(number(t.second, n.min(2))),
            Piece::Part(_, n) => out.extend(culture::name(MARKERS, t.hour / 12).iter().take(n)),
        }
        plain = out.len();
        skip = None;
    }
    out
}

/// The caller's time, or now.
fn time_arg(t: *const SystemTime) -> SystemTime {
    if t.is_null() {
        return calendar::system_time_of(calendar::now());
    }
    // SAFETY: the caller's SYSTEMTIME.
    unsafe { t.read_unaligned() }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// A date as text, or the error.
fn date(culture: Option<Culture>, flags: u32, t: *const SystemTime, picture: Option<&[u16]>) -> Result<Vec<u16>, u32> {
    let culture = culture.ok_or(ERROR_INVALID_PARAMETER)?;
    let layout = flags & (DATE_LTRREADING | DATE_RTLREADING | DATE_AUTOLAYOUT);
    let kind = flags & (DATE_SHORTDATE | DATE_LONGDATE | DATE_YEARMONTH);
    let mut known = LOCALE_USE_CP_ACP | DATE_USE_ALT_CALENDAR | layout;
    if picture.is_none() {
        known |= LOCALE_NOUSEROVERRIDE | kind;
    }
    if flags & !known != 0 || layout.count_ones() > 1 || kind.count_ones() > 1 {
        return Err(ERROR_INVALID_FLAGS);
    }
    let t = time_arg(t);
    // Only the date is looked at.
    let day = SystemTime { year: t.year, month: t.month, day: t.day, ..SystemTime::default() };
    let t = calendar::system_time_of(calendar::ticks_of(&day).ok_or(ERROR_INVALID_PARAMETER)?);
    let own = wide(match kind {
        DATE_LONGDATE => culture.long_date(),
        DATE_YEARMONTH => culture.year_month(),
        _ => culture.short_date(),
    });
    let mark = (layout != 0).then_some(if layout == DATE_RTLREADING { RTL_MARK } else { LTR_MARK });
    Ok(date_text(picture.unwrap_or(&own), &t, mark))
}

/// A time as text, or the error.
fn time(culture: Option<Culture>, flags: u32, t: *const SystemTime, picture: Option<&[u16]>) -> Result<Vec<u16>, u32> {
    let culture = culture.ok_or(ERROR_INVALID_PARAMETER)?;
    let mut known = LOCALE_USE_CP_ACP | TIME_NOMINUTESORSECONDS | TIME_NOSECONDS | TIME_NOTIMEMARKER | TIME_FORCE24HOURFORMAT;
    if picture.is_none() {
        known |= LOCALE_NOUSEROVERRIDE;
    }
    if flags & !known != 0 {
        return Err(ERROR_INVALID_FLAGS);
    }
    let t = time_arg(t);
    // A leap second is let through.
    if t.hour > 23 || t.minute > 59 || t.second > 60 || t.milliseconds > 999 {
        return Err(ERROR_INVALID_PARAMETER);
    }
    let own = wide(culture.time());
    Ok(time_text(picture.unwrap_or(&own), &t, flags))
}

/// Gives the text, or sets the error.
///
/// # Safety
/// `buf` has `size` units.
unsafe fn give<T: Copy + Default>(text: Result<Vec<T>, u32>, buf: *mut T, size: i32) -> i32 {
    match text {
        // SAFETY: the caller's contract.
        Ok(s) => unsafe { counted(&s, buf, size) },
        Err(e) => {
            SetLastError(e);
            0
        }
    }
}

fn picture(p: *const u16) -> Option<&'static [u16]> {
    (!p.is_null()).then(|| wide_z(p))
}

/// # Safety
/// `t` is null or a SYSTEMTIME; the strings are null or NUL-terminated; `buf`
/// has `size` units.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDateFormatEx(name: *const u16, flags: u32, t: *const SystemTime, format: *const u16, buf: *mut u16, size: i32, calendar: *const u16) -> i32 {
    // The calendar is reserved.
    let culture = Culture::by_name(name).filter(|_| calendar.is_null());
    // SAFETY: the caller's contract.
    unsafe { give(date(culture, flags, t, picture(format)), buf, size) }
}

/// # Safety
/// As [`GetDateFormatEx`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDateFormatW(lcid: u32, flags: u32, t: *const SystemTime, format: *const u16, buf: *mut u16, size: i32) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { give(date(Culture::by_lcid(lcid), flags, t, picture(format)), buf, size) }
}

/// # Safety
/// As [`GetDateFormatEx`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDateFormatA(lcid: u32, flags: u32, t: *const SystemTime, format: *const u8, buf: *mut u8, size: i32) -> i32 {
    let format = (!format.is_null()).then(|| ansi_arg(format));
    let text = date(Culture::by_lcid(lcid), flags, t, format.as_ref().map(|f| wide_z(f.as_ptr())));
    // SAFETY: the caller's contract.
    unsafe { give(text.map(|s| to_ansi(&s)), buf, size) }
}

/// # Safety
/// As [`GetDateFormatEx`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTimeFormatEx(name: *const u16, flags: u32, t: *const SystemTime, format: *const u16, buf: *mut u16, size: i32) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { give(time(Culture::by_name(name), flags, t, picture(format)), buf, size) }
}

/// # Safety
/// As [`GetDateFormatEx`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTimeFormatW(lcid: u32, flags: u32, t: *const SystemTime, format: *const u16, buf: *mut u16, size: i32) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { give(time(Culture::by_lcid(lcid), flags, t, picture(format)), buf, size) }
}

/// # Safety
/// As [`GetDateFormatEx`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTimeFormatA(lcid: u32, flags: u32, t: *const SystemTime, format: *const u8, buf: *mut u8, size: i32) -> i32 {
    let format = (!format.is_null()).then(|| ansi_arg(format));
    let text = time(Culture::by_lcid(lcid), flags, t, format.as_ref().map(|f| wide_z(f.as_ptr())));
    // SAFETY: the caller's contract.
    unsafe { give(text.map(|s| to_ansi(&s)), buf, size) }
}
