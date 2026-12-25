//! FormatMessage's formatting: the inserts and escapes of a message, and
//! its line breaks.
//!
//! Measured on Windows 11 (k32fmt.c):
//!
//! * `%n` with or without `!format!` is an insert, with one or two digits.
//!   The format is printf's without floating point (`%1!f!` prints `f`);
//!   `*` takes the width from the insert's own number and the value from
//!   the next that no insert or `*` has reached yet. In a `va_list` such a
//!   value does not count as an insert; in an array it still does.
//! * `%0` ends the message, `%n`, `%t`, `%r` and `%b` are a line break, tab,
//!   return and blank, `%` before anything else is dropped, and at the end
//!   of the message, or before a format without its second `!`, it is an
//!   error. When inserts are ignored those, `%%` and `%.` stay as written.
//! * Line breaks of the message come out as CR LF, or as a blank with a
//!   maximum width (0xFF: only that). Lines are broken as soon as they reach
//!   the width: at the last blank, dropping the blanks there, else right
//!   where they are. An insert is not broken, `%t` moves on to the next
//!   multiple of 8 and one more.

use crate::error::ERROR_INVALID_PARAMETER;
use alloc::vec::Vec;
use opos_rtl::fmt::{self, Convert, Options, Sink, SliceArgs};

const PERCENT: u16 = b'%' as u16;
const BANG: u16 = b'!' as u16;
const CR: u16 = b'\r' as u16;
const LF: u16 = b'\n' as u16;
const TAB: u16 = b'\t' as u16;
const BLANK: u16 = b' ' as u16;
/// FORMAT_MESSAGE_MAX_WIDTH_MASK: no line breaks but the `%n`.
const ONE_LINE: usize = 0xFF;

/// A message's inserts.
pub struct Inserts {
    at: *const u64,
    /// An array (else a va_list).
    array: bool,
    /// How far the array was read.
    reached: usize,
    /// What was read from the va_list as inserts 1, 2, ...
    read: Vec<u64>,
    /// Whether strings and characters are ANSI unless a format says.
    narrow: bool,
}

impl Inserts {
    /// # Safety
    /// `at` is null or has the inserts the message uses, 8 bytes each,
    /// strings NUL-terminated.
    pub unsafe fn new(at: *const u64, array: bool, narrow: bool) -> Inserts {
        Inserts { at, array, reached: 0, read: Vec::new(), narrow }
    }

    /// The next value that was not read yet.
    fn next(&mut self) -> u64 {
        if self.array {
            return self.get(self.reached + 1);
        }
        // SAFETY: `new`'s contract.
        unsafe {
            let v = self.at.read_unaligned();
            self.at = self.at.add(1);
            v
        }
    }

    /// Insert `n` (from 1).
    fn get(&mut self, n: usize) -> u64 {
        if self.array {
            self.reached = self.reached.max(n);
            // SAFETY: `new`'s contract.
            return unsafe { self.at.add(n - 1).read_unaligned() };
        }
        while self.read.len() < n {
            let v = self.next();
            self.read.push(v);
        }
        self.read[n - 1]
    }

    /// Insert `n` as `format` (what stands between the `!`) prints it.
    fn print(&mut self, n: usize, format: &[u16]) -> Result<Vec<u16>, u32> {
        if self.at.is_null() {
            return Err(ERROR_INVALID_PARAMETER);
        }
        let mut args = Vec::from([self.get(n)]);
        for _ in format.iter().filter(|&&c| c == u16::from(b'*')) {
            args.push(self.next());
        }
        if let Some(rest) = not_an_integer(format) {
            return Ok(rest.to_vec());
        }
        let mut text = Text(Vec::new());
        if !format.is_empty() {
            let f = self.printf_format(format);
            // SAFETY: a NUL-terminated format, whose arguments are as many
            // as it has `*` and one; the caller vouches for the strings.
            unsafe { fmt::format(&mut text, f.as_ptr(), &mut SliceArgs { args: &args, at: 0 }, &Options::UCRT, &Ansi) }.map_err(|_| ERROR_INVALID_PARAMETER)?;
        }
        Ok(text.0)
    }

    /// The format for the wide printf: `s` and `c` without a size get the
    /// function's own, `S` and `C` the other.
    fn printf_format(&self, format: &[u16]) -> Vec<u16> {
        let mut f = Vec::from([PERCENT]);
        for (i, &c) in format.iter().enumerate() {
            let sized = i > 0 && [b'h', b'l', b'w'].contains(&(format[i - 1] as u8));
            match c as u8 {
                b's' | b'c' | b'S' | b'C' if c < 0x80 => {
                    let own = c >= u16::from(b'a');
                    if !sized {
                        f.push(u16::from(if self.narrow == own { b'h' } else { b'l' }));
                    }
                    f.push(c | 0x20);
                }
                _ => f.push(c),
            }
        }
        f.push(0);
        f
    }
}

/// From its letter on, a format that asks for what is not supported: a
/// floating-point number, or `n`.
fn not_an_integer(format: &[u16]) -> Option<&[u16]> {
    let at = format.iter().position(|&c| !(c < 0x80 && b"-+ #0123456789.*hlwIzjtL".contains(&(c as u8))))?;
    (format[at] < 0x80 && b"eEfFgGaAn".contains(&(format[at] as u8))).then_some(&format[at..])
}

struct Text(Vec<u16>);

impl Sink<u16> for Text {
    fn write(&mut self, units: &[u16]) -> bool {
        self.0.extend_from_slice(units);
        true
    }
}

/// Characters to and from the ANSI code page (one byte each).
struct Ansi;

impl Convert for Ansi {
    fn wide_to_narrow(&self, c: u16, out: &mut [u8; 8]) -> Option<usize> {
        let b = crate::nls::to_ansi(&[c]);
        out.get_mut(..b.len())?.copy_from_slice(&b);
        Some(b.len())
    }

    fn narrow_to_wide(&self, bytes: &[u8]) -> Option<(usize, u16)> {
        crate::nls::from_ansi(bytes.get(..1)?).first().map(|&c| (1, c))
    }
}

/// The message as it is written, with its line breaks.
struct Lines {
    out: Vec<u16>,
    /// 0: the message's own lines.
    width: usize,
    column: usize,
    start: usize,
    /// The last blank of the line, in `out`.
    blank: Option<usize>,
}

impl Lines {
    fn new(width: usize) -> Lines {
        Lines { out: Vec::new(), width, column: 0, start: 0, blank: None }
    }

    fn new_line(&mut self) {
        self.out.extend([CR, LF]);
        self.begin();
    }

    fn begin(&mut self) {
        self.start = self.out.len();
        self.column = 0;
        self.blank = None;
    }

    /// A line break in the message's text.
    fn soft_break(&mut self) {
        if self.width == 0 { self.new_line() } else { self.blank(BLANK, 1) }
    }

    fn blank(&mut self, c: u16, columns: usize) {
        self.blank = Some(self.out.len());
        self.put(&[c], columns);
    }

    fn put_char(&mut self, c: u16) {
        if c == BLANK { self.blank(c, 1) } else { self.put(&[c], 1) }
    }

    /// Adds what is not broken, `columns` wide.
    fn put(&mut self, units: &[u16], columns: usize) {
        self.out.extend_from_slice(units);
        self.column += columns;
        if matches!(self.width, 0 | ONE_LINE) || self.column < self.width {
            return;
        }
        let Some(blank) = self.blank else { return self.new_line() };
        let rest = self.out.split_off(blank + 1);
        self.out.truncate(blank);
        while self.out.len() > self.start && matches!(self.out.last(), Some(&(BLANK | TAB))) {
            self.out.pop();
        }
        self.new_line();
        self.column = rest.len();
        self.out.extend(rest);
    }

    fn tab(&mut self) {
        self.blank(TAB, 9 - self.column % 8);
    }

    fn carriage_return(&mut self) {
        self.out.push(CR);
        self.begin();
    }
}

/// The insert a message has after a `%`: its number, its format if it has
/// one, and its length.
fn insert(s: &[u16]) -> Result<Option<(usize, Option<&[u16]>, usize)>, u32> {
    let digits = s.iter().take(2).take_while(|&&c| (0x30..=0x39).contains(&c)).count();
    if digits == 0 {
        return Ok(None);
    }
    let n = s[..digits].iter().fold(0, |n, &c| n * 10 + usize::from(c - 0x30));
    if s.get(digits) != Some(&BANG) {
        return Ok(Some((n, None, digits)));
    }
    let format = &s[digits + 1..];
    let end = format.iter().position(|&c| c == BANG).ok_or(ERROR_INVALID_PARAMETER)?;
    Ok(Some((n, Some(&format[..end]), digits + end + 2)))
}

/// The message `text` with its inserts (None: they stay as written), its
/// lines at most `width` long (0: as they are).
pub fn message(text: &[u16], mut inserts: Option<Inserts>, width: u8) -> Result<Vec<u16>, u32> {
    let mut lines = Lines::new(usize::from(width));
    let mut i = 0;
    while let Some(&c) = text.get(i) {
        i += 1;
        match c {
            PERCENT => {}
            CR | LF => {
                if c == CR && text.get(i) == Some(&LF) {
                    i += 1;
                }
                lines.soft_break();
                continue;
            }
            _ => {
                lines.put_char(c);
                continue;
            }
        }
        let after = &text[i..];
        let &c = after.first().ok_or(ERROR_INVALID_PARAMETER)?;
        if c == u16::from(b'0') {
            break;
        }
        if let Some((n, format, length)) = insert(after)? {
            match &mut inserts {
                Some(inserts) => {
                    let s = inserts.print(n, format.unwrap_or(&[u16::from(b's')]))?;
                    lines.put(&s, s.len());
                }
                None => text[i - 1..i + length].iter().for_each(|&c| lines.put_char(c)),
            }
            i += length;
            continue;
        }
        i += 1;
        match u8::try_from(c) {
            Ok(b'n') => lines.new_line(),
            Ok(b't') => lines.tab(),
            Ok(b'r') => lines.carriage_return(),
            Ok(b'b') => lines.blank(BLANK, 1),
            _ => {
                if inserts.is_none() {
                    lines.put_char(PERCENT);
                }
                lines.put_char(c);
            }
        }
    }
    Ok(lines.out)
}
