//! Dates and times: FILETIME (100 ns since 1601) and SYSTEMTIME.

use crate::error::{ERROR_CALL_NOT_IMPLEMENTED, ERROR_INVALID_PARAMETER, SetLastError, refuse};
use crate::nt;

pub const TICKS_PER_DAY: u64 = 864_000_000_000;
pub const TICKS_PER_MS: u64 = 10_000;
/// Days from 1601-01-01 (where FILETIME starts) to 1970-01-01.
const DAYS_1601_TO_1970: i64 = 134_774;

/// SYSTEMTIME.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SystemTime {
    pub year: u16,
    pub month: u16,
    pub day_of_week: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
    pub milliseconds: u16,
}

/// The proleptic Gregorian date of a day count from 1970-01-01.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(month <= 2), month, day)
}

/// The day count from 1970-01-01 of a proleptic Gregorian date.
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = y - i64::from(m <= 2);
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = i64::from(if m > 2 { m - 3 } else { m + 9 });
    let doy = (153 * mp + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The days of month `m`.
pub fn days_in_month(y: i64, m: u32) -> u32 {
    match m {
        2 if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

pub fn system_time_of(ticks: u64) -> SystemTime {
    let days = ticks / TICKS_PER_DAY;
    let (y, m, d) = civil_from_days(days as i64 - DAYS_1601_TO_1970);
    let in_day = ticks % TICKS_PER_DAY;
    let ms = in_day / TICKS_PER_MS;
    SystemTime {
        year: y as u16,
        month: m as u16,
        // 1601-01-01 was a Monday.
        day_of_week: ((days + 1) % 7) as u16,
        day: d as u16,
        hour: (ms / 3_600_000) as u16,
        minute: (ms / 60_000 % 60) as u16,
        second: (ms / 1000 % 60) as u16,
        milliseconds: (ms % 1000) as u16,
    }
}

/// Converts a FILETIME to a SYSTEMTIME; fails for times before 1601 and
/// after the year 30827.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn FileTimeToSystemTime(ft: *const u64, st: *mut SystemTime) -> i32 {
    // SAFETY: the caller's FILETIME (4-byte aligned) and SYSTEMTIME.
    let ticks = unsafe { ft.read_unaligned() };
    if ticks >= 1 << 63 {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: as above.
    unsafe { st.write_unaligned(system_time_of(ticks)) };
    1
}

/// The FILETIME of a date and time that exist (the day of the week is
/// ignored).
pub fn ticks_of(t: &SystemTime) -> Option<u64> {
    let (y, m, d) = (i64::from(t.year), u32::from(t.month), u32::from(t.day));
    if !(1601..=30_827).contains(&y) || !(1..=12).contains(&m) || d < 1 || d > days_in_month(y, m) || t.hour > 23 || t.minute > 59 || t.second > 59 || t.milliseconds > 999 {
        return None;
    }
    let days = (days_from_civil(y, m, d) + DAYS_1601_TO_1970) as u64;
    let ms = ((u64::from(t.hour) * 60 + u64::from(t.minute)) * 60 + u64::from(t.second)) * 1000 + u64::from(t.milliseconds);
    Some(days * TICKS_PER_DAY + ms * TICKS_PER_MS)
}

/// The current UTC time as a FILETIME.
pub fn now() -> u64 {
    let mut t = 0u64;
    // SAFETY: a valid out pointer.
    unsafe { nt::NtQuerySystemTime(&mut t) };
    t
}

/// Converts a SYSTEMTIME to a FILETIME; fails for a date that does not
/// exist.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SystemTimeToFileTime(st: *const SystemTime, ft: *mut u64) -> i32 {
    // SAFETY: the caller's SYSTEMTIME.
    let Some(ticks) = ticks_of(&unsafe { st.read_unaligned() }) else {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    };
    // SAFETY: the caller's FILETIME.
    unsafe { ft.write_unaligned(ticks) };
    1
}

/// The current UTC date and time.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSystemTime(st: *mut SystemTime) {
    // SAFETY: the caller's SYSTEMTIME.
    unsafe { st.write_unaligned(system_time_of(now())) };
}

/// The local date and time: OpOS's time zone is UTC (see
/// [`crate::timezone`]).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetLocalTime(st: *mut SystemTime) {
    // SAFETY: forwarded.
    unsafe { GetSystemTime(st) };
}

// --------------------------------------------------------- DOS times ----

/// FILETIME units in a DOS time's step of two seconds.
const DOS_STEP: u64 = 2 * 1000 * TICKS_PER_MS;
/// The years a DOS date can say.
const DOS_YEARS: core::ops::RangeInclusive<u16> = 1980..=2107;

/// Converts a FILETIME to a date and a time as FAT has them, up to the next
/// two seconds; fails for years that FAT cannot say.
///
/// # Safety
/// The pointers are valid.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn FileTimeToDosDateTime(ft: *const u64, date: *mut u16, time: *mut u16) -> i32 {
    // SAFETY: the caller's contract.
    let ticks = unsafe { ft.read_unaligned() };
    let t = system_time_of(ticks.checked_next_multiple_of(DOS_STEP).unwrap_or(0));
    if ticks >= 1 << 63 || !DOS_YEARS.contains(&t.year) {
        return refuse(ERROR_INVALID_PARAMETER);
    }
    // SAFETY: as above.
    unsafe {
        date.write_unaligned((t.year - DOS_YEARS.start()) << 9 | t.month << 5 | t.day);
        time.write_unaligned(t.hour << 11 | t.minute << 5 | t.second / 2);
    }
    1
}

/// Converts a date and a time of FAT to a FILETIME.
///
/// # Safety
/// `ft` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DosDateTimeToFileTime(date: u16, time: u16, ft: *mut u64) -> i32 {
    let t = SystemTime {
        year: DOS_YEARS.start() + (date >> 9),
        month: date >> 5 & 15,
        day: date & 31,
        hour: time >> 11,
        minute: time >> 5 & 63,
        second: (time & 31) * 2,
        ..SystemTime::default()
    };
    // SAFETY: the caller's contract.
    unsafe { SystemTimeToFileTime(&t, ft) }
}

/// Sets the clock, which programs cannot here, as SetSystemTime cannot.
///
/// # Safety
/// `st` is null or valid.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetLocalTime(st: *const SystemTime) -> i32 {
    // SAFETY: the caller's contract.
    let good = !st.is_null() && ticks_of(&unsafe { st.read_unaligned() }).is_some();
    refuse(if good { ERROR_CALL_NOT_IMPLEMENTED } else { ERROR_INVALID_PARAMETER })
}
