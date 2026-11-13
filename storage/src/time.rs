//! Timestamps: NT FILETIME (100 ns units since 1601-01-01 UTC), the format
//! OpFS stores, and conversions to and from FAT's local date/time fields.

/// 100 ns intervals from 1601-01-01 to 1970-01-01.
pub const UNIX_EPOCH: u64 = 116_444_736_000_000_000;

/// Days from 1970-01-01 to `y-m-d` (proleptic Gregorian).
pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (i64::from(m) + 9) % 12;
    let doy = (153 * mp + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// (year, month, day) of the day `z` days after 1970-01-01.
pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// FILETIME of a calendar date and time (UTC).
pub fn filetime(y: i64, mo: u32, d: u32, h: u32, mi: u32, s: u32) -> u64 {
    let days = days_from_civil(y, mo, d);
    let secs = days * 86_400 + i64::from(h * 3600 + mi * 60 + s);
    (secs.max(-(UNIX_EPOCH as i64 / 10_000_000)) * 10_000_000 + UNIX_EPOCH as i64) as u64
}

/// FAT (date, time) fields of a FILETIME (2-second resolution, 1980-2107).
pub fn to_fat(ft: u64) -> (u16, u16) {
    let secs = (ft.saturating_sub(UNIX_EPOCH) / 10_000_000) as i64;
    let (y, m, d) = civil_from_days(secs.div_euclid(86_400));
    let t = secs.rem_euclid(86_400) as u32;
    if !(1980..=2107).contains(&y) {
        return (0x21, 0); // 1980-01-01
    }
    let date = (((y - 1980) as u16) << 9) | ((m as u16) << 5) | d as u16;
    let time = (((t / 3600) as u16) << 11) | ((((t / 60) % 60) as u16) << 5) | ((t % 60) / 2) as u16;
    (date, time)
}

/// FILETIME of FAT (date, time) fields.
pub fn from_fat(date: u16, time: u16) -> u64 {
    let y = 1980 + i64::from(date >> 9);
    let m = u32::from((date >> 5) & 0xF).clamp(1, 12);
    let d = u32::from(date & 0x1F).max(1);
    filetime(y, m, d, u32::from(time >> 11), u32::from((time >> 5) & 0x3F), u32::from(time & 0x1F) * 2)
}
