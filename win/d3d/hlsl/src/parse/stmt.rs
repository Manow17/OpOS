//! Statements. Those that are open lie in a list, so neither braces nor a
//! thousand `else if` cost stack.

use super::Parser;
use super::decl::Place;
use super::expr::How;
use super::types::DECLARED;
use crate::check::Mark;
use crate::names::{Name, kw};
use crate::pre::lex::reach;
use crate::report::{Got, Span, Stop};
use crate::token::{Punct, Tok};
use crate::tree::{Attribute, Case, Do, E, Hint, S};
use crate::types::{Scalar, Ty};
use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

/// How many `else if` one `if` has at most.
const CHAIN: u32 = 4096;

/// Whether what follows a statement is reached, as fxc sees it in a `switch`.
#[derive(Clone, Copy, PartialEq, Default)]
enum Flow {
    #[default]
    Goes,
    Breaks,
    Returns,
}

type Made = (S, Flow);

#[derive(Default)]
struct List {
    made: Vec<S>,
    flow: Flow,
}

impl List {
    fn push(&mut self, (s, flow): Made) {
        self.made.push(s);
        if self.flow == Flow::Goes {
            self.flow = flow;
        }
    }
}

/// `if (on)`; `chain`: how many `else if` it stands behind.
#[derive(Clone, Copy)]
struct If {
    at: Span,
    on: E,
    hint: Hint,
    chain: u32,
}

/// Labels, and the statements up to the next ones.
struct Group {
    labels: Vec<(Option<u32>, Span)>,
    /// The first word.
    start: Span,
    begun: bool,
    list: List,
}

struct Switch {
    at: Span,
    on: E,
    hint: Hint,
    mark: Mark,
    groups: Vec<Group>,
    /// The last token of every group that goes on into the next one.
    falls: Vec<Span>,
}

/// What waits for a statement.
enum Open {
    Block(Span, List),
    Then(If, Mark),
    Else(If, Mark, Made),
    Loop { at: Span, first: Vec<S>, on: Option<E>, step: Option<E>, hint: Hint, mark: Mark },
    /// `do`.
    Late(Hint, Mark),
    Switch(Box<Switch>),
}

/// The attributes that a statement can have.
type Known = &'static [(Name, Hint)];
const OF_IF: Known = &[(kw::BRANCH, Hint::Branch), (kw::FLATTEN, Hint::Flatten)];
const OF_LOOP: Known = &[(kw::LOOP, Hint::Loop), (kw::FASTOPT, Hint::FastOpt), (kw::UNROLL, Hint::Unroll(0)), (kw::ALLOW_UAV_CONDITION, Hint::AllowAccess)];
const OF_SWITCH: Known = &[(kw::BRANCH, Hint::Branch), (kw::FLATTEN, Hint::Flatten), (kw::FORCECASE, Hint::ForceCase), (kw::CALL, Hint::Call)];

impl Parser<'_, '_> {
    /// A function's statements up to `}`, whose place is the second. `{` has been read.
    pub fn body(&mut self) -> Got<(Vec<S>, Span)> {
        let mut open = vec![Open::Block(self.before, List::default())];
        loop {
            let made = if self.is(Punct::CloseBrace) {
                match (open.pop(), open.is_empty()) {
                    (Some(Open::Block(_, list)), true) => {
                        let end = self.expect(Punct::CloseBrace)?;
                        return Ok((list.made, end));
                    }
                    (Some(Open::Block(at, list)), false) => Some(self.close_block(at, list)),
                    (Some(Open::Switch(s)), _) => Some(self.close_switch(*s)?),
                    _ => return Err(self.unexpected()),
                }
            } else {
                let before = (open.len(), self.depth, self.within.len(), self.check.scopes());
                match self.statement(&mut open) {
                    // Like fxc: what cannot be read up to `;` is a statement.
                    Err(_) if self.recover(Punct::Semicolon) => {
                        open.truncate(before.0);
                        self.depth = before.1;
                        self.within.truncate(before.2);
                        self.check.close_to(before.3);
                        Some(self.nothing(self.before))
                    }
                    made => made?,
                }
            };
            if let Some(made) = made {
                match self.place(&mut open, made) {
                    Err(_) if self.recover(Punct::Semicolon) => {}
                    done => done?,
                }
            }
        }
    }

    fn close_block(&mut self, at: Span, list: List) -> Made {
        self.bump();
        self.check.close();
        self.depth -= 1;
        (self.check.stmt(at, Do::Block(list.made)), list.flow)
    }

    /// Gives a statement to what waits for it, which may be the end of that too.
    fn place(&mut self, open: &mut Vec<Open>, mut made: Made) -> Got<()> {
        loop {
            let waits = match open.last_mut() {
                Some(Open::Block(_, list)) => {
                    list.push(made);
                    return Ok(());
                }
                Some(Open::Switch(s)) => {
                    if let Some(g) = s.groups.last_mut() {
                        g.list.push(made);
                    }
                    return Ok(());
                }
                _ => open.pop(),
            };
            made = match waits {
                Some(Open::Then(head, mark)) => {
                    if self.word() == Some(kw::ELSE) {
                        self.bump();
                        open.push(Open::Else(head, mark, made));
                        return Ok(());
                    }
                    self.close_if(head, mark, made, None)
                }
                Some(Open::Else(head, mark, then)) => self.close_if(head, mark, then, Some(made)),
                Some(Open::Loop { at, first, on, step, hint, mark }) => {
                    self.within.pop();
                    self.depth -= 1;
                    let inside = self.check.end(mark);
                    (self.check.stmt(at, Do::Loop { first, on, step, body: made.0, late: false, hint, inside }), around_loop(made.1))
                }
                Some(Open::Late(hint, mark)) => self.close_late(hint, mark, made)?,
                _ => return Ok(()),
            };
        }
    }

    // ---- What begins ----

    /// A whole statement, or None: it waits for one inside.
    fn statement(&mut self, open: &mut Vec<Open>) -> Got<Option<Made>> {
        let word = self.word();
        if let Some(Open::Switch(s)) = open.last_mut() {
            if matches!(word, Some(kw::CASE | kw::DEFAULT)) {
                self.label(s)?;
                return Ok(None);
            }
            match s.groups.last_mut() {
                Some(g) => g.begun = true,
                None => return Err(self.unexpected()),
            }
        }
        let attributes = self.attributes()?;
        let at = self.at();
        match self.word() {
            Some(kw::IF) => self.begin_if(open, &attributes)?,
            Some(kw::FOR) => self.begin_for(open, &attributes)?,
            Some(kw::WHILE) => {
                self.deeper()?;
                self.bump();
                let mark = self.check.begin();
                let on = self.in_parens()?.0;
                let at = reach(at, self.before);
                let on = Some(self.check.condition(at, "while", on)?);
                let hint = self.hint(&attributes, OF_LOOP)?;
                self.within.push(true);
                open.push(Open::Loop { at, first: Vec::new(), on, step: None, hint, mark });
            }
            Some(kw::DO) => {
                self.deeper()?;
                self.bump();
                let hint = self.hint(&attributes, OF_LOOP)?;
                self.within.push(true);
                open.push(Open::Late(hint, self.check.begin()));
            }
            Some(kw::SWITCH) => self.begin_switch(open, &attributes)?,
            Some(word @ (kw::BREAK | kw::CONTINUE | kw::RETURN | kw::DISCARD)) => {
                self.hint(&attributes, &[])?;
                return self.jump(word, at).map(Some);
            }
            Some(kw::TYPEDEF) => {
                self.typedef()?;
                return Ok(Some(self.nothing(at)));
            }
            _ if self.is(Punct::OpenBrace) => {
                self.deeper()?;
                self.bump();
                self.check.open();
                open.push(Open::Block(at, List::default()));
            }
            _ if self.eat(Punct::Semicolon) => return Ok(Some(self.nothing(at))),
            _ if self.is_mod(DECLARED) || self.is_type() => {
                let list = self.local(Place::Local)?;
                self.expect(Punct::Semicolon)?;
                return Ok(Some(self.several(open, at, list)));
            }
            _ => {
                let made = self.expression(None)?;
                self.expect(Punct::Semicolon)?;
                self.hint(&attributes, &[])?;
                return Ok(Some((made, Flow::Goes)));
            }
        }
        Ok(None)
    }

    fn nothing(&mut self, at: Span) -> Made {
        (self.check.stmt(at, Do::Nothing), Flow::Goes)
    }

    /// The statements of one declaration, all but the last put where they
    /// belong; without braces around they become a block.
    fn several(&mut self, open: &mut [Open], at: Span, mut list: Vec<S>) -> Made {
        let Some(last) = list.pop() else { return self.nothing(at) };
        let around = match open.last_mut() {
            Some(Open::Block(_, l)) => Some(l),
            Some(Open::Switch(s)) => s.groups.last_mut().map(|g| &mut g.list),
            _ => None,
        };
        match around {
            Some(l) => l.made.append(&mut list),
            None if list.is_empty() => {}
            None => {
                list.push(last);
                return (self.check.stmt(at, Do::Block(list)), Flow::Goes);
            }
        }
        (last, Flow::Goes)
    }

    /// Variables, or an expression that begins with a type. `;` is left.
    fn local(&mut self, place: Place) -> Got<Vec<S>> {
        let mods = self.mods(DECLARED)?;
        let alone = self.names_struct() && place == Place::Local;
        let (ty, at) = if mods.words.is_empty() { self.ty(place == Place::Local, false)? } else { (self.full_type(&mods, place == Place::Local)?, self.before) };
        if alone && self.is(Punct::Semicolon) {
            return Ok(Vec::new());
        }
        if mods.words.is_empty() && self.is(Punct::OpenParen) {
            return Ok(vec![self.expression(Some((ty, at)))?]);
        }
        self.variables(ty, &mods, place)
    }

    /// `;` is left.
    fn expression(&mut self, ty: Option<(Ty, Span)>) -> Got<S> {
        if ty.is_none() {
            self.no_type()?;
        }
        let (e, at) = self.expr_from(How::Full, ty)?;
        Ok(self.check.stmt(at, Do::Expr(e)))
    }

    /// `Foo x;`: fxc takes both for types.
    fn no_type(&mut self) -> Got<()> {
        let Some(name) = self.word().filter(|n| !self.reserved.contains(n)) else { return Ok(()) };
        if !matches!(self.peek(), Tok::Name(_) | Tok::Int(..) | Tok::Float(..) | Tok::Text(_) | Tok::Punct(Punct::OpenBrace | Punct::Not | Punct::Tilde | Punct::Colon)) {
            return Ok(());
        }
        let at = self.at();
        let stop = self.unrecognized(at, name);
        self.bump();
        if let Some(name) = self.word().filter(|n| !self.reserved.contains(n))
            && !self.is_type()
        {
            let at = self.at();
            self.unrecognized(at, name);
        }
        Err(stop)
    }

    fn jump(&mut self, word: Name, at: Span) -> Got<Made> {
        self.bump();
        if word == kw::RETURN {
            return self.result(at);
        }
        let at = reach(at, self.expect(Punct::Semicolon)?);
        let (kind, flow) = match (word, self.within.last()) {
            (kw::DISCARD, _) => (Do::Discard, Flow::Goes),
            (kw::BREAK, None) => return Err(self.error(at, 3518, format_args!("break must be inside loop"))),
            (kw::BREAK, _) => (Do::Break, Flow::Breaks),
            (_, Some(true)) => (Do::Continue, Flow::Goes),
            (_, Some(false)) if self.within.contains(&true) => return Err(self.error(at, 3708, format_args!("continue cannot be used in a switch"))),
            _ => return Err(self.error(at, 3519, format_args!("continue must be inside loop"))),
        };
        Ok((self.check.stmt(at, kind), flow))
    }

    /// `return` has been read.
    fn result(&mut self, at: Span) -> Got<Made> {
        let mut value = None;
        if !self.is(Punct::Semicolon) {
            self.only_error = false;
            match self.expr(How::Full) {
                Ok(v) => value = Some(v.0),
                Err(stop) => {
                    // fxc goes on as if nothing had been given.
                    if !self.only_error && self.is(Punct::Semicolon) {
                        let _ = self.check.returned(reach(at, self.at()), None);
                    }
                    return Err(stop);
                }
            }
        }
        let at = reach(at, self.expect(Punct::Semicolon)?);
        let value = self.check.returned(at, value)?;
        Ok((self.check.stmt(at, Do::Return(value)), Flow::Returns))
    }

    // ---- if ----

    fn begin_if(&mut self, open: &mut Vec<Open>, attributes: &[Attribute]) -> Got<()> {
        let at = self.at();
        let chain = match open.last() {
            Some(Open::Else(head, ..)) => head.chain + 1,
            _ => 0,
        };
        if chain == 0 {
            self.deeper()?;
        } else if chain > CHAIN {
            return Err(self.error(at, 3000, format_args!("syntax error: nesting is too deep")));
        }
        self.bump();
        let on = self.in_parens()?.0;
        let at = reach(at, self.before);
        let on = self.check.condition(at, "if", on)?;
        let hint = self.hint(attributes, OF_IF)?;
        open.push(Open::Then(If { at, on, hint, chain }, self.check.begin()));
        Ok(())
    }

    fn close_if(&mut self, head: If, mark: Mark, then: Made, other: Option<Made>) -> Made {
        if head.chain == 0 {
            self.depth -= 1;
        }
        let flow = match (then.1, other.map(|o| o.1)) {
            (_, None | Some(Flow::Goes)) | (Flow::Goes, _) => Flow::Goes,
            (Flow::Returns, Some(Flow::Returns)) => Flow::Returns,
            _ => Flow::Breaks,
        };
        let inside = self.check.end(mark);
        (self.check.stmt(head.at, Do::If { on: head.on, then: then.0, other: other.map(|o| o.0), hint: head.hint, inside }), flow)
    }

    // ---- Loops ----

    fn begin_for(&mut self, open: &mut Vec<Open>, attributes: &[Attribute]) -> Got<()> {
        self.deeper()?;
        let at = self.at();
        self.bump();
        self.expect(Punct::OpenParen)?;
        let first = if self.is(Punct::Semicolon) {
            Vec::new()
        } else if self.is_mod(DECLARED) || self.is_type() {
            self.local(Place::Loop)?
        } else {
            vec![self.expression(None)?]
        };
        self.expect(Punct::Semicolon)?;
        let mark = self.check.begin();
        let mut on = None;
        if !self.is(Punct::Semicolon) {
            let e = self.expr(How::Full)?.0;
            on = Some(self.check.condition(at, "for", e)?);
        }
        self.expect(Punct::Semicolon)?;
        let step = if self.is(Punct::CloseParen) { None } else { Some(self.expr(How::Full)?.0) };
        let at = reach(at, self.expect(Punct::CloseParen)?);
        let hint = self.hint(attributes, OF_LOOP)?;
        self.within.push(true);
        open.push(Open::Loop { at, first, on, step, hint, mark });
        Ok(())
    }

    /// `while (on);` after `do` and its statement.
    fn close_late(&mut self, hint: Hint, mark: Mark, body: Made) -> Got<Made> {
        self.within.pop();
        self.depth -= 1;
        let at = self.at();
        if self.word() != Some(kw::WHILE) {
            return Err(self.unexpected());
        }
        self.bump();
        let on = self.in_parens()?.0;
        let at = reach(at, self.before);
        let on = Some(self.check.condition(at, "do", on)?);
        self.expect(Punct::Semicolon)?;
        let inside = self.check.end(mark);
        Ok((self.check.stmt(at, Do::Loop { first: Vec::new(), on, step: None, body: body.0, late: true, hint, inside }), around_loop(body.1)))
    }

    // ---- switch ----

    fn begin_switch(&mut self, open: &mut Vec<Open>, attributes: &[Attribute]) -> Got<()> {
        self.deeper()?;
        let at = self.at();
        self.bump();
        let on = self.in_parens()?.0;
        let at = reach(at, self.before);
        let on = self.check.condition(at, "switch", on)?;
        let hint = self.hint(attributes, OF_SWITCH)?;
        self.expect(Punct::OpenBrace)?;
        self.within.push(false);
        self.check.open();
        open.push(Open::Switch(Box::new(Switch { at, on, hint, mark: self.check.begin(), groups: Vec::new(), falls: Vec::new() })));
        Ok(())
    }

    /// `case 1:` or `default:`.
    fn label(&mut self, s: &mut Switch) -> Got<()> {
        if s.groups.last().is_some_and(|g| g.begun) {
            self.close_group(s);
        }
        let start = self.at();
        let is_default = self.word() == Some(kw::DEFAULT);
        self.bump();
        let mut value = None;
        if !is_default {
            let e = self.expr(How::Item)?.0;
            let Some(n) = self.check.whole(e) else {
                let (at, what) = (self.check.at(e), if self.check.numeric(e).is_some_and(|n| n.1.count() == 1) { "non-numeric" } else { "non-scalar" });
                return Err(self.error(at, 3020, format_args!("{what} case expression")));
            };
            value = Some(n as u32);
        }
        let label = (value, reach(start, self.expect(Punct::Colon)?));
        match s.groups.last_mut() {
            Some(g) if !g.begun => g.labels.push(label),
            _ => s.groups.push(Group { labels: vec![label], start, begun: false, list: List::default() }),
        }
        Ok(())
    }

    /// Its last token has just been read. fxc looks at the other groups before it stops.
    fn close_group(&mut self, s: &mut Switch) {
        if let Some(g) = s.groups.last()
            && g.list.flow == Flow::Goes
        {
            self.error(reach(g.start, self.before), 3533, format_args!("non-empty case statements must have break or return"));
            s.falls.push(self.before);
        }
    }

    fn close_switch(&mut self, mut s: Switch) -> Got<Made> {
        if !s.groups.last().is_some_and(|g| g.begun) {
            return Err(self.unexpected());
        }
        self.close_group(&mut s);
        self.bump();
        if !s.falls.is_empty() {
            for &at in s.falls.iter().filter(|_| s.groups.len() > 1) {
                self.error(at, 3537, format_args!("Fall-throughs in switch statements are not allowed."));
            }
            return Err(Stop);
        }
        self.twice(&s.groups)?;
        self.within.pop();
        self.check.close();
        self.depth -= 1;
        let flow = if s.groups.iter().all(|g| g.list.flow == Flow::Returns) { Flow::Returns } else { Flow::Goes };
        let cases = s.groups.into_iter().map(|g| Case { labels: g.labels.into_iter().map(|l| l.0).collect(), body: g.list.made }).collect();
        let inside = self.check.end(s.mark);
        Ok((self.check.stmt(s.at, Do::Switch { on: s.on, cases, hint: s.hint, inside }), flow))
    }

    /// Labels that are there twice. Which of the two fxc points at follows from how it sorts them.
    fn twice(&mut self, groups: &[Group]) -> Got<()> {
        let labels: Vec<(Option<u32>, Span)> = groups.iter().flat_map(|g| g.labels.iter().copied()).collect();
        let mut seen: BTreeMap<Option<u32>, (usize, Span)> = BTreeMap::new();
        for (n, &(value, at)) in labels.iter().enumerate() {
            let Some((before, earlier)) = seen.insert(value, (n, at)) else { continue };
            let Some(value) = value else {
                return Err(self.error(at, 3532, format_args!("error, duplicate default in switch statement")));
            };
            let at = if n == before + 1 || labels.len() == 2 { earlier } else { at };
            return Err(self.error(at, 3532, format_args!("error, duplicate case {value}")));
        }
        Ok(())
    }

    // ---- Attributes ----

    /// What the attributes before a statement ask for.
    fn hint(&mut self, attributes: &[Attribute], known: Known) -> Got<Hint> {
        let mut found: Vec<(Name, Hint)> = Vec::new();
        for a in attributes {
            let Some(&(name, hint)) = known.iter().find(|k| k.0 == a.name) else {
                self.unknown_attribute(a, known)?;
                continue;
            };
            let (hint, most) = if name == kw::UNROLL { (self.times(a, known)?, "1 or 0 parameters") } else { (Some(hint).filter(|_| a.values.is_empty()), "0 parameter(s)") };
            if a.values.len() > usize::from(name == kw::UNROLL) {
                let (text, count) = (self.check.names.text(name), a.values.len());
                self.check.report.warning(a.at, 3554, format_args!("can't match attribute {text}, {most} expected, found {count}"))?;
            }
            found.extend(hint.map(|h| (name, h)));
        }
        let Some(at) = attributes.first().map(|a| a.at) else { return Ok(Hint::None) };
        self.fits(at, &found, known)?;
        // `allow_uav_condition` says nothing of the others.
        Ok(found.iter().find(|f| f.1 != Hint::AllowAccess).or(found.first()).map_or(Hint::None, |f| f.1))
    }

    fn unknown_attribute(&mut self, a: &Attribute, known: Known) -> Got<()> {
        let mut list = String::new();
        for (n, (word, _)) in known.iter().enumerate() {
            list.push_str(if n == 0 { ", valid attributes are: " } else { ", " });
            list.push_str(self.check.names.str(*word));
        }
        let text = self.check.names.text(a.name);
        self.check.report.warning(a.at, 3554, format_args!("unknown attribute {text}, or attribute invalid for this statement{list}"))
    }

    /// `unroll(8)`. None: it cannot be used.
    fn times(&mut self, a: &Attribute, known: Known) -> Got<Option<Hint>> {
        let e = match *a.values.as_slice() {
            [] => return Ok(Some(Hint::Unroll(0))),
            [e] => e,
            _ => return Ok(None),
        };
        let kind = self.check.numeric(e).map(|n| n.0);
        match (kind, self.check.whole(e)) {
            (Some(kind), Some(n)) if !kind.is_float() => match u32::try_from(n) {
                Ok(n) if kind != Scalar::Bool => Ok(Some(Hint::Unroll(n))),
                _ => {
                    let at = self.check.at(e);
                    Err(self.error(at, 3084, format_args!("cannot match attribute unroll, non-uint parameters found")))
                }
            },
            _ => {
                self.check.report.warning(a.at, 3554, format_args!("cannot match attribute unroll, parameter 1 is expected to be of type int"))?;
                self.unknown_attribute(a, known)?;
                Ok(None)
            }
        }
    }

    /// Attributes that exclude each other.
    fn fits(&mut self, at: Span, found: &[(Name, Hint)], known: Known) -> Got<()> {
        let has = |name: Name| found.iter().any(|f| f.0 == name);
        for (n, (name, _)) in found.iter().enumerate() {
            if found.iter().take(n).any(|f| f.0 == *name) {
                let text = self.check.names.text(*name);
                return Err(self.error(at, 3524, format_args!("duplicate attribute {text}")));
            }
        }
        let mut good = Ok(());
        if known.iter().any(|k| k.0 == kw::CALL) && found.len() > 1 {
            good = Err(self.error(at, 3524, format_args!("can't use branch, flatten, call  or case attributes together")));
        }
        for (a, b) in [(kw::BRANCH, kw::FLATTEN), (kw::LOOP, kw::UNROLL), (kw::FASTOPT, kw::UNROLL)] {
            if has(a) && has(b) {
                let (a, b) = (self.check.names.text(a), self.check.names.text(b));
                good = Err(self.error(at, 3524, format_args!("can't use {a} and {b} attributes together")));
            }
        }
        good
    }
}

/// A `break` in a loop ends just that.
fn around_loop(body: Flow) -> Flow {
    if body == Flow::Returns { Flow::Returns } else { Flow::Goes }
}
