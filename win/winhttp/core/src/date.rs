//! HTTP's dates (RFC 9110 section 5.6.7), in its three forms.

use alloc::format;
use alloc::string::String;

const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// 100 ns from 1601 to 1970, and in a second.
const EPOCH: u64 = 116_444_736_000_000_000;
const SECOND: u64 = 10_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Date {
    pub year: u16,
    /// From 1.
    pub month: u16,
    pub day: u16,
    /// From Sunday, 0.
    pub weekday: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
}

/// Days from 1970 to a day.
fn days(year: u16, month: u16, day: u16) -> i64 {
    let (y, m) = if month > 2 { (i64::from(year), i64::from(month) - 3) } else { (i64::from(year) - 1, i64::from(month) + 9) };
    y * 365 + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) + (m * 153 + 2) / 5 + i64::from(day) - 1 - 719_468
}

impl Date {
    /// A date as servers write it: a weekday first, a comma or not, then the
    /// day, the month and the year in either order, and a time.
    pub fn parse(text: &str) -> Option<Date> {
        let mut words = text.split([' ', ',', '-']).filter(|w| !w.is_empty()).peekable();
        let named = |list: &[&str], w: &str| list.iter().position(|n| w.get(..3).is_some_and(|w| w.eq_ignore_ascii_case(n)));
        named(&DAYS, words.next()?)?;
        let number = |w: &str| w.parse::<u16>().ok();
        let time = |w: &str| {
            let mut parts = w.split(':').map(|p| p.parse::<u16>().ok());
            let (h, m, s) = (parts.next()??, parts.next()??, parts.next()??);
            (h < 24 && m < 60 && s < 61).then_some((h, m, s))
        };
        let (year, month, day, (hour, minute, second));
        if let Some(m) = named(&MONTHS, words.peek()?) {
            // Sun Nov  6 08:49:37 1994
            words.next();
            (month, day, (hour, minute, second)) = (m, number(words.next()?)?, time(words.next()?)?);
            year = number(words.next()?)?;
        } else {
            day = number(words.next()?)?;
            month = named(&MONTHS, words.next()?)?;
            let y = number(words.next()?)?;
            year = if y < 50 { y + 2000 } else if y < 100 { y + 1900 } else { y };
            (hour, minute, second) = time(words.next()?)?;
        }
        if !(1601..=9999).contains(&year) || !(1..=31).contains(&day) {
            return None;
        }
        let weekday = (days(year, month as u16 + 1, day) + 4).rem_euclid(7) as u16;
        Some(Date { year, month: month as u16 + 1, day, weekday, hour, minute, second })
    }

    /// `Sun, 06 Nov 1994 08:49:37 GMT`; None for a month or a weekday that is
    /// none.
    pub fn text(&self) -> Option<String> {
        let (weekday, month) = (DAYS.get(usize::from(self.weekday))?, MONTHS.get(usize::from(self.month).checked_sub(1)?)?);
        Some(format!("{weekday}, {:02} {month} {:04} {:02}:{:02}:{:02} GMT", self.day, self.year, self.hour, self.minute, self.second))
    }

    /// As a FILETIME.
    pub fn filetime(&self) -> u64 {
        let seconds = days(self.year, self.month, self.day) * 86400 + i64::from(self.hour) * 3600 + i64::from(self.minute) * 60 + i64::from(self.second);
        EPOCH.wrapping_add_signed(seconds * SECOND as i64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn three_forms() {
        let d = Date { year: 1994, month: 11, day: 6, weekday: 0, hour: 8, minute: 49, second: 37 };
        for t in ["Sun, 06 Nov 1994 08:49:37 GMT", "Sunday, 06-Nov-94 08:49:37 GMT", "Sun Nov  6 08:49:37 1994"] {
            assert_eq!(Date::parse(t), Some(d), "{t}");
        }
        assert_eq!(d.text().unwrap(), "Sun, 06 Nov 1994 08:49:37 GMT");
        assert_eq!((d.filetime() - EPOCH) / SECOND, 784_111_777);
        for t in ["", "Sun", "06 Nov 1994", "Sun, 06 Nov 1994", "Sun, 06 Nov 1994 25:00:00", "Sun, 99999999 Nov 1994 1:1:1", "no time at all", "\u{e9}\u{e9}, 1 Jan 2000 1:1:1"] {
            assert_eq!(Date::parse(t), None, "{t}");
        }
        assert_eq!(Date::parse("Mon, 29 Feb 2024 00:00:00").unwrap().weekday, 4);
    }
}
