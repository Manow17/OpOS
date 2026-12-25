//! The text of an INI file: finding and changing its sections and entries,
//! leaving everything else as it stands.
//!
//! Measured on Windows 11 (k32ini.c): lines end in CR LF, LF or CR. A
//! section's name goes from `[` to `]` or the end of the line; only the first
//! section of a name counts. Names are compared without case and without the
//! blanks around them; a line without `=`, or that begins with `;`, is no
//! entry. A value loses the blanks around it and then one pair of quotes. A
//! new entry comes after the section's last one, or in the last section at the
//! end of the file. A file that begins with FF FE is UTF-16, others are in the
//! ANSI code page.

use crate::nls::{from_ansi, to_ansi};
use alloc::vec::Vec;
use core::ops::Range;

const CR: u16 = b'\r' as u16;
const LF: u16 = b'\n' as u16;
const EQUALS: u16 = b'=' as u16;
const UTF16_MARK: [u8; 2] = [0xFF, 0xFE];

pub struct Ini {
    text: Vec<u16>,
    utf16: bool,
}

/// A line: what it says, and where the next one begins.
struct Line {
    content: Range<usize>,
    next: usize,
}

enum Kind<'a> {
    Section(&'a [u16]),
    Entry(&'a [u16], &'a [u16]),
    /// A comment, a blank line, or anything else.
    Other,
}

fn is_blank(c: u16) -> bool {
    c == u16::from(b' ') || c == u16::from(b'\t')
}

pub fn trim(s: &[u16]) -> &[u16] {
    let start = s.iter().position(|&c| !is_blank(c)).unwrap_or(s.len());
    let end = s.iter().rposition(|&c| !is_blank(c)).map_or(start, |i| i + 1);
    &s[start..end]
}

fn same(a: &[u16], b: &[u16]) -> bool {
    let upper = |&c: &u16| opos_rtl::nls::upper(c);
    trim(a).iter().map(upper).eq(trim(b).iter().map(upper))
}

/// `s` without the quotes around it.
fn unquoted(s: &[u16]) -> &[u16] {
    match s {
        [q @ (0x22 | 0x27), inner @ .., end] if q == end => inner,
        _ => s,
    }
}

fn kind(line: &[u16]) -> Kind<'_> {
    let line = trim(line);
    match line.first() {
        Some(0x5B) => Kind::Section(trim(line[1..].split(|&c| c == 0x5D).next().unwrap_or_default())),
        Some(0x3B) | None => Kind::Other,
        _ => match line.iter().position(|&c| c == EQUALS) {
            Some(i) => Kind::Entry(trim(&line[..i]), trim(&line[i + 1..])),
            None => Kind::Other,
        },
    }
}

impl Ini {
    pub fn from_bytes(bytes: &[u8]) -> Ini {
        match bytes.strip_prefix(&UTF16_MARK) {
            Some(b) => Ini { text: b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect(), utf16: true },
            None => Ini { text: from_ansi(bytes), utf16: false },
        }
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        if !self.utf16 {
            return to_ansi(&self.text);
        }
        UTF16_MARK.into_iter().chain(self.text.iter().flat_map(|c| c.to_le_bytes())).collect()
    }

    /// Ends the last line as writing the file does: with a line break if it has
    /// none, or without the line if that is blank.
    pub fn end_last_line(&mut self) {
        let Some(last) = self.lines().pop().filter(|l| l.next == l.content.end) else { return };
        if trim(&self.text[last.content.clone()]).is_empty() {
            self.text.truncate(last.content.start);
        } else {
            self.text.extend([CR, LF]);
        }
    }

    fn lines(&self) -> Vec<Line> {
        let mut lines = Vec::new();
        let mut start = 0;
        while start < self.text.len() {
            let end = self.text[start..].iter().position(|&c| c == CR || c == LF).map_or(self.text.len(), |i| start + i);
            let next = if self.text[end..].starts_with(&[CR, LF]) { end + 2 } else { (end + 1).min(self.text.len()) };
            lines.push(Line { content: start..end, next });
            start = next;
        }
        lines
    }

    fn kind(&self, line: &Line) -> Kind<'_> {
        kind(&self.text[line.content.clone()])
    }

    pub fn sections(&self) -> Vec<Vec<u16>> {
        let name = |l: &Line| if let Kind::Section(s) = self.kind(l) { Some(s.to_vec()) } else { None };
        self.lines().iter().filter_map(name).collect()
    }

    /// The lines of `section`, its header first, and whether another section
    /// follows.
    fn section(&self, section: &[u16]) -> Option<(Vec<Line>, bool)> {
        let mut lines = self.lines();
        let at = lines.iter().position(|l| matches!(self.kind(l), Kind::Section(s) if same(s, section)))?;
        lines.drain(..at);
        let end = lines.iter().skip(1).position(|l| matches!(self.kind(l), Kind::Section(_))).map(|i| i + 1);
        lines.truncate(end.unwrap_or(lines.len()));
        Some((lines, end.is_some()))
    }

    /// The names of the entries of `section`.
    pub fn keys(&self, section: &[u16]) -> Option<Vec<Vec<u16>>> {
        let name = |l: &Line| if let Kind::Entry(k, _) = self.kind(l) { Some(k.to_vec()) } else { None };
        Some(self.section(section)?.0.iter().filter_map(name).collect())
    }

    /// The lines of `section` that are neither blank nor comments; entries
    /// without the blanks around their name and value.
    pub fn section_lines(&self, section: &[u16]) -> Option<Vec<Vec<u16>>> {
        let (lines, _) = self.section(section)?;
        let said = |l: &Line| match self.kind(l) {
            Kind::Entry(k, v) => Some(entry(k, v)),
            _ => Some(trim(&self.text[l.content.clone()]).to_vec()).filter(|s| s.first().is_some_and(|&c| c != u16::from(b';'))),
        };
        Some(lines[1..].iter().filter_map(said).collect())
    }

    pub fn value(&self, section: &[u16], key: &[u16]) -> Option<Vec<u16>> {
        self.section(section)?.0.iter().find_map(|l| match self.kind(l) {
            Kind::Entry(k, v) if same(k, key) => Some(unquoted(v).to_vec()),
            _ => None,
        })
    }

    /// The last entry of a section's lines, or its header.
    fn last_entry<'a>(&self, lines: &'a [Line]) -> &'a Line {
        lines.iter().rev().find(|l| matches!(self.kind(l), Kind::Entry(..))).unwrap_or(&lines[0])
    }

    /// Puts `lines` where `range` is, each with a line break.
    fn replace(&mut self, range: Range<usize>, lines: &[&[u16]]) {
        let mut new = Vec::new();
        if range.start > 0 && ![CR, LF].contains(&self.text[range.start - 1]) {
            new.extend([CR, LF]);
        }
        for l in lines {
            new.extend_from_slice(l);
            new.extend([CR, LF]);
        }
        drop(self.text.splice(range, new));
    }

    /// Sets an entry, or with no value removes it.
    pub fn set(&mut self, section: &[u16], key: &[u16], value: Option<&[u16]>) {
        let Some((lines, followed)) = self.section(section) else {
            if let Some(v) = value {
                let end = self.text.len();
                self.replace(end..end, &[&header(section), &entry(trim(key), v)]);
            }
            return;
        };
        let old = lines.iter().find_map(|l| match self.kind(l) {
            Kind::Entry(k, _) if same(k, key) => Some((l, k.to_vec())),
            _ => None,
        });
        match (old, value) {
            (Some((l, name)), Some(v)) => {
                // The line keeps its line break, if it has one.
                let new = entry(&name, v);
                if l.next > l.content.end {
                    drop(self.text.splice(l.content.clone(), new));
                } else {
                    self.replace(l.content.clone(), &[&new]);
                }
            }
            (Some((l, _)), None) => {
                self.text.drain(l.content.start..l.next);
            }
            (None, Some(v)) => {
                let at = if followed { self.last_entry(&lines).next } else { self.text.len() };
                self.replace(at..at, &[&entry(trim(key), v)]);
            }
            (None, None) => {}
        }
    }

    /// Gives `section` the lines `new`, or with none removes it. What stands
    /// after its last entry stays.
    pub fn set_section(&mut self, section: &[u16], new: Option<&[Vec<u16>]>) {
        let old = self.section(section).map(|(lines, _)| lines[0].content.start..self.last_entry(&lines).next);
        let Some(new) = new else {
            if let Some(range) = old {
                self.text.drain(range);
            }
            return;
        };
        let header = header(section);
        let lines: Vec<&[u16]> = core::iter::once(&header[..]).chain(new.iter().map(|l| &l[..])).collect();
        self.replace(old.unwrap_or(self.text.len()..self.text.len()), &lines);
    }
}

fn header(section: &[u16]) -> Vec<u16> {
    [0x5B].iter().chain(trim(section)).chain(&[0x5D]).copied().collect()
}

fn entry(key: &[u16], value: &[u16]) -> Vec<u16> {
    key.iter().chain(&[EQUALS]).chain(value).copied().collect()
}
