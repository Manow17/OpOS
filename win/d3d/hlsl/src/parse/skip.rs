//! What only effects (`.fx`) use, or Direct3D 9: annotations, states,
//! techniques. fxc reads it when it compiles a shader and leaves it out, and
//! so do we; only its grammar is looked at.

use super::Parser;
use super::expr::How;
use crate::names::{Name, kw};
use crate::report::Got;
use crate::token::{Punct, Tok};

impl Parser<'_, '_> {
    /// `<float x = 1; string y = "a";>`: whether there were any.
    pub fn annotations(&mut self) -> Got<bool> {
        if !self.eat(Punct::Less) {
            return Ok(false);
        }
        while !self.eat(Punct::Greater) {
            self.ty(false, false)?;
            let (name, at) = self.new_name()?;
            self.counts()?;
            if self.is(Punct::Semicolon) {
                let text = self.check.names.text(name);
                return Err(self.error(at, 3012, format_args!("'{text}': missing value")));
            }
            self.expect(Punct::Equal)?;
            self.expr(How::First)?;
            self.expect(Punct::Semicolon)?;
        }
        Ok(true)
    }

    /// `{ Filter = Linear; }`, or a list of such for an array.
    pub fn states(&mut self) -> Got<()> {
        self.expect(Punct::OpenBrace)?;
        if !self.is(Punct::OpenBrace) {
            return self.states_in();
        }
        loop {
            self.expect(Punct::OpenBrace)?;
            self.states_in()?;
            if !self.eat(Punct::Comma) || self.is(Punct::CloseBrace) {
                break;
            }
        }
        self.expect(Punct::CloseBrace)?;
        Ok(())
    }

    /// `Name[1] = value;` and, in a pass, `Name(...);`, up to `}`.
    fn states_in(&mut self) -> Got<()> {
        while !self.eat(Punct::CloseBrace) {
            match self.word() {
                None | Some(kw::IF | kw::ELSE | kw::FOR | kw::WHILE | kw::DO | kw::SWITCH | kw::CASE | kw::DEFAULT | kw::BREAK | kw::CONTINUE | kw::RETURN | kw::DISCARD | kw::ASM | kw::ASM_FRAGMENT) => {
                    return Err(self.unexpected());
                }
                Some(_) => self.bump(),
            }
            if self.eat(Punct::OpenParen) {
                self.over(Punct::CloseParen)?;
                self.expect(Punct::Semicolon)?;
                continue;
            }
            if self.eat(Punct::OpenSquare) {
                self.over(Punct::CloseSquare)?;
            }
            self.expect(Punct::Equal)?;
            if self.is(Punct::Semicolon) {
                return Err(self.unexpected());
            }
            self.over(Punct::Semicolon)?;
        }
        Ok(())
    }

    /// Up to `end`, and over it; brackets on the way have to close.
    fn over(&mut self, end: Punct) -> Got<()> {
        let mut deep = 0u32;
        loop {
            match self.tok() {
                Tok::Punct(p) if deep == 0 && p == end => {
                    self.bump();
                    return Ok(());
                }
                Tok::Punct(Punct::OpenParen | Punct::OpenBrace | Punct::OpenSquare) => deep += 1,
                Tok::Punct(Punct::CloseParen | Punct::CloseBrace | Punct::CloseSquare) if deep > 0 => deep -= 1,
                Tok::Punct(Punct::CloseParen | Punct::CloseBrace | Punct::CloseSquare) | Tok::End => return Err(self.unexpected()),
                _ => {}
            }
            self.bump();
        }
    }

    /// `{ ... }`, whatever is in it.
    pub fn over_braces(&mut self) -> Got<()> {
        self.expect(Punct::OpenBrace)?;
        self.over(Punct::CloseBrace)
    }

    /// `BlendState b { ... };` and its like.
    pub fn effect(&mut self) -> Got<()> {
        self.bump();
        loop {
            self.new_name()?;
            self.counts()?;
            self.binds(false)?;
            self.annotations()?;
            if self.is(Punct::OpenBrace) {
                self.states()?;
            } else if self.eat(Punct::Equal) {
                return self.over(Punct::Semicolon);
            }
            if !self.eat(Punct::Comma) {
                break;
            }
        }
        self.expect(Punct::Semicolon)?;
        Ok(())
    }

    fn is_word(&self, words: &[&str]) -> bool {
        self.word().is_some_and(|n| words.iter().any(|w| self.check.names.str(n).eq_ignore_ascii_case(w)))
    }

    pub fn is_technique(&self, name: Name) -> bool {
        name == kw::FXGROUP || self.is_word(&["technique", "technique10", "technique11"])
    }

    /// The word, then a name and annotations, which may be missing, and `{`.
    fn effect_head(&mut self) -> Got<()> {
        self.bump();
        if self.word().is_some_and(|n| !self.reserved.contains(&n)) {
            self.bump();
        }
        self.annotations()?;
        self.expect(Punct::OpenBrace)?;
        Ok(())
    }

    pub fn technique(&mut self) -> Got<()> {
        if self.word() == Some(kw::FXGROUP) {
            self.effect_head()?;
            while !self.eat(Punct::CloseBrace) {
                self.passes()?;
            }
            return Ok(());
        }
        self.passes()
    }

    fn passes(&mut self) -> Got<()> {
        if !self.is_word(&["technique", "technique10", "technique11"]) {
            return Err(self.unexpected());
        }
        self.effect_head()?;
        while !self.eat(Punct::CloseBrace) {
            if !self.is_word(&["pass"]) {
                return Err(self.unexpected());
            }
            self.effect_head()?;
            self.states_in()?;
        }
        Ok(())
    }
}
