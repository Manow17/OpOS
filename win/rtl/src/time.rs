//! The C runtimes' calendar: seconds since 1970 to broken-down time and
//! back, and the time zone the `TZ` variable describes.
//!
//! Measured on Windows (ucrtbase.dll and msvcrt.dll):
//!
//! - `gmtime` takes -43200 (twelve hours before 1970) up to a day in 3001,
//!   `localtime` 0 up to about half a day less; the last seconds differ
//!   between the runtimes ([`Limits`]) and a zone may lower them.
//! - `mktime` adds the fields up in 64 bits, whatever their size, and
//!   accepts what `localtime` can give back. A wrong `tm_isdst` moves the
//!   clock by an hour and is then set right.
//! - `TZ` is three characters of name, a signed offset
//!   (`hours[:minutes[:seconds]]`, west is positive) and three characters
//!   of the daylight time's name. Longer names are not understood: the
//!   offset then reads as 0.
//! - Daylight time follows the rules of the United States for every zone
//!   given by `TZ`: until 2006 from the first Sunday of April to the last
//!   of October (also before 1987, when it really began on April's last),
//!   since 2007 from the second Sunday of March to the first of November;
//!   always at two o'clock.

use alloc::vec::Vec;

pub mod format;
pub mod names;
#[cfg(test)]
mod tests;

/// The runtimes' `struct tm`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tm {
    pub sec: i32,
    pub min: i32,
    pub hour: i32,
    pub mday: i32,
    pub mon: i32,
    /// Since 1900.
    pub year: i32,
    pub wday: i32,
    pub yday: i32,
    pub isdst: i32,
}

impl Tm {
    /// Every field -1: what the `_s` functions leave after an error.
    pub const INVALID: Tm = Tm { sec: -1, min: -1, hour: -1, mday: -1, mon: -1, year: -1, wday: -1, yday: -1, isdst: -1 };
}

/// The largest times a runtime converts, and the years `mktime` reads.
struct Limits {
    gmtime: i64,
    localtime: i64,
    year: i32,
}

/// The smallest time `gmtime` converts.
const GMTIME_MIN: i64 = -43200;

const fn limits(ucrt: bool) -> Limits {
    if ucrt {
        Limits { gmtime: 32_536_850_399, localtime: 32_536_799_999, year: 1102 }
    } else {
        Limits { gmtime: 32_535_291_599, localtime: 32_535_244_799, year: 1101 }
    }
}

/// The largest time the 32-bit `localtime` and `mktime` take.
pub const fn localtime32_max(ucrt: bool) -> i64 {
    if ucrt { 2_147_471_999 } else { i32::MAX as i64 }
}

const DAY: i64 = 86400;

/// `_timezone`, `_daylight` and `_dstbias`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Offsets {
    /// Seconds west of UTC.
    pub timezone: i32,
    /// Not 0 when the zone has daylight time.
    pub daylight: i32,
    /// What daylight time adds to `timezone`.
    pub dstbias: i32,
}

/// A time zone: its offsets and the names of its two times.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Zone {
    pub offsets: Offsets,
    pub names: [Vec<u8>; 2],
}

impl Zone {
    /// The zone of OpOS's clock, for programs without `TZ`. Windows gives
    /// the same values when it is set to UTC.
    pub fn utc() -> Zone {
        let name = b"Coordinated Universal Time".to_vec();
        Zone { offsets: Offsets { timezone: 0, daylight: 0, dstbias: 0 }, names: [name.clone(), name] }
    }

    /// The zone of a `TZ` value (not empty).
    pub fn parse(tz: &[u8], ucrt: bool) -> Zone {
        let (standard, mut rest) = tz.split_at(tz.len().min(3));
        let negative = rest.first() == Some(&b'-');
        if negative {
            rest = &rest[1..];
        }
        let mut seconds = atol(rest).wrapping_mul(3600);
        rest = skip(rest, |c| c == b'+' || c.is_ascii_digit());
        for unit in [60, 1] {
            let Some(after) = rest.strip_prefix(b":") else { break };
            seconds = seconds.wrapping_add(atol(after).wrapping_mul(unit));
            rest = skip(after, |c| c.is_ascii_digit());
        }
        let daylight = &rest[..rest.len().min(3)];
        // msvcrt stores the name's first character as the flag.
        let flag = daylight.first().map_or(0, |&c| if ucrt { 1 } else { i32::from(c) });
        Zone {
            offsets: Offsets { timezone: if negative { seconds.wrapping_neg() } else { seconds }, daylight: flag, dstbias: -3600 },
            names: [standard.to_vec(), daylight.to_vec()],
        }
    }
}

fn skip(s: &[u8], what: impl Fn(u8) -> bool) -> &[u8] {
    &s[s.iter().position(|&c| !what(c)).unwrap_or(s.len())..]
}

/// `atol`: spaces, a sign, digits; the largest value on overflow.
fn atol(s: &[u8]) -> i32 {
    let s = skip(s, |c| c == b' ' || (9..=13).contains(&c));
    let (negative, digits) = match s.first() {
        Some(b'-') => (true, &s[1..]),
        Some(b'+') => (false, &s[1..]),
        _ => (false, s),
    };
    let value = digits.iter().take_while(|c| c.is_ascii_digit()).fold(0i64, |n, &c| (n * 10 + i64::from(c - b'0')).min(1 << 40));
    (if negative { -value } else { value }).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

pub fn is_leap(year: i64) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

/// Days before each month in a common year.
const BEFORE: [i32; 13] = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334, 365];

/// Days before month `mon` (0-12) of `year`.
fn days_before(year: i64, mon: usize) -> i32 {
    BEFORE[mon] + i32::from(mon > 1 && is_leap(year))
}

/// The length of month `mon` (0-11) of `year`.
pub fn month_length(year: i64, mon: usize) -> i32 {
    days_before(year, mon + 1) - days_before(year, mon)
}

/// Days from 1970 to the first day of `year`.
fn year_start(year: i64) -> i64 {
    let y = year - 1;
    y * 365 + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) - 719_162
}

/// The calendar's view of `t`, without any limit.
fn civil(t: i64) -> Tm {
    let days = t.div_euclid(DAY);
    let second = t.rem_euclid(DAY) as i32;
    // An estimate at most one year off, then corrected.
    let mut year = 1970 + (days * 400).div_euclid(146_097);
    if year_start(year) > days {
        year -= 1;
    } else if year_start(year + 1) <= days {
        year += 1;
    }
    let yday = (days - year_start(year)) as i32;
    let mon = (1..12).rev().find(|&m| days_before(year, m) <= yday).unwrap_or(0);
    Tm {
        sec: second % 60,
        min: second / 60 % 60,
        hour: second / 3600,
        mday: yday - days_before(year, mon) + 1,
        mon: mon as i32,
        year: (year - 1900) as i32,
        wday: (days + 4).rem_euclid(7) as i32,
        yday,
        isdst: 0,
    }
}

/// `gmtime`; None where the runtime fails.
pub fn gmtime(t: i64, ucrt: bool) -> Option<Tm> {
    if !(GMTIME_MIN..=limits(ucrt).gmtime).contains(&t) {
        return None;
    }
    let mut tm = civil(t);
    // The runtimes divide towards zero here: the last hours of 1969 are
    // given as a Thursday.
    tm.wday = ((t / DAY + 4) % 7) as i32;
    Some(tm)
}

/// `localtime`; None where the runtime fails.
pub fn localtime(t: i64, zone: &Offsets, ucrt: bool) -> Option<Tm> {
    let max = limits(ucrt);
    if !(0..=max.localtime).contains(&t) {
        return None;
    }
    let standard = t - i64::from(zone.timezone);
    if standard > max.gmtime {
        return None;
    }
    let tm = civil(standard);
    if zone.daylight == 0 || !in_daylight(&tm, zone.dstbias) {
        return Some(tm);
    }
    Some(Tm { isdst: 1, ..civil(standard - i64::from(zone.dstbias)) })
}

/// Whether daylight time applies at `tm`, a standard time.
fn in_daylight(tm: &Tm, dstbias: i32) -> bool {
    if tm.year < 67 {
        return false;
    }
    let year = i64::from(tm.year) + 1900;
    let first = year_start(year);
    // The day of the year of the first Sunday on or after day `day`.
    let sunday = |mon: usize, day: i32| -> i32 {
        let yday = days_before(year, mon) + day;
        yday + (3 - first - i64::from(yday)).rem_euclid(7) as i32
    };
    let (start, end) = if year < 2007 { (sunday(3, 0), sunday(9, 24)) } else { (sunday(2, 7), sunday(10, 0)) };
    let at = |yday: i32, second: i32| i64::from(yday) * DAY + i64::from(second);
    let now = at(tm.yday, tm.hour * 3600 + tm.min * 60 + tm.sec);
    // Two o'clock of daylight time is one o'clock of standard time.
    (at(start, 7200)..at(end, 7200) + i64::from(dstbias)).contains(&now)
}

/// Seconds since 1970 of the fields taken as UTC.
fn seconds(tm: &Tm, ucrt: bool) -> Option<i64> {
    if !(69..=limits(ucrt).year).contains(&tm.year) {
        return None;
    }
    let mon = i64::from(tm.mon);
    let year = 1900 + i64::from(tm.year) + mon.div_euclid(12);
    let days = year_start(year) + i64::from(days_before(year, mon.rem_euclid(12) as usize)) + i64::from(tm.mday) - 1;
    Some(((days * 24 + i64::from(tm.hour)) * 60 + i64::from(tm.min)) * 60 + i64::from(tm.sec))
}

/// The fields as a failing `mktime` or `_mkgmtime` leaves them: the month
/// is brought into the year, but the year is not changed for it. A year
/// out of range is found before that.
pub fn failed(tm: &Tm, ucrt: bool) -> Tm {
    let read = (69..=limits(ucrt).year).contains(&tm.year);
    Tm { mon: if read { tm.mon.rem_euclid(12) } else { tm.mon }, ..*tm }
}

/// `mktime`: the time and the fields set right; None where the runtime
/// fails.
pub fn mktime(tm: &Tm, zone: &Offsets, ucrt: bool) -> Option<(i64, Tm)> {
    let mut t = seconds(tm, ucrt)? + i64::from(zone.timezone);
    let mut local = localtime(t, zone, ucrt)?;
    if tm.isdst > 0 || (tm.isdst < 0 && local.isdst > 0) {
        t += i64::from(zone.dstbias);
        local = localtime(t, zone, ucrt)?;
    }
    Some((t, local))
}

/// `_mkgmtime`: the same for UTC.
pub fn mkgmtime(tm: &Tm, ucrt: bool) -> Option<(i64, Tm)> {
    let t = seconds(tm, ucrt)?;
    Some((t, gmtime(t, ucrt)?))
}

/// The length of `asctime`'s text, without its terminator.
pub const ASCTIME_LEN: usize = 25;

/// `asctime`: `Fri Jan  2 03:04:05 2009` and a line feed (msvcrt pads the
/// day with a 0); None for fields that are no date. The day of the year is
/// not looked at, and years from 10000 on are given as they come.
pub fn asctime(tm: &Tm, ucrt: bool) -> Option<[u8; ASCTIME_LEN]> {
    let year = i64::from(tm.year) + 1900;
    let valid = tm.year >= 0
        && (0..12).contains(&tm.mon)
        && (0..24).contains(&tm.hour)
        && (0..60).contains(&tm.min)
        && (0..=if ucrt { 60 } else { 59 }).contains(&tm.sec)
        && (0..7).contains(&tm.wday)
        && (1..=month_length(year, tm.mon as usize)).contains(&tm.mday);
    if !valid {
        return None;
    }
    let mut out = *b"ddd mmm  0 00:00:00 0000\n";
    let two = |out: &mut [u8], v: i32| {
        out[0] = b'0' + (v / 10) as u8;
        out[1] = b'0' + (v % 10) as u8;
    };
    out[..3].copy_from_slice(&names::C.names.short_days[tm.wday as usize].as_bytes()[..3]);
    out[4..7].copy_from_slice(&names::C.names.short_months[tm.mon as usize].as_bytes()[..3]);
    two(&mut out[8..], tm.mday);
    if ucrt && tm.mday < 10 {
        out[8] = b' ';
    }
    two(&mut out[11..], tm.hour);
    two(&mut out[14..], tm.min);
    two(&mut out[17..], tm.sec);
    out[20] = b'0'.wrapping_add((year / 1000) as u8);
    out[21] = b'0' + (year / 100 % 10) as u8;
    two(&mut out[22..], (year % 100) as i32);
    Some(out)
}
