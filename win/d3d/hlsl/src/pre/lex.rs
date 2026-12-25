//! Bytes into [`Piece`]s: tokens that still know how they were written.
//!
//! Bytes count as characters of their own (as Latin-1), so text that is not
//! valid UTF-8 goes through unharmed. A backslash at the end of a line joins
//! it with the next one before anything else sees it.

use crate::names::{Name, Names, kw};
use crate::report::{Got, Report, Span};
use crate::token::{Punct, Suffix, Tok};
use alloc::borrow::Cow;
use alloc::string::String;
use alloc::vec::Vec;

/// A token as it was written.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Piece {
    pub at: Span,
    pub tok: Tok,
    /// The spelling; of punctuation it is empty.
    pub text: Name,
    /// A blank stood before it.
    pub space: bool,
}

/// The end of a line. Empty lines after it belong to it.
pub const LINE_END: Tok = Tok::Punct(Punct::Other('\n'));
/// A whole number that 32 bits cannot hold. No character of a source is above 0xFF.
pub const BIG: Tok = Tok::Punct(Punct::Other('\u{E002}'));

const ARROW: Punct = Punct::Other('\u{E003}');
const DOTS: Punct = Punct::Other('\u{E004}');

/// The longer ones stand first.
const WRITTEN: [(&str, Punct); 52] = [
    ("<<=", Punct::ShiftLeftEqual), (">>=", Punct::ShiftRightEqual), ("...", DOTS),
    ("->", ARROW), ("::", Punct::DoubleColon), ("++", Punct::PlusPlus), ("--", Punct::MinusMinus), ("&&", Punct::AndAnd), ("||", Punct::OrOr),
    ("<=", Punct::LessEqual), (">=", Punct::GreaterEqual), ("==", Punct::EqualEqual), ("!=", Punct::NotEqual), ("<<", Punct::ShiftLeft), (">>", Punct::ShiftRight),
    ("+=", Punct::PlusEqual), ("-=", Punct::MinusEqual), ("*=", Punct::StarEqual), ("/=", Punct::SlashEqual), ("%=", Punct::PercentEqual),
    ("&=", Punct::AndEqual), ("|=", Punct::OrEqual), ("^=", Punct::CaretEqual), ("##", Punct::HashHash), ("#@", Punct::HashAt),
    ("(", Punct::OpenParen), (")", Punct::CloseParen), ("{", Punct::OpenBrace), ("}", Punct::CloseBrace), ("[", Punct::OpenSquare), ("]", Punct::CloseSquare),
    (";", Punct::Semicolon), (",", Punct::Comma), (":", Punct::Colon), (".", Punct::Dot), ("?", Punct::Question),
    ("+", Punct::Plus), ("-", Punct::Minus), ("*", Punct::Star), ("/", Punct::Slash), ("%", Punct::Percent), ("!", Punct::Not), ("~", Punct::Tilde),
    ("&", Punct::And), ("|", Punct::Or), ("^", Punct::Caret), ("<", Punct::Less), (">", Punct::Greater), ("=", Punct::Equal), ("#", Punct::Hash),
    ("\\", Punct::Other('\\')), ("'", Punct::Other('\'')),
];

/// A punctuation mark as it is written.
pub fn write_punct(p: Punct, out: &mut String) {
    match WRITTEN.iter().find(|w| w.1 == p) {
        Some((text, _)) => out.push_str(text),
        None => {
            if let Punct::Other(c) = p {
                out.push(c);
            }
        }
    }
}

impl Piece {
    pub fn write(&self, names: &Names, out: &mut String) {
        match self.tok {
            Tok::Punct(p) if self.text == kw::EMPTY => write_punct(p, out),
            _ => out.push_str(names.str(self.text)),
        }
    }

    pub fn is(&self, p: Punct) -> bool {
        self.tok == Tok::Punct(p)
    }

    /// Nothing more comes in this line.
    pub fn ends(&self) -> bool {
        self.tok == LINE_END || self.tok == Tok::End
    }
}

/// From one place to another. Of what goes over more than one line fxc shows
/// the first character only.
pub fn reach(from: Span, to: Span) -> Span {
    if (from.file, from.line) == (to.file, to.line) { Span { last: from.last.max(to.last), ..from } } else { Span { last: from.first, ..from } }
}

fn is_blank(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\r' | 0x0B | 0x0C)
}

fn is_word(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// The character after a backslash, and those that belong to it.
fn escape(of: &mut core::iter::Peekable<core::str::Chars>) -> char {
    let Some(c) = of.next() else { return '\\' };
    let mut digits = |first: u32, radix: u32, most: u32| {
        let mut n = first;
        for _ in 0..most {
            let Some(d) = of.peek().and_then(|c| c.to_digit(radix)) else { break };
            n = n * radix + d;
            of.next();
        }
        char::from(n as u8)
    };
    match c {
        'n' => '\n',
        't' => '\t',
        'r' => '\r',
        'a' => '\x07',
        'b' => '\x08',
        'f' => '\x0C',
        'v' => '\x0B',
        'x' => digits(0, 16, 2),
        '0'..='7' => digits(c.to_digit(8).unwrap_or(0), 8, 2),
        c => c,
    }
}

/// What stands between quotation marks, without its backslashes.
pub fn unescaped(text: &str) -> String {
    let (mut out, mut from) = (String::new(), text.chars().peekable());
    while let Some(c) = from.next() {
        out.push(if c == '\\' { escape(&mut from) } else { c });
    }
    out
}

pub struct Lexer<'a> {
    bytes: Cow<'a, [u8]>,
    pos: usize,
    pub line: u32,
    column: u32,
    pub file: u16,
    /// The column after the last token; the end of a line counts as standing there.
    after: u32,
    /// Nothing of this line has been read.
    pub fresh: bool,
    /// The text of tokens put together: no comments, no lines.
    bare: bool,
}

/// To come back to, within a line.
struct Spot(usize, u32, u32);

impl<'a> Lexer<'a> {
    pub fn new(bytes: Cow<'a, [u8]>, file: u16) -> Lexer<'a> {
        Lexer { bytes, pos: 0, line: 1, column: 1, file, after: 1, fresh: true, bare: false }
    }

    // ---- Characters ----

    /// How long the joint of two lines is that comes next. To fxc it is a blank.
    fn joint(&self) -> usize {
        match self.bytes.get(self.pos..) {
            Some([b'\\', b'\n', ..]) => 2,
            Some([b'\\', b'\r', b'\n', ..]) => 3,
            _ => 0,
        }
    }

    fn now(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    /// The character `n` behind the one that comes next.
    fn ahead(&self, n: usize) -> Option<u8> {
        self.bytes.get(self.pos + n).copied()
    }

    fn step(&mut self) {
        if self.now() == Some(b'\n') {
            (self.line, self.column) = (self.line.wrapping_add(1), 1);
        } else {
            self.column = self.column.saturating_add(1);
        }
        self.pos += 1;
    }

    fn take(&mut self, out: &mut String) {
        if let Some(c) = self.now() {
            out.push(char::from(c));
            self.step();
        }
    }

    fn take_while(&mut self, out: &mut String, fits: fn(u8) -> bool) {
        while self.now().is_some_and(fits) {
            self.take(out);
        }
    }

    /// The character that comes next.
    pub fn here(&self) -> Span {
        self.place(self.column)
    }

    fn place(&self, column: u32) -> Span {
        let column = column.min(u32::from(u16::MAX)) as u16;
        Span { line: self.line, file: self.file, first: column, last: column }
    }

    /// From `start` to the character before this one.
    fn since(&self, start: Span) -> Span {
        let last = self.column.saturating_sub(1).min(u32::from(u16::MAX)) as u16;
        if self.line == start.line && last > start.first { Span { last, ..start } } else { start }
    }

    fn spot(&self) -> Spot {
        Spot(self.pos, self.line, self.column)
    }

    fn back(&mut self, to: Spot) {
        (self.pos, self.line, self.column) = (to.0, to.1, to.2);
    }

    // ---- Blanks and comments ----

    /// Over blanks and comments, over ends of lines only with `lines`. Whether there were any.
    fn blanks(&mut self, lines: bool, report: &mut Report) -> Got<bool> {
        let from = self.pos;
        while let Some(c) = self.now() {
            match c {
                b'\n' if !lines => break,
                b'\n' => self.step(),
                c if is_blank(c) => self.step(),
                _ if self.joint() > 0 => {
                    for _ in 0..self.joint() {
                        self.step();
                    }
                }
                b'/' if !self.bare && self.ahead(1) == Some(b'/') => {
                    while self.now().is_some_and(|c| c != b'\n') {
                        for _ in 0..self.joint().max(1) {
                            self.step();
                        }
                    }
                }
                b'/' if !self.bare && self.ahead(1) == Some(b'*') => self.comment(report)?,
                _ => break,
            }
        }
        Ok(self.pos != from)
    }

    fn comment(&mut self, report: &mut Report) -> Got<()> {
        self.step();
        self.step();
        while let Some(c) = self.now() {
            self.step();
            if c == b'*' && self.now() == Some(b'/') {
                self.step();
                return Ok(());
            }
        }
        let at = self.place(self.after);
        report.fault(at, 1001, format_args!("comment continues past end of file"));
        Ok(())
    }

    // ---- Tokens ----

    pub fn next(&mut self, names: &mut Names, report: &mut Report) -> Got<Piece> {
        let space = self.blanks(false, report)?;
        let start = self.here();
        self.fresh = false;
        let Some(c) = self.now() else {
            return Ok(Piece { at: start, tok: Tok::End, text: kw::EMPTY, space });
        };
        let mut text = String::new();
        let tok = match c {
            b'\n' => {
                let at = self.place(self.after);
                self.step();
                self.blanks(true, report)?;
                self.fresh = true;
                return Ok(Piece { at, tok: LINE_END, text: kw::EMPTY, space });
            }
            b'"' => {
                self.quoted(&mut text, report)?;
                let inner = text.get(1..text.len() - 1).unwrap_or("");
                Tok::Text(names.of(&unescaped(inner)))
            }
            b'\'' => match self.character(&mut text) {
                Some(tok) => tok,
                None => self.punct(),
            },
            b'0'..=b'9' => self.number(&mut text),
            b'.' if self.ahead(1).is_some_and(|c| c.is_ascii_digit()) => self.float(&mut text),
            c if is_word(c) => {
                self.take_while(&mut text, is_word);
                Tok::Name(names.of(&text))
            }
            _ => self.punct(),
        };
        self.after = self.column;
        Ok(Piece { at: self.since(start), tok, text: names.of(&text), space })
    }

    fn punct(&mut self) -> Tok {
        let three = [self.ahead(0), self.ahead(1), self.ahead(2)];
        let fits = |text: &str| text.bytes().zip(three).all(|(a, b)| Some(a) == b);
        let (length, punct) = match WRITTEN.iter().find(|w| fits(w.0)) {
            Some(&(text, p)) => (text.len(), p),
            None => (1, Punct::Other(char::from(three[0].unwrap_or(b' ')))),
        };
        for _ in 0..length {
            self.step();
        }
        Tok::Punct(punct)
    }

    fn quoted(&mut self, text: &mut String, report: &mut Report) -> Got<()> {
        let start = self.here();
        self.take(text);
        loop {
            match self.now() {
                None => {
                    report.fault(start, 1006, format_args!("string continues past end of file"));
                    return Ok(());
                }
                Some(b'\n') => {
                    // The end of the line belongs to it, and is not counted.
                    text.push('\n');
                    (self.pos, self.column) = (self.pos + 1, self.column.saturating_add(1));
                    report.fault(start, 1005, format_args!("string continues past end of line"));
                    return Ok(());
                }
                Some(b'"') => {
                    self.take(text);
                    return Ok(());
                }
                Some(b'\\') => {
                    for _ in 0..self.joint().max(2) {
                        self.take(text);
                    }
                }
                Some(_) => self.take(text),
            }
        }
    }

    /// `'a'`, `'\n'`: one character, or the mark alone.
    fn character(&mut self, text: &mut String) -> Option<Tok> {
        let spot = self.spot();
        self.take(text);
        match self.now() {
            Some(b'\\') => {
                self.take(text);
                if self.now() == Some(b'x') {
                    self.take(text);
                    self.take_while(text, |c| c.is_ascii_hexdigit());
                } else if self.now().is_some_and(|c| (b'0'..=b'7').contains(&c)) {
                    self.take_while(text, |c| (b'0'..=b'7').contains(&c));
                } else if self.now().is_some_and(|c| c != b'\n') {
                    self.take(text);
                }
            }
            Some(c) if c != b'\'' && c != b'\n' => self.take(text),
            _ => {}
        }
        if self.now() != Some(b'\'') || text.len() < 2 {
            self.back(spot);
            text.clear();
            return None;
        }
        self.take(text);
        let value = text.get(1..text.len() - 1).map(unescaped).and_then(|t| t.chars().next()).unwrap_or('\0');
        Some(Tok::Int(value as u32, Suffix::Unsigned))
    }

    fn number(&mut self, text: &mut String) -> Tok {
        if self.now() == Some(b'0') && self.ahead(1) == Some(b'x') && self.ahead(2).is_some_and(|c| c.is_ascii_hexdigit()) {
            self.take(text);
            self.take(text);
            self.take_while(text, |c| c.is_ascii_hexdigit());
            return self.whole(text, 16);
        }
        // A number that begins with 0 is octal if it is whole: 08 is 0 and 8.
        let octal = self.now() == Some(b'0');
        let spot = self.spot();
        let most = if octal { 512 } else { usize::MAX };
        for _ in 0..most {
            if !self.now().is_some_and(|c| c.is_ascii_digit()) {
                break;
            }
            self.take(text);
        }
        if self.now() == Some(b'.') || self.exponent() {
            return self.float(text);
        }
        if octal && text.bytes().any(|c| c > b'7') {
            self.back(spot);
            text.clear();
            self.take_while(text, |c| (b'0'..=b'7').contains(&c));
        }
        let all_zero = text.bytes().all(|c| c == b'0');
        self.whole(text, if octal && !all_zero { 8 } else { 10 })
    }

    /// `text` holds the digits. fxc takes a hexadecimal or octal number as unsigned.
    fn whole(&mut self, text: &mut String, radix: u32) -> Tok {
        let digits = if radix == 16 { text.get(2..).unwrap_or("") } else { text.as_str() };
        let value = digits.chars().filter_map(|c| c.to_digit(radix)).try_fold(0u32, |n, d| n.checked_mul(radix)?.checked_add(d));
        let (mut unsigned, mut long) = (false, false);
        loop {
            match self.now() {
                Some(b'u' | b'U') if !unsigned => unsigned = true,
                Some(b'l' | b'L') if !long => long = true,
                _ => break,
            }
            self.take(text);
        }
        match value {
            Some(v) => Tok::Int(v, if unsigned || radix != 10 { Suffix::Unsigned } else { Suffix::None }),
            None => BIG,
        }
    }

    /// Whether an exponent comes.
    fn exponent(&self) -> bool {
        matches!(self.now(), Some(b'e' | b'E'))
            && match self.ahead(1) {
                Some(b'+' | b'-') => self.ahead(2).is_some_and(|c| c.is_ascii_digit()),
                c => c.is_some_and(|c| c.is_ascii_digit()),
            }
    }

    /// `text` holds the digits before the point.
    fn float(&mut self, text: &mut String) -> Tok {
        if self.now() == Some(b'.') {
            self.take(text);
            if let Some(v) = self.not_a_number(text) {
                return Tok::Float(v, self.float_suffix(text));
            }
            self.take_while(text, |c| c.is_ascii_digit());
        }
        if self.exponent() {
            self.take(text);
            self.take(text);
            self.take_while(text, |c| c.is_ascii_digit());
        }
        let bytes = text.as_bytes();
        let value = opos_rtl::num::parse_float(|i| bytes.get(i).copied().map_or(0, u32::from), false, b'.').value;
        Tok::Float(value, self.float_suffix(text))
    }

    /// `1.#INF` and its like, as Microsoft's C library writes them.
    fn not_a_number(&mut self, text: &mut String) -> Option<f64> {
        if text.as_str() != "1." || self.now() != Some(b'#') {
            return None;
        }
        let known = [("#INF", 0x7FF0_0000_0000_0000), ("#IND", 0xFFF8_0000_0000_0000), ("#QNAN", 0x7FFC_0000_0000_0000), ("#SNAN", 0x7FFC_0000_0000_0000u64)];
        let (word, bits) = known.into_iter().find(|(w, _)| w.bytes().enumerate().all(|(n, c)| self.ahead(n) == Some(c)))?;
        for _ in 0..word.len() {
            self.take(text);
        }
        Some(f64::from_bits(bits))
    }

    fn float_suffix(&mut self, text: &mut String) -> Suffix {
        let suffix = match self.now() {
            Some(b'f' | b'F') => Suffix::Float,
            Some(b'h' | b'H') => Suffix::Half,
            Some(b'l' | b'L') => Suffix::Double,
            _ => return Suffix::None,
        };
        self.take(text);
        suffix
    }

    // ---- The rest of a line ----

    /// What `#include` names: the name, and whether it stood in quotation
    /// marks. None: something else stands there.
    pub fn header(&mut self, report: &mut Report) -> Got<Option<(String, bool, Span)>> {
        self.blanks(false, report)?;
        let start = self.here();
        let close = match self.now() {
            Some(b'"') => b'"',
            Some(b'<') => b'>',
            _ => return Ok(None),
        };
        self.step();
        let mut name = Vec::new();
        loop {
            match self.now() {
                None => return Err(report.error(start, 1006, format_args!("string continues past end of file"))),
                Some(b'\n') => return Err(report.error(start, 1005, format_args!("string continues past end of line"))),
                Some(c) => {
                    self.step();
                    if c == close {
                        break;
                    }
                    name.push(c);
                }
            }
        }
        Ok(Some((String::from_utf8_lossy(&name).into_owned(), close == b'"', self.since(start))))
    }

    /// The rest of the line as it stands, for `#error`.
    pub fn rest(&mut self) -> String {
        let mut text = String::new();
        while self.now().is_some_and(is_blank) {
            self.step();
        }
        self.take_while(&mut text, |c| c != b'\n');
        text.truncate(text.trim_end().len());
        text
    }
}

/// The tokens of a text that was put together from others, all at one place.
pub fn again(text: &str, at: Span, names: &mut Names, report: &mut Report) -> Got<Vec<Piece>> {
    let bytes: Vec<u8> = text.chars().map(|c| c as u8).collect();
    let mut lexer = Lexer::new(Cow::Owned(bytes), at.file);
    lexer.bare = true;
    let mut out = Vec::new();
    loop {
        let p = lexer.next(names, report)?;
        if p.tok == Tok::End {
            return Ok(out);
        }
        out.push(Piece { at, ..p });
    }
}
