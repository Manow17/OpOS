//! Where things stand in the source, and what the compiler says about them,
//! in fxc's form: `file(line,first-last): error X3004: undeclared identifier 'x'`.
//!
//! Like fxc, the compiler ends with the first error (a few come in pairs):
//! functions give `Got<T>`, and `?` passes on [`Stop`], whose message is
//! written already. Only the parser goes on where fxc's does: after a
//! statement that it cannot read.

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::fmt::{Arguments, Write};

/// Characters of one line, counted from 1.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub struct Span {
    pub line: u32,
    pub file: u16, // of `Report::files`
    pub first: u16,
    pub last: u16,
}

impl Span {
    /// Its first character.
    pub fn start(self) -> Span {
        Span { last: self.first, ..self }
    }
}

/// An error is written: nothing goes on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Stop;
pub type Got<T> = Result<T, Stop>;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Treat {
    Error,
    Silent,
    Once,
}

/// No longer than this; what comes after is left out.
const LONGEST: usize = 1 << 20;

pub struct Report {
    pub files: Vec<String>,
    pub text: String,
    /// `D3DCOMPILE_WARNINGS_ARE_ERRORS`.
    pub strict: bool,
    /// `#pragma warning`: by number.
    pub treat: BTreeMap<u32, Treat>,
    said: BTreeSet<(Span, u32, String)>,
    failed: bool,
    /// The preprocessor found errors that do not end the work.
    faults: bool,
}

impl Report {
    pub fn new(strict: bool) -> Report {
        Report { files: Vec::new(), text: String::new(), strict, treat: BTreeMap::new(), said: BTreeSet::new(), failed: false, faults: false }
    }

    /// The number of a file's name.
    pub fn file(&mut self, name: &str) -> u16 {
        if let Some(n) = self.files.iter().position(|f| f == name) {
            return n as u16;
        }
        if self.files.len() < usize::from(u16::MAX) {
            self.files.push(name.into());
        }
        self.files.len() as u16 - 1
    }

    fn line(&mut self, at: Span, kind: &str, number: u32, words: Arguments) {
        if self.text.len() > LONGEST {
            return;
        }
        let file = self.files.get(usize::from(at.file)).map_or("", |f| f);
        let _ = write!(self.text, "{file}({},{}", at.line, at.first);
        if at.last > at.first {
            let _ = write!(self.text, "-{}", at.last);
        }
        // `#error` has no number.
        let _ = if number == 0 { writeln!(self.text, "): {kind}: {words}") } else { writeln!(self.text, "): {kind} X{number:04}: {words}") };
    }

    /// `return Err(report.error(at, 3004, format_args!("...")))`.
    pub fn error(&mut self, at: Span, number: u32, words: Arguments) -> Stop {
        self.failed = true;
        self.line(at, "error", number, words);
        Stop
    }

    /// An error of the preprocessor after which even the parser goes on.
    pub fn fault(&mut self, at: Span, number: u32, words: Arguments) {
        self.faults = true;
        self.line(at, "error", number, words);
    }

    /// An error of the whole source.
    pub fn plain(&mut self, number: u32, words: Arguments) -> Stop {
        self.failed = true;
        let _ = writeln!(self.text, "error X{number:04}: {words}");
        Stop
    }

    /// Each place says the same only once.
    pub fn warning(&mut self, at: Span, number: u32, words: Arguments) -> Got<()> {
        let treat = self.treat.get(&number).copied();
        let place = if treat == Some(Treat::Once) { (Span::default(), number, String::new()) } else { (at, number, words.to_string()) };
        if treat == Some(Treat::Silent) || !self.said.insert(place) {
            return Ok(());
        }
        if self.strict {
            self.line(at, "error", 3129, format_args!("warning treated as error"));
        }
        if self.strict || treat == Some(Treat::Error) {
            return Err(self.error(at, number, words));
        }
        self.line(at, "warning", number, words);
        Ok(())
    }

    /// The first warning of this number at a place.
    pub fn first(&mut self, at: Span, number: u32, words: Arguments) -> Got<()> {
        match self.said.range((at, number, String::new())..).next() {
            Some((a, n, _)) if (*a, *n) == (at, number) => Ok(()),
            _ => self.warning(at, number, words),
        }
    }

    pub fn failed(&self) -> bool {
        self.failed
    }

    /// Whether there was no error at all.
    pub fn good(&self) -> bool {
        !self.failed && !self.faults
    }
}
