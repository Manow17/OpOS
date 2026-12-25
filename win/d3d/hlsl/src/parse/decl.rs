//! Names after a type: variables, functions, members; and what follows them.

use super::Parser;
use super::expr::How;
use super::types::{BARE, DECLARED, PASSED};
use crate::check::{Binds, Mods, Param, Register};
use crate::names::{Name, kw};
use crate::pre::lex::reach;
use crate::report::{Got, Span};
use crate::token::{Punct, Tok};
use crate::tree::{Attribute, Do, E, F, S, V};
use crate::types::{SemanticName, Ty};
use alloc::collections::BTreeSet;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// A method whose body is read once all members are known.
pub struct Later {
    function: F,
    names: BTreeSet<Name>,
    /// Its opening brace.
    pos: usize,
    pack_rows: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Place {
    Global,
    Local,
    /// In the first part of `for`.
    Loop,
}

/// From `(` to the last thing before the body.
struct Head {
    params: Vec<Param>,
    names: BTreeSet<Name>,
    semantic: Option<SemanticName>,
    end: Span,
}

impl Parser<'_, '_> {
    // ---- Outside of functions ----

    /// Variables, a function or a struct.
    pub fn declaration(&mut self, attributes: Vec<Attribute>) -> Got<()> {
        let free = attributes.is_empty();
        let mut mods = self.mods(DECLARED)?;
        let alone = self.names_struct();
        let ty = self.full_type(&mods, free)?;
        mods.called = self.called;
        if alone && self.eat(Punct::Semicolon) {
            return Ok(());
        }
        if matches!(self.tok(), Tok::Name(_)) && self.peek() == Tok::Punct(Punct::OpenParen) {
            return self.function(ty, &mods, attributes);
        }
        if !free {
            self.new_name()?;
            return Err(self.unexpected());
        }
        self.variables(ty, &mods, Place::Global)?;
        self.expect(Punct::Semicolon)?;
        Ok(())
    }

    /// Whether a struct with a name comes, which needs no variable.
    pub fn names_struct(&self) -> bool {
        matches!(self.word(), Some(kw::STRUCT | kw::CLASS)) && matches!(self.peek(), Tok::Name(_))
    }

    pub fn typedef(&mut self) -> Got<()> {
        self.bump();
        let mods = self.mods(BARE)?;
        let of = self.full_type(&mods, true)?;
        let called = self.called;
        loop {
            let (name, at) = self.new_name()?;
            let ty = self.sized(of, at)?;
            let name = self.declared(name);
            self.check.typedef(at, name, ty, called)?;
            if !self.eat(Punct::Comma) {
                break;
            }
        }
        self.expect(Punct::Semicolon)?;
        Ok(())
    }

    /// The name under which the checker keeps what is declared here.
    fn declared(&mut self, name: Name) -> Name {
        if self.in_function {
            self.locals.insert(name);
        }
        self.full_name(name)
    }

    // ---- Variables ----

    /// `a[2] : register(c0) = 1, b`. Gives the statements that make them.
    pub fn variables(&mut self, ty: Ty, mods: &Mods, place: Place) -> Got<Vec<S>> {
        let (mut made, mut own) = (Vec::new(), BTreeSet::new());
        loop {
            let (name, at) = self.new_name()?;
            let ty = self.sized(ty, at)?;
            let whole = reach(at, self.before);
            let binds = self.binds(false)?;
            let first = place == Place::Loop && own.insert(name);
            let var = match place {
                Place::Global => {
                    self.annotations()?;
                    let name = self.declared(name);
                    self.check.global(at, name, ty, mods, binds)?
                }
                _ => {
                    self.bare_local(name, at, &binds)?;
                    self.locals.insert(name);
                    if first { self.check.loop_local(at, name, ty, mods)? } else { self.check.local(at, name, ty, mods)? }
                }
            };
            let value = self.value(var, at, whole)?;
            if place != Place::Global && !mods.has(kw::STATIC) {
                made.push(self.check.stmt(at, Do::Declare(var, value)));
            }
            if !self.eat(Punct::Comma) {
                return Ok(made);
            }
        }
    }

    /// Local variables have neither a semantic nor annotations.
    fn bare_local(&mut self, name: Name, at: Span, binds: &Binds) -> Got<()> {
        let what = if binds.semantic.is_some() || !binds.registers.is_empty() {
            (3043, "semantics")
        } else if self.annotations()? {
            (3040, "annotations")
        } else {
            return Ok(());
        };
        let text = self.check.names.text(name);
        Err(self.error(reach(at, self.before), what.0, format_args!("'{text}': local variables cannot have {}", what.1)))
    }

    /// `= value`, or states of Direct3D 9, which mean nothing here.
    /// `whole`: the name and what stands in `[ ]`.
    fn value(&mut self, var: V, at: Span, whole: Span) -> Got<Option<E>> {
        match self.tok() {
            Tok::Punct(Punct::Equal) => {
                self.bump();
                if matches!(self.word(), Some(kw::SAMPLER_STATE | kw::STATEBLOCK_STATE)) {
                    self.bump();
                    self.states()?;
                    return Ok(None);
                }
                let (e, end) = self.expr(How::First)?;
                self.check.first(reach(at, end), var, e).map(Some)
            }
            Tok::Punct(Punct::OpenBrace) => {
                self.states()?;
                Ok(None)
            }
            Tok::Punct(Punct::Comma | Punct::Semicolon) => {
                self.check.without(whole, var)?;
                Ok(None)
            }
            _ => Err(self.unexpected()),
        }
    }

    /// The type of `name[2][3]`.
    fn sized(&mut self, ty: Ty, at: Span) -> Got<Ty> {
        let counts = self.counts()?;
        if counts.is_empty() { Ok(ty) } else { self.check.array(reach(at, self.before), ty, &counts) }
    }

    // ---- After `:` ----

    /// Semantics and registers, any number of them.
    pub fn binds(&mut self, member: bool) -> Got<Binds> {
        let mut all = Binds::default();
        while self.is(Punct::Colon) {
            let start = self.at();
            self.bump();
            match self.word() {
                Some(kw::REGISTER) => {
                    let register = self.register()?;
                    if member {
                        return Err(self.error(register.at, 3202, format_args!("location semantics cannot be specified on members")));
                    }
                    all.registers.push(register);
                }
                Some(kw::PACKOFFSET) => {
                    all.offset = Some(self.offset()?);
                    if member || self.buffers == 0 {
                        return Err(self.error(reach(start, self.before), 3091, format_args!("packoffset is only allowed in a constant buffer")));
                    }
                }
                _ => {
                    let (name, end) = self.new_name()?;
                    all.semantic = Some(self.semantic(name, reach(start, end)));
                }
            }
        }
        Ok(all)
    }

    fn semantic(&mut self, name: Name, at: Span) -> SemanticName {
        let text = self.check.names.text(name);
        let word = text.trim_end_matches(|c: char| c.is_ascii_digit());
        let index = text[word.len()..].bytes().fold(0u32, |n, c| n.wrapping_mul(10).wrapping_add(u32::from(c - b'0')));
        SemanticName { name: self.check.names.of(word), index, at }
    }

    /// `register(ps_5_0, t3[1], space1)`.
    fn register(&mut self) -> Got<Register> {
        self.bump();
        self.expect(Punct::OpenParen)?;
        let (first, at) = self.new_name()?;
        let mut index = self.subscript()?;
        let mut more = [None, None];
        for next in &mut more {
            if !self.eat(Punct::Comma) {
                break;
            }
            *next = Some(self.new_name()?.0);
            index = self.subscript()?.or(index);
        }
        let at = reach(at, self.before);
        self.expect(Punct::CloseParen)?;
        let (profile, name, space) = match more {
            [None, _] => (None, first, None),
            [Some(space), None] if self.check.names.str(space).starts_with("space") => (None, first, Some(space)),
            [Some(name), space] => (Some(first), name, space),
        };
        Ok(Register { at, profile, name, index, space })
    }

    fn subscript(&mut self) -> Got<Option<E>> {
        if !self.eat(Punct::OpenSquare) {
            return Ok(None);
        }
        let (e, _) = self.expr(How::Full)?;
        self.expect(Punct::CloseSquare)?;
        Ok(Some(e))
    }

    /// `packoffset(c4.x)`; `c4[1]` is `c5`.
    #[allow(clippy::type_complexity)]
    fn offset(&mut self) -> Got<(Name, Option<(Name, Span)>, Span)> {
        self.bump();
        self.expect(Punct::OpenParen)?;
        let (mut name, at) = self.new_name()?;
        if let Some(e) = self.subscript()? {
            let more = self.check.whole(e).and_then(|n| u32::try_from(n).ok());
            let number = self.check.names.str(name).strip_prefix('c').and_then(|n| n.parse::<u32>().ok());
            if let Some(sum) = more.zip(number).and_then(|(a, b)| a.checked_add(b)) {
                name = self.check.names.of(&format!("c{sum}"));
            }
        }
        let part = if self.eat(Punct::Dot) { Some(self.new_name()?) } else { None };
        self.expect(Punct::CloseParen)?;
        Ok((name, part, at))
    }

    // ---- Functions ----

    fn function(&mut self, ty: Ty, mods: &Mods, attributes: Vec<Attribute>) -> Got<()> {
        let (name, at) = self.new_name()?;
        let head = self.head()?;
        let whole = reach(Span { first: at.last, ..at }, head.end);
        for (word, number) in [(kw::EXTERN, 3006), (kw::UNIFORM, 3047)] {
            if mods.has(word) {
                let (text, word) = (self.check.names.text(name), self.check.names.text(word));
                return Err(self.error(at, number, format_args!("'{text}': functions cannot be declared '{word}'")));
            }
        }
        let (f, around) = match self.of_struct(name) {
            Some((own, struct_name, name)) => {
                let around = core::mem::replace(&mut self.prefix, self.check.names.string(struct_name));
                (self.check.outer_method(whole, own, name, ty, mods, attributes, head.params, head.semantic)?, Some(around))
            }
            None => {
                let name = self.full_name(name);
                (self.check.open_function(whole, name, ty, mods, attributes, head.params, head.semantic)?, None)
            }
        };
        if self.eat(Punct::Semicolon) {
            self.check.announce(f)?;
        } else {
            self.function_body(f, head.names)?;
        }
        if let Some(around) = around {
            self.prefix = around;
        }
        Ok(())
    }

    /// Parameters, and what stands between them and `{` or `;`, which has to come.
    fn head(&mut self) -> Got<Head> {
        let params = self.params()?;
        let binds = self.binds(false)?;
        if let Some(r) = binds.registers.first() {
            self.check.report.warning(r.at, 3202, format_args!("location semantics do not apply to functions"))?;
        }
        self.annotations()?;
        let end = self.tokens[self.pos - 1].at;
        if !self.is(Punct::Semicolon) && !self.is(Punct::OpenBrace) {
            return Err(self.unexpected());
        }
        Ok(Head { names: params.iter().filter_map(|p| p.name).collect(), params, semantic: binds.semantic, end })
    }

    fn params(&mut self) -> Got<Vec<Param>> {
        self.expect(Punct::OpenParen)?;
        let mut all = Vec::new();
        if self.word() == Some(kw::VOID) && self.peek() == Tok::Punct(Punct::CloseParen) {
            self.bump();
        }
        if self.eat(Punct::CloseParen) {
            return Ok(all);
        }
        loop {
            match self.param() {
                Ok(p) => all.push(p),
                Err(_) if self.recover(Punct::CloseParen) => return Ok(all),
                Err(stop) => return Err(stop),
            }
            if !self.eat(Punct::Comma) {
                break;
            }
        }
        self.expect(Punct::CloseParen)?;
        Ok(all)
    }

    fn param(&mut self) -> Got<Param> {
        let mods = self.mods(PASSED)?;
        let ty = self.full_type(&mods, false)?;
        let (name, at) = self.new_name()?;
        let ty = self.sized(ty, at)?;
        let binds = self.binds(false)?;
        self.annotations()?;
        if self.is(Punct::OpenBrace) {
            self.states()?;
        }
        let default = if self.eat(Punct::Equal) { Some(self.expr(How::First)?.0) } else { None };
        Ok(Param { at, name: Some(name), ty, mods, binds, default })
    }

    fn function_body(&mut self, f: F, names: BTreeSet<Name>) -> Got<()> {
        self.expect(Punct::OpenBrace)?;
        // A struct in a function may have methods.
        let locals = core::mem::replace(&mut self.locals, names);
        let within = core::mem::take(&mut self.within);
        let inside = core::mem::replace(&mut self.in_function, true);
        let (body, end) = self.body()?;
        (self.locals, self.within, self.in_function) = (locals, within, inside);
        self.check.close_function(f, body, end)
    }

    // ---- Structs ----

    /// `struct S : Base { ... }`.
    pub fn structure(&mut self, named: bool) -> Got<(Ty, Span)> {
        let start = self.at();
        let interface = self.word() == Some(kw::INTERFACE);
        let class = interface || self.word() == Some(kw::CLASS);
        self.bump();
        let mut name = None;
        if class || matches!(self.tok(), Tok::Name(_)) {
            if !named {
                return Err(self.unexpected());
            }
            name = Some(self.new_name()?);
        }
        let (base, promised) = self.base()?;
        let from = self.before;
        self.expect(Punct::OpenBrace)?;
        let at = name.map_or(start, |n| n.1);
        if interface && (base.is_some() || !promised.is_empty()) {
            return Err(self.error(from, 3107, format_args!("interfaces cannot inherit from other types")));
        }
        let name = name.map(|n| self.declared(n.0));
        self.check.open_struct(at, name, base)?;

        let own = name.map_or_else(|| "<unnamed>".into(), |n| self.check.names.text(n));
        // Outside of functions the name has its prefix already.
        let inner = if name.is_some() && !self.in_function { String::from(&*own) } else { self.inside(&own)? };
        let (around, later) = (core::mem::replace(&mut self.prefix, inner), core::mem::take(&mut self.later));
        while !self.is(Punct::CloseBrace) {
            self.member(&own, interface)?;
        }
        self.methods()?;
        (self.prefix, self.later) = (around, later);
        let end = self.expect(Punct::CloseBrace)?;
        let ty = self.check.close_struct(&promised)?;
        if interface {
            self.check.interfaces.insert(ty);
        }
        Ok((ty, reach(start, end)))
    }

    /// The struct behind `:`, if there is one, and the interfaces.
    fn base(&mut self) -> Got<(Option<Ty>, Vec<Ty>)> {
        let mut promised = Vec::new();
        if !self.eat(Punct::Colon) {
            return Ok((None, promised));
        }
        let (ty, at) = self.ty(false, true)?;
        let mut end = None;
        // Interfaces only promise methods: nothing comes from them.
        let mut base = Some(ty).filter(|t| !self.check.interfaces.contains(t));
        if base.is_none() {
            promised.push(ty);
        }
        while self.eat(Punct::Comma) {
            let (ty, at) = self.ty(false, true)?;
            if self.check.interfaces.contains(&ty) {
                promised.push(ty);
            } else if base.replace(ty).is_some() {
                end = Some(at);
            }
        }
        match end {
            Some(end) => Err(self.error(reach(at, end), 3095, format_args!("multiple concrete base types specified"))),
            None => Ok((base, promised)),
        }
    }

    /// Members of one type, or a method, of the struct `own`.
    fn member(&mut self, own: &str, interface: bool) -> Got<()> {
        let attributes = self.attributes()?;
        let mut mods = self.mods(DECLARED)?;
        let of = self.full_type(&mods, false)?;
        mods.called = self.called;
        if matches!(self.tok(), Tok::Name(_)) && self.peek() == Tok::Punct(Punct::OpenParen) {
            return self.method(of, &mods, attributes, interface);
        }
        loop {
            let (name, at) = self.new_name()?;
            if interface {
                let text = self.check.names.text(name);
                return Err(self.error(at, 3104, format_args!("'{text}': interfaces cannot contain data")));
            }
            if !attributes.is_empty() {
                return Err(self.unexpected());
            }
            let ty = self.sized(of, at)?;
            let binds = self.binds(true)?;
            let text = self.check.names.text(name);
            if self.annotations()? {
                return Err(self.error(reach(at, self.before), 3040, format_args!("'{own}::{text}': struct/class members cannot have annotations")));
            }
            if mods.has(kw::STATIC) {
                let whole = self.check.names.of(&format!("{}::{text}", self.prefix));
                self.globals.insert(whole);
                let var = self.check.global(at, whole, ty, &mods, binds)?;
                self.value(var, at, at)?;
            } else {
                for (word, number) in [(kw::CONST, 3035), (kw::UNIFORM, 3047), (kw::EXTERN, 3006)] {
                    if mods.has(word) {
                        let word = self.check.names.text(word);
                        return Err(self.error(at, number, format_args!("'{text}': struct/class members cannot be declared '{word}'")));
                    }
                }
                self.check.member(at, name, ty, &mods, binds.semantic)?;
                if self.has_value()? {
                    return Err(self.error(reach(at, self.before), 3009, format_args!("'{own}::{text}': struct/class members cannot have default values")));
                }
            }
            if !self.eat(Punct::Comma) {
                break;
            }
        }
        self.expect(Punct::Semicolon)?;
        Ok(())
    }

    /// Reads a member's value, which it cannot have.
    fn has_value(&mut self) -> Got<bool> {
        if self.is(Punct::OpenBrace) {
            self.states()?;
        } else if self.eat(Punct::Equal) {
            self.expr(How::First)?;
        } else {
            return Ok(false);
        }
        Ok(true)
    }

    /// A method's head; its body is left for later.
    fn method(&mut self, ty: Ty, mods: &Mods, attributes: Vec<Attribute>, interface: bool) -> Got<()> {
        let (name, at) = self.new_name()?;
        let head = self.head()?;
        let whole = reach(Span { first: at.last, ..at }, head.end);
        let function = self.check.method_head(whole, name, ty, mods, attributes, head.params, head.semantic)?;
        if !self.eat(Punct::Semicolon) {
            if interface {
                let (own, text) = (&self.prefix, self.check.names.text(name));
                let own = own.clone();
                return Err(self.error(whole, 3106, format_args!("'{own}::{text}': interface methods cannot have bodies")));
            }
            self.later.push(Later { function, names: head.names, pos: self.pos, pack_rows: self.check.pack_rows });
            self.over_braces()?;
        }
        Ok(())
    }

    /// The bodies that were left out; what follows them is read again from where it stood.
    fn methods(&mut self) -> Got<()> {
        let list = core::mem::take(&mut self.later);
        if list.is_empty() {
            return Ok(());
        }
        let (pos, before, pack_rows, treat) = (self.pos, self.before, self.check.pack_rows, self.check.report.treat.clone());
        for method in list {
            (self.pos, self.check.pack_rows) = (method.pos, method.pack_rows);
            self.check.open_method(method.function)?;
            self.function_body(method.function, method.names)?;
        }
        (self.pos, self.before, self.check.pack_rows, self.check.report.treat) = (pos, before, pack_rows, treat);
        Ok(())
    }
}
