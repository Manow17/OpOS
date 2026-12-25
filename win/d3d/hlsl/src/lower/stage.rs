//! From the outside in and back: what the shader's own function takes from
//! the pipeline, what it gives, and the variables that live as long as it runs.

use super::layout::Layout;
use super::place::{Place, Root, Vals};
use super::signature::{self, Item, Link, Side, Signature};
use super::{Home, List, Lower};
use crate::check::known::form;
use crate::report::{Got, Span, Stop};
use crate::tree::{Do, E, F, Role, S, V, What};
use crate::types::{Interpolation, Kind, Scalar, SemanticName, Ty, Type};
use alloc::collections::BTreeSet;
use alloc::vec;
use alloc::vec::Vec;
use opos_gputypes::Topology;
use opos_gputypes::front::slot;
use opos_shader::{Bin, Interpolate, Io, Op, Place as Memory, Shape, Stage, SysValue, Type as Form, Value};

/// What one shader's parameters say.
#[derive(Clone, Default)]
pub struct Signatures {
    pub inputs: Signature,
    /// By stream; all but a geometry shader have one.
    pub outputs: Vec<Signature>,
    /// A patch's constants.
    pub patch: Signature,
}

/// The slots of a signature, as a shader declares them.
pub fn slots(s: &Signature) -> Vec<Io> {
    let mut all: Vec<Io> = Vec::new();
    for &(slot, component, kind, system) in &s.slots {
        let i = slot as usize;
        if all.len() <= i {
            all.resize(i + 1, Io { mask: 0, kind: Interpolate::Flat, system: None });
        }
        all[i] = Io { mask: all[i].mask | 1 << component, kind, system };
    }
    all
}

/// What a parameter of the shader's own function is.
#[derive(Clone, Copy, PartialEq)]
enum Part {
    /// Numbers that come, go, or both.
    Plain { takes: bool, gives: bool },
    /// Of each of the primitive's vertices.
    Vertices(Ty),
    /// Control points that the hull shader's first part made.
    Points(Ty),
    Stream(Ty),
}

impl Lower<'_> {
    /// Every variable that the function, and what it calls, names.
    fn reached(&self, f: F) -> BTreeSet<V> {
        let p = self.p;
        let (mut functions, mut seen, mut exprs, mut stmts): (Vec<F>, BTreeSet<F>, Vec<E>, Vec<S>) = (vec![f], BTreeSet::from([f]), Vec::new(), Vec::new());
        let mut vars = BTreeSet::new();
        loop {
            if let Some(e) = exprs.pop() {
                let kind = &p.expr(e).kind;
                match kind {
                    &What::Variable(v) if vars.insert(v) => exprs.extend(p.var(v).first),
                    &What::Call(f, _) if seen.insert(f) => functions.push(f),
                    _ => {}
                }
                kind.parts(&mut |e| exprs.push(e));
            } else if let Some(s) = stmts.pop() {
                match &p.stmt(s).kind {
                    Do::Expr(e) => exprs.push(*e),
                    Do::Declare(_, e) | Do::Return(e) => exprs.extend(*e),
                    Do::Block(all) => stmts.extend(all),
                    Do::If { on, then, other, .. } => {
                        exprs.push(*on);
                        stmts.push(*then);
                        stmts.extend(*other);
                    }
                    Do::Loop { first, on, step, body, .. } => {
                        stmts.extend(first);
                        exprs.extend(on.iter().chain(step));
                        stmts.push(*body);
                    }
                    Do::Switch { on, cases, .. } => {
                        exprs.push(*on);
                        cases.iter().for_each(|c| stmts.extend(&c.body));
                    }
                    Do::Nothing | Do::Break | Do::Continue | Do::Discard => {}
                }
            } else if let Some(f) = functions.pop() {
                stmts.extend(p.function(f).body.iter().flatten());
            } else {
                return vars;
            }
        }
    }

    /// Variables from outside of functions: the group's, and those with a value.
    fn globals(&mut self, f: F) -> Got<()> {
        let p = self.p;
        let mut shared = 0u32;
        let reached = self.reached(f);
        for &v in &reached {
            let var = p.var(v);
            match var.role {
                Role::Shared => {
                    let (size, align) = crate::check::bind::tight(&p.types, var.ty);
                    let at = shared.next_multiple_of(align.max(4));
                    shared = at.saturating_add(size);
                    self.homes.insert(v, Home::Memory(Memory::Shared, at));
                }
                Role::Constant { .. } if var.written => {
                    let place = self.path_of(v)?;
                    let value = self.load_place(&place);
                    self.new_home(v, Some(value))?;
                }
                _ => {}
            }
        }
        self.c.shader.shared = shared.next_multiple_of(4);
        for &v in reached.iter().filter(|&&v| p.var(v).role == Role::Static) {
            let var = p.var(v);
            if self.homes.contains_key(&v) || var.known.is_some() && !var.changed && !self.moved.contains(&v) {
                continue;
            }
            let value = match (&var.known, var.first) {
                (Some(k), _) => Some(self.constants(var.ty, k)),
                (None, Some(e)) => Some(self.value(e)?),
                _ => None,
            };
            self.new_home(v, value)?;
        }
        Ok(())
    }

    fn part_of(&self, v: V) -> Part {
        let var = self.p.var(v);
        match self.p.types.get(var.ty) {
            Type::Object(o) if o.kind == Kind::InputPatch || o.kind == Kind::OutputPatch && self.stage == Stage::Domain => Part::Vertices(o.of),
            Type::Object(o) if o.kind == Kind::OutputPatch => Part::Points(o.of),
            Type::Object(o) if o.kind.is_stream() => Part::Stream(o.of),
            Type::Array(of, _) if self.stage == Stage::Geometry => Part::Vertices(of),
            _ => match var.role {
                Role::Parameter { takes, gives } => Part::Plain { takes, gives },
                _ => Part::Plain { takes: false, gives: false },
            },
        }
    }

    fn signature(&mut self, side: Side, stream: u8, items: &[Item]) -> Got<Signature> {
        signature::build(self.p, self.names, self.report, self.entry, side, stream, items)
    }

    /// Whether the stage has parameters of these sorts.
    fn sorts(&mut self, f: F, parts: &[(V, Part)], patch: bool) -> Got<()> {
        let name = self.names.str(self.p.function(f).name);
        let mut points = 0;
        for &(v, part) in parts {
            let var = self.p.var(v);
            let kind = self.p.types.object(var.ty).map(|o| o.kind);
            points += u32::from(kind == Some(Kind::OutputPatch));
            let wrong = match kind {
                Some(Kind::InputPatch) if !matches!(self.stage, Stage::Hull | Stage::Geometry) => "InputPatch inputs can only be used in hull and geometry (5_0+) shaders",
                Some(Kind::OutputPatch) if self.stage != Stage::Domain && !patch => "OutputPatch inputs can only be used in the domain shaders and a hull shader's patch constant function",
                Some(Kind::OutputPatch) if points > 1 => "may only have one OutputPatch parameter",
                _ => "",
            };
            if !wrong.is_empty() {
                return Err(self.report.error(var.at, 3658, format_args!("'{name}': {wrong}")));
            }
            let own = |s: SemanticName| ["SV_PrimitiveID", "SV_GSInstanceID"].iter().any(|n| n.eq_ignore_ascii_case(self.names.str(s.name)));
            if self.stage == Stage::Geometry && matches!(part, Part::Plain { takes: true, .. }) && !var.semantic.is_some_and(own) {
                let param = self.names.str(var.name);
                return Err(self.report.error(var.at, 3514, format_args!("'{name}': input parameter '{param}' must have a geometry specifier")));
            }
        }
        Ok(())
    }

    /// The whole of one shader. `patch`: the hull shader's part that runs once a patch.
    pub fn write_shader(&mut self, f: F, patch: bool) -> Got<()> {
        let p = self.p;
        let function = p.function(f);
        let parts: Vec<(V, Part)> = function.params.iter().filter(|&&v| matches!(p.var(v).role, Role::Parameter { .. })).map(|&v| (v, self.part_of(v))).collect();
        let item = |v: V, ty: Ty| Item { ty, semantic: p.var(v).semantic, how: p.var(v).how, at: p.var(v).at, var: Some(v) };
        let result = (function.ty != Ty::VOID).then_some(Item { ty: function.ty, semantic: function.semantic, how: Interpolation::default(), at: function.at, var: None });

        self.sorts(f, &parts, patch)?;

        // What comes.
        let vertices: Vec<Item> = parts.iter().filter_map(|&(v, part)| if let Part::Vertices(of) = part { Some(item(v, of)) } else { None }).collect();
        let plain: Vec<Item> = parts.iter().filter(|x| matches!(x.1, Part::Plain { takes: true, .. })).map(|x| item(x.0, p.var(x.0).ty)).collect();
        let mut made = Signatures::default();
        let split = self.stage == Stage::Domain || self.stage == Stage::Hull;
        let mut plain_links;
        let mut vertex_links;
        if split {
            made.inputs = self.signature(Side::In, 0, &vertices)?;
            let s = self.signature(if self.stage == Stage::Domain { Side::Patch } else { Side::In }, 0, &plain)?;
            (vertex_links, plain_links) = (made.inputs.links.clone(), s.links.clone());
            if self.stage == Stage::Domain {
                made.patch = s;
            }
        } else {
            let mut all: Vec<Item> = Vec::new();
            for &(v, part) in &parts {
                match part {
                    Part::Vertices(of) => all.push(item(v, of)),
                    Part::Plain { takes: true, .. } => all.push(item(v, p.var(v).ty)),
                    _ => {}
                }
            }
            made.inputs = self.signature(Side::In, 0, &all)?;
            (vertex_links, plain_links) = (Vec::new(), Vec::new());
            let mut at = 0;
            for &(v, part) in &parts {
                let (ty, to) = match part {
                    Part::Vertices(of) => (of, &mut vertex_links),
                    Part::Plain { takes: true, .. } => (p.var(v).ty, &mut plain_links),
                    _ => continue,
                };
                let count = p.types.leaves(ty) as usize;
                to.extend_from_slice(&made.inputs.links[at..at + count]);
                at += count;
            }
        }
        self.set_shape(patch, &made);
        self.globals(f)?;

        // Each parameter its place.
        let (mut plain_links, mut vertex_links) = (plain_links.into_iter(), vertex_links.into_iter());
        for &(v, part) in &parts {
            let ty = p.var(v).ty;
            match part {
                Part::Vertices(of) => {
                    let links = vertex_links.by_ref().take(p.types.leaves(of) as usize).collect();
                    self.list_of(v, links, self.stage == Stage::Domain);
                }
                Part::Points(of) => {
                    let s = self.signature(Side::Out, 0, &[item(v, of)])?;
                    let points = slots(&s);
                    if let Shape::Patch { points: p, .. } = &mut self.c.shader.shape {
                        *p = points;
                    }
                    self.list_of(v, s.links, true);
                }
                Part::Stream(of) => {
                    let n = self.streams.len();
                    if n > 3 {
                        return Err(self.report.error(p.var(v).at, 3000, format_args!("a geometry shader has four streams at most")));
                    }
                    let s = self.signature(Side::Out, n as u8, &[Item { how: Interpolation::default(), ..item(v, of) }])?;
                    self.streams.push((of, s));
                    let n = self.c.u32(n as u32);
                    self.homes.insert(v, Home::Place(Place::values(ty, vec![n])));
                }
                Part::Plain { takes: true, .. } => {
                    let links: Vec<Link> = plain_links.by_ref().take(p.types.leaves(ty) as usize).collect();
                    let scalars = self.scalars(ty);
                    let mut value = Vals::with_capacity(links.len());
                    for (link, s) in links.into_iter().zip(scalars) {
                        value.push(self.input(link, s));
                    }
                    self.new_home(v, Some(value))?;
                }
                Part::Plain { .. } => self.new_home(v, None)?,
            }
        }

        self.c.shader.outputs = self.stream_slots();
        let value = self.inline(f)?;
        let shared = self.c.shader.shared;
        if shared > opos_shader::check::SHARED {
            let profile = &self.entry.profile;
            return Err(self.report.plain(4586, format_args!("The total amount of group shared memory ({shared} bytes) exceeds the {profile} limit of 32768 bytes")));
        }
        let kinds = parts.iter().filter(|x| matches!(x.1, Part::Stream(_))).map(|x| self.p.types.object(p.var(x.0).ty).map(|o| o.kind));
        let lines = kinds.enumerate().any(|(n, k)| self.emits >> n & 1 != 0 && k != Some(Kind::PointStream));
        if self.stage == Stage::Geometry && !matches!(self.entry.shape, Shape::Geometry { output: Topology::Points, .. }) {
            // Only streams of points can be several; those without vertices are none.
            self.streams.truncate(8 - self.emits.leading_zeros() as usize);
            self.c.shader.outputs = self.stream_slots();
        }
        if self.emits.count_ones() > 1 && lines {
            return Err(self.report.plain(4592, format_args!("when multiple GS output streams are used they must be pointlists")));
        }

        // What goes.
        let side = if patch { Side::Patch } else { Side::Out };
        let given: Vec<V> = parts.iter().filter(|x| matches!(x.1, Part::Plain { gives: true, .. })).map(|x| x.0).collect();
        let items: Vec<Item> = result.into_iter().chain(given.iter().map(|&v| item(v, p.var(v).ty))).collect();
        if self.stage == Stage::Compute && !items.is_empty() {
            let name = self.names.str(function.name);
            if result.is_some_and(|r| r.semantic.is_none() && self.p.types.numeric(r.ty).is_some()) {
                self.report.error(function.at, 3503, format_args!("'{name}': function return value missing semantics"));
            }
            let at = items.iter().rfind(|i| i.var.is_some() || i.semantic.is_some()).map(|i| i.at);
            return Err(at.map_or(Stop, |at| self.report.error(at, 3507, format_args!("'{name}': Compute shaders can't return values, outputs must be written in writable resources (UAVs)."))));
        }
        if self.stage == Stage::Geometry {
            made.outputs = core::mem::take(&mut self.streams).into_iter().map(|s| s.1).collect();
        } else if self.stage != Stage::Compute {
            let s = self.signature(side, 0, &items)?;
            let mut all: Vec<(Value, Scalar)> = value.into_iter().zip(self.scalars(function.ty)).collect();
            for v in given {
                let place = self.path_of(v)?;
                let value = self.load_place(&place);
                all.extend(value.into_iter().zip(self.scalars(p.var(v).ty)));
            }
            self.c.shader.outputs = slots(&s);
            let mut left = &all[..];
            for i in &items {
                let (own, rest) = left.split_at((p.types.leaves(i.ty) as usize).min(left.len()));
                left = rest;
                if own.iter().any(|v| self.c.unset.of(v.0).is_some()) {
                    let name = self.names.str(i.var.map_or(function.name, |v| p.var(v).name));
                    self.report.warning(i.at, 3578, format_args!("Output value '{name}' is not completely initialized"))?;
                }
            }
            self.outputs(&s.links, &all, 0);
            if patch {
                made.patch = s;
            } else {
                made.outputs = vec![s];
            }
        }
        self.signatures = made;
        Ok(())
    }

    pub fn take_signatures(&mut self) -> Signatures {
        core::mem::take(&mut self.signatures)
    }

    fn set_shape(&mut self, patch: bool, made: &Signatures) {
        let s = &mut self.c.shader;
        (s.early, s.group) = (self.entry.early, self.entry.group);
        s.shape = match &self.entry.shape {
            &Shape::Hull { input, output, .. } if patch => Shape::Patch { input, output, points: Vec::new() },
            Shape::Domain { domain, count, .. } => Shape::Domain { domain: *domain, count: *count, points: slots(&made.inputs) },
            other => other.clone(),
        };
        s.inputs = slots(if self.stage == Stage::Domain { &made.patch } else { &made.inputs });
    }

    /// The slots of a geometry shader's streams, one after the other.
    fn stream_slots(&self) -> Vec<Io> {
        let mut all: Vec<Io> = Vec::new();
        for (n, (_, s)) in self.streams.iter().enumerate() {
            if n > 0 {
                all.resize(n * slot::STREAM as usize, Io { mask: 0, kind: Interpolate::Flat, system: None });
            }
            all.extend(slots(s));
        }
        all
    }

    fn list_of(&mut self, v: V, links: Vec<Link>, points: bool) {
        self.lists.push(List { links, points });
        self.homes.insert(v, Home::Place(Place::new(self.p.var(v).ty, Root::Vertices { list: self.lists.len() - 1, vertex: None }, 0)));
    }

    // ---- Numbers from outside ----

    /// A number that arrives in 32 bits, as what it is declared to be.
    fn arrived(&mut self, s: Scalar, make: Op) -> Value {
        let t = match form(s) {
            Form::F32 => Form::F32,
            _ => Form::I32,
        };
        let v = self.c.op_as(Some(t), 1, make)[0];
        if s == Scalar::Bool { self.c.truth(v) } else { v }
    }

    fn system(&mut self, which: SysValue, s: Scalar) -> Value {
        let key = (4, which as u32, 0, 0);
        let v = match self.c.recall(key) {
            Some(v) => v[0],
            None => {
                let v = self.c.one(Op::System(which));
                self.c.remember(key, [v; 4]);
                v
            }
        };
        let t = form(s);
        match self.c.ty(v) {
            from if from == t => v,
            Form::Bool => {
                let (all, none) = (self.c.i32(-1), self.c.i32(0));
                let v = self.c.select(v, all, none);
                self.c.bits(t, v)
            }
            _ if s == Scalar::Bool => self.c.truth(v),
            _ => self.c.bits(t, v),
        }
    }

    fn input(&mut self, link: Link, s: Scalar) -> Value {
        match link {
            Link::Nowhere => self.c.zero(form(s)),
            Link::System(v) => self.system(v, s),
            Link::Slot { slot, component } => self.arrived(s, Op::Input { slot, component }),
            Link::Thread(k) => {
                let k = usize::from(k);
                let group = [SysValue::GroupX, SysValue::GroupY, SysValue::GroupZ][k];
                let group = self.system(group, Scalar::Uint);
                let size = self.c.u32(self.entry.group[k]);
                let first = self.c.bin(Bin::Mul, group, size);
                let own = self.system([SysValue::LocalX, SysValue::LocalY, SysValue::LocalZ][k], Scalar::Uint);
                let sum = self.c.bin(Bin::Add, first, own);
                if s == Scalar::Bool { self.c.truth(sum) } else { self.c.bits(form(s), sum) }
            }
            Link::ThreadOfGroup => {
                let [w, h, _] = self.entry.group;
                let (x, y, z) = (self.system(SysValue::LocalX, Scalar::Uint), self.system(SysValue::LocalY, Scalar::Uint), self.system(SysValue::LocalZ, Scalar::Uint));
                let (w, h) = (self.c.u32(w), self.c.u32(h));
                let sum = self.c.bin(Bin::Mul, z, h);
                let sum = self.c.bin(Bin::Add, sum, y);
                let sum = self.c.bin(Bin::Mul, sum, w);
                let sum = self.c.bin(Bin::Add, sum, x);
                if s == Scalar::Bool { self.c.truth(sum) } else { self.c.bits(form(s), sum) }
            }
        }
    }

    /// Number `n` of a vertex or control point.
    pub fn vertex(&mut self, list: usize, vertex: Value, n: u32, s: Scalar) -> Value {
        let points = self.lists[list].points;
        match self.lists[list].links.get(n as usize) {
            Some(&Link::Slot { slot, component }) => {
                let key = (5 + points as u8, vertex.0, slot * 4 + component, s as u8);
                if let Some(v) = self.c.recall(key) {
                    return v[0];
                }
                let op = if points { Op::PointOf { point: vertex, slot, component } } else { Op::InputOf { vertex, slot, component } };
                let v = self.arrived(s, op);
                self.c.remember(key, [v; 4]);
                v
            }
            Some(&Link::System(which)) => self.system(which, s),
            _ => self.c.zero(form(s)),
        }
    }

    // ---- And back ----

    fn outputs(&mut self, links: &[Link], all: &[(Value, Scalar)], first: u32) {
        for (&link, &(v, s)) in links.iter().zip(all) {
            let Link::Slot { slot, component } = link else { continue };
            let value = if s == Scalar::Bool { self.c.digit(v) } else { self.to_words(v).0 };
            // Depth is a float, coverage and the stencil reference whole numbers.
            let value = match (self.stage, slot) {
                (Stage::Pixel, 8) => self.c.bits(Form::F32, value),
                (Stage::Pixel, 9 | 10) => self.c.bits(Form::I32, value),
                _ => value,
            };
            self.c.act(Op::Output { slot: slot + first, component, value });
        }
    }

    /// `stream.Append(vertex)`, or `RestartStrip()` without one.
    pub fn emit(&mut self, at: Span, stream: E, vertex: Option<E>) -> Got<()> {
        let n = self.single(stream)?;
        let Some(n) = self.c.known(n).filter(|&n| (n as usize) < self.streams.len()) else {
            return Err(self.report.error(at, 3000, format_args!("which stream this is has to be known when the shader is compiled")));
        };
        self.emits |= 1 << n;
        if let Some(e) = vertex {
            let ty = self.streams[n as usize].0;
            let value = self.value(e)?;
            let value = self.converted(self.p.expr(e).ty, ty, value);
            let all: Vec<(Value, Scalar)> = value.into_iter().zip(self.scalars(ty)).collect();
            let links = self.streams[n as usize].1.links.clone();
            self.outputs(&links, &all, n as u32 * slot::STREAM);
            self.c.act(Op::Emit(n as u8));
        } else {
            self.c.act(Op::Cut(n as u8));
        }
        Ok(())
    }

    /// Where a variable stands.
    pub fn path_of(&mut self, v: V) -> Got<Place> {
        self.variable(v)
    }

    /// A variable that is seen without having been declared.
    pub fn declare(&mut self, v: V) {
        // What goes wrong here has written its message.
        let _ = self.new_home(v, None);
    }

    /// Whether nobody writes where this stands.
    pub fn is_constant(&self, p: &Place) -> bool {
        matches!(p.root, Root::Memory { on: Memory::View(b), layout: Layout::Constant, .. } if b.table % 4 != 2) || matches!(p.root, Root::Mixed(_))
    }
}

