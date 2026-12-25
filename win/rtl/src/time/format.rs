//! `strftime` in both runtimes.
//!
//! Text is UTF-16 units throughout; the narrow functions widen their bytes
//! and give the locale's names in its code page as such units
//! ([`Format::text`]).
//!
//! Measured on Windows: the UCRT knows C99's conversions, msvcrt C90's
//! only (and `%z` as `%Z`). `#` leaves out leading zeros, and turns `%c`
//! and `%x` into the long date; on others it changes nothing. The UCRT
//! skips `E` and `O` after the `#`. A field out of its range fails when a
//! conversion shows it, a wrong conversion always; the UCRT takes a 60th
//! second.

use super::names::Times;
use super::{Offsets, Tm};
use alloc::string::ToString;
use alloc::vec::Vec;

/// Why `strftime` gives nothing (errno is EINVAL for both; the UCRT calls
/// the invalid-parameter handler once more for a field).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// An unknown conversion.
    Conversion,
    /// A field of the `tm` is out of range.
    Field,
}

/// What the conversions depend on besides the time.
pub struct Format<'a> {
    pub times: &'static Times,
    /// The C locale: `%c` is `asctime`'s form in the UCRT, and `%r` has
    /// twelve hours.
    pub c_locale: bool,
    pub ucrt: bool,
    pub offsets: Offsets,
    /// The zone's names, standard time's first.
    pub zone: [&'a [u16]; 2],
    /// A name of the locale in the output's encoding.
    pub text: &'a dyn Fn(&str) -> Vec<u16>,
}

/// One formatting run.
struct Run<'a, 'f> {
    f: &'a Format<'f>,
    tm: &'a Tm,
    out: Vec<u16>,
}

type Done = Result<(), Error>;

impl Format<'_> {
    /// Formats `tm` by `pattern`. msvcrt looks at the time only when a
    /// conversion needs it, so it may be missing.
    pub fn format(&self, pattern: &[u16], tm: Option<&Tm>) -> Result<Vec<u16>, Error> {
        let Some(tm) = tm else {
            return if pattern.contains(&u16::from(b'%')) { Err(Error::Conversion) } else { Ok(pattern.to_vec()) };
        };
        let mut run = Run { f: self, tm, out: Vec::new() };
        run.pattern(pattern)?;
        Ok(run.out)
    }
}

impl Run<'_, '_> {
    fn pattern(&mut self, pattern: &[u16]) -> Done {
        let mut units = pattern.iter().copied();
        while let Some(c) = units.next() {
            if c != u16::from(b'%') {
                self.out.push(c);
                continue;
            }
            let mut next = || units.next().and_then(|c| u8::try_from(c).ok()).ok_or(Error::Conversion);
            let mut c = next()?;
            let plain = c == b'#';
            if plain {
                c = next()?;
            }
            if self.f.ucrt && matches!(c, b'E' | b'O') {
                c = next()?;
            }
            if self.f.ucrt { self.c99(c, plain)? } else { self.c90(c, plain)? }
        }
        Ok(())
    }

    /// The UCRT's additions, then the common conversions.
    fn c99(&mut self, c: u8, plain: bool) -> Done {
        let tm = self.tm;
        match c {
            b'c' if self.f.c_locale && !plain => self.all(b"a b e T Y", false)?,
            b'C' => {
                let year = self.year()?;
                self.number(year / 100, 2, plain);
            }
            b'D' => self.all(b"m/d/y", plain)?,
            b'e' => {
                let day = field(tm.mday, 1, 31)?;
                if day < 10 && !plain {
                    self.out.push(u16::from(b' '));
                }
                self.number(day, 1, true);
            }
            b'F' => self.all(b"Y-m-d", plain)?,
            b'g' => {
                let year = self.iso_year()?;
                self.number(year % 100, 2, false);
            }
            b'G' => {
                let year = self.iso_year()?;
                self.number(year, 4, false);
            }
            b'h' => self.c90(b'b', plain)?,
            b'n' => self.out.push(u16::from(b'\n')),
            b'R' => self.all(b"H:M", plain)?,
            b'r' if self.f.c_locale => self.all(b"I:M:S p", plain)?,
            b'r' => self.picture(self.f.times.time)?,
            b't' => self.out.push(u16::from(b'\t')),
            b'T' => self.all(b"H:M:S", plain)?,
            b'u' => {
                let day = field(tm.wday, 0, 6)?;
                self.number(if day == 0 { 7 } else { day }, 1, true);
            }
            b'V' => {
                let (_, week) = iso_week(tm);
                self.number(week, 2, plain);
            }
            b'y' => {
                let year = self.year()?;
                self.number(year % 100, 2, plain);
            }
            b'z' => self.offset(),
            _ => self.c90(c, plain)?,
        }
        Ok(())
    }

    fn c90(&mut self, c: u8, plain: bool) -> Done {
        let (tm, times) = (self.tm, self.f.times);
        match c {
            b'%' => self.out.push(u16::from(b'%')),
            b'a' => self.name(&times.names.short_days, tm.wday)?,
            b'A' => self.name(&times.names.days, tm.wday)?,
            b'b' => self.name(&times.names.short_months, tm.mon)?,
            b'B' => self.name(&times.names.months, tm.mon)?,
            b'c' | b'x' => {
                self.picture(if plain { times.long_date } else { times.short_date })?;
                if c == b'c' {
                    self.out.push(u16::from(b' '));
                    self.picture(times.time)?;
                }
            }
            b'd' => self.number(field(tm.mday, 1, 31)?, 2, plain),
            b'H' => self.number(field(tm.hour, 0, 23)?, 2, plain),
            b'I' => self.number(hour12(field(tm.hour, 0, 23)?), 2, plain),
            b'j' => self.number(field(tm.yday, 0, 365)? + 1, 3, plain),
            b'm' => self.number(field(tm.mon, 0, 11)? + 1, 2, plain),
            b'M' => self.number(field(tm.min, 0, 59)?, 2, plain),
            b'p' => self.half()?,
            b'S' => self.number(self.second()?, 2, plain),
            b'U' | b'W' => {
                // Weeks start on Sunday (U) or Monday (W); days before the
                // first one are in week 0.
                let day = field(tm.wday, 0, 6)?;
                let day = if c == b'U' { day } else { (day + 6) % 7 };
                self.number((field(tm.yday, 0, 365)? + 7 - day) / 7, 2, plain);
            }
            b'w' => self.number(field(tm.wday, 0, 6)?, 1, true),
            b'X' => self.picture(times.time)?,
            b'y' => self.number((i64::from(tm.year) + 1900).rem_euclid(100) as i32, 2, plain),
            b'Y' => {
                let year = self.year()?;
                self.number(year, 4, plain);
            }
            b'z' | b'Z' => self.out.extend_from_slice(self.f.zone[usize::from(tm.isdst != 0)]),
            _ => return Err(Error::Conversion),
        }
        Ok(())
    }

    /// Several of the UCRT's conversions: the letters of `list`, with
    /// anything else as it is.
    fn all(&mut self, list: &[u8], plain: bool) -> Done {
        for &c in list {
            if c.is_ascii_alphabetic() { self.c99(c, plain)? } else { self.out.push(u16::from(c)) }
        }
        Ok(())
    }

    /// A Windows date or time picture (`dddd, d. MMMM yyyy`).
    fn picture(&mut self, picture: &str) -> Done {
        let (tm, names) = (self.tm, self.f.times.names);
        let mut rest = picture;
        while let Some(c) = rest.chars().next() {
            if c == '\'' {
                let (quoted, after) = rest[1..].split_once('\'').unwrap_or((&rest[1..], ""));
                self.put(quoted);
                rest = after;
                continue;
            }
            let after = rest.trim_start_matches(c);
            let count = rest.len() - after.len();
            let plain = count == 1;
            match (c, count) {
                ('d', 1 | 2) => self.c90(b'd', plain)?,
                ('d', _) => self.name(&names.days, tm.wday)?,
                ('M', 1 | 2) => self.c90(b'm', plain)?,
                ('M', _) => self.name(&names.months, tm.mon)?,
                ('y', 1 | 2) if self.f.ucrt => self.c99(b'y', plain)?,
                ('y', 1 | 2) => self.c90(b'y', plain)?,
                ('y', _) => self.c90(b'Y', false)?,
                ('H', _) => self.c90(b'H', plain)?,
                ('h', _) => self.c90(b'I', plain)?,
                ('m', _) => self.c90(b'M', plain)?,
                ('s', _) => self.c90(b'S', plain)?,
                ('t', _) => self.half()?,
                _ => self.put(&rest[..count]),
            }
            rest = after;
        }
        Ok(())
    }

    fn put(&mut self, name: &str) {
        let text = (self.f.text)(name);
        self.out.extend_from_slice(&text);
    }

    fn name(&mut self, names: &[&str], index: i32) -> Done {
        let name = usize::try_from(index).ok().and_then(|i| names.get(i)).ok_or(Error::Field)?;
        self.put(name);
        Ok(())
    }

    fn half(&mut self) -> Done {
        let hour = field(self.tm.hour, 0, 23)?;
        self.put(self.f.times.halves[usize::from(hour >= 12)]);
        Ok(())
    }

    fn second(&self) -> Result<i32, Error> {
        field(self.tm.sec, 0, if self.f.ucrt { 60 } else { 59 })
    }

    fn year(&self) -> Result<i32, Error> {
        Ok(field(self.tm.year, -1900, 8099)? + 1900)
    }

    fn iso_year(&self) -> Result<i32, Error> {
        Ok(self.year()? + iso_week(self.tm).0)
    }

    /// `width` digits, or as many as the number has when `plain`. A
    /// negative number (the ISO year before the year 0) gives the
    /// characters below `0`, as the UCRT does.
    fn number(&mut self, value: i32, width: u32, plain: bool) {
        if plain {
            self.out.extend(value.to_string().encode_utf16());
            return;
        }
        for place in (0..width).rev() {
            self.out.push((i32::from(b'0') + value / 10i32.pow(place) % 10) as u16);
        }
    }

    /// The UCRT's `%z`: hours and minutes east of UTC.
    fn offset(&mut self) {
        let o = &self.f.offsets;
        let west = i64::from(o.timezone) + if self.tm.isdst != 0 { i64::from(o.dstbias) } else { 0 };
        self.out.push(u16::from(if west > 0 { b'-' } else { b'+' }));
        let minutes = west.abs() / 60;
        self.number((minutes / 60) as i32, 2, false);
        self.number((minutes % 60) as i32, 2, false);
    }
}

fn field(value: i32, min: i32, max: i32) -> Result<i32, Error> {
    if (min..=max).contains(&value) { Ok(value) } else { Err(Error::Field) }
}

fn hour12(hour: i32) -> i32 {
    if hour % 12 == 0 { 12 } else { hour % 12 }
}

/// The ISO 8601 week `tm` lies in, and by how much that week's year
/// differs from the date's.
fn iso_week(tm: &Tm) -> (i32, i32) {
    // Years by the weekday (Monday is 0) of their first day.
    let long = |first: i64, leap: bool| first == 3 || (leap && first == 2);
    let year = i64::from(tm.year) + 1900;
    let yday = i64::from(tm.yday);
    let day = (i64::from(tm.wday) + 6).rem_euclid(7);
    let first = (day - yday).rem_euclid(7);
    let week = (yday - day + 10).div_euclid(7);
    if week < 1 {
        let leap = super::is_leap(year - 1);
        let before = (first - if leap { 366 } else { 365 }).rem_euclid(7);
        return (-1, if long(before, leap) { 53 } else { 52 });
    }
    if week > 52 && !long(first, super::is_leap(year)) {
        return (1, 1);
    }
    (0, week as i32)
}
