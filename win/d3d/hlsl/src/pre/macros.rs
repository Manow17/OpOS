//! Macros. fxc does not follow the C standard to the letter, and neither do
//! we:
//!
//! * arguments are replaced before anything looks at them: at `#` and `##`
//!   too, and commas that come out of a macro part arguments;
//! * brackets and braces hold commas together, as parentheses do;
//! * an argument that is empty is an error, X1516;
//! * a macro that leads back to itself, or to one that does, is never replaced.
//!
//! What a macro is replaced with is read as if it stood in the source, so a
//! chain of macros costs no stack. Only loops that `##` puts together are
//! left, and they end at the limit of work.

use super::lex::{LINE_END, Lexer, Piece, again, reach, unescaped};
use super::Pre;
use crate::names::{Name, kw};
use crate::report::{Got, Span};
use crate::token::{Punct, Suffix, Tok};
use alloc::borrow::Cow;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::format;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

/// No single token that `#` or `##` makes is longer.
const LONGEST: usize = 1 << 20;

pub struct Macro {
    /// How many parameters; None: it has no parentheses.
    params: Option<usize>,
    body: Rc<[Piece]>,
    /// For each piece of the body: which parameter it is, counted from 1.
    slots: Vec<usize>,
}

impl Macro {
    /// The same but for where it stands.
    fn same(&self, other: &Macro) -> bool {
        let key = |m: &Macro| m.body.iter().map(|p| (p.text, p.space)).collect::<Vec<_>>();
        self.params == other.params && self.slots == other.slots && key(self) == key(other) && self.body.iter().zip(&*other.body).all(|(a, b)| a.tok == b.tok)
    }
}

/// Pieces that are read in place of a macro.
pub struct Source {
    body: Rc<[Piece]>,
    next: usize,
    /// The macro's place: that of all of them.
    at: Span,
}

impl Source {
    pub fn take(&mut self) -> Option<Piece> {
        let p = *self.body.get(self.next)?;
        self.next += 1;
        Some(Piece { at: self.at, ..p })
    }
}

/// A macro whose arguments are being read.
struct Call {
    of: Rc<Macro>,
    name: Piece,
    args: Vec<Vec<Piece>>,
    /// Open parentheses, and other brackets, in the argument.
    round: usize,
    other: usize,
    /// A line has ended since the last piece.
    line: bool,
}

impl Pre<'_, '_> {
    // ---- #define ----

    /// Of D3DCompile's list and the compiler's own.
    pub(super) fn given(&mut self, file: u16, name: &str, value: &str) -> Got<()> {
        let at = Span { line: 1, file, first: 1, last: 1 };
        self.charge(at, name.len().saturating_add(value.len()))?;
        let good = name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_') && !name.is_empty() && !name.starts_with(|c: char| c.is_ascii_digit());
        if !good {
            return Ok(());
        }
        let mut lexer = Lexer::new(Cow::Borrowed(value.as_bytes()), file);
        let mut body = Vec::new();
        let end = loop {
            let p = lexer.next(self.names, self.report)?;
            if p.ends() {
                break p;
            }
            body.push(p);
        };
        let slots = vec![0; body.len()];
        let name = self.names.of(name);
        self.set(name, Macro { params: None, body: body.into(), slots }, end.at)
    }

    fn set(&mut self, name: Name, new: Macro, at: Span) -> Got<()> {
        if self.macros.get(&name).is_some_and(|old| !old.same(&new)) {
            let text = self.names.text(name);
            self.report.warning(at, 1519, format_args!("'{text}' : macro redefinition"))?;
        }
        self.macros.insert(name, Rc::new(new));
        self.round.clear();
        Ok(())
    }

    pub(super) fn define(&mut self) -> Got<()> {
        let p = self.word()?;
        let name = match p.tok {
            Tok::Name(n) if n != kw::DEFINED => n,
            _ => {
                self.unexpected(p);
                return Ok(());
            }
        };
        let mut p = self.word()?;
        let (mut params, mut number) = (None, None);
        if p.is(Punct::OpenParen) && !p.space {
            let Some((found, count)) = self.params()? else { return Ok(()) };
            (params, number) = (Some(found), Some(count));
            p = self.word()?;
        }
        let (mut body, mut slots) = (Vec::new(), Vec::new());
        while !p.ends() {
            slots.push(match (&params, p.tok) {
                (Some(params), Tok::Name(n)) => params.get(&n).copied().unwrap_or(0),
                _ => 0,
            });
            body.push(p);
            p = self.word()?;
        }
        let made = Macro { params: number, body: body.into(), slots };
        self.set(name, made, p.at)
    }

    /// The names in parentheses, which of them each is, from 1, and how many
    /// there are. Of two alike the first counts.
    fn params(&mut self) -> Got<Option<(BTreeMap<Name, usize>, usize)>> {
        let (mut params, mut number) = (BTreeMap::new(), 0);
        loop {
            let p = self.word()?;
            let Tok::Name(name) = p.tok else {
                self.unexpected(p);
                self.nothing_more()?;
                return Ok(None);
            };
            number += 1;
            if params.contains_key(&name) {
                let text = self.names.text(name);
                self.fault(p.at, 1511, format_args!("duplicate macro parameter '{text}'"));
            } else {
                params.insert(name, number);
            }
            let p = self.word()?;
            match p.tok {
                Tok::Punct(Punct::Comma) => {}
                Tok::Punct(Punct::CloseParen) => return Ok(Some((params, number))),
                _ => {
                    self.unexpected(p);
                    self.nothing_more()?;
                    return Ok(None);
                }
            }
        }
    }

    // ---- Which are replaced ----

    /// Whether a macro leads to one that names itself.
    fn goes_round(&mut self, name: Name, of: &Rc<Macro>, at: Span) -> Got<bool> {
        if let Some(&known) = self.round.get(&name) {
            return Ok(known);
        }
        let mut open = BTreeSet::from([name]);
        let mut way = vec![(name, of.clone(), 0)];
        while let Some((name, of, next)) = way.last_mut() {
            let Some(p) = of.body.get(*next) else {
                self.round.insert(*name, false);
                open.remove(name);
                way.pop();
                continue;
            };
            let parameter = of.slots.get(*next).is_some_and(|&s| s != 0);
            *next += 1;
            let Tok::Name(to) = p.tok else { continue };
            let Some(m) = self.macros.get(&to).filter(|_| !parameter) else { continue };
            match self.round.get(&to) {
                Some(false) => {}
                None if !open.contains(&to) => {
                    open.insert(to);
                    way.push((to, m.clone(), 0));
                }
                _ => {
                    self.round.extend(way.into_iter().map(|w| (w.0, true)));
                    return Ok(true);
                }
            }
            self.work = self.work.saturating_add(1);
            if self.work > super::WORK {
                return Err(self.too_much(at));
            }
        }
        Ok(false)
    }

    // ---- Reading ----

    /// The next piece, macros replaced.
    pub(super) fn next(&mut self) -> Got<Piece> {
        let mut calls: Vec<Call> = Vec::new();
        loop {
            let mut p = self.raw()?;
            if p.ends() {
                let Some(c) = calls.last_mut() else { return Ok(p) };
                if p.tok == LINE_END && !self.in_line {
                    c.line = true;
                    continue;
                }
                while let Some(c) = calls.pop() {
                    self.fault(c.name.at, 1515, format_args!("unexpected end of file in macro expansion"));
                    p = c.name;
                }
                return Ok(p);
            }
            if let Tok::Name(name) = p.tok {
                match self.macros.get(&name).cloned() {
                    Some(m) if !self.goes_round(name, &m, p.at)? => {
                        if m.params.is_none() {
                            self.replace(m.body.clone(), p)?;
                            continue;
                        }
                        let after = self.raw()?;
                        if after.is(Punct::OpenParen) {
                            calls.push(Call { of: m, name: p, args: vec![Vec::new()], round: 0, other: 0, line: false });
                            continue;
                        }
                        self.held = Some(after);
                    }
                    Some(_) => {}
                    None if name == kw::LINE_ => {
                        let text = self.names.of(&format!("{}", p.at.line));
                        p = Piece { tok: Tok::Int(p.at.line, Suffix::None), text, ..p };
                    }
                    None if name == kw::FILE_ => p = self.file_name(p),
                    None => {}
                }
            }
            if let Some(c) = calls.last_mut() {
                p.space |= core::mem::take(&mut c.line);
                if !c.closes(p) {
                    continue;
                }
                let Some(c) = calls.pop() else { continue };
                if c.args.len() == c.of.params.unwrap_or(0) && c.args.iter().all(|a| !a.is_empty()) {
                    let mut body = self.filled(&c)?;
                    body.extend(Some(p).filter(|p| !p.is(Punct::CloseParen)));
                    self.replace(body.into(), Piece { at: reach(c.name.at, p.at), ..c.name })?;
                    continue;
                }
                let text = self.names.text(c.name.text);
                self.fault(c.name.at, 1516, format_args!("not enough actual parameters for macro '{text}'"));
                p = c.name;
                if let Some(c) = calls.last_mut() {
                    c.closes(p);
                    continue;
                }
            }
            return Ok(p);
        }
    }

    fn file_name(&mut self, p: Piece) -> Piece {
        // Bytes that look like characters, as everywhere.
        let name: String = self.report.files.get(usize::from(p.at.file)).map(|f| f.bytes().map(char::from).collect()).unwrap_or_default();
        let written = format!("\"{}\"", name.replace('\\', "\\\\"));
        Piece { tok: Tok::Text(self.names.of(&name)), text: self.names.of(&written), ..p }
    }

    /// Reads `body` next, in place of `name`.
    fn replace(&mut self, body: Rc<[Piece]>, name: Piece) -> Got<()> {
        self.worked(name.at, 1)?;
        // One that is read to its end would lie there as long as the chain goes on.
        while self.sources.last().is_some_and(|s| s.next >= s.body.len()) {
            self.sources.pop();
        }
        self.sources.push(Source { body, next: 0, at: name.at });
        Ok(())
    }

    // ---- Arguments into the body ----

    fn filled(&mut self, c: &Call) -> Got<Vec<Piece>> {
        let (body, at) = (&c.of.body, c.name.at);
        // A parameter's argument, or the piece itself.
        let part = |k: usize| -> &[Piece] {
            let slot = c.of.slots.get(k).copied().unwrap_or(0);
            match slot.checked_sub(1).and_then(|s| c.args.get(s)) {
                Some(arg) => arg,
                None => body.get(k..=k).unwrap_or(&[]),
            }
        };
        let mut out: Vec<Piece> = Vec::new();
        let (mut k, mut joins) = (0, false);
        while let Some(&p) = body.get(k) {
            let more = k + 1 < body.len();
            let made;
            let put = if more && (p.is(Punct::Hash) || p.is(Punct::HashAt)) {
                k += 1;
                made = [self.quoted(p, part(k))?];
                &made[..]
            } else if more && p.is(Punct::HashHash) && !out.is_empty() {
                // Two of them join nothing.
                let double = body.get(k + 1).is_some_and(|p| p.is(Punct::HashHash));
                k += if double { 2 } else { 1 };
                joins = !double;
                continue;
            } else {
                part(k)
            };
            k += 1;
            self.worked(at, put.len())?;
            let Some((first, rest)) = put.split_first() else { continue };
            match out.pop() {
                Some(before) if joins => out.extend(self.joined(before, *first)?),
                before => {
                    out.extend(before);
                    out.push(Piece { space: p.space, ..*first });
                }
            }
            out.extend(rest);
            joins = false;
        }
        Ok(out)
    }

    /// `a ## b`: one token, or what else the two read as.
    fn joined(&mut self, a: Piece, b: Piece) -> Got<Vec<Piece>> {
        let mut text = String::new();
        a.write(self.names, &mut text);
        b.write(self.names, &mut text);
        self.made(a.at, &text)?;
        let mut all = again(&text, a.at, self.names, self.report)?;
        if let Some(first) = all.first_mut() {
            first.space = a.space;
        }
        Ok(all)
    }

    fn made(&mut self, at: Span, text: &str) -> Got<()> {
        if text.len() > LONGEST {
            return Err(self.too_much(at));
        }
        self.charge(at, text.len())
    }

    /// `#x` a string, `#@x` a character.
    fn quoted(&mut self, mark: Piece, of: &[Piece]) -> Got<Piece> {
        let mut inner = String::new();
        for (n, p) in of.iter().enumerate() {
            if n != 0 && p.space {
                inner.push(' ');
            }
            let from = inner.len();
            p.write(self.names, &mut inner);
            if matches!(p.tok, Tok::Text(_)) || inner[from..].starts_with('\'') {
                let own = inner.split_off(from);
                for c in own.chars() {
                    if c == '"' || c == '\\' {
                        inner.push('\\');
                    }
                    inner.push(c);
                }
            }
            if inner.len() > LONGEST {
                return Err(self.too_much(mark.at));
            }
        }
        self.made(mark.at, &inner)?;
        if mark.is(Punct::Hash) {
            let text = self.names.of(&format!("\"{inner}\""));
            return Ok(Piece { tok: Tok::Text(self.names.of(&unescaped(&inner))), text, ..mark });
        }
        let mut letters = inner.chars();
        Ok(match (letters.next(), letters.next()) {
            (Some(c), None) => Piece { tok: Tok::Int(c as u32, Suffix::Unsigned), text: self.names.of(&format!("'{c}'")), ..mark },
            _ => Piece { tok: Tok::Punct(Punct::Other('\'')), text: kw::EMPTY, ..mark },
        })
    }
}

impl Call {
    /// Takes a piece of the arguments; true: it was the last parenthesis, or
    /// another bracket that closes nothing.
    fn closes(&mut self, p: Piece) -> bool {
        match p.tok {
            Tok::Punct(Punct::OpenParen) => self.round += 1,
            Tok::Punct(Punct::OpenSquare | Punct::OpenBrace) => self.other += 1,
            Tok::Punct(Punct::CloseSquare | Punct::CloseBrace) => match self.other.checked_sub(1) {
                Some(left) => self.other = left,
                None => return true,
            },
            Tok::Punct(Punct::CloseParen) => match self.round.checked_sub(1) {
                Some(left) => self.round = left,
                None => return true,
            },
            Tok::Punct(Punct::Comma) if self.round == 0 && self.other == 0 => {
                self.args.push(Vec::new());
                return false;
            }
            _ => {}
        }
        if let Some(arg) = self.args.last_mut() {
            arg.push(p);
        }
        false
    }
}
