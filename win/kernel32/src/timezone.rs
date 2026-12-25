//! Time zones: this system's, which is always UTC, and conversions with the
//! zone a program describes.
//!
//! Measured on Windows 11 (k32zone.c): a TIME_ZONE_INFORMATION whose dates
//! are both set has daylight time from the daylight date to the standard
//! date (the other way round in the south, where the year begins with it);
//! without either date its bias is all that counts. A date with year 0 is
//! the nth weekday of its month, 5 being the last. Of the local times that do
//! not exist or exist twice, the first change of the clock decides: in
//! spring and in autumn both are read as daylight time.

use crate::calendar::{SystemTime, TICKS_PER_DAY, days_in_month, system_time_of, ticks_of};
use crate::error::{ERROR_INVALID_PARAMETER, SetLastError};
use crate::file::ERROR_FILE_NOT_FOUND;

const TICKS_PER_MINUTE: i64 = 600_000_000;
/// The current zone has no daylight time.
const TIME_ZONE_ID_UNKNOWN: u32 = 0;
const UTC_KEY: &str = "UTC";
const UTC_NAME: &str = "Coordinated Universal Time";

/// TIME_ZONE_INFORMATION.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct TimeZone {
    bias: i32,
    standard_name: [u16; 32],
    standard_date: SystemTime,
    standard_bias: i32,
    daylight_name: [u16; 32],
    daylight_date: SystemTime,
    daylight_bias: i32,
}

/// DYNAMIC_TIME_ZONE_INFORMATION.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct DynamicTimeZone {
    zone: TimeZone,
    key: [u16; 128],
    dynamic_disabled: u8,
}

const _: () = assert!(size_of::<TimeZone>() == 172 && size_of::<DynamicTimeZone>() == 432);

fn name<const N: usize>(s: &str) -> [u16; N] {
    let mut n = [0; N];
    n.iter_mut().zip(s.encode_utf16()).for_each(|(to, c)| *to = c);
    n
}

/// This system's zone.
fn utc() -> TimeZone {
    let never = SystemTime::default();
    TimeZone { bias: 0, standard_name: name(UTC_NAME), standard_date: never, standard_bias: 0, daylight_name: name(UTC_NAME), daylight_date: never, daylight_bias: 0 }
}

/// # Safety
/// `zone` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTimeZoneInformation(zone: *mut TimeZone) -> u32 {
    // SAFETY: the caller's contract.
    unsafe { zone.write_unaligned(utc()) };
    TIME_ZONE_ID_UNKNOWN
}

/// # Safety
/// `zone` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDynamicTimeZoneInformation(zone: *mut DynamicTimeZone) -> u32 {
    // SAFETY: the caller's contract.
    unsafe { zone.write_unaligned(DynamicTimeZone { zone: utc(), key: name(UTC_KEY), dynamic_disabled: 0 }) };
    TIME_ZONE_ID_UNKNOWN
}

/// The zone in a year: only UTC (or NULL, the current one) is known, others
/// are ERROR_FILE_NOT_FOUND, as on Windows a zone its registry does not have.
///
/// # Safety
/// `dynamic` is null or a DYNAMIC_TIME_ZONE_INFORMATION; `zone` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTimeZoneInformationForYear(_year: u16, dynamic: *const DynamicTimeZone, zone: *mut TimeZone) -> i32 {
    // SAFETY: the caller's contract.
    let key = (!dynamic.is_null()).then(|| unsafe { (&raw const (*dynamic).key).read_unaligned() });
    if key.is_some_and(|k| !k.iter().copied().take_while(|&c| c != 0).eq(UTC_KEY.encode_utf16())) {
        SetLastError(ERROR_FILE_NOT_FOUND);
        return 0;
    }
    // SAFETY: the caller's contract.
    unsafe { zone.write_unaligned(utc()) };
    1
}

/// When the clock is changed in `year`, in the local time before the change;
/// None if the date does not exist.
fn change(date: &SystemTime, year: u16) -> Option<i64> {
    if date.year != 0 {
        return ticks_of(date).map(|t| t as i64);
    }
    if !(1..=5).contains(&date.day) || !(1..=12).contains(&date.month) {
        return None;
    }
    let first = ticks_of(&SystemTime { year, day: 1, ..*date })?;
    let weekday = (date.day_of_week % 7 + 7 - system_time_of(first).day_of_week) % 7;
    let mut day = weekday + 7 * (date.day - 1);
    while u32::from(day) >= days_in_month(i64::from(year), u32::from(date.month)) {
        day -= 7;
    }
    Some((first + u64::from(day) * TICKS_PER_DAY) as i64)
}

/// The minutes from local time to UTC at `ticks`, which is UTC or, if
/// `local`, local time. None if the zone's dates do not exist.
fn bias_at(zone: &TimeZone, ticks: i64, year: u16, local: bool) -> Option<i64> {
    let bias = i64::from(zone.bias);
    if zone.standard_date.month == 0 || zone.daylight_date.month == 0 {
        return Some(bias);
    }
    let (standard, daylight) = (bias + i64::from(zone.standard_bias), bias + i64::from(zone.daylight_bias));
    // The clock is changed at a local time of what was before.
    let (mut begin, mut end) = (change(&zone.daylight_date, year)?, change(&zone.standard_date, year)?);
    if !local {
        begin += standard * TICKS_PER_MINUTE;
        end += daylight * TICKS_PER_MINUTE;
    }
    let in_daylight = if begin < end { (begin..end).contains(&ticks) } else { !(end..begin).contains(&ticks) };
    Some(if in_daylight { daylight } else { standard })
}

/// `from` converted to (or, if `local`, from) the zone's local time.
fn converted(zone: &TimeZone, from: &SystemTime, local: bool) -> Option<SystemTime> {
    let ticks = ticks_of(from)? as i64;
    let bias = bias_at(zone, ticks, from.year, local)? * TICKS_PER_MINUTE;
    let to = u64::try_from(if local { ticks.checked_add(bias) } else { ticks.checked_sub(bias) }?).ok()?;
    Some(system_time_of(to))
}

/// # Safety
/// `zone` is null (the current zone) or a TIME_ZONE_INFORMATION; `from` and
/// `to` are null or a SYSTEMTIME.
unsafe fn convert(zone: *const TimeZone, from: *const SystemTime, to: *mut SystemTime, local: bool) -> i32 {
    let done = if from.is_null() || to.is_null() {
        None
    } else {
        // SAFETY: the caller's contract.
        let (zone, from) = unsafe { (if zone.is_null() { utc() } else { zone.read_unaligned() }, from.read_unaligned()) };
        converted(&zone, &from, local)
    };
    let Some(t) = done else {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    };
    // SAFETY: the caller's contract.
    unsafe { to.write_unaligned(t) };
    1
}

/// # Safety
/// `zone` is null or a TIME_ZONE_INFORMATION; the times are null or valid.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SystemTimeToTzSpecificLocalTime(zone: *const TimeZone, utc: *const SystemTime, local: *mut SystemTime) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { convert(zone, utc, local, false) }
}

/// # Safety
/// As [`SystemTimeToTzSpecificLocalTime`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn TzSpecificLocalTimeToSystemTime(zone: *const TimeZone, local: *const SystemTime, utc: *mut SystemTime) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { convert(zone, local, utc, true) }
}

/// Local time is UTC.
///
/// # Safety
/// Both are a FILETIME.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn FileTimeToLocalFileTime(utc: *const u64, local: *mut u64) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { local.write_unaligned(utc.read_unaligned()) };
    1
}

/// # Safety
/// Both are a FILETIME.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LocalFileTimeToFileTime(local: *const u64, utc: *mut u64) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { utc.write_unaligned(local.read_unaligned()) };
    1
}
