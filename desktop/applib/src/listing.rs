//! The File Manager's rows: what each is, their order, and how sizes,
//! dates and types are written.
//!
//! * **Order.** Drives, then folders, then files, whatever the column and
//!   direction. Within them by the chosen column: names in natural order
//!   ([`natural_cmp`]: `file2` before `file10`, without case), sizes,
//!   types (then names), dates (then names). Descending reverses the
//!   column's order; ties stay by name, A to Z.
//! * **Sizes** in bytes under 1 KB, else in KB, MB, GB or TB (of 1024)
//!   with three significant digits, cut rather than rounded up (so 1 MB
//!   less a byte is "1023 KB", never "1.00 MB").
//! * **Dates** as `YYYY-MM-DD hh:mm`, from the file's last write time (a
//!   FILETIME, in UTC: OpOS keeps no time zone).

use alloc::format;
use alloc::string::String;
use core::cmp::Ordering;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Drive,
    Folder,
    File,
}

/// A row: a drive, a folder or a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub kind: Kind,
    pub size: u64,
    /// The last write time (FILETIME: 100 ns since 1601, UTC).
    pub modified: u64,
}

/// The File Manager's columns, in their order on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Column {
    Name,
    Size,
    Type,
    Modified,
}

pub const COLUMNS: [Column; 4] = [Column::Name, Column::Size, Column::Type, Column::Modified];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sort {
    pub column: Column,
    pub descending: bool,
}

impl Sort {
    pub const NAME: Sort = Sort { column: Column::Name, descending: false };

    /// After a click on `column`'s heading: the other way if it was the
    /// column already, else that column (names A to Z, dates newest
    /// first, sizes largest first, types A to Z).
    pub fn clicked(self, column: Column) -> Sort {
        if self.column == column {
            Sort { column, descending: !self.descending }
        } else {
            Sort { column, descending: matches!(column, Column::Size | Column::Modified) }
        }
    }
}

/// Compares names as people read them: runs of digits by their value
/// (leading zeros aside: `a2` before `a10`, `a02` after `a2`), the rest
/// without case; equal so far, by the characters themselves.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    let mut tie = Ordering::Equal;
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => break,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(c), Some(d)) if c.is_ascii_digit() && d.is_ascii_digit() => {
                let take = |it: &mut core::iter::Peekable<core::str::Chars>| {
                    let mut s = String::new();
                    while let Some(&c) = it.peek() {
                        if !c.is_ascii_digit() {
                            break;
                        }
                        s.push(c);
                        it.next();
                    }
                    s
                };
                let (m, n) = (take(&mut x), take(&mut y));
                let (mt, nt) = (m.trim_start_matches('0'), n.trim_start_matches('0'));
                match mt.len().cmp(&nt.len()).then_with(|| mt.cmp(nt)) {
                    Ordering::Equal => {
                        if tie == Ordering::Equal {
                            // Fewer leading zeros first.
                            tie = m.len().cmp(&n.len());
                        }
                    }
                    o => return o,
                }
            }
            (Some(c), Some(d)) => {
                x.next();
                y.next();
                let (lc, ld) = (c.to_lowercase(), d.to_lowercase());
                match lc.cmp(ld) {
                    Ordering::Equal => {
                        if tie == Ordering::Equal {
                            tie = c.cmp(&d);
                        }
                    }
                    o => return o,
                }
            }
        }
    }
    tie
}

/// The type column of a row.
pub fn type_text(e: &Entry) -> String {
    match e.kind {
        Kind::Drive => String::from("Drive"),
        Kind::Folder => String::from("Folder"),
        Kind::File => crate::assoc::type_name(&e.name),
    }
}

/// Sorts `rows` (see the module's rules).
pub fn sort(rows: &mut [Entry], s: Sort) {
    rows.sort_by(|a, b| {
        let by_name = || natural_cmp(&a.name, &b.name);
        a.kind.cmp(&b.kind).then_with(|| {
            let o = match s.column {
                Column::Name => by_name(),
                Column::Size => a.size.cmp(&b.size),
                Column::Type => type_text(a).to_lowercase().cmp(&type_text(b).to_lowercase()),
                Column::Modified => a.modified.cmp(&b.modified),
            };
            let o = if s.descending { o.reverse() } else { o };
            o.then_with(by_name)
        })
    });
}

/// A size as the list writes it.
pub fn size_text(bytes: u64) -> String {
    if bytes < 1024 {
        return if bytes == 1 { String::from("1 byte") } else { format!("{bytes} bytes") };
    }
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    let mut unit = 0;
    let mut scale: u64 = 1024;
    while unit + 1 < UNITS.len() && bytes >= scale * 1024 {
        scale *= 1024;
        unit += 1;
    }
    // Hundredths of the unit, cut.
    let h = (u128::from(bytes) * 100 / u128::from(scale)) as u64;
    let u = UNITS[unit];
    if h < 1000 {
        format!("{}.{:02} {u}", h / 100, h % 100)
    } else if h < 10_000 {
        format!("{}.{} {u}", h / 100, (h % 100) / 10)
    } else {
        format!("{} {u}", h / 100)
    }
}

/// The civil date and time of a FILETIME (UTC): year, month, day, hour,
/// minute, second.
pub fn civil(filetime: u64) -> (u32, u32, u32, u32, u32, u32) {
    let secs = filetime / 10_000_000;
    let mut days = secs / 86_400;
    let rest = secs % 86_400;
    // 1601 starts a 400-year cycle of the Gregorian calendar.
    let mut year = 1601 + 400 * (days / 146_097) as u32;
    days %= 146_097;
    let leap = |y: u32| (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    loop {
        let n = if leap(year) { 366 } else { 365 };
        if days < n {
            break;
        }
        days -= n;
        year += 1;
    }
    let lengths = [31, if leap(year) { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let mut month = 0;
    while days >= lengths[month] {
        days -= lengths[month];
        month += 1;
    }
    (year, month as u32 + 1, days as u32 + 1, (rest / 3600) as u32, (rest / 60 % 60) as u32, (rest % 60) as u32)
}

/// A FILETIME as the list writes it (`2026-12-10 14:05`); empty for 0.
pub fn date_text(filetime: u64) -> String {
    if filetime == 0 {
        return String::new();
    }
    let (y, mo, d, h, mi, _) = civil(filetime);
    format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}")
}

/// The size column of a row (empty for drives and folders).
pub fn size_column(e: &Entry) -> String {
    match e.kind {
        Kind::File => size_text(e.size),
        _ => String::new(),
    }
}

/// The status line's count: "1 item", "4 items", "2 of 4 selected".
pub fn count_text(total: usize, selected: usize) -> String {
    match (total, selected) {
        (1, 0 | 1) => String::from("1 item"),
        (n, 0 | 1) => format!("{n} items"),
        (n, s) => format!("{s} of {n} selected"),
    }
}
