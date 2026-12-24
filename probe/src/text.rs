//! The probe's text. A page is a head, `opos-probe <page>/<pages> <lines>
//! <checksum of the whole text>`, and that many lines; the serial log has
//! the same pages as the screen and its codes. From the line `xe <device>
//! <revision>` on, the text is a recording for `opos-xe-model`: lines of
//! `<register> <value>`, both hex.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write;

pub const HEAD: &str = "opos-probe";
/// Bytes of a page: what a code of 97 modules a side holds, which a screen
/// of 768 lines shows with 7 pixels to a module.
pub const PAGE: usize = 666;
/// The longest line the kernel writes.
pub const LINE: usize = 60;

/// The checksum of Ethernet and PNG.
pub fn checksum(text: &[u8]) -> u32 {
    !text.iter().fold(!0u32, |sum, &byte| {
        (0..8).fold(sum ^ u32::from(byte), |s, _| s >> 1 ^ 0xEDB8_8320 & (s & 1).wrapping_neg())
    })
}

/// Cuts a text into pages. Every line has to be ASCII and at most [`LINE`]
/// characters.
pub fn pages(text: &str) -> Vec<String> {
    let head = HEAD.len() + " 999/999 99 01234567".len();
    let mut cut: Vec<(usize, String)> = Vec::new();
    for line in text.lines() {
        match cut.last_mut() {
            Some((lines, page)) if head + page.len() + 1 + line.len() <= PAGE => {
                *lines += 1;
                let _ = write!(page, "\n{line}");
            }
            _ => cut.push((1, format!("\n{line}"))),
        }
    }
    let (count, sum) = (cut.len(), checksum(text.trim_end().as_bytes()));
    cut.iter().enumerate().map(|(i, (lines, page))| format!("{HEAD} {}/{count} {lines} {sum:08X}{page}", i + 1)).collect()
}

/// Pages on their way back to a text, in any order and with anything between
/// them: a phone's notes, a serial log.
#[derive(Default)]
pub struct Pages {
    /// Checksum and number of pages, once one is known.
    of: Option<(u32, usize)>,
    pages: Vec<Option<String>>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Fault {
    /// Pages of two probes, or two that say different things.
    Mixed(usize),
    /// Pages not seen yet.
    Missing(Vec<usize>),
    /// All pages are there, but the text is not the one that was shown.
    Changed,
}

struct Head {
    page: usize,
    pages: usize,
    lines: usize,
    sum: u32,
}

/// `1/9 34 0A1B2C3D` behind the head's name.
fn head(line: &str) -> Option<Head> {
    let mut words = line.split_whitespace().skip_while(|w| *w != HEAD).skip(1);
    let (page, pages) = words.next()?.split_once('/')?;
    let lines = words.next()?.parse().ok()?;
    let head = Head { page: page.parse().ok()?, pages: pages.parse().ok()?, lines, sum: u32::from_str_radix(words.next()?, 16).ok()? };
    ((1..=head.pages).contains(&head.page) && head.pages < 1000).then_some(head)
}

impl Pages {
    /// Takes every whole page of `text`; how many there were.
    pub fn add(&mut self, text: &str) -> Result<usize, Fault> {
        let mut lines = text.lines().map(str::trim);
        let mut found = 0;
        while let Some(line) = lines.next() {
            let Some(head) = head(line) else { continue };
            let page: Vec<&str> = lines.clone().take(head.lines).collect();
            if page.len() < head.lines || page.iter().any(|l| l.contains(HEAD)) {
                continue; // cut off
            }
            if *self.of.get_or_insert((head.sum, head.pages)) != (head.sum, head.pages) {
                return Err(Fault::Mixed(head.page));
            }
            self.pages.resize(head.pages, None);
            let (page, slot) = (page.join("\n"), &mut self.pages[head.page - 1]);
            if *slot.get_or_insert_with(|| page.clone()) != page {
                return Err(Fault::Mixed(head.page));
            }
            found += 1;
        }
        Ok(found)
    }

    /// The whole text, checked.
    pub fn text(&self) -> Result<String, Fault> {
        let missing: Vec<usize> = self.pages.iter().enumerate().filter(|(_, p)| p.is_none()).map(|(i, _)| i + 1).collect();
        let Some((sum, _)) = self.of.filter(|_| missing.is_empty()) else { return Err(Fault::Missing(missing)) };
        let text = self.pages.iter().flatten().map(String::as_str).collect::<Vec<_>>().join("\n");
        if checksum(text.as_bytes()) == sum { Ok(text) } else { Err(Fault::Changed) }
    }
}

/// The recording in a whole text; `None` if the PC has no chip the probe
/// knows.
pub fn recording(text: &str) -> Option<&str> {
    let start = if text.starts_with("xe ") { 0 } else { text.find("\nxe ")? + 1 };
    Some(&text[start..])
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn sample() -> String {
        let mut text = String::from("OpOS 0.7.0\npci 00:02.0 8086:4C8A 030000 04\nxe 4C8A 4\n");
        for i in 0..400u32 {
            let _ = writeln!(text, "{:X} {:08X}", 0x7_0000 + 4 * i, i.wrapping_mul(0x9E37_79B9));
        }
        text
    }

    #[test]
    fn the_checksum_is_the_common_one() {
        assert_eq!(checksum(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn pages_come_back_in_any_order_out_of_any_text() {
        let text = sample();
        let pages = pages(&text);
        assert!(pages.len() > 5);
        assert!(pages.iter().all(|p| p.len() <= PAGE && crate::qr::encode(p.as_bytes()).unwrap().size <= 97));
        let mut back = Pages::default();
        for (i, page) in pages.iter().enumerate().rev() {
            let noise = format!("[1.0] something\r\n{}\r\nand more\r\n", page.replace('\n', "\r\n"));
            assert_eq!(back.add(&noise), Ok(1));
            assert_eq!(back.text().is_ok(), i == 0);
        }
        assert_eq!(back.add(&pages[2]), Ok(1), "a page may come twice");
        assert_eq!(back.text().unwrap(), text.trim_end());
        assert!(recording(&text).unwrap().starts_with("xe 4C8A 4\n70000 00000000\n70004 9E3779B9\n"));
        assert_eq!(recording("no chip"), None);
    }

    #[test]
    fn what_is_missing_or_wrong_is_said() {
        let text = sample();
        let pages = pages(&text);
        let mut back = Pages::default();
        assert_eq!(back.text(), Err(Fault::Missing(vec![])));
        assert_eq!(back.add(&pages[1][..100]), Ok(0), "half a page is none");
        for page in &pages[2..] {
            assert_eq!(back.add(page), Ok(1));
        }
        assert_eq!(back.text(), Err(Fault::Missing(vec![1, 2])));
        let wrong = pages[3].replacen("70", "71", 1);
        assert_eq!(back.add(&wrong), Err(Fault::Mixed(4)));
        assert_eq!(back.add("opos-probe 1/2 1 00000000\nx"), Err(Fault::Mixed(1)));
        let mut other = Pages::default();
        assert_eq!(other.add("opos-probe 1/1 1 00000000\nx"), Ok(1));
        assert_eq!(other.text(), Err(Fault::Changed));
    }
}
