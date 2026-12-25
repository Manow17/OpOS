//! `#if` and its family: which lines are read, and the expressions that say so.

use super::Pre;
use super::lex::Piece;
use crate::names::kw;
use crate::report::{Got, Span};
use crate::token::{Punct, Tok};
use alloc::vec::Vec;

/// An `#if` whose `#endif` has not come.
pub struct Cond {
    /// One of its branches has been read.
    taken: bool,
    /// `#else` was there.
    last: bool,
}

/// What waits for a value.
enum Wait {
    Open,
    Not,
    Neg,
    Two(Punct, u8),
    /// Of `a ? b : c`: before the colon, and after it.
    Ask,
    Choose,
}

/// What the piece after a value says.
enum Next {
    More,
    /// It does not belong to the expression, which is whole.
    Over,
    Wrong,
}

/// How strongly an operator binds.
fn strength(p: Punct) -> Option<u8> {
    Some(match p {
        Punct::OrOr => 1,
        Punct::AndAnd => 2,
        Punct::Or => 3,
        Punct::Caret => 4,
        Punct::And => 5,
        Punct::EqualEqual | Punct::NotEqual => 6,
        Punct::Less | Punct::Greater | Punct::LessEqual | Punct::GreaterEqual => 7,
        Punct::Plus | Punct::Minus => 8,
        Punct::Star | Punct::Slash => 9,
        _ => return None,
    })
}

/// Numbers have 32 bits and no sign. None: divided by 0.
fn work_out(p: Punct, a: u32, b: u32) -> Option<u32> {
    Some(match p {
        Punct::OrOr => u32::from(a != 0 || b != 0),
        Punct::AndAnd => u32::from(a != 0 && b != 0),
        Punct::Or => a | b,
        Punct::Caret => a ^ b,
        Punct::And => a & b,
        Punct::EqualEqual => u32::from(a == b),
        Punct::NotEqual => u32::from(a != b),
        Punct::Less => u32::from(a < b),
        Punct::Greater => u32::from(a > b),
        Punct::LessEqual => u32::from(a <= b),
        Punct::GreaterEqual => u32::from(a >= b),
        Punct::Plus => a.wrapping_add(b),
        Punct::Minus => a.wrapping_sub(b),
        Punct::Star => a.wrapping_mul(b),
        _ => return a.checked_div(b),
    })
}

/// Values and what waits for them, so that nothing goes as deep as the parentheses.
#[derive(Default)]
struct Sum {
    values: Vec<(u32, Span)>,
    waits: Vec<Wait>,
}

impl Sum {
    fn change(&mut self, f: fn(u32) -> u32) {
        if let Some(v) = self.values.last_mut() {
            v.0 = f(v.0);
        }
    }

    /// `!` and `-` before the value that has just come.
    fn signs(&mut self) {
        loop {
            match self.waits.last() {
                Some(Wait::Not) => self.change(|v| u32::from(v == 0)),
                Some(Wait::Neg) => self.change(u32::wrapping_neg),
                _ => return,
            }
            self.waits.pop();
        }
    }

    /// Works out what binds at least as strongly as `least`; the error is where 0 divides.
    fn settle(&mut self, least: u8) -> Result<(), Span> {
        loop {
            match self.waits.last() {
                Some(&Wait::Two(p, strength)) if strength >= least => {
                    let (Some(b), Some(a)) = (self.values.pop(), self.values.pop()) else { return Ok(()) };
                    self.values.push((work_out(p, a.0, b.0).ok_or(b.1)?, a.1));
                }
                Some(Wait::Choose) if least == 0 => {
                    let (Some(no), Some(yes), Some(on)) = (self.values.pop(), self.values.pop(), self.values.pop()) else { return Ok(()) };
                    self.values.push((if on.0 != 0 { yes.0 } else { no.0 }, on.1));
                }
                _ => return Ok(()),
            }
            self.waits.pop();
        }
    }
}

impl Pre<'_, '_> {
    /// After an `#if` of any kind. None: its condition could not be read, and
    /// like fxc we go on as if the line were not there.
    pub(super) fn begin(&mut self, on: Option<bool>) -> Got<()> {
        let (Some(on), Some(f)) = (on, self.files.last_mut()) else { return Ok(()) };
        f.conds.push(Cond { taken: on, last: false });
        if on { Ok(()) } else { self.skip() }
    }

    /// `#if`: whether the next lines count.
    pub(super) fn asked(&mut self) -> Got<Option<bool>> {
        let Some((on, end)) = self.condition()? else { return Ok(None) };
        self.over(end);
        Ok(Some(on))
    }

    /// What stands behind an expression does not belong there, but does no harm.
    fn over(&mut self, end: Piece) {
        if !end.ends() {
            self.unexpected(end);
        }
    }

    /// `#else` and `#elif`, met while the branch before them was read.
    pub(super) fn other(&mut self, word: Piece, asks: bool) -> Got<()> {
        let mut end = word;
        if asks {
            let Some((_, last)) = self.condition()? else { return Ok(()) };
            end = last;
        }
        let mut skips = false;
        match self.files.last_mut().and_then(|f| f.conds.last_mut()) {
            None if asks => self.fault(end.at, 1508, format_args!("unexpected #elif")),
            None => self.fault(end.at, 1509, format_args!("unexpected #else")),
            Some(c) if c.last => self.after_else(end.at, asks),
            Some(c) => {
                c.last = !asks;
                skips = true;
            }
        }
        if asks {
            self.over(end);
        } else {
            self.nothing_more()?;
        }
        if skips { self.skip() } else { Ok(()) }
    }

    fn after_else(&mut self, at: Span, asks: bool) {
        if asks {
            self.fault(at, 1513, format_args!("unexpected #elif following #else"));
        } else {
            self.fault(at, 1514, format_args!("unexpected #else following #else"));
        }
    }

    pub(super) fn endif(&mut self, word: Piece) -> Got<()> {
        if self.files.last_mut().and_then(|f| f.conds.pop()).is_none() {
            self.fault(word.at, 1510, format_args!("unexpected #endif"));
        }
        self.nothing_more()
    }

    /// Over lines that do not count, up to a branch that does or the end.
    /// Leaves off in the line of the directive that says so.
    fn skip(&mut self) -> Got<()> {
        let mut deep = 0u32;
        loop {
            let first = self.files.last().is_some_and(|f| f.lexer.fresh);
            let p = self.read()?;
            if p.tok == Tok::End {
                // Whoever reads on finds the open condition.
                self.ended = Some(p);
                return Ok(());
            }
            if !(first && p.is(Punct::Hash)) {
                continue;
            }
            self.ended = None;
            let word = self.word()?;
            match word.tok {
                Tok::Name(kw::IF | kw::IFDEF | kw::IFNDEF) => deep += 1,
                Tok::Name(kw::ENDIF) if deep > 0 => deep -= 1,
                Tok::Name(kw::ENDIF) => {
                    if let Some(f) = self.files.last_mut() {
                        f.conds.pop();
                    }
                    return Ok(());
                }
                Tok::Name(n @ (kw::ELSE | kw::ELIF)) if deep == 0 => {
                    if self.branch(word, n == kw::ELIF)? {
                        return Ok(());
                    }
                }
                _ => {}
            }
        }
    }

    /// `#else` or `#elif` after lines that did not count: whether the next ones do.
    fn branch(&mut self, word: Piece, asks: bool) -> Got<bool> {
        let on = !asks || self.asked()?.unwrap_or(false);
        let Some(c) = self.files.last_mut().and_then(|f| f.conds.last_mut()) else { return Ok(true) };
        if c.last {
            self.after_else(word.at, asks);
            return Ok(false);
        }
        c.last = !asks;
        let on = on && !c.taken;
        c.taken |= on;
        Ok(on)
    }

    /// The expression after `#if`, and the piece behind it. None: an error has been written.
    fn condition(&mut self) -> Got<Option<(bool, Piece)>> {
        self.sources.clear();
        self.held = None;
        let mut sum = Sum::default();
        let mut wants = true;
        loop {
            let p = self.next()?;
            if wants {
                if !self.value(&mut sum, &mut wants, p)? {
                    return Ok(None);
                }
                continue;
            }
            match self.operator(&mut sum, &mut wants, p) {
                Next::More => {}
                Next::Over => return Ok(sum.values.last().map(|v| (v.0 != 0, p))),
                Next::Wrong => return Ok(None),
            }
        }
    }

    /// Where a value has to come. Whether that was good.
    fn value(&mut self, sum: &mut Sum, wants: &mut bool, p: Piece) -> Got<bool> {
        let value = match p.tok {
            Tok::Int(v, _) => v,
            Tok::Name(kw::DEFINED) => match self.defined()? {
                Some(v) => v.into(),
                None => return Ok(false),
            },
            Tok::Name(n) if self.macros.contains_key(&n) => {
                return Err(self.report.error(p.at, 1518, format_args!("invalid or unsupported integer constant expression")));
            }
            // A name that means nothing is 0.
            Tok::Name(_) => 0,
            Tok::Punct(Punct::Plus) => return Ok(true),
            Tok::Punct(mark @ (Punct::OpenParen | Punct::Not | Punct::Minus)) => {
                sum.waits.push(match mark {
                    Punct::OpenParen => Wait::Open,
                    Punct::Not => Wait::Not,
                    _ => Wait::Neg,
                });
                return Ok(true);
            }
            _ => {
                self.unexpected(p);
                return Ok(false);
            }
        };
        sum.values.push((value, p.at));
        *wants = false;
        Ok(true)
    }

    /// Where an operator, `)` or the end has to come.
    fn operator(&mut self, sum: &mut Sum, wants: &mut bool, p: Piece) -> Next {
        sum.signs();
        let strength = match p.tok {
            Tok::Punct(mark) => strength(mark).map(|s| (mark, s)),
            _ => None,
        };
        let asks = p.is(Punct::Question);
        if let Err(at) = sum.settle(strength.map_or(u8::from(asks), |s| s.1)) {
            self.fault(at, 1503, format_args!("division by zero in preprocessor expression"));
            return Next::Wrong;
        }
        let wait = match (strength, sum.waits.last()) {
            (Some((mark, s)), _) => Wait::Two(mark, s),
            (_, Some(Wait::Open)) if p.is(Punct::CloseParen) => {
                sum.waits.pop();
                return Next::More;
            }
            (_, Some(Wait::Ask)) if p.is(Punct::Colon) => {
                sum.waits.pop();
                Wait::Choose
            }
            // Between `?` and `:` there is no other one without parentheses.
            (_, Some(Wait::Ask)) => {
                self.unexpected(p);
                return Next::Wrong;
            }
            _ if asks => Wait::Ask,
            (_, None) => return Next::Over,
            _ => {
                self.unexpected(p);
                return Next::Wrong;
            }
        };
        sum.waits.push(wait);
        *wants = true;
        Next::More
    }

    /// `defined X`, `defined(X)`: the name is not replaced.
    fn defined(&mut self) -> Got<Option<bool>> {
        let mut p = self.raw()?;
        let round = p.is(Punct::OpenParen);
        if round {
            p = self.raw()?;
        }
        let Tok::Name(name) = p.tok else {
            self.unexpected(p);
            return Ok(None);
        };
        if round {
            let close = self.raw()?;
            if !close.is(Punct::CloseParen) {
                self.unexpected(close);
                return Ok(None);
            }
        }
        Ok(Some(self.macros.contains_key(&name)))
    }
}
