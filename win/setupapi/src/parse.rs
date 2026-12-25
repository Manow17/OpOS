//! The text of an INF file: sections of lines, a line being an optional key
//! and values between commas.
//!
//! Measured on Windows: `;` begins a comment; a backslash at a line's end
//! joins the next one to it; quotes keep blanks, commas and semicolons, and
//! `""` in them is a quote; sections of the same name are one; behind the
//! `]` anything may stand; `%name%` is a string of the `Strings` section,
//! `%%` a percent sign, an unknown name stays as it is, and in `Strings`
//! itself nothing is replaced.

use crate::sys::language;
use alloc::vec::Vec;
use opos_shelltext::{from_ansi, same, utf16};

const ERROR_EXPECTED_SECTION_NAME: u32 = 0xE000_0000;
const ERROR_BAD_SECTION_NAME_LINE: u32 = 0xE000_0001;
const ERROR_GENERAL_SYNTAX: u32 = 0xE000_0003;

#[derive(Default)]
pub struct Line {
    key: Option<Vec<u16>>,
    values: Vec<Vec<u16>>,
}

pub struct Section {
    name: Vec<u16>,
    pub lines: Vec<Line>,
}

pub struct Inf {
    pub sections: Vec<Section>,
}

impl Line {
    /// The key is field 0, and so is a value that stands alone.
    pub fn field(&self, i: usize) -> Option<&[u16]> {
        match (i, &self.key, self.values.as_slice()) {
            (0, Some(key), _) => Some(key),
            (0, None, [alone]) => Some(alone),
            (0, None, _) => None,
            _ => self.values.get(i - 1).map(Vec::as_slice),
        }
    }

    pub fn values(&self) -> &[Vec<u16>] {
        &self.values
    }
}

impl Inf {
    /// The index of a section.
    pub fn section(&self, name: &[u16]) -> Option<usize> {
        self.sections.iter().position(|s| same(&s.name, name))
    }

    /// The first line of a section with a key, or the first at all, from
    /// line `from` on.
    pub fn line(&self, section: usize, key: Option<&[u16]>, from: usize) -> Option<usize> {
        let lines = &self.sections.get(section)?.lines;
        let fits = |line: &Line| key.is_none_or(|key| line.field(0).is_some_and(|own| same(own, key)));
        (from..lines.len()).find(|&i| fits(&lines[i]))
    }

    /// The first value behind a key.
    pub fn value(&self, section: &str, key: &str) -> Option<&[u16]> {
        let section = self.section(&utf16(section))?;
        self.sections[section].lines[self.line(section, Some(&utf16(key)), 0)?].field(1)
    }
}

/// The characters of a file: UTF-16 with a mark or that looks like it, or
/// else the ANSI code page.
fn decode(bytes: &[u8]) -> Vec<u16> {
    let (marked, wide) = match bytes {
        [0xFF, 0xFE, ..] => (true, true),
        [first, 0, ..] => (false, *first != 0),
        _ => (false, false),
    };
    if !wide {
        return from_ansi(bytes);
    }
    let bytes = if marked { &bytes[2..] } else { bytes };
    bytes.chunks_exact(2).map(|unit| u16::from_le_bytes([unit[0], unit[1]])).collect()
}

/// Reads the text from its start to its end.
struct Reader<'a> {
    rest: &'a [u16],
    /// The current line, from 1.
    number: u32,
}

const fn unit(c: u8) -> u16 {
    c as u16
}
const NEW_LINE: u16 = unit(b'\n');
const QUOTE: u16 = unit(b'"');
const COMMENT: u16 = unit(b';');
const PERCENT: u16 = unit(b'%');

fn is_blank(c: u16) -> bool {
    [b' ', b'\t', b'\r'].map(u16::from).contains(&c)
}

/// A value under way.
#[derive(Default)]
struct Value {
    text: Vec<u16>,
    /// How much of it stays: blanks behind it do not.
    kept: usize,
}

impl Value {
    fn push(&mut self, c: u16) {
        self.text.push(c);
        self.kept = self.text.len();
    }
    /// A blank counts only between two others.
    fn blank(&mut self, c: u16) {
        if self.kept > 0 {
            self.text.push(c);
        }
    }
    fn end(&mut self) -> Vec<u16> {
        self.text.truncate(core::mem::take(&mut self.kept));
        core::mem::take(&mut self.text)
    }
}

impl Reader<'_> {
    fn next(&mut self) -> Option<u16> {
        let (&c, rest) = self.rest.split_first()?;
        self.rest = rest;
        self.number += u32::from(c == NEW_LINE);
        Some(c)
    }

    /// Goes to the end of the line, not over it.
    fn skip_line(&mut self) {
        let end = self.rest.iter().position(|&c| c == NEW_LINE).unwrap_or(self.rest.len());
        self.rest = &self.rest[end..];
    }

    fn skip_blanks(&mut self) {
        let end = self.rest.iter().position(|&c| !is_blank(c)).unwrap_or(self.rest.len());
        self.rest = &self.rest[end..];
    }

    /// Whether nothing but blanks and a comment follows on this line.
    fn at_end(&self) -> bool {
        self.rest.iter().find(|&&c| !is_blank(c)).is_none_or(|&c| c == NEW_LINE || c == COMMENT)
    }

    /// What stands in quotes, up to the closing one or the line's end.
    fn quoted(&mut self, value: &mut Value) {
        while self.rest.first().is_some_and(|&c| c != NEW_LINE) {
            match self.next() {
                Some(QUOTE) if self.rest.first() == Some(&QUOTE) => {
                    self.next();
                    value.push(QUOTE);
                }
                Some(QUOTE) | None => return,
                Some(c) => value.push(c),
            }
        }
    }

    /// The section's name behind a `[`.
    fn name(&mut self) -> Result<Vec<u16>, u32> {
        let end = self.rest.iter().position(|&c| c == unit(b']') || c == NEW_LINE);
        let end = end.filter(|&end| self.rest[end] != NEW_LINE).ok_or(ERROR_BAD_SECTION_NAME_LINE)?;
        let name = self.rest[..end].to_vec();
        self.skip_line();
        Ok(name)
    }

    fn line(&mut self) -> Line {
        let (mut line, mut value) = (Line::default(), Value::default());
        while let Some(&c) = self.rest.first().filter(|&&c| c != NEW_LINE) {
            self.next();
            match c {
                COMMENT => {
                    self.skip_line();
                    break;
                }
                QUOTE => self.quoted(&mut value),
                c if is_blank(c) => value.blank(c),
                c if c == unit(b',') => line.values.push(value.end()),
                c if c == unit(b'=') && line.key.is_none() && line.values.is_empty() => line.key = Some(value.end()),
                c if c == unit(b'\\') && self.at_end() => {
                    self.skip_line();
                    self.next();
                    self.skip_blanks();
                }
                c => value.push(c),
            }
        }
        line.values.push(value.end());
        line
    }
}

/// The file's sections, or an error and its line, from 1 (0 for none).
pub fn parse(bytes: &[u8]) -> Result<Inf, (u32, u32)> {
    /// Ctrl+Z ends a text.
    const END: u16 = 0x1A;
    let text = decode(bytes);
    let end = text.iter().position(|&c| c == END).unwrap_or(text.len());
    let mut reader = Reader { rest: &text[..end], number: 1 };
    let mut inf = Inf { sections: Vec::new() };
    let mut current = None;
    loop {
        reader.skip_blanks();
        let Some(&c) = reader.rest.first() else { break };
        if c == NEW_LINE {
            reader.next();
        } else if c == COMMENT {
            reader.skip_line();
        } else if c == unit(b'[') {
            reader.next();
            let name = reader.name().map_err(|e| (e, reader.number))?;
            current = inf.section(&name).or_else(|| {
                inf.sections.push(Section { name, lines: Vec::new() });
                Some(inf.sections.len() - 1)
            });
        } else {
            let section = current.ok_or((ERROR_EXPECTED_SECTION_NAME, reader.number))?;
            inf.sections[section].lines.push(reader.line());
        }
    }
    if inf.sections.is_empty() {
        return Err((ERROR_GENERAL_SYNTAX, 0));
    }
    replace(&mut inf);
    Ok(inf)
}

/// Puts the strings in the place of their names.
fn replace(inf: &mut Inf) {
    let own = alloc::format!("Strings.{:04x}", language());
    // The user's language comes before the common strings.
    let names = [utf16(&own), utf16("Strings")];
    let mut strings: Vec<(Vec<u16>, Vec<u16>)> = Vec::new();
    for section in names.iter().filter_map(|name| inf.section(name)) {
        let lines = inf.sections[section].lines.iter();
        strings.extend(lines.filter_map(|l| Some((l.field(0)?.to_vec(), l.field(1)?.to_vec()))));
    }
    // In whatever language.
    let is_strings = |name: &[u16]| name.split(|&c| c == unit(b'.')).next().is_some_and(|start| same(start, &names[1]));
    for line in inf.sections.iter_mut().filter(|s| !is_strings(&s.name)).flat_map(|s| &mut s.lines) {
        line.key.iter_mut().chain(&mut line.values).for_each(|text| *text = expand(text, &strings));
    }
}

fn expand(text: &[u16], strings: &[(Vec<u16>, Vec<u16>)]) -> Vec<u16> {
    let mut new = Vec::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.iter().position(|&c| c == PERCENT) {
        let Some(length) = rest[start + 1..].iter().position(|&c| c == PERCENT) else { break };
        let (whole, name) = (&rest[start..start + length + 2], &rest[start + 1..start + 1 + length]);
        new.extend_from_slice(&rest[..start]);
        match strings.iter().find(|s| same(&s.0, name)) {
            _ if name.is_empty() => new.push(PERCENT),
            Some(string) => new.extend_from_slice(&string.1),
            None => new.extend_from_slice(whole),
        }
        rest = &rest[start + length + 2..];
    }
    new.extend_from_slice(rest);
    new
}
