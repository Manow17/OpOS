//! The File Manager's order, sizes, dates and types.

use crate::assoc::{self, Opener};
use crate::listing::{Column, Entry, Kind, Sort, civil, count_text, date_text, natural_cmp, size_column, size_text, sort, type_text};
use core::cmp::Ordering;
use std::string::String;
use std::vec::Vec;

fn file(name: &str, size: u64, modified: u64) -> Entry {
    Entry { name: name.into(), kind: Kind::File, size, modified }
}

fn folder(name: &str, modified: u64) -> Entry {
    Entry { name: name.into(), kind: Kind::Folder, size: 0, modified }
}

fn names(rows: &[Entry]) -> Vec<&str> {
    rows.iter().map(|e| e.name.as_str()).collect()
}

#[test]
fn natural_order() {
    let mut v = ["file10.txt", "File2.txt", "file1.txt", "a", "B", "file02.txt", "file2.txt", "x9y10", "x9y9", "x10", "", "file1a"];
    v.sort_by(|a, b| natural_cmp(a, b));
    assert_eq!(v, ["", "a", "B", "file1.txt", "file1a", "File2.txt", "file2.txt", "file02.txt", "file10.txt", "x9y9", "x9y10", "x10"]);
    assert_eq!(natural_cmp("abc", "ABC"), Ordering::Greater);
    assert_eq!(natural_cmp("abc", "abc"), Ordering::Equal);
    assert_eq!(natural_cmp("a99999999999999999999999b", "a100000000000000000000000b"), Ordering::Less);
    assert_eq!(natural_cmp("é", "É"), Ordering::Greater);
    assert_eq!(natural_cmp("pic 2", "pic 10"), Ordering::Less);
}

#[test]
fn folders_come_first_whatever_the_order() {
    let rows = || std::vec![file("b.txt", 300, 5), folder("Zed", 9), file("a10.png", 10, 7), folder("alpha", 1), file("a9.jpg", 2000, 7), file("c", 300, 1)];
    let mut v = rows();
    sort(&mut v, Sort::NAME);
    assert_eq!(names(&v), ["alpha", "Zed", "a9.jpg", "a10.png", "b.txt", "c"]);
    sort(&mut v, Sort { column: Column::Name, descending: true });
    assert_eq!(names(&v), ["Zed", "alpha", "c", "b.txt", "a10.png", "a9.jpg"]);
    sort(&mut v, Sort { column: Column::Size, descending: true });
    // Equal sizes stay by name.
    assert_eq!(names(&v), ["alpha", "Zed", "a9.jpg", "b.txt", "c", "a10.png"]);
    sort(&mut v, Sort { column: Column::Size, descending: false });
    assert_eq!(names(&v), ["alpha", "Zed", "a10.png", "b.txt", "c", "a9.jpg"]);
    sort(&mut v, Sort { column: Column::Modified, descending: true });
    assert_eq!(names(&v), ["Zed", "alpha", "a9.jpg", "a10.png", "b.txt", "c"]);
    sort(&mut v, Sort { column: Column::Type, descending: false });
    // File, JPEG image, PNG image, Text document.
    assert_eq!(names(&v), ["alpha", "Zed", "c", "a9.jpg", "a10.png", "b.txt"]);
    let mut d = std::vec![Entry { name: "D:".into(), kind: Kind::Drive, size: 0, modified: 0 }, folder("a", 0), Entry { name: "C:".into(), kind: Kind::Drive, size: 0, modified: 0 }];
    sort(&mut d, Sort { column: Column::Name, descending: true });
    assert_eq!(names(&d), ["D:", "C:", "a"]);
}

#[test]
fn clicking_a_heading() {
    let s = Sort::NAME.clicked(Column::Name);
    assert_eq!(s, Sort { column: Column::Name, descending: true });
    assert_eq!(s.clicked(Column::Name), Sort::NAME);
    assert_eq!(Sort::NAME.clicked(Column::Size), Sort { column: Column::Size, descending: true });
    assert_eq!(Sort::NAME.clicked(Column::Modified), Sort { column: Column::Modified, descending: true });
    assert_eq!(Sort::NAME.clicked(Column::Type), Sort { column: Column::Type, descending: false });
}

#[test]
fn sizes() {
    let cases = [
        (0, "0 bytes"),
        (1, "1 byte"),
        (1023, "1023 bytes"),
        (1024, "1.00 KB"),
        (1536, "1.50 KB"),
        (10_239, "9.99 KB"),
        (10_240, "10.0 KB"),
        (102_400, "100 KB"),
        (1_048_575, "1023 KB"),
        (1_048_576, "1.00 MB"),
        (5_000_000, "4.76 MB"),
        (1 << 30, "1.00 GB"),
        (1 << 40, "1.00 TB"),
        (u64::MAX, "16777215 TB"),
    ];
    for (n, s) in cases {
        assert_eq!(size_text(n), s, "{n}");
    }
    assert_eq!(size_column(&folder("x", 0)), "");
    assert_eq!(size_column(&file("x", 2048, 0)), "2.00 KB");
}

/// The date of day `n` after 1601-01-01, counted a day at a time.
fn by_days(n: u64) -> (u32, u32, u32) {
    let (mut y, mut m, mut d) = (1601u32, 1u32, 1u32);
    for _ in 0..n {
        let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
        let len = match m {
            2 if leap => 29,
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            _ => 31,
        };
        d += 1;
        if d > len {
            d = 1;
            m += 1;
            if m > 12 {
                m = 1;
                y += 1;
            }
        }
    }
    (y, m, d)
}

#[test]
fn dates() {
    const DAY: u64 = 86_400 * 10_000_000;
    // 1970-01-01 and 2024-02-29 13:45:30 from their Unix times.
    let unix = |s: u64| (s + 11_644_473_600) * 10_000_000;
    assert_eq!(civil(unix(0)), (1970, 1, 1, 0, 0, 0));
    assert_eq!(civil(unix(1_709_164_800 + 13 * 3600 + 45 * 60 + 30)), (2024, 2, 29, 13, 45, 30));
    assert_eq!(date_text(unix(1_709_164_800 + 13 * 3600 + 45 * 60 + 30)), "2024-02-29 13:45");
    assert_eq!(date_text(0), "");
    assert_eq!(civil(1), (1601, 1, 1, 0, 0, 0));
    // Every 997th day from 1601 to past 2400, against counting days.
    let mut n = 0u64;
    let mut prev = 0u64;
    let mut d = (1601, 1, 1);
    while n < 300_000 {
        // Walk on from the last one.
        for _ in prev..n {
            d = {
                let (y, m, dd) = d;
                let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
                let len = match m {
                    2 if leap => 29,
                    2 => 28,
                    4 | 6 | 9 | 11 => 30,
                    _ => 31,
                };
                if dd < len { (y, m, dd + 1) } else if m < 12 { (y, m + 1, 1) } else { (y + 1, 1, 1) }
            };
        }
        prev = n;
        let (y, m, dd, h, mi, s) = civil(n * DAY + 23 * 36_000_000_000 + 59 * 600_000_000 + 59 * 10_000_000);
        assert_eq!((y, m, dd, h, mi, s), (d.0, d.1, d.2, 23, 59, 59), "day {n}");
        n += 997;
    }
    assert_eq!(by_days(146_097), (2001, 1, 1));
}

#[test]
fn types_and_openers() {
    assert_eq!(type_text(&file("A.PNG", 0, 0)), "PNG image");
    assert_eq!(type_text(&file("photo.jpeg", 0, 0)), "JPEG image");
    assert_eq!(type_text(&file("readme.txt", 0, 0)), "Text document");
    assert_eq!(type_text(&file("game.exe", 0, 0)), "Application");
    assert_eq!(type_text(&file("data.xyz", 0, 0)), "XYZ file");
    assert_eq!(type_text(&file("Makefile", 0, 0)), "File");
    assert_eq!(type_text(&file(".hidden", 0, 0)), "File");
    assert_eq!(type_text(&file("trailing.", 0, 0)), "File");
    assert_eq!(type_text(&folder("x.png", 0)), "Folder");
    assert_eq!(assoc::opener("a.BMP"), Opener::Viewer);
    assert_eq!(assoc::opener("a.exe"), Opener::Run);
    assert_eq!(assoc::opener("a.log"), Opener::Notepad);
    assert_eq!(assoc::opener("a.dll"), Opener::Nothing);
    assert_eq!(assoc::opener("a"), Opener::Nothing);
    assert!(assoc::is_image("x.jfif"));
    assert!(!assoc::is_image("x.gif"));
    assert_eq!(assoc::command("C:\\pics\\a b.png").as_deref(), Some("viewer.exe \"C:\\pics\\a b.png\""));
    assert_eq!(assoc::command("C:\\notes.txt").as_deref(), Some("notepad.exe C:\\notes.txt"));
    assert_eq!(assoc::command("C:\\t\\run me.exe").as_deref(), Some("\"C:\\t\\run me.exe\""));
    assert_eq!(assoc::command("C:\\x.dat"), None);
    // Every extension in the table is lower case and appears once.
    let mut seen: Vec<&str> = Vec::new();
    for (e, _, _) in assoc::TABLE {
        assert_eq!(*e, e.to_lowercase());
        assert!(!seen.contains(e));
        seen.push(e);
    }
}

#[test]
fn counts() {
    assert_eq!(count_text(0, 0), "0 items");
    assert_eq!(count_text(1, 0), "1 item");
    assert_eq!(count_text(1, 1), "1 item");
    assert_eq!(count_text(5, 1), "5 items");
    assert_eq!(count_text(5, 3), "3 of 5 selected");
    let _ = String::new();
}
