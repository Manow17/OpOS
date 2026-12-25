//! Automation's dates: days since 30 December 1899 as a double, the time of
//! day as the fraction. The fraction counts forward before that day too:
//! -1.75 is 18:00 on the 29th.

use crate::number;
use crate::sys;
use crate::value::Place;
use alloc::vec::Vec;
use opos_com::E_INVALIDARG;

const SECONDS: i64 = 86_400;
/// 1 January 100, and the day after 31 December 9999.
const FIRST: f64 = -657_434.0;
const END: f64 = 2_958_466.0;
/// Days from 1 March of year 0 to 30 December 1899.
const EPOCH: i64 = 693_899;
/// Days in 400 years.
const CYCLE: i64 = 146_097;

/// A SYSTEMTIME's fields in their order.
type SystemTime = [u16; 8];

/// The date, if it is one.
pub fn check(v: f64) -> Option<f64> {
    (v > FIRST - 1.0 && v < END).then_some(v)
}

/// Days since the epoch. Days beyond the month's end run on into the next.
fn days(year: i64, month: i64, day: i64) -> i64 {
    // Years from March to February, so that the leap day is the last.
    let months = year * 12 + month - 3;
    let (year, month) = (months.div_euclid(12), months.rem_euclid(12));
    year * 365 + year.div_euclid(4) - year.div_euclid(100) + year.div_euclid(400) + (153 * month + 2) / 5 + day - 1 - EPOCH
}

/// Year, month and day of a day since the epoch.
fn civil(days: i64) -> (i64, i64, i64) {
    let days = days + EPOCH;
    let (cycle, day) = (days.div_euclid(CYCLE), days.rem_euclid(CYCLE));
    let year = (day - day / 1460 + day / 36_524 - day / (CYCLE - 1)) / 365;
    let day = day - (year * 365 + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let day = day - (153 * month + 2) / 5 + 1;
    let (over, month) = ((month + 2) / 12, (month + 2) % 12 + 1);
    (cycle * 400 + year + over, month, day)
}

/// The date of a day and its second.
fn join(days: i64, second: i64) -> f64 {
    let time = second as f64 / SECONDS as f64;
    if days < 0 { days as f64 - time } else { days as f64 + time }
}

/// The day and the second nearest to a date's time.
fn split(v: f64) -> Option<(i64, i64)> {
    let v = check(v)?;
    let day = v as i64;
    let fraction = (v - day as f64).abs();
    match (fraction * SECONDS as f64 + 0.5) as i64 {
        // Not into the year 10000.
        SECONDS if day + 1 >= END as i64 => Some((day, SECONDS - 1)),
        SECONDS => Some((day + 1, 0)),
        second => Some((day, second)),
    }
}

/// The SYSTEMTIME's fields; milliseconds are always 0.
fn fields(day: i64, second: i64) -> SystemTime {
    let (year, month, date) = civil(day);
    // The epoch was a Saturday.
    let weekday = (day + 6).rem_euclid(7);
    [year, month, weekday, date, second / 3600, second / 60 % 60, second % 60, 0].map(|v| v as u16)
}

/// The date in the locale's short form, or the time, or both: whichever is
/// there, unless the flags want one of them.
pub fn text(v: f64, place: &Place) -> Result<Vec<u16>, i32> {
    const TIME_ONLY: u32 = 1;
    const DATE_ONLY: u32 = 2;
    let (day, second) = split(v).ok_or(E_INVALIDARG)?;
    let time = fields(day, second);
    let mut out = Vec::new();
    if place.flags & TIME_ONLY == 0 && (day != 0 || place.flags & DATE_ONLY != 0) {
        out = date_text(place.lcid, time)?;
    }
    if place.flags & DATE_ONLY == 0 && (second != 0 || out.is_empty()) {
        if !out.is_empty() {
            out.push(u16::from(b' '));
        }
        let mut buffer = [0_u16; 80];
        // SAFETY: the time and the buffer with its size.
        let n = unsafe { sys::GetTimeFormatW(place.lcid, 0, &time, core::ptr::null(), buffer.as_mut_ptr(), buffer.len() as i32) };
        out.extend(written(&buffer, n)?);
    }
    Ok(out)
}

/// The locale's short date. GetDateFormat begins at 1601: earlier years get
/// the text of a year 2000 years later, whose days are the same, with their
/// own number in it.
fn date_text(lcid: u32, mut time: SystemTime) -> Result<Vec<u16>, i32> {
    const DATE_SHORTDATE: u32 = 1;
    const LATER: u16 = 2000;
    let year = time[0];
    if year < 1601 {
        time[0] += LATER;
    }
    let mut buffer = [0_u16; 80];
    // SAFETY: the time and the buffer with its size.
    let n = unsafe { sys::GetDateFormatW(lcid, DATE_SHORTDATE, &time, core::ptr::null(), buffer.as_mut_ptr(), buffer.len() as i32) };
    let text = written(&buffer, n)?;
    let later = number::whole(i128::from(time[0]));
    match text.windows(later.len()).position(|w| w == later) {
        Some(at) if time[0] != year => {
            let own = number::whole(i128::from(year));
            Ok([&text[..at], &own, &text[at + later.len()..]].concat())
        }
        _ => Ok(text.to_vec()),
    }
}

/// What a function wrote that counts the NUL, 0 if it failed.
fn written(buffer: &[u16], n: i32) -> Result<&[u16], i32> {
    usize::try_from(n - 1).ok().and_then(|n| buffer.get(..n)).ok_or(E_INVALIDARG)
}

/// 0 if a field is out of range. Days up to 31 run on into the next month,
/// day 0 is the last of the month before; two digits are a year from 1950 to
/// 2049. Milliseconds are left out.
///
/// # Safety
/// `time` is a SYSTEMTIME; `out` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SystemTimeToVariantTime(time: *const SystemTime, out: *mut f64) -> i32 {
    // SAFETY: the caller's structure.
    let [year, month, _, day, hour, minute, second, _] = unsafe { time.read_unaligned() }.map(i64::from);
    let year = match year {
        0..=49 => year + 2000,
        50..=99 => year + 1900,
        _ => year,
    };
    if year > 9999 || !(1..=12).contains(&month) || day > 31 || hour > 23 || minute > 59 || second > 59 {
        return 0;
    }
    let date = join(days(year, month, day), hour * 3600 + minute * 60 + second);
    if check(date).is_none() {
        return 0;
    }
    // SAFETY: the caller's word.
    unsafe { out.write_unaligned(date) };
    1
}

/// The time to the nearest second; 0 if there is no such date.
///
/// # Safety
/// `out` has room for a SYSTEMTIME.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn VariantTimeToSystemTime(date: f64, out: *mut SystemTime) -> i32 {
    let Some((day, second)) = split(date) else { return 0 };
    // SAFETY: the caller's word.
    unsafe { out.write_unaligned(fields(day, second)) };
    1
}

/// Month 0 and day 0 are the ones before the first.
///
/// # Safety
/// `out` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DosDateTimeToVariantTime(date: u16, time: u16, out: *mut f64) -> i32 {
    let (date, time) = (i64::from(date), i64::from(time));
    let (year, month, day) = (1980 + (date >> 9), date >> 5 & 15, date & 31);
    let (hour, minute, second) = (time >> 11, time >> 5 & 63, (time & 31) * 2);
    if month > 12 || hour > 23 || minute > 59 || second > 59 {
        return 0;
    }
    // SAFETY: the caller's word.
    unsafe { out.write_unaligned(join(days(year, month, day), hour * 3600 + minute * 60 + second)) };
    1
}

/// 0 for years that DOS did not have.
///
/// # Safety
/// `date` and `time` are writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn VariantTimeToDosDateTime(v: f64, date: *mut u16, time: *mut u16) -> i32 {
    let Some((day, second)) = split(v) else { return 0 };
    let (year, month, day) = civil(day);
    if !(1980..=2107).contains(&year) {
        return 0;
    }
    // SAFETY: the caller's word.
    unsafe {
        date.write_unaligned(((year - 1980) << 9 | month << 5 | day) as u16);
        time.write_unaligned((second / 3600 << 11 | second / 60 % 60 << 5 | second % 60 / 2) as u16);
    }
    1
}
