//! The preprocessor, as fxc's: the source's bytes into the parser's tokens.
//!
//! * `lex.rs`: bytes to pieces; here: files, lines, directives; `cond.rs`:
//!   `#if` and what it asks; `macros.rs`: what names are replaced with;
//!   `print.rs`: the text that D3DPreprocess gives.
//!
//! An error in a directive does not end the work, as with fxc: the line is
//! left out, and more errors may follow. Text that cannot be read (`#error`,
//! a file that is missing, a string without its end) ends it.
//!
//! **Limits**: pieces that are read again and again ([`WORK`]), tokens given
//! ([`TOKENS`]), bytes read or put together ([`BYTES`]), files in files.

mod cond;
pub mod lex;
mod macros;
mod print;

pub use print::print;

use crate::Input;
use crate::names::{Name, Names, kw};
use crate::report::{Got, Report, Span, Stop, Treat};
use crate::token::{Punct, Suffix, Tok, Token};
use alloc::borrow::Cow;
use alloc::collections::BTreeMap;
use alloc::format;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use cond::Cond;
use core::fmt::Arguments;
use lex::{LINE_END, Lexer, Piece};
use macros::{Macro, Source};

/// What the parser gets of `#pragma pack_matrix`: this, then a name:
/// `row_major`, `column_major` or, for neither, the empty one.
pub const PACK: Punct = Punct::Other('\u{E000}');
/// Of `#pragma warning`: this, `error`, `disable`, `once` or `default`, and the number.
pub const TREAT: Punct = Punct::Other('\u{E001}');
/// Here the preprocessor said something: this, and the number of `Read::said`.
pub const SAID: Punct = Punct::Other('\u{E003}');

const WORK: usize = 1 << 22;
const TOKENS: usize = 1 << 20;
const BYTES: usize = 1 << 26;
/// The source, and files in it one in another.
const FILES: usize = 32;

/// A file that is being read.
struct File<'a> {
    lexer: Lexer<'a>,
    conds: Vec<Cond>,
}

/// What `#line` says of the lines after it.
struct Moved {
    line: u32,
    file: Option<u16>,
}

pub struct Pre<'a, 'n> {
    input: &'n mut Input<'a>,
    names: &'n mut Names,
    report: &'n mut Report,
    files: Vec<File<'a>>,
    macros: BTreeMap<Name, Rc<Macro>>,
    /// Which macros lead to one that names itself, as far as asked.
    round: BTreeMap<Name, bool>,
    /// What macros were replaced with and has not been read yet.
    sources: Vec<Source>,
    /// A piece that was read too early.
    held: Option<Piece>,
    /// In a directive: nothing is read beyond its line, whose end is `ended`.
    in_line: bool,
    ended: Option<Piece>,
    /// Another end of a line that comes next.
    again: Option<Piece>,
    moved: Option<Moved>,
    coming: Option<File<'a>>,
    marks: Vec<Token>,
    /// What `#pragma pack_matrix` said last.
    pack: Name,
    work: usize,
    bytes: usize,
}

/// What the parser gets.
#[derive(Default)]
pub struct Read {
    /// The last is `Tok::End`.
    pub tokens: Vec<Token>,
    /// Messages, which come between the parser's.
    pub said: Vec<String>,
    /// The end came early, and the reason is given.
    pub stopped: bool,
    end: Span,
}

pub fn run(input: &mut Input, names: &mut Names, report: &mut Report) -> Read {
    // The parser hears of `#pragma warning` in its place, and carries it out again.
    let before = report.treat.clone();
    let mut read = Read::default();
    let first = report.text.len();
    read.stopped = Pre::new(input, names, report).and_then(|mut p| p.tokens(&mut read)).is_err();
    read.hear(report, first);
    read.tokens.push(Token { at: read.end, tok: Tok::End });
    report.treat = before;
    read
}

impl Read {
    /// Takes what was said since `first`.
    fn hear(&mut self, report: &mut Report, first: usize) {
        if report.text.len() > first {
            let (at, number) = (Span::default(), Tok::Int(self.said.len() as u32, Suffix::None));
            self.tokens.extend([Tok::Punct(SAID), number].map(|tok| Token { at, tok }));
            self.said.push(report.text.split_off(first));
        }
    }
}

impl<'a, 'n> Pre<'a, 'n> {
    fn new(input: &'n mut Input<'a>, names: &'n mut Names, report: &'n mut Report) -> Got<Pre<'a, 'n>> {
        let main = report.file(input.name);
        let nowhere = report.file("");
        let (source, defines) = (input.source, input.defines);
        let mut p = Pre {
            input,
            names,
            report,
            files: Vec::new(),
            macros: BTreeMap::new(),
            round: BTreeMap::new(),
            sources: Vec::new(),
            held: None,
            in_line: false,
            ended: None,
            again: None,
            moved: None,
            coming: None,
            marks: Vec::new(),
            pack: kw::EMPTY,
            work: 0,
            bytes: 0,
        };
        for (name, value) in [("D3DX", ""), ("D3DX_VERSION", "0xa2f"), ("DIRECT3D", "")].into_iter().chain(defines.iter().copied()) {
            p.given(nowhere, name, value)?;
        }
        p.charge(p.end(), source.len())?;
        p.files.push(File { lexer: Lexer::new(Cow::Borrowed(source), main), conds: Vec::new() });
        Ok(p)
    }

    /// All but `Tok::End`, which gets its place here.
    fn tokens(&mut self, to: &mut Read) -> Got<()> {
        loop {
            let first = self.report.text.len();
            let p = self.next()?;
            to.hear(self.report, first);
            to.tokens.append(&mut self.marks);
            match p.tok {
                // fxc reads over a number that is too large.
                LINE_END | lex::BIG => continue,
                Tok::End => {
                    to.end = p.at;
                    return Ok(());
                }
                tok => to.tokens.push(Token { at: p.at, tok }),
            }
            if to.tokens.len() > TOKENS {
                return Err(self.too_much(p.at));
            }
        }
    }

    // ---- Limits and errors ----

    fn too_much(&mut self, at: Span) -> Stop {
        self.report.error(at, 1500, format_args!("the source and its macros are too large"))
    }

    fn worked(&mut self, at: Span, pieces: usize) -> Got<()> {
        self.work = self.work.saturating_add(pieces);
        if self.work > WORK { Err(self.too_much(at)) } else { Ok(()) }
    }

    fn charge(&mut self, at: Span, bytes: usize) -> Got<()> {
        self.bytes = self.bytes.saturating_add(bytes);
        if self.bytes > BYTES { Err(self.too_much(at)) } else { Ok(()) }
    }

    /// An error after which the work goes on.
    fn fault(&mut self, at: Span, number: u32, words: Arguments) {
        self.report.fault(at, number, words);
    }

    fn unexpected(&mut self, p: Piece) {
        let mut text = String::new();
        p.write(self.names, &mut text);
        let what = match p.tok {
            Tok::End => "end of file".into(),
            LINE_END => "end of line".into(),
            Tok::Int(v, _) => format!("integer '{v}l'"),
            lex::BIG => format!("integer '{text}'"),
            Tok::Float(..) => format!("float '{text}'"),
            Tok::Text(_) => "string constant".into(),
            _ => format!("token '{text}'"),
        };
        self.fault(p.at, 1500, format_args!("syntax error : unexpected {what}"));
    }

    // ---- Pieces ----

    /// Where the source is being read.
    fn end(&self) -> Span {
        self.files.last().map_or_else(Span::default, |f| f.lexer.here())
    }

    /// The next piece; macros have not been replaced yet, directives are carried out.
    fn raw(&mut self) -> Got<Piece> {
        if let Some(p) = self.held.take() {
            return Ok(p);
        }
        while let Some(s) = self.sources.last_mut() {
            if let Some(p) = s.take() {
                self.worked(p.at, 1)?;
                return Ok(p);
            }
            self.sources.pop();
        }
        if self.in_line { self.word() } else { self.from_file() }
    }

    /// Straight from the file; at its end again and again `Tok::End`.
    fn read(&mut self) -> Got<Piece> {
        match self.files.last_mut() {
            Some(f) => f.lexer.next(self.names, self.report),
            None => Ok(Piece { at: Span::default(), tok: Tok::End, text: kw::EMPTY, space: false }),
        }
    }

    /// Of the directive's line; once that has ended, its end.
    fn word(&mut self) -> Got<Piece> {
        if let Some(end) = self.ended {
            return Ok(end);
        }
        let p = self.read()?;
        if p.ends() {
            self.ended = Some(p);
        }
        Ok(p)
    }

    fn from_file(&mut self) -> Got<Piece> {
        loop {
            if let Some(p) = self.again.take() {
                return Ok(p);
            }
            let first = self.files.last().is_some_and(|f| f.lexer.fresh);
            let p = self.read()?;
            if p.tok == Tok::End {
                let inner = self.files.len() > 1;
                let open = self.files.last_mut().is_some_and(|f| !core::mem::take(&mut f.conds).is_empty());
                if open {
                    self.fault(p.at, 1502, format_args!("unexpected end of file"));
                }
                if !inner {
                    return Ok(p);
                }
                self.files.pop();
                return Ok(Piece { tok: LINE_END, ..p });
            }
            if !(first && p.is(Punct::Hash)) {
                return Ok(p);
            }
            if let Some(end) = self.directive()? {
                return Ok(end);
            }
        }
    }

    // ---- Directives ----

    /// `#` has been read. Gives the end of the line, or None where the file ends with it.
    fn directive(&mut self) -> Got<Option<Piece>> {
        (self.in_line, self.ended) = (true, None);
        let done = self.command();
        self.in_line = false;
        self.sources.clear();
        self.held = None;
        done?;
        let mut end = loop {
            if let Some(end) = self.ended {
                break end;
            }
            let p = self.read()?;
            if p.ends() {
                self.ended = Some(p);
            }
        };
        if let Some(to) = self.moved.take()
            && let Some(f) = self.files.last_mut()
        {
            // Empty lines after this one have been counted already.
            f.lexer.line = f.lexer.line.wrapping_sub(end.at.line).wrapping_sub(1).wrapping_add(to.line);
            if let Some(file) = to.file {
                f.lexer.file = file;
                (end.at.file, end.at.line) = (file, to.line.wrapping_sub(1));
            }
        }
        if let Some(file) = self.coming.take() {
            self.files.push(file);
            return Ok(Some(Piece { tok: LINE_END, ..end }));
        }
        if let Some(p) = &mut self.again {
            (p.at, p.tok) = (end.at, LINE_END);
        }
        Ok((end.tok == LINE_END).then_some(end))
    }

    fn command(&mut self) -> Got<()> {
        let p = self.word()?;
        let Tok::Name(name) = p.tok else {
            self.unexpected(p);
            return Ok(());
        };
        match name {
            kw::DEFINE => self.define(),
            kw::UNDEF => {
                if let Some((name, _)) = self.only_name()? {
                    self.macros.remove(&name);
                    self.round.clear();
                }
                Ok(())
            }
            kw::IF => {
                let on = self.asked()?;
                self.begin(on)
            }
            kw::IFDEF | kw::IFNDEF => {
                let on = self.only_name()?.map(|(n, _)| self.macros.contains_key(&n) == (name == kw::IFDEF));
                self.begin(on)
            }
            kw::ELSE | kw::ELIF => self.other(p, name == kw::ELIF),
            kw::ENDIF => self.endif(p),
            kw::INCLUDE => self.include(),
            kw::ERROR => {
                let text = self.files.last_mut().map(|f| f.lexer.rest()).unwrap_or_default();
                Err(self.report.error(p.at, 0, format_args!("{text}")))
            }
            kw::LINE => self.line(),
            kw::PRAGMA => self.pragma(),
            _ => {
                let text = self.names.text(name);
                self.fault(p.at, 1504, format_args!("invalid preprocessor command '{text}'"));
                Ok(())
            }
        }
    }

    /// The line has to end here.
    fn nothing_more(&mut self) -> Got<()> {
        let p = self.word()?;
        if !p.ends() {
            self.unexpected(p);
        }
        Ok(())
    }

    /// A name, and nothing after it.
    fn only_name(&mut self) -> Got<Option<(Name, Span)>> {
        let p = self.word()?;
        let Tok::Name(name) = p.tok else {
            self.unexpected(p);
            return Ok(None);
        };
        self.nothing_more()?;
        Ok(Some((name, p.at)))
    }

    fn include(&mut self) -> Got<()> {
        let Some(f) = self.files.last_mut() else { return Ok(()) };
        let Some((name, own, at)) = f.lexer.header(self.report)? else {
            let p = self.word()?;
            self.unexpected(p);
            return Ok(());
        };
        if self.files.len() >= FILES {
            return Err(self.report.error(at, 1506, format_args!("too many nested #includes")));
        }
        let around = self.files.len() - 1;
        let Some(include) = &mut self.input.include else {
            return Err(self.report.error(at, 1505, format_args!("No include handler specified, can't perform a #include. Use D3DX APIs or provide your own include handler.")));
        };
        let Some(bytes) = include(&name, own, around) else {
            return Err(self.report.error(at, 1507, format_args!("failed to open source file: '{name}'")));
        };
        // An empty file costs something too.
        self.charge(at, bytes.len().saturating_add(256))?;
        let file = self.report.file(&name);
        self.coming = Some(File { lexer: Lexer::new(Cow::Owned(bytes), file), conds: Vec::new() });
        self.nothing_more()
    }

    fn line(&mut self) -> Got<()> {
        let p = self.word()?;
        let Tok::Int(line, _) = p.tok else {
            self.unexpected(p);
            return Ok(());
        };
        let p = self.word()?;
        let file = match p.tok {
            Tok::Text(name) => {
                let name = self.names.text(name);
                let file = self.report.file(&name);
                self.nothing_more()?;
                Some(file)
            }
            _ => {
                if !p.ends() {
                    self.unexpected(p);
                }
                None
            }
        };
        self.moved = Some(Moved { line, file });
        Ok(())
    }

    fn pragma(&mut self) -> Got<()> {
        let mut list = Vec::new();
        loop {
            let p = self.word()?;
            if p.ends() {
                break;
            }
            list.push(p);
        }
        let Some((&first, rest)) = list.split_first() else { return Ok(()) };
        let good = match first.tok {
            Tok::Name(kw::PACK_MATRIX) => self.pack_matrix(first.at, rest),
            Tok::Name(kw::WARNING) => self.warnings(first.at, rest),
            Tok::Name(kw::MESSAGE) => self.message(rest),
            // Constants of Direct3D 9's shaders, and rules of fxc's own.
            Tok::Name(kw::DEF | kw::RULEDISABLE) => true,
            _ => {
                let mut text = String::new();
                first.write(self.names, &mut text);
                self.report.warning(first.at, 3568, format_args!("'{text}' : unknown pragma ignored"))?;
                false
            }
        };
        if !good {
            // What fxc's text shows of a line that it could not use.
            self.again = Some(first);
        }
        Ok(())
    }

    fn pack_matrix(&mut self, at: Span, rest: &[Piece]) -> bool {
        let word = match rest {
            [a, w, b] if a.is(Punct::OpenParen) && b.is(Punct::CloseParen) => match w.tok {
                Tok::Name(n @ (kw::ROW_MAJOR | kw::COLUMN_MAJOR)) => n,
                _ => kw::EMPTY,
            },
            [a, b] if a.is(Punct::OpenParen) && b.is(Punct::CloseParen) => kw::EMPTY,
            _ => return false,
        };
        self.pack = word;
        self.marks.extend([Token { at, tok: Tok::Punct(PACK) }, Token { at, tok: Tok::Name(word) }]);
        true
    }

    /// `warning(disable: 3206 3207; error: 3571)`.
    fn warnings(&mut self, at: Span, rest: &[Piece]) -> bool {
        let Some((open, rest)) = rest.split_first() else { return false };
        if !open.is(Punct::OpenParen) {
            return false;
        }
        let rest = match rest.split_last() {
            Some((close, rest)) if close.is(Punct::CloseParen) => rest,
            _ => rest,
        };
        let mut found = Vec::new();
        for part in rest.split(|p| p.is(Punct::Semicolon)) {
            let [Piece { tok: Tok::Name(how @ (kw::DISABLE | kw::ERROR | kw::ONCE | kw::DEFAULT)), .. }, colon, numbers @ ..] = part else { return false };
            if !colon.is(Punct::Colon) {
                return false;
            }
            for n in numbers {
                let Tok::Int(n, _) = n.tok else { return false };
                found.push((*how, n));
            }
        }
        for (how, number) in found {
            treat(self.report, how, number);
            self.marks.extend([Tok::Punct(TREAT), Tok::Name(how), Tok::Int(number, Suffix::None)].map(|tok| Token { at, tok }));
        }
        true
    }

    /// `message("a" "b")`.
    fn message(&mut self, rest: &[Piece]) -> bool {
        let [open, texts @ .., close] = rest else { return false };
        if !open.is(Punct::OpenParen) || !close.is(Punct::CloseParen) {
            return false;
        }
        let mut all = String::new();
        for t in texts {
            let Tok::Text(t) = t.tok else { return false };
            all.push_str(self.names.str(t));
        }
        all.push('\n');
        if self.report.text.len() < BYTES {
            self.report.text.push_str(&all);
        }
        true
    }
}

/// What `#pragma warning(how: number)` does.
pub fn treat(report: &mut Report, how: Name, number: u32) {
    let treat = match how {
        kw::DISABLE => Treat::Silent,
        kw::ERROR => Treat::Error,
        kw::ONCE => Treat::Once,
        _ => {
            report.treat.remove(&number);
            return;
        }
    };
    report.treat.insert(number, treat);
}
