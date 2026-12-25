//! Which function a call means: of those that take as many arguments the one
//! whose conversions are the least bad.

use super::{Check, Meaning, intrinsics, methods};
use crate::names::{Name, kw};
use crate::report::{Got, Span};
use crate::tree::{E, F, Role, V, What};
use crate::types::{Ty, Type};
use alloc::vec::Vec;
use opos_gputypes::shader::Stage;

impl Check<'_> {
    pub fn call(&mut self, at: Span, name: Name, name_at: Span, args: Vec<E>) -> Got<E> {
        let _ = name_at;
        match self.find(name) {
            Some(Meaning::Functions(all)) => {
                let all = all.clone();
                if self.fits(&all, &args) {
                    return self.choose_function(at, name, &all, None, args);
                }
                // One of the language's may be meant instead.
                if let Some(e) = self.scopes[0].get(&name).is_some().then(|| intrinsics::resolve(self, at, name, args.clone())).transpose()?.flatten() {
                    return Ok(e);
                }
                self.choose_function(at, name, &all, None, args)
            }
            Some(Meaning::Type(t)) => {
                let t = *t;
                self.make(at, t, args)
            }
            Some(_) => {
                let text = self.names.text(name);
                Err(self.report.error(at, 3005, format_args!("'{text}': identifier represents a variable, not a function")))
            }
            None => match intrinsics::resolve(self, at, name, args)? {
                Some(e) => Ok(e),
                None => Err(self.unknown(at, name)),
            },
        }
    }

    /// The parameters that are written in the call.
    fn asked(&self, f: F) -> &[V] {
        let f = self.p.function(f);
        &f.params[usize::from(f.this.is_some())..]
    }

    fn takes(&self, f: F, count: usize) -> bool {
        let (params, function) = (self.asked(f).len(), self.p.function(f));
        let must = function.defaults[function.params.len() - params..].iter().filter(|d| d.is_none()).count();
        (must..=params).contains(&count)
    }

    /// How bad the call of `f` would be.
    fn price(&self, f: F, args: &[E]) -> Option<u32> {
        if !self.takes(f, args.len()) {
            return None;
        }
        let one = |(&v, &e): (&V, &E)| {
            let (var, from) = (self.p.var(v), self.ty(e));
            let there = match self.p.expr(e).kind {
                What::List(_) => Some(0),
                _ => self.cost(from, var.ty),
            };
            match var.role {
                Role::Parameter { gives: true, takes } => {
                    let back = self.cost(var.ty, from).filter(|_| self.p.types.leaves(from) == self.p.types.leaves(var.ty));
                    if takes { Some(there?.max(back?)) } else { back }
                }
                _ => there,
            }
        };
        self.asked(f).iter().zip(args).try_fold(0u32, |sum, x| Some(sum.saturating_add(one(x)?)))
    }

    fn fits(&self, all: &[F], args: &[E]) -> bool {
        all.iter().any(|&f| self.price(f, args).is_some())
    }

    fn choose_function(&mut self, at: Span, name: Name, all: &[F], of: Option<E>, args: Vec<E>) -> Got<E> {
        let prices: Vec<(u32, F)> = all.iter().filter_map(|&f| Some((self.price(f, &args)?, f))).collect();
        if let Some(&(least, f)) = prices.iter().min_by_key(|p| p.0) {
            if prices.iter().filter(|p| p.0 == least).count() > 1 {
                let text = self.names.text(name);
                return Err(self.report.error(at, 3067, format_args!("'{text}': ambiguous function call")));
            }
            return self.call_function(at, name, f, of, args);
        }
        // None: the last that takes as many says what is wrong.
        match all.iter().rev().copied().find(|&f| self.takes(f, args.len())) {
            Some(f) => self.call_function(at, name, f, of, args),
            None => {
                let (text, count) = (self.names.text(name), args.len());
                match all.first().and_then(|&f| self.p.function(f).owner) {
                    Some(owner) => {
                        let (owner, count) = (self.type_name(owner), count + usize::from(of.is_some()));
                        let owner = owner.trim_start_matches("struct ");
                        Err(self.report.error(at, 3013, format_args!("'{owner}::{text}': no matching {count} parameter method")))
                    }
                    None => Err(self.report.error(at, 3013, format_args!("'{text}': no matching {count} parameter function"))),
                }
            }
        }
    }

    /// `of`: the object of a method, None: this method's own.
    fn call_function(&mut self, at: Span, name: Name, f: F, of: Option<E>, args: Vec<E>) -> Got<E> {
        let function = self.p.function(f).clone();
        let mut all = Vec::with_capacity(function.params.len());
        if let Some(this) = function.this {
            let of = match (of, self.this()) {
                (Some(of), _) => of,
                (None, Some(own)) => self.variable(at, own),
                _ => {
                    let text = self.names.text(name);
                    return Err(self.report.error(at, 3000, format_args!("'{text}': a method needs an object")));
                }
            };
            all.push(self.front(at, of, this)?);
        } else if of.is_some() {
            let text = self.names.text(name);
            return Err(self.report.error(at, 3099, format_args!("'{text}': static methods cannot be called on objects")));
        }
        let own = usize::from(function.this.is_some());
        let given = args.len();
        for (e, &v) in args.into_iter().zip(&function.params[own..]) {
            let (role, ty) = (self.p.var(v).role, self.p.var(v).ty);
            let e = match role {
                Role::Parameter { gives: true, takes } => {
                    if takes {
                        self.needs(at, e, ty, Some(name))?;
                    }
                    self.gives(at, e, ty, Some(name))?
                }
                _ => self.needs(at, e, ty, Some(name))?,
            };
            all.push(e);
        }
        for d in &function.defaults[own + given..] {
            all.extend(*d);
        }
        // What it does, its caller does.
        if function.body.is_some() {
            self.written.extend(&function.inside.writes);
            if function.inside.slopes {
                self.note_slopes();
            }
            if function.inside.literal {
                self.note_literal();
            }
        } else if self.stage == Stage::Pixel {
            self.note_slopes(); // it is not known yet
        }
        Ok(self.expr(at, function.ty, What::Call(f, all)))
    }

    /// The object of a method as the type that has the method. A constant one
    /// cannot be written, so the method works on a copy.
    fn front(&mut self, at: Span, of: E, this: V) -> Got<E> {
        let (from, to) = (self.ty(of), self.p.var(this).ty);
        if self.p.expr(of).place {
            self.writes(at, of)?;
        }
        if from == to {
            return Ok(of);
        }
        let place = self.p.expr(of).place;
        let e = self.expr(at, to, What::Front(of));
        self.p.exprs[e.0 as usize].place = place;
        Ok(e)
    }

    /// `a.f(x)`.
    pub fn method(&mut self, at: Span, of: E, name: Name, name_at: Span, args: Vec<E>) -> Got<E> {
        let _ = name_at;
        let ty = self.ty(of);
        match self.p.types.get(ty) {
            Type::Struct(n) => {
                let all: Vec<F> = self.p.types.structs[n as usize].methods.iter().filter(|m| m.0 == name).map(|m| m.1).collect();
                if all.is_empty() {
                    let (ty, text) = (self.type_name(ty), self.names.text(name));
                    return Err(self.report.error(at, 3088, format_args!("{ty} does not have method '{text}'")));
                }
                self.choose_function(at, name, &all, Some(of), args)
            }
            Type::Object(_) => methods::resolve(self, at, of, name, args),
            _ => {
                let ty = self.type_name(ty);
                Err(self.report.error(at, 3087, format_args!("{ty} object does not have methods")))
            }
        }
    }

    /// `S::f(x)`.
    pub fn static_call(&mut self, at: Span, own: Ty, name: Name, name_at: Span, args: Vec<E>) -> Got<E> {
        let _ = name_at;
        let all: Vec<F> = match self.p.types.get(own) {
            Type::Struct(n) => self.p.types.structs[n as usize].methods.iter().filter(|m| m.0 == name).map(|m| m.1).collect(),
            _ => Vec::new(),
        };
        if all.is_empty() || name == kw::EMPTY {
            let (own, text) = (self.type_name(own), self.names.text(name));
            return Err(self.report.error(at, 3088, format_args!("{own} does not have method '{text}'")));
        }
        self.choose_function(at, name, &all, None, args)
    }
}
