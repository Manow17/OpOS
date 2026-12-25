//! Textures, buffers and samplers: which one an expression means, and what
//! their elements are.

use super::layout::{self, Layout};
use super::place::{Place, Root, Vals};
use super::{Lower, Slot, Stated};
use crate::check::known::form;
use crate::report::{Got, Span};
use crate::tree::{E, Known};
use crate::types::{Kind, Object, Scalar, Shape, Ty};
use alloc::vec::Vec;
use opos_shader::{AtomicOp, Bin, Bound, Op, Place as Memory, Type as Form, Value};

/// A resource or sampler: where it is bound, and what it is.
#[derive(Clone, Copy, Debug)]
pub struct Handle {
    pub bound: Bound,
    pub object: Object,
    /// Of `Program::resources`.
    pub resource: u32,
    /// For an old sampler, whose texture is another register.
    element: u32,
    more: Option<Value>,
}

impl Lower<'_> {
    // ---- Which one ----

    /// The register `element` (and `more`, while the shader runs) of a slot.
    /// Its number is decided when all is written.
    fn bound(&mut self, slot: Slot, space: u32, element: u32, more: Option<Value>) -> Bound {
        let class = slot.class(self.p);
        let table = class as u32 + 4 * self.spaces.binary_search(&space).unwrap_or(0) as u32;
        let key = (2, table, slot.number(), 0);
        let index = match self.c.recall((key.0, key.1 << 24 | key.2, element, 0)) {
            Some([v, ..]) => v,
            None => {
                let v = self.c.later();
                self.stated.insert(v.0, Stated { slot, element, open: false });
                self.c.remember((key.0, key.1 << 24 | key.2, element, 0), [v; 4]);
                v
            }
        };
        let Some(more) = more else { return Bound { table, index, varies: false } };
        let sum = self.c.bin(Bin::Add, index, more);
        self.stated.insert(sum.0, Stated { slot, element, open: true });
        Bound { table, index: sum, varies: true }
    }

    /// What tells one bound register from another in a memo.
    pub fn slot_key(&self, b: Bound) -> u32 {
        b.index.0
    }

    pub fn buffer(&mut self, buffer: u32, element: u32, more: Option<Value>) -> Bound {
        let space = self.p.buffers[buffer as usize].register.map_or(0, |r| r.1);
        self.bound(Slot::Buffer(buffer), space, element, more)
    }

    /// A handle as a value: its number among all.
    pub fn new_handle(&mut self, resource: u32, element: u32, more: Option<Value>) -> Value {
        let Some(r) = self.p.resources.get(resource as usize) else { return self.c.u32(u32::MAX) };
        let Some(object) = self.p.object(resource, element) else { return self.c.u32(u32::MAX) };
        let bound = self.bound(Slot::Resource(resource), r.register.map_or(0, |r| r.1), element, more);
        self.handles.push(Handle { bound, object, resource, element, more });
        self.c.u32(self.handles.len() as u32 - 1)
    }

    fn take(&mut self, v: Option<Value>, at: Span) -> Got<Handle> {
        if let Some((n, by)) = v.and_then(|v| self.c.unset.of(v)).map(|n| (n, self.reading)) {
            let name = self.names.str(self.p.var(self.c.unset.all[n].0).name);
            return Err(self.report.error(by, 4000, format_args!("variable '{name}' used without having been completely initialized")));
        }
        match v.and_then(|v| self.c.known(v)).and_then(|k| self.handles.get(k as usize).copied()) {
            Some(h) => Ok(h),
            None => Err(self.report.error(at, 3511, format_args!("which texture, buffer or sampler this is has to be known when the shader is compiled"))),
        }
    }

    pub fn handle(&mut self, e: E) -> Got<Handle> {
        let at = self.p.expr(e).at;
        let v = self.value(e)?;
        self.take(v.first().copied(), at)
    }

    pub fn handle_of(&mut self, p: &Place, e: E) -> Got<Handle> {
        let at = self.p.expr(e).at;
        let v = self.load_place(p);
        self.take(v.first().copied(), at)
    }

    /// Direct3D 9's samplers stand for a texture and a sampler.
    pub fn both(&mut self, e: E) -> Got<(Handle, Handle)> {
        let h = self.handle(e)?;
        let space = self.p.resources[h.resource as usize].texture.map_or(0, |r| r.1);
        let bound = self.bound(Slot::Texture(h.resource), space, h.element, h.more);
        Ok((Handle { bound, ..h }, h))
    }

    // ---- Shapes of values ----

    pub fn scalars(&self, t: Ty) -> Vec<Scalar> {
        let mut all = Vec::new();
        self.p.types.scalars(t, &mut all);
        all
    }

    pub fn scalar(&self, e: E) -> Scalar {
        self.p.types.numeric(self.p.expr(e).ty).map_or(Scalar::Int, |n| n.0)
    }

    pub fn shape(&self, e: E) -> Shape {
        self.p.types.numeric(self.p.expr(e).ty).map_or(Shape::One, |n| n.1)
    }

    // ---- Memory ----

    fn in_view(view: Bound, at: Value, t: Ty) -> Place {
        Place::new(t, Root::Memory { on: Memory::View(view), base: at, layout: Layout::Tight, fetch: false }, 0)
    }

    /// A value of type `t` at byte `at` of a raw or structured buffer.
    pub fn load(&mut self, view: Bound, at: Value, t: Ty) -> Vals {
        self.load_place(&Self::in_view(view, at, t))
    }

    pub fn save(&mut self, view: Bound, at: Value, t: Ty, v: &[Value]) {
        self.store(&Self::in_view(view, at, t), v);
    }

    /// Four words of a typed texture or buffer as a value of type `t`.
    pub fn from_texel(&mut self, got: [Value; 4], t: Ty) -> Vals {
        let mut words = got.into_iter();
        let mut all = Vec::new();
        for s in self.scalars(t) {
            let zero = Value(0);
            let low = words.next().unwrap_or(zero);
            let high = if s == Scalar::Double { words.next() } else { None };
            all.push(self.from_words(low, high, s));
        }
        all
    }

    /// And back. What the type does not have repeats its first.
    pub fn to_texel(&mut self, v: &[Value], _: Ty) -> [Value; 4] {
        let mut words = Vec::new();
        for &v in v {
            let (low, high) = self.to_words(v);
            words.push(low);
            words.extend(high);
        }
        let zero = self.c.i32(0);
        let first = words.first().copied().unwrap_or(zero);
        // All of one type.
        let t = self.c.ty(first);
        core::array::from_fn(|k| {
            let w = words.get(k).copied().unwrap_or(first);
            self.c.bits(t, w)
        })
    }

    /// Interlocked*: groupshared memory, a buffer's or a texture's element; gives the old value.
    pub fn atomic(&mut self, at: Span, target: E, op: AtomicOp, value: Value, compare: Option<Value>) -> Got<Value> {
        let p = self.path(target)?;
        let one = self.only(&p);
        let part = matches!(&p.root, Root::Texel { of, .. } if self.p.types.leaves(of.of) != 1);
        if (part || self.scalar(target).is_float() && op != AtomicOp::Swap) && matches!(p.root, Root::Texel { .. } | Root::Memory { on: Memory::View(_) | Memory::Shared, .. }) {
            let profile = self.profile;
            return Err(self.report.error(at, 3681, format_args!("{profile} only supports interlocked operations on scalar int or uint data")));
        }
        let (value, compare) = (self.c.bits(Form::I32, value), compare.map(|c| self.c.bits(Form::I32, c)));
        match (&p.root, one) {
            (&Root::Memory { on, base, .. }, Some(n)) if !matches!(on, Memory::Scratch | Memory::Root(_)) => {
                let by = self.c.u32(n);
                let at = self.c.bin(Bin::Add, base, by);
                Ok(self.c.one(Op::Atomic { op, on, at, value, compare }))
            }
            (&Root::Texel { view, of, at, .. }, Some(0)) if of.kind.is_access() => Ok(self.c.one(Op::AtomicTexel { op, view, at, value, compare })),
            _ => Err(self.report.error(at, 3549, format_args!("interlocked targets must be groupshared or UAV elements"))),
        }
    }

    /// Known now, or a loop around it has to be unrolled until it is.
    pub fn literal(&mut self, at: Span, v: Value, what: &str) -> Got<i32> {
        if let Some(k) = self.c.known(v) {
            return Ok(k as i32);
        }
        if self.loops > 0 {
            self.wants_literal = true;
            return Err(crate::report::Stop);
        }
        Err(self.report.error(at, 3512, format_args!("{what}")))
    }

    // ---- Tables ----

    /// Puts the numbers `first..` of a type into `Unit::data`, once: the byte.
    pub fn data_of(&mut self, k: &Known, first: u32, t: Ty, at: Span) -> Got<u32> {
        let key = (k.as_ptr() as usize, first, t.0);
        if let Some(&byte) = self.tables.at.get(&key) {
            return Ok(byte);
        }
        let byte = self.tables.data.len() as u32 * 4;
        let size = layout::size(&self.p.types, t);
        if byte.saturating_add(size) > 1 << 22 {
            return Err(self.report.error(at, 3511, format_args!("too many constants are indexed")));
        }
        let mut places = Vec::new();
        layout::leaves(&self.p.types, Layout::Rows, t, byte, &mut places);
        self.tables.data.resize((byte + size) as usize / 4, 0);
        for ((place, s), &bits) in places.into_iter().zip(self.scalars(t)).zip(&k[first as usize..]) {
            let word = place as usize / 4;
            self.tables.data[word] = if s == Scalar::Bool && bits != 0 { u32::MAX } else { bits as u32 };
            if form(s) == Form::F64 {
                self.tables.data[word + 1] = (bits >> 32) as u32;
            }
        }
        self.tables.at.insert(key, byte);
        // The key stays right as long as the numbers live: they belong to the program.
        Ok(byte)
    }
}

/// What a resource is to its caller.
pub fn is_typed(k: Kind) -> bool {
    k.is_texture() || matches!(k, Kind::Buffer | Kind::RWBuffer)
}
