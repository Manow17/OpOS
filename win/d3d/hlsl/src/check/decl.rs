//! Declarations: variables, structs, buffers, functions.

use super::{Check, Meaning};
use crate::names::{Name, kw};
use crate::report::{Got, Span, Stop};
use crate::tree::{Attribute, Buffer, E, F, Function, Inside, Known, Role, S, V, Variable, What};
use crate::types::{Interpolation, Kind, Member, NO_END, Scalar, SemanticName, Struct, Ty, Type};
use alloc::vec;
use alloc::vec::Vec;
use opos_gputypes::shader::Stage;

/// The words before a type.
#[derive(Clone, Default)]
pub struct Mods {
    pub words: Vec<(Name, Span)>,
    /// See `Variable::called`.
    pub called: Option<Name>,
}

impl Mods {
    pub fn at(&self, w: Name) -> Option<Span> {
        self.words.iter().find(|x| x.0 == w).map(|x| x.1)
    }

    pub fn has(&self, w: Name) -> bool {
        self.at(w).is_some()
    }

    fn how(&self) -> Interpolation {
        Interpolation { flat: self.has(kw::NOINTERPOLATION), linear: self.has(kw::NOPERSPECTIVE), centroid: self.has(kw::CENTROID), sample: self.has(kw::SAMPLE) }
    }
}

/// What follows a name after `:`.
#[derive(Clone, Default)]
pub struct Binds {
    pub semantic: Option<SemanticName>,
    pub registers: Vec<Register>,
    /// `packoffset(c4.x)`.
    pub offset: Option<(Name, Option<(Name, Span)>, Span)>,
}

/// `register(ps_5_0, t0[2], space1)`.
#[derive(Clone)]
pub struct Register {
    pub at: Span,
    pub profile: Option<Name>,
    pub name: Name,
    pub index: Option<E>,
    pub space: Option<Name>,
}

pub struct Param {
    pub at: Span,
    pub name: Option<Name>,
    pub ty: Ty,
    pub mods: Mods,
    pub binds: Binds,
    pub default: Option<E>,
}

/// A function whose braces are open.
pub struct Open {
    pub function: F,
    mark: super::Mark,
    params: Vec<V>,
}

/// A struct whose braces are open; its scope stands in `Check::scopes`.
pub struct Body {
    pub ty: Ty,
    pub name: Name,
    /// Members from its base.
    base: usize,
    at: Span,
}

impl Check<'_> {
    pub fn redefined(&mut self, at: Span, name: Name) -> Stop {
        let text = self.names.text(name);
        self.report.error(at, 3003, format_args!("redefinition of '{text}'"))
    }

    fn add(&mut self, at: Span, name: Name, ty: Ty, role: Role) -> V {
        self.p.vars.push(Variable {
            name,
            at,
            ty,
            called: None,
            role,
            constant: false,
            precise: false,
            semantic: None,
            how: Interpolation::default(),
            known: None,
            written: false,
            changed: false,
            uniform: false,
            first: None,
        });
        V(self.p.vars.len() as u32 - 1)
    }

    fn at_var(&mut self, v: V) -> &mut Variable {
        &mut self.p.vars[v.0 as usize]
    }

    // ---- Variables ----

    /// A name after a type outside of functions, or in a constant buffer.
    pub fn global(&mut self, at: Span, name: Name, ty: Ty, mods: &Mods, binds: Binds) -> Got<V> {
        if self.scopes[0].contains_key(&name) || self.type_named(name).is_some() {
            return Err(self.redefined(at, name));
        }
        let text = self.names.text(name);
        if mods.has(kw::STATIC) && mods.has(kw::EXTERN) {
            return Err(self.report.error(at, 3007, format_args!("'{text}': extern global variables cannot be declared 'static'")));
        }
        let shared = mods.has(kw::GROUPSHARED);
        if shared && self.stage != Stage::Compute {
            let profile = self.profile;
            self.report.warning(at, 3579, format_args!("{profile} does not support groupshared, groupshared ignored"))?;
        }
        let object = self.p.types.object_in(ty);
        let objects = self.p.types.has_objects(ty);
        if mods.has(kw::STATIC) && objects && self.has_numbers(ty) {
            return Err(self.report.error(at, 3007, format_args!("'{text}': variables containing textures, samplers and UAVs can only be declared 'static' if the variable only contains resources")));
        }
        let role = if mods.has(kw::STATIC) || shared && self.stage != Stage::Compute || ty == Ty::VOID || ty == Ty::TEXT {
            Role::Static
        } else if shared {
            if !self.plain(ty) {
                return Err(self.report.error(at, 3010, format_args!("'{text}': groupshared variables cannot hold resources")));
            }
            Role::Shared
        } else if object.is_some_and(|o| matches!(o.kind, Kind::ConstantBuffer | Kind::TextureBuffer)) {
            return self.whole_buffer(at, name, ty, binds);
        } else if object.is_some() {
            Role::Resource(self.p.resources.len() as u32)
        } else {
            Role::Constant { buffer: self.inside.last().copied().unwrap_or(0), offset: u32::MAX }
        };
        if role == Role::Static && !objects || matches!(role, Role::Constant { .. }) {
            self.bounded(at, ty)?;
        }
        let v = self.add(at, name, ty, role);
        let constant = mods.has(kw::CONST) || matches!(role, Role::Constant { .. });
        let precise = mods.has(kw::PRECISE);
        let var = self.at_var(v);
        (var.constant, var.precise, var.semantic, var.how, var.called) = (constant, precise, binds.semantic, mods.how(), mods.called);
        if objects && role != Role::Static {
            if self.holds(&binds) {
                self.placed.insert(v);
            }
            self.resources_of(v, &binds, mods.has(kw::GLOBALLYCOHERENT))?;
        }
        match role {
            // An array of textures moves the numbers behind it.
            Role::Resource(_) => {
                let buffer = self.inside.last().copied().unwrap_or(0);
                self.p.buffers[buffer as usize].members.push(v);
            }
            Role::Constant { buffer, .. } => {
                if let Some(half) = self.half_in(ty) {
                    if self.flags & super::COMPATIBLE == 0 && self.model.0 >= 4 {
                        let (profile, half) = (self.profile, half.name());
                        return Err(self.report.error(at, 3650, format_args!("'{text}': global variables cannot use the '{half}' type in {profile}. To treat this variable as a float, use the backwards compatibility flag.")));
                    }
                }
                self.fixed = mods.has(kw::CONST).then_some(v);
                self.p.buffers[buffer as usize].members.push(v);
                self.offset_of(v, &binds)?;
            }
            _ => {}
        }
        self.scopes[0].insert(name, Meaning::Var(v));
        Ok(v)
    }

    fn has_numbers(&self, ty: Ty) -> bool {
        let mut objects = Vec::new();
        self.p.types.objects(ty, 0, &mut objects);
        objects.len() as u32 != self.p.types.leaves(ty)
    }

    fn half_in(&self, ty: Ty) -> Option<Scalar> {
        let mut ty = ty;
        while let Type::Array(of, _) = self.p.types.get(ty) {
            ty = of;
        }
        self.p.types.numeric(ty).map(|n| n.0).filter(|&s| s == Scalar::Half)
    }

    /// `ConstantBuffer<T> name[n]`.
    fn whole_buffer(&mut self, at: Span, name: Name, ty: Ty, binds: Binds) -> Got<V> {
        let Some(o) = self.p.types.object_in(ty) else { return Err(Stop) };
        let texture = o.kind == Kind::TextureBuffer;
        let register = self.buffer_register(at, texture, &binds)?;
        let count = match self.p.types.get(ty) {
            Type::Array(_, NO_END) => NO_END,
            Type::Array(..) => self.p.types.leaves(ty),
            _ => 1,
        };
        let v = self.add(at, name, ty, Role::Constant { buffer: self.p.buffers.len() as u32, offset: 0 });
        self.at_var(v).constant = true;
        let bytes = super::bind::bytes(&self.p.types, o.of).next_multiple_of(16);
        self.p.buffers.push(Buffer { name, at, texture, register, members: vec![v], bytes, count, whole: Some(o.of) });
        self.scopes[0].insert(name, Meaning::Var(v));
        Ok(v)
    }

    pub fn local(&mut self, at: Span, name: Name, ty: Ty, mods: &Mods) -> Got<V> {
        if let Some(there) = self.here(name) {
            let parameter = matches!(there, Meaning::Var(v) if matches!(self.p.var(*v).role, Role::Parameter { .. }));
            if parameter {
                let text = self.names.text(name);
                return Err(self.report.error(at, 3036, format_args!("redefinition of formal parameter '{text}'")));
            }
            return Err(self.redefined(at, name));
        }
        for (word, number) in [(kw::UNIFORM, 3047), (kw::EXTERN, 3006), (kw::GROUPSHARED, 3010), (kw::SHARED, 3009)] {
            if mods.has(word) {
                let (text, word) = (self.names.text(name), self.names.text(word));
                return Err(self.report.error(at, number, format_args!("'{text}': local variables cannot be declared '{word}'")));
            }
        }
        self.bounded(at, ty)?;
        let v = self.add(at, name, ty, if mods.has(kw::STATIC) { Role::Static } else { Role::Local });
        let var = self.at_var(v);
        (var.constant, var.precise) = (mods.has(kw::CONST), mods.has(kw::PRECISE));
        self.put(name, Meaning::Var(v));
        Ok(v)
    }

    /// Declared in a `for`: it lives on behind the loop, but the next one can take its name.
    pub fn loop_local(&mut self, at: Span, name: Name, ty: Ty, mods: &Mods) -> Got<V> {
        let before = matches!(self.here(name), Some(Meaning::Var(v)) if !matches!(self.p.var(*v).role, Role::Parameter { .. }));
        if before {
            let text = self.names.text(name);
            self.report.warning(at, 3078, format_args!("'{text}': loop control variable conflicts with a previous declaration in the outer scope; most recent declaration will be used"))?;
            if let Some(s) = self.scopes.last_mut() {
                s.remove(&name);
            }
        }
        self.local(at, name, ty, mods)
    }

    /// `= value`.
    pub fn first(&mut self, at: Span, var: V, value: E) -> Got<E> {
        let (ty, role, constant) = (self.p.var(var).ty, self.p.var(var).role, self.p.var(var).constant);
        let text = self.names.text(self.p.var(var).name);
        let list = matches!(self.p.expr(value).kind, What::List(_));
        if matches!(self.p.expr(value).kind, What::Comma(a, _) if !matches!(self.p.expr(a).kind, What::Comma(..))) {
            let at = self.at(value);
            self.report.warning(at, 3081, format_args!("potentially unintended use of a comma expression in a variable initializer"))?;
        }
        // `float a[] = { 1, 2, 3 }`.
        let ty = match self.p.types.get(ty) {
            Type::Array(of, NO_END) => {
                let (each, all) = (self.p.types.leaves(of), self.numbers_in(value));
                if each == 0 || all == 0 || all % each != 0 {
                    return Err(self.report.error(at, 3075, format_args!("'{text}': implicit array type does not match initial value")));
                }
                let ty = self.p.types.of(Type::Array(of, all / each));
                self.bounded(at, ty)?;
                self.at_var(var).ty = ty;
                ty
            }
            _ => ty,
        };
        let made = if list {
            match self.converted(at, value, ty, None)? {
                Some(e) => e,
                None => return Err(self.report.error(at, 3017, format_args!("'{text}': initializer does not match type"))),
            }
        } else {
            self.needs(at, value, ty, None)?
        };
        let known = self.p.expr(made).known.clone();
        match role {
            Role::Constant { .. } => {
                // The shader sees only what its caller put into the buffer.
                if self.fixed == Some(var) {
                    self.report.warning(at, 3207, format_args!("Initializer used on a global 'const' variable. This requires setting an external constant. If a literal is desired, use 'static const' instead."))?;
                }
                if known.is_none() {
                    return Err(self.report.error(at, 3011, format_args!("'{text}': initial value must be a literal expression")));
                }
                self.at_var(var).known = known;
            }
            Role::Static => {
                if !self.open.is_empty() && self.names_locals(made) {
                    let name = self.p.var(var).at;
                    return Err(self.report.error(name, 3691, format_args!("invalid variable reference in static variable initializer.  Locals cannot be used to initialize static variables")));
                }
                let known = known.map(|k| self.without_minus_zero(ty, &k));
                let var = self.at_var(var);
                (var.known, var.first) = (known, Some(made));
            }
            Role::Shared => {} // fxc forgets it without a word
            _ if constant => self.at_var(var).known = known,
            _ => {}
        }
        Ok(made)
    }

    /// A static's value that is known has no -0: fxc writes 0.
    fn without_minus_zero(&self, ty: Ty, k: &[u64]) -> Known {
        let mut scalars = Vec::new();
        self.p.types.scalars(ty, &mut scalars);
        let minus = |s: Scalar| if s == Scalar::Double { 1 << 63 } else { 1 << 31 };
        k.iter().zip(scalars).map(|(&bits, s)| if s.is_float() && bits == minus(s) { 0 } else { bits }).collect()
    }

    /// How many numbers a list has.
    fn numbers_in(&self, list: E) -> u32 {
        let (mut left, mut n) = (vec![list], 0u32);
        while let Some(e) = left.pop() {
            match &self.p.expr(e).kind {
                What::List(more) => left.extend(more),
                _ => n = n.saturating_add(self.p.types.leaves(self.ty(e))),
            }
        }
        n
    }

    /// Whether a value depends on a local variable or a parameter.
    fn names_locals(&self, value: E) -> bool {
        let mut left = vec![value];
        while let Some(e) = left.pop() {
            match &self.p.expr(e).kind {
                What::Variable(v) if matches!(self.p.var(*v).role, Role::Local | Role::Parameter { .. }) && !(self.p.var(*v).constant && self.p.var(*v).known.is_some()) => return true,
                kind => kind.parts(&mut |e| left.push(e)),
            }
        }
        false
    }

    /// After a declaration without `=`.
    pub fn without(&mut self, at: Span, var: V) -> Got<()> {
        let v = self.p.var(var);
        let (ty, role, text) = (v.ty, v.role, self.names.text(v.name));
        let resource = matches!(role, Role::Resource(_) | Role::Constant { .. }) && self.p.types.object_in(ty).is_some();
        if matches!(self.p.types.get(ty), Type::Array(_, NO_END)) && !(resource && self.model >= (5, 1)) {
            return Err(self.report.error(at, 3074, format_args!("'{text}': implicit array missing initial value")));
        }
        if v.constant && role == Role::Local {
            return Err(self.report.error(v.at, 3012, format_args!("'{text}': missing initial value")));
        }
        if role == Role::Static {
            // It begins as 0.
            let leaves = self.p.types.leaves(ty) as usize;
            if self.plain(ty) {
                self.at_var(var).known = Some(vec![0; leaves].into());
            }
        }
        Ok(())
    }

    // ---- Structs ----

    pub fn open_struct(&mut self, at: Span, name: Option<Name>, extends: Option<Ty>) -> Got<()> {
        if self.structs.len() >= 16 {
            return Err(self.report.error(at, 3000, format_args!("structs nest too deep")));
        }
        let given = name;
        let name = name.unwrap_or_else(|| self.names.of("<unnamed>"));
        if given.is_some_and(|n| self.here(n).is_some()) {
            return Err(self.redefined(at, name));
        }
        let (members, methods) = match extends.map(|b| self.p.types.get(b)) {
            Some(Type::Struct(n)) => {
                let s = &self.p.types.structs[n as usize];
                (s.members.clone(), s.methods.clone())
            }
            None => (Vec::new(), Vec::new()),
            Some(_) => {
                let text = self.names.text(name);
                return Err(self.report.error(at, 3000, format_args!("'{text}': the base has to be a struct")));
            }
        };
        let base = members.len();
        self.p.types.structs.push(Struct { name, base: extends.map(|b| (b, base)), members, methods });
        let ty = self.p.types.of(Type::Struct(self.p.types.structs.len() as u32 - 1));
        if given.is_some() {
            self.put(name, Meaning::Type(ty));
        }
        self.structs.push(Body { ty, name, base, at });
        self.enter_struct(ty);
        Ok(())
    }

    /// A scope with a struct's members and methods.
    fn enter_struct(&mut self, ty: Ty) {
        self.open();
        let Type::Struct(n) = self.p.types.get(ty) else { return };
        let s = &self.p.types.structs[n as usize];
        let (members, methods): (Vec<Name>, Vec<(Name, F)>) = (s.members.iter().map(|m| m.name).collect(), s.methods.clone());
        for (k, name) in members.into_iter().enumerate() {
            self.put(name, Meaning::Member(k as u32));
        }
        for (name, f) in methods {
            self.put_function(name, f);
        }
    }

    fn put_function(&mut self, name: Name, f: F) {
        match self.scopes.last_mut().and_then(|s| s.get_mut(&name)) {
            Some(Meaning::Functions(all)) => all.push(f),
            _ => self.put(name, Meaning::Functions(vec![f])),
        }
    }

    pub fn member(&mut self, at: Span, name: Name, ty: Ty, mods: &Mods, semantic: Option<SemanticName>) -> Got<()> {
        let Some(&Body { ty: own, name: outer, base, .. }) = self.structs.last() else { return Err(Stop) };
        if self.contains_open(ty) {
            let text = self.names.text(name);
            return Err(self.report.error(at, 3111, format_args!("'{text}': types cannot contain members of their own type")));
        }
        if matches!(self.p.types.get(ty), Type::Array(_, NO_END)) || ty == Ty::VOID {
            let text = self.names.text(name);
            return Err(self.report.error(at, 3074, format_args!("'{text}': implicit array missing initial value")));
        }
        if self.p.types.members(own)[base..].iter().any(|m| m.name == name) {
            let (outer, text) = (self.names.text(outer), self.names.text(name));
            return Err(self.report.error(at, 3003, format_args!("redefinition of '{outer}::{text}'")));
        }
        let number = self.p.types.members(own).len() as u32;
        self.p.types.grow(own, Member { name, ty, called: mods.called, semantic, how: mods.how(), precise: mods.has(kw::PRECISE) });
        self.bounded(at, own)?;
        self.put(name, Meaning::Member(number));
        Ok(())
    }

    fn contains_open(&self, ty: Ty) -> bool {
        match self.p.types.get(ty) {
            Type::Array(of, _) => self.contains_open(of),
            Type::Struct(_) => self.structs.iter().any(|b| b.ty == ty) || self.p.types.members(ty).iter().any(|m| self.contains_open(m.ty)),
            _ => false,
        }
    }

    /// `promised`: the interfaces it said that it has.
    pub fn close_struct(&mut self, promised: &[Ty]) -> Got<Ty> {
        let Some(body) = self.structs.pop() else { return Err(Stop) };
        let methods = |t: Ty| match self.p.types.get(t) {
            Type::Struct(n) => self.p.types.structs[n as usize].methods.clone(),
            _ => Vec::new(),
        };
        let own = methods(body.ty);
        let mut wrong = None;
        for &interface in promised {
            for (name, f) in methods(interface) {
                let (class, face, text) = (self.names.text(body.name), self.type_name(interface), self.names.text(name));
                match own.iter().find(|m| m.0 == name && self.same_params(m.1, f)).map(|m| self.p.function(m.1)) {
                    None => wrong = Some(self.report.error(body.at, 3108, format_args!("'{class}': class does not implement method {face}::{text}"))),
                    Some(m) if !self.p.types.same(m.ty, self.p.function(f).ty) => {
                        wrong = Some(self.report.error(m.at.start(), 3109, format_args!("'{class}::{text}': return type does not match overridden method")));
                    }
                    _ => {}
                }
            }
        }
        if let Some(stop) = wrong {
            return Err(stop);
        }
        self.close();
        self.p.types.settle(body.ty);
        Ok(body.ty)
    }

    // ---- Constant buffers ----

    pub fn open_buffer(&mut self, at: Span, texture: bool, name: Name, binds: Binds) -> Got<()> {
        let register = self.buffer_register(at, texture, &binds)?;
        self.inside.push(self.p.buffers.len() as u32);
        self.p.buffers.push(Buffer { name, at, texture, register, members: Vec::new(), bytes: 0, count: 1, whole: None });
        Ok(())
    }

    pub fn close_buffer(&mut self) {
        self.inside.pop();
    }

    // ---- Functions ----

    pub fn open_function(&mut self, at: Span, name: Name, ty: Ty, mods: &Mods, attributes: Vec<Attribute>, params: Vec<Param>, semantic: Option<SemanticName>) -> Got<F> {
        let own = self.type_named(name).is_some();
        let what = match self.scopes[0].get(&name) {
            Some(Meaning::Var(_)) => "variable",
            Some(Meaning::Type(_)) => "type",
            _ if own => "type",
            _ => "",
        };
        if !what.is_empty() {
            let text = self.names.text(name);
            return Err(self.report.error(at, 3003, format_args!("'{text}' already defined as a {what}")));
        }
        let before = match self.scopes[0].get(&name) {
            Some(Meaning::Functions(all)) => all.clone(),
            _ => Vec::new(),
        };
        let made = self.head(at, name, ty, mods, attributes, params, semantic, None)?;
        let f = self.known_head(at, name, made, &before)?;
        if !before.contains(&f) {
            match self.scopes[0].get_mut(&name) {
                Some(Meaning::Functions(all)) => all.push(f),
                _ => {
                    self.scopes[0].insert(name, Meaning::Functions(vec![f]));
                }
            }
        }
        self.enter_function(f);
        Ok(f)
    }

    /// A method's head, in its struct's braces.
    pub fn method_head(&mut self, at: Span, name: Name, ty: Ty, mods: &Mods, attributes: Vec<Attribute>, params: Vec<Param>, semantic: Option<SemanticName>) -> Got<F> {
        let Some(own) = self.structs.last().map(|b| b.ty) else { return Err(Stop) };
        let this = (!mods.has(kw::STATIC)).then_some(own);
        let made = self.head(at, name, ty, mods, attributes, params, semantic, Some((own, this.is_some())))?;
        let f = made;
        let Type::Struct(n) = self.p.types.get(own) else { return Err(Stop) };
        // A base's method of that kind is seen no more.
        let same: Vec<F> = self.p.types.structs[n as usize].methods.iter().filter(|m| m.0 == name && self.same_params(m.1, f)).map(|m| m.1).collect();
        for old in same {
            if self.p.function(old).owner == Some(own) {
                let (own, text) = (self.type_name(own), self.names.text(name));
                return Err(self.report.error(at.start(), 3003, format_args!("redefinition of '{own}::{text}'")));
            }
            self.p.types.structs[n as usize].methods.retain(|m| m.1 != old);
            if let Some(Meaning::Functions(all)) = self.scopes.last_mut().and_then(|s| s.get_mut(&name)) {
                all.retain(|&x| x != old);
            }
        }
        self.p.types.structs[n as usize].methods.push((name, f));
        self.put_function(name, f);
        Ok(f)
    }

    /// The body of a method whose head has been read.
    pub fn open_method(&mut self, f: F) -> Got<()> {
        if let Some(body) = self.structs.last() {
            self.p.types.settle(body.ty);
        }
        self.enter_function(f);
        Ok(())
    }

    /// `float S::f(float x) { ... }`.
    pub fn outer_method(&mut self, at: Span, own: Ty, name: Name, ty: Ty, mods: &Mods, attributes: Vec<Attribute>, params: Vec<Param>, semantic: Option<SemanticName>) -> Got<F> {
        let Type::Struct(n) = self.p.types.get(own) else {
            let own = self.type_name(own);
            return Err(self.report.error(at, 3000, format_args!("{own} does not have methods")));
        };
        let before: Vec<F> = self.p.types.structs[n as usize].methods.iter().filter(|m| m.0 == name).map(|m| m.1).collect();
        let is_static = before.iter().any(|&f| self.p.function(f).this.is_none());
        let made = self.head(at, name, ty, mods, attributes, params, semantic, Some((own, !is_static)))?;
        let f = self.known_head(at, name, made, &before)?;
        if !before.contains(&f) {
            let (own, text) = (self.type_name(own), self.names.text(name));
            return Err(self.report.error(at.start(), 3098, format_args!("'{own}::{text}': method not found in class")));
        }
        self.enter_struct(own);
        self.enter_function(f);
        Ok(f)
    }

    fn same_params(&self, a: F, b: F) -> bool {
        let own = |f: F| {
            let f = self.p.function(f);
            f.params[usize::from(f.this.is_some())..].iter().map(|&v| self.p.var(v).ty)
        };
        own(a).count() == own(b).count() && own(a).zip(own(b)).all(|(a, b)| self.p.types.same(a, b))
    }

    /// If the function was announced before, that one, with the new parameters.
    fn known_head(&mut self, at: Span, name: Name, made: F, before: &[F]) -> Got<F> {
        let own = self.p.function(made).owner.map(|t| self.type_name(t));
        let Some(old) = before.iter().copied().find(|&f| self.same_params(f, made)) else { return Ok(made) };
        if self.p.function(old).body.is_some() {
            let Some(own) = own else { return Err(self.redefined(at, name)) };
            let text = self.names.text(name);
            self.report.error(at, 3003, format_args!("redefinition of '{own}::{text}'"));
            return Err(self.report.error(at, 3126, format_args!("{own}::{text} did not match any prototype in the class")));
        }
        if !self.p.types.same(self.p.function(old).ty, self.p.function(made).ty) {
            let text = self.names.text(name);
            return Err(self.report.error(at, 3068, format_args!("'{text}': function return value differs from prototype")));
        }
        let mut new = self.p.function(made).clone();
        for (k, d) in self.p.function(old).defaults.iter().enumerate() {
            if new.defaults[k].is_none() {
                new.defaults[k] = *d;
            }
        }
        new.owner = new.owner.or(self.p.function(old).owner);
        self.p.functions[old.0 as usize] = new;
        Ok(old)
    }

    #[allow(clippy::too_many_arguments)]
    fn head(&mut self, at: Span, name: Name, ty: Ty, mods: &Mods, attributes: Vec<Attribute>, params: Vec<Param>, semantic: Option<SemanticName>, own: Option<(Ty, bool)>) -> Got<F> {
        let text = self.names.text(name);
        if matches!(self.p.types.get(ty), Type::Array(..)) {
            return Err(self.report.error(at, 3000, format_args!("'{text}': a function cannot return an array")));
        }
        let (mut list, mut defaults, mut primitive, mut this) = (Vec::new(), Vec::new(), None, None);
        if let Some((own, true)) = own {
            let v = self.add(at, kw::THIS, own, Role::Parameter { takes: true, gives: true });
            list.push(v);
            defaults.push(None);
            this = Some(v);
        }
        for p in params {
            let name = p.name.unwrap_or(kw::EMPTY);
            let word = self.names.text(name);
            if p.name.is_some() && list.iter().any(|&v| self.p.var(v).name == name) {
                return Err(self.redefined(p.at, name));
            }
            if p.ty == Ty::VOID {
                return Err(self.report.error(p.at, 3038, format_args!("'{word}': function parameters cannot be void")));
            }
            if matches!(self.p.types.get(p.ty), Type::Array(_, NO_END)) {
                return Err(self.report.error(p.at, 3072, format_args!("'{word}': array dimensions of function parameters must be explicit")));
            }
            self.bounded(p.at, p.ty)?;
            let gives = p.mods.has(kw::OUT) || p.mods.has(kw::INOUT);
            let takes = p.mods.has(kw::IN) || p.mods.has(kw::INOUT) || !gives;
            if gives && p.mods.has(kw::CONST) {
                return Err(self.report.error(p.at, 3046, format_args!("'{word}': output parameters cannot be declared 'const'")));
            }
            let default = match p.default {
                Some(e) => {
                    let at = self.at(e);
                    Some(self.needs(at, e, p.ty, None)?)
                }
                None => None,
            };
            if default.is_none() && defaults.last().is_some_and(Option::is_some) {
                return Err(self.report.error(p.at, 3044, format_args!("'{text}': missing default value for parameter '{word}'")));
            }
            primitive = primitive.or([kw::POINT, kw::LINE, kw::TRIANGLE, kw::LINEADJ, kw::TRIANGLEADJ].into_iter().find(|&w| p.mods.has(w)));
            let v = self.add(p.at, name, p.ty, Role::Parameter { takes, gives });
            let var = self.at_var(v);
            (var.constant, var.precise, var.semantic, var.how, var.uniform) = (p.mods.has(kw::CONST), p.mods.has(kw::PRECISE), p.binds.semantic, p.mods.how(), p.mods.has(kw::UNIFORM));
            if !p.binds.registers.is_empty() {
                self.params.push((v, p.binds));
            }
            list.push(v);
            defaults.push(default);
        }
        self.p.functions.push(Function {
            name,
            at,
            ty,
            params: list,
            defaults,
            semantic,
            precise: mods.has(kw::PRECISE),
            attributes,
            body: None,
            inside: Inside::default(),
            this,
            owner: own.map(|o| o.0),
            primitive,
        });
        Ok(F(self.p.functions.len() as u32 - 1))
    }

    fn enter_function(&mut self, f: F) {
        self.open();
        let params = self.p.function(f).params.clone();
        for &v in &params {
            let name = self.p.var(v).name;
            if name != kw::EMPTY && name != kw::THIS {
                self.put(name, Meaning::Var(v));
            }
        }
        let mark = self.begin();
        self.open.push(Open { function: f, mark, params });
    }

    /// Only announced.
    pub fn announce(&mut self, f: F) -> Got<()> {
        self.leave_function(f).map(|_| ())
    }

    fn leave_function(&mut self, f: F) -> Got<Inside> {
        let Some(open) = self.open.pop() else { return Err(Stop) };
        self.close();
        if self.p.function(f).owner.is_some() && self.structs.last().map(|b| b.ty) != self.p.function(f).owner {
            self.close(); // `S::f` opened the struct's names too
        }
        let mut inside = self.end(open.mark);
        inside.writes.retain(|v| !open.params.contains(v));
        Ok(inside)
    }

    pub fn close_function(&mut self, f: F, body: Vec<S>, _: Span) -> Got<()> {
        let inside = self.leave_function(f)?;
        let f = &mut self.p.functions[f.0 as usize];
        (f.inside, f.body) = (inside, Some(body));
        Ok(())
    }

    /// The value after `return`.
    pub fn returned(&mut self, at: Span, value: Option<E>) -> Got<Option<E>> {
        let Some(f) = self.open.last().map(|o| o.function) else { return Err(Stop) };
        let (ty, text) = (self.p.function(f).ty, self.names.text(self.p.function(f).name));
        match value {
            None if ty == Ty::VOID => Ok(None),
            None => Err(self.report.error(at, 3080, format_args!("'{text}': function must return a value"))),
            Some(_) if ty == Ty::VOID => Err(self.report.error(at, 3079, format_args!("'{text}': void functions cannot return a value"))),
            Some(e) => self.needs(at, e, ty, None).map(Some),
        }
    }
}
