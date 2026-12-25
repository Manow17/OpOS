//! Expressions. What waits for a value lies in a list of its own, so
//! parentheses and long sums cost no stack.
//!
//! A value comes with its extent, parentheses included: that is what a larger
//! expression around it reaches from or to. The checker's own (`Check::at`)
//! has none, as fxc says it of a value that stands alone.

use super::Parser;
use super::types::BARE;
use crate::names::{Name, kw};
use crate::pre::lex::reach;
use crate::report::{Got, Span};
use crate::token::{Punct, Tok};
use crate::tree::{Binary, E, Unary};
use crate::types::Ty;
use alloc::vec::Vec;

/// What may stand here.
#[derive(Clone, Copy, PartialEq)]
pub enum How {
    /// Anything, commas too.
    Full,
    /// No comma outside of parentheses.
    Item,
    /// As `Item`, or `{ a, b }`.
    First,
    /// No comparison either: what follows may be `>`.
    Sum,
}

pub type Value = (E, Span);

#[derive(Clone, Copy)]
enum Prefix {
    Plus,
    Plain(Unary),
    /// `++`, and `--` for true.
    Step(bool),
}

enum Callee {
    Function(Name),
    Make(Ty),
    Method(E, Name),
    /// `S::f`.
    Static(Ty, Name),
}

/// What waits for the value that is read next.
enum Wait {
    Prefix(Prefix, Span),
    Cast(Ty, Span),
    Binary(Binary, u8, Value),
    Assign(Option<Binary>, Value),
    /// Before `:`.
    Ask(Value),
    /// After it.
    Choose(Value, Value),
    Comma(Value),
    Paren(Span),
    /// From where, and the place of the function's name.
    Args(Callee, Span, Span, Vec<E>),
    Index(Value),
    List(Span, Vec<E>),
}

struct Work {
    how: How,
    waits: Vec<Wait>,
    /// How many of them end with a bracket of their own.
    closed: u32,
}

/// What an operator or bracket leads to.
enum Next {
    /// A value has to come.
    Operand,
    /// This is one, and `.x` or `[1]` may follow.
    Value(Value),
    Done(Value),
}

/// Operators that `How::Sum` stops at bind less.
const SUM: u8 = 9;

fn operation(p: Punct) -> Option<(Binary, u8)> {
    Some(match p {
        Punct::OrOr => (Binary::Either, 1),
        Punct::AndAnd => (Binary::Both, 2),
        Punct::Or => (Binary::Or, 3),
        Punct::Caret => (Binary::Xor, 4),
        Punct::And => (Binary::And, 5),
        Punct::EqualEqual => (Binary::Equal, 6),
        Punct::NotEqual => (Binary::NotEqual, 6),
        Punct::Less => (Binary::Less, 7),
        Punct::LessEqual => (Binary::LessEqual, 7),
        Punct::Greater => (Binary::Greater, 7),
        Punct::GreaterEqual => (Binary::GreaterEqual, 7),
        Punct::ShiftLeft => (Binary::Shl, 8),
        Punct::ShiftRight => (Binary::Shr, 8),
        Punct::Plus => (Binary::Add, SUM),
        Punct::Minus => (Binary::Sub, SUM),
        Punct::Star => (Binary::Mul, 10),
        Punct::Slash => (Binary::Div, 10),
        Punct::Percent => (Binary::Rem, 10),
        _ => return None,
    })
}

/// `=` (nothing more to do) and `+=` and its like.
fn assignment(p: Punct) -> Option<Option<Binary>> {
    Some(match p {
        Punct::Equal => None,
        Punct::PlusEqual => Some(Binary::Add),
        Punct::MinusEqual => Some(Binary::Sub),
        Punct::StarEqual => Some(Binary::Mul),
        Punct::SlashEqual => Some(Binary::Div),
        Punct::PercentEqual => Some(Binary::Rem),
        Punct::AndEqual => Some(Binary::And),
        Punct::OrEqual => Some(Binary::Or),
        Punct::CaretEqual => Some(Binary::Xor),
        Punct::ShiftLeftEqual => Some(Binary::Shl),
        Punct::ShiftRightEqual => Some(Binary::Shr),
        _ => return None,
    })
}

impl Work {
    /// Whether nothing around asks for a closing bracket.
    fn is_open(&self) -> bool {
        self.closed == 0
    }
}

impl Parser<'_, '_> {
    pub fn expr(&mut self, how: How) -> Got<Value> {
        self.expr_from(how, None)
    }

    /// `( ... )` after `if` and its like.
    pub fn in_parens(&mut self) -> Got<Value> {
        self.expect(Punct::OpenParen)?;
        let value = self.expr(How::Full)?;
        self.expect(Punct::CloseParen)?;
        Ok(value)
    }

    /// An expression whose first type, `float3` of `float3(x)`, has been read.
    pub fn expr_from(&mut self, how: How, ty: Option<(Ty, Span)>) -> Got<Value> {
        let mut w = Work { how, waits: Vec::new(), closed: 0 };
        let mut value = match ty {
            Some((ty, at)) => self.begin_call(&mut w, Callee::Make(ty), at, at)?,
            None => None,
        };
        loop {
            let Some(v) = (match value.take() {
                None => self.operand(&mut w)?,
                found => found,
            }) else {
                continue;
            };
            let Some(v) = self.postfix(&mut w, v)? else { continue };
            let v = self.prefixes(&mut w, v)?;
            match self.operator(&mut w, v)? {
                Next::Operand => {}
                Next::Value(v) => value = Some(v),
                Next::Done(v) => return Ok(v),
            }
        }
    }

    // ---- What waits ----

    fn wait(&mut self, w: &mut Work, on: Wait) -> Got<()> {
        if !matches!(on, Wait::Binary(..)) {
            self.deeper()?;
        }
        w.closed += u32::from(matches!(on, Wait::Paren(_) | Wait::Args(..) | Wait::Index(_) | Wait::List(..)));
        w.waits.push(on);
        Ok(())
    }

    /// Takes the last that waits, which the caller has looked at.
    fn unwait(&mut self, w: &mut Work) {
        match w.waits.pop() {
            None | Some(Wait::Binary(..)) => {}
            Some(on) => {
                self.depth -= 1;
                w.closed -= u32::from(matches!(on, Wait::Paren(_) | Wait::Args(..) | Wait::Index(_) | Wait::List(..)));
            }
        }
    }

    // ---- Values ----

    /// None: something waits for a value now.
    fn operand(&mut self, w: &mut Work) -> Got<Option<Value>> {
        let at = self.at();
        let e = match self.tok() {
            Tok::Int(v, suffix) => self.check.int(at, v, suffix),
            Tok::Float(v, suffix) => self.check.float(at, v, suffix),
            Tok::Text(first) => return Ok(Some(self.text(first, at))),
            Tok::Name(kw::TRUE) => self.check.bool(at, true),
            Tok::Name(kw::FALSE) => self.check.bool(at, false),
            Tok::Name(name) => return self.named(w, name, at),
            Tok::Punct(p) => return self.opening(w, p, at),
            Tok::End => return Err(self.unexpected()),
        };
        self.bump();
        Ok(Some((e, at)))
    }

    /// `"a" "b"` is one text.
    fn text(&mut self, first: Name, at: Span) -> Value {
        self.bump();
        let (mut name, mut at) = (first, at);
        if matches!(self.tok(), Tok::Text(_)) {
            let mut all = self.check.names.string(first);
            while let Tok::Text(more) = self.tok() {
                all.push_str(self.check.names.str(more));
                at = reach(at, self.at());
                self.bump();
            }
            name = self.check.names.of(&all);
        }
        (self.check.text(at, name), at)
    }

    fn opening(&mut self, w: &mut Work, p: Punct, at: Span) -> Got<Option<Value>> {
        let prefix = match p {
            Punct::OpenParen => return self.paren(w, at),
            Punct::OpenBrace if matches!(w.waits.last(), Some(Wait::List(..))) || w.waits.is_empty() && w.how == How::First => {
                self.bump();
                self.wait(w, Wait::List(at, Vec::new()))?;
                return Ok(None);
            }
            Punct::Plus => Prefix::Plus,
            Punct::Minus => Prefix::Plain(Unary::Neg),
            Punct::Not => Prefix::Plain(Unary::Not),
            Punct::Tilde => Prefix::Plain(Unary::Flip),
            Punct::PlusPlus => Prefix::Step(false),
            Punct::MinusMinus => Prefix::Step(true),
            _ => return Err(self.unexpected()),
        };
        self.bump();
        self.wait(w, Wait::Prefix(prefix, at))?;
        Ok(None)
    }

    /// `(`: an expression, or a type to convert to.
    fn paren(&mut self, w: &mut Work, at: Span) -> Got<Option<Value>> {
        self.bump();
        if !self.is_mod(BARE) && !self.is_type() {
            self.wait(w, Wait::Paren(at))?;
            return Ok(None);
        }
        let mods = self.mods(BARE)?;
        let (mut ty, type_at) = if mods.words.is_empty() { self.ty(false, false)? } else { (self.full_type(&mods, false)?, self.before) };
        if mods.words.is_empty() && self.is(Punct::OpenParen) {
            self.wait(w, Wait::Paren(at))?;
            return self.begin_call(w, Callee::Make(ty), type_at, type_at);
        }
        let counts = self.counts()?;
        if !counts.is_empty() {
            ty = self.check.array(reach(type_at, self.before), ty, &counts)?;
        }
        self.expect(Punct::CloseParen)?;
        self.wait(w, Wait::Cast(ty, at))?;
        Ok(None)
    }

    fn named(&mut self, w: &mut Work, name: Name, at: Span) -> Got<Option<Value>> {
        if self.is_type() {
            let (ty, at) = self.ty(false, false)?;
            return self.begin_call(w, Callee::Make(ty), at, at);
        }
        if self.reserved.contains(&name) {
            return Err(self.unexpected());
        }
        self.bump();
        if self.is(Punct::OpenParen) {
            let callee = match self.of_struct(name) {
                Some((own, _, name)) => Callee::Static(own, name),
                None => Callee::Function(self.meant(name)),
            };
            return self.begin_call(w, callee, at, at);
        }
        let name = self.meant(name);
        Ok(Some((self.check.name(at, name)?, at)))
    }

    /// `S::f`: the struct, its name and the short one.
    pub fn of_struct(&mut self, name: Name) -> Option<(Ty, Name, Name)> {
        let text = self.check.names.text(name);
        let (own, short) = text.rsplit_once("::")?;
        let own = self.check.names.of(own);
        let own = self.meant(own);
        let ty = self.check.type_named(own)?;
        Some((ty, own, self.check.names.of(short)))
    }

    /// `(` has to come: arguments up to `)`.
    fn begin_call(&mut self, w: &mut Work, callee: Callee, from: Span, name_at: Span) -> Got<Option<Value>> {
        self.expect(Punct::OpenParen)?;
        if self.is(Punct::CloseParen) {
            return self.call(callee, from, name_at, Vec::new()).map(Some);
        }
        self.wait(w, Wait::Args(callee, from, name_at, Vec::new()))?;
        Ok(None)
    }

    /// `)` is there.
    fn call(&mut self, callee: Callee, from: Span, name_at: Span, args: Vec<E>) -> Got<Value> {
        let at = reach(from, self.at());
        self.bump();
        self.only_error = true;
        let e = match callee {
            Callee::Function(name) => self.check.call(at, name, name_at, args)?,
            Callee::Make(ty) => self.check.make(at, ty, args)?,
            Callee::Method(of, name) => self.check.method(at, of, name, name_at, args)?,
            Callee::Static(own, name) => self.check.static_call(at, own, name, name_at, args)?,
        };
        self.only_error = false;
        Ok((e, at))
    }

    /// `.x`, `[i]`, `++` after a value. None: something waits for a value now.
    fn postfix(&mut self, w: &mut Work, mut v: Value) -> Got<Option<Value>> {
        loop {
            match self.tok() {
                Tok::Punct(Punct::Dot) => {
                    self.bump();
                    let (name, name_at) = self.new_name()?;
                    if self.is(Punct::OpenParen) {
                        return match self.begin_call(w, Callee::Method(v.0, name), v.1, name_at)? {
                            Some(made) => {
                                v = made;
                                continue;
                            }
                            None => Ok(None),
                        };
                    }
                    let at = reach(v.1, name_at);
                    v = (self.check.member_of(at, v.0, name, name_at)?, at);
                }
                Tok::Punct(Punct::OpenSquare) => {
                    self.bump();
                    self.wait(w, Wait::Index(v))?;
                    return Ok(None);
                }
                Tok::Punct(p @ (Punct::PlusPlus | Punct::MinusMinus)) => {
                    let at = reach(v.1, self.at());
                    self.bump();
                    v = (self.check.step(at, v.0, p == Punct::MinusMinus, true)?, at);
                }
                _ => return Ok(Some(v)),
            }
        }
    }

    /// `-`, `(float)` and so on before a value that has ended.
    fn prefixes(&mut self, w: &mut Work, mut v: Value) -> Got<Value> {
        loop {
            v = match w.waits.last() {
                Some(&Wait::Prefix(prefix, from)) => {
                    let at = reach(from, v.1);
                    let e = match prefix {
                        Prefix::Plus => self.check.plus(at, v.0)?,
                        Prefix::Plain(op) => self.check.unary(at, op, v.0)?,
                        Prefix::Step(down) => self.check.step(at, v.0, down, false)?,
                    };
                    (e, at)
                }
                Some(&Wait::Cast(ty, from)) => {
                    let at = reach(from, v.1);
                    (self.check.cast(at, ty, v.0)?, at)
                }
                _ => return Ok(v),
            };
            self.unwait(w);
        }
    }

    // ---- Operators and brackets ----

    fn operator(&mut self, w: &mut Work, v: Value) -> Got<Next> {
        let limited = w.how == How::Sum && w.is_open();
        let Tok::Punct(p) = self.tok() else { return self.end_of(w, v) };
        if let Some((op, strength)) = operation(p)
            && !(limited && strength < SUM)
        {
            let v = self.work_out(w, v, strength)?;
            self.bump();
            self.wait(w, Wait::Binary(op, strength, v))?;
            return Ok(Next::Operand);
        }
        if limited && matches!(p, Punct::Question | Punct::Equal) {
            return self.end_of(w, v);
        }
        // Only what binds as strongly as a sign may stand left of `=`.
        if let Some(op) = assignment(p)
            && !matches!(w.waits.last(), Some(Wait::Binary(..) | Wait::Choose(..)))
        {
            self.bump();
            self.wait(w, Wait::Assign(op, v))?;
            return Ok(Next::Operand);
        }
        match p {
            Punct::Question => {
                let v = self.work_out(w, v, 0)?;
                self.bump();
                self.wait(w, Wait::Ask(v))?;
                Ok(Next::Operand)
            }
            Punct::Colon => {
                let v = self.finish(w, v)?;
                let Some(&Wait::Ask(on)) = w.waits.last() else { return self.end_of(w, v) };
                self.bump();
                self.unwait(w);
                self.wait(w, Wait::Choose(on, v))?;
                Ok(Next::Operand)
            }
            Punct::Comma => {
                let v = self.finish(w, v)?;
                self.comma(w, v)
            }
            _ => self.end_of(w, v),
        }
    }

    /// Works out what binds at least as strongly.
    fn work_out(&mut self, w: &mut Work, mut v: Value, least: u8) -> Got<Value> {
        while let Some(&Wait::Binary(op, strength, left)) = w.waits.last() {
            if strength < least {
                break;
            }
            let at = reach(left.1, v.1);
            v = (self.check.binary(at, op, left.0, v.0)?, at);
            self.unwait(w);
        }
        Ok(v)
    }

    /// Everything up to a comma or bracket, but for a comma itself.
    fn finish(&mut self, w: &mut Work, v: Value) -> Got<Value> {
        let mut v = self.work_out(w, v, 0)?;
        loop {
            v = match w.waits.last() {
                Some(&Wait::Assign(op, to)) => {
                    let at = reach(to.1, v.1);
                    (self.check.assign(at, to.0, op, v.0)?, at)
                }
                Some(&Wait::Choose(on, yes)) => {
                    let at = reach(on.1, v.1);
                    (self.check.choose(at, on.0, yes.0, v.0)?, at)
                }
                _ => return Ok(v),
            };
            self.unwait(w);
        }
    }

    /// `a, v`, if a comma waits.
    fn after_comma(&mut self, w: &mut Work, v: Value) -> Got<Value> {
        let Some(&Wait::Comma(left)) = w.waits.last() else { return Ok(v) };
        let at = reach(left.1, v.1);
        let e = self.check.comma(at, left.0, v.0)?;
        self.unwait(w);
        Ok((e, at))
    }

    fn comma(&mut self, w: &mut Work, v: Value) -> Got<Next> {
        let v = self.after_comma(w, v)?;
        match w.waits.last_mut() {
            Some(Wait::Args(.., args)) => {
                args.push(v.0);
                self.bump();
            }
            Some(Wait::List(_, items)) => {
                items.push(v.0);
                self.bump();
                if self.is(Punct::CloseBrace) {
                    return self.close_list(w);
                }
            }
            Some(Wait::Paren(_) | Wait::Index(_)) => {
                self.bump();
                self.wait(w, Wait::Comma(v))?;
            }
            None if w.how == How::Full => {
                self.bump();
                self.wait(w, Wait::Comma(v))?;
            }
            None => return Ok(Next::Done(v)),
            Some(_) => return Err(self.unexpected()),
        }
        Ok(Next::Operand)
    }

    /// A bracket that closes, or something that does not belong to the expression.
    fn end_of(&mut self, w: &mut Work, v: Value) -> Got<Next> {
        let v = self.finish(w, v)?;
        let v = self.after_comma(w, v)?;
        let here = self.at();
        match (w.waits.last_mut(), self.tok()) {
            (None, _) => Ok(Next::Done(v)),
            (Some(&mut Wait::Paren(from)), Tok::Punct(Punct::CloseParen)) => {
                self.unwait(w);
                self.bump();
                Ok(Next::Value((v.0, reach(from, here))))
            }
            (Some(&mut Wait::Index(of)), Tok::Punct(Punct::CloseSquare)) => {
                self.unwait(w);
                self.bump();
                let at = reach(of.1, here);
                self.only_error = true;
                let e = self.check.index(at, of.0, v.0)?;
                self.only_error = false;
                Ok(Next::Value((e, at)))
            }
            (Some(Wait::Args(..)), Tok::Punct(Punct::CloseParen)) => {
                self.depth -= 1;
                w.closed -= 1;
                let Some(Wait::Args(callee, from, name_at, mut args)) = w.waits.pop() else { return Err(self.unexpected()) };
                args.push(v.0);
                self.call(callee, from, name_at, args).map(Next::Value)
            }
            (Some(Wait::List(_, items)), Tok::Punct(Punct::CloseBrace)) => {
                items.push(v.0);
                self.close_list(w)
            }
            _ => Err(self.unexpected()),
        }
    }

    /// `}` is there, and all of the list's values.
    fn close_list(&mut self, w: &mut Work) -> Got<Next> {
        self.depth -= 1;
        w.closed -= 1;
        let Some(Wait::List(from, items)) = w.waits.pop() else { return Err(self.unexpected()) };
        let at = reach(from, self.at());
        self.bump();
        let v = (self.check.list(at, items), at);
        match (w.waits.last(), self.tok()) {
            (None, _) => Ok(Next::Done(v)),
            (Some(_), Tok::Punct(Punct::Comma | Punct::CloseBrace)) => Ok(Next::Value(v)),
            _ => Err(self.unexpected()),
        }
    }
}
