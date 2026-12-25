//! The methods of textures, buffers and streams in the shader form, as
//! fxc's own code for them is read by `gpu/d3d/dxbc`; and Direct3D 9's `tex2D`
//! and its like.

use super::Lower;
use super::layout::{self, Layout};
use super::place::Vals;
use super::resource::Handle;
use crate::check::intrinsics::Intrinsic;
use crate::check::known::form;
use crate::check::methods::{Method, is_cube};
use crate::report::{Got, Span};
use crate::tree::E;
use crate::types::{Kind, Scalar, Ty};
use alloc::format;
use alloc::vec;
use alloc::vec::Vec;
use opos_shader::{Bin, Bound, Cmp, Conv, Lod, Op, Place as Memory, Stage, Tri, Type, Value};

/// What tells a shader that all of its texels were there.
const MAPPED: u32 = u32::MAX;

/// Where the samples of a pixel lie, in sixteenths from its middle: of 1, 2,
/// 4, 8, 16, and the second half of 16.
type Places = [[i8; 2]; 8];
const STANDARD: [(i32, Places); 6] = [
    (1, [[0, 0]; 8]),
    (2, [[4, 4], [-4, -4], [0, 0], [0, 0], [0, 0], [0, 0], [0, 0], [0, 0]]),
    (4, [[-2, -6], [6, -2], [-6, 2], [2, 6], [0, 0], [0, 0], [0, 0], [0, 0]]),
    (8, [[1, -3], [-1, 3], [5, 1], [-3, -5], [-5, 5], [-7, -1], [3, 7], [7, -7]]),
    (16, [[1, 1], [-1, -3], [-3, 2], [4, -1], [-5, -2], [2, 5], [5, 3], [3, -5]]),
    (24, [[-2, 6], [0, -7], [-4, -6], [-6, 4], [-8, 0], [7, -4], [6, 7], [-7, -8]]),
];

/// What a call has behind its fixed arguments.
struct More { offset: Option<E>, clamp: Option<E>, status: Option<E> }

fn more(which: Method, kind: Kind, args: &[E]) -> More {
    let mut left = args.iter().skip(which.fixed(kind)).copied();
    let offset = if which.has_offset(kind) { left.next() } else { None };
    let clamps = matches!(which, Method::Sample | Method::SampleBias | Method::SampleGrad | Method::SampleCmp);
    let clamp = if clamps { left.next() } else { None };
    More { offset, clamp, status: left.next() }
}

impl Lower<'_> {
    pub fn method(&mut self, at: Span, which: Method, of: E, args: &[E], ty: Ty) -> Got<Vals> {
        match which {
            Method::RestartStrip => {
                self.emit(at, of, None)?;
                return Ok(Vals::new());
            }
            Method::Append if self.p.types.object(self.p.expr(of).ty).is_some_and(|o| o.kind.is_stream()) => {
                self.emit(at, of, args.first().copied())?;
                return Ok(Vals::new());
            }
            _ => {}
        }
        let h = self.handle(of)?;
        self.can(at, which, &h, args)?;
        let more = more(which, h.object.kind, args);
        let got = match which {
            Method::Load if h.object.kind.is_structured() => {
                let element = self.first(args, 0)?;
                self.element_at(&h, element, None)
            }
            Method::Load => self.fetch(at, &h, args, &more, ty)?,
            Method::LoadWords(_) => {
                let byte = self.first(args, 0)?;
                self.load(h.bound, byte, ty)
            }
            Method::StoreWords(_) => {
                let byte = self.first(args, 0)?;
                if let Some(&e) = args.get(1) {
                    let v = self.value(e)?;
                    self.save(h.bound, byte, self.p.expr(e).ty, &v);
                }
                return Ok(Vals::new());
            }
            Method::Gather { channel, compare } => return self.gather(at, &h, (channel, compare), args, ty),
            Method::GetDimensions => {
                self.dimensions(&h, args)?;
                return Ok(Vals::new());
            }
            Method::SamplePosition => {
                let index = self.first(args, 0)?;
                let count = self.c.one(Op::Samples { view: Some(h.bound) });
                return Ok(self.sample_position(count, index).into());
            }
            Method::LevelOfDetail { clamped } => {
                let (sampler, place) = (self.sampler_of(args)?, self.values(args, 1)?);
                let place = self.spread(h.object.kind, &place);
                let got = self.c.op(2, Op::LodOf { view: h.bound, sampler, at: place, slopes: None });
                return Ok(Vals::from([got[usize::from(!clamped)]]));
            }
            Method::Interlocked(which) => {
                self.raw_atomic(&h, which, args)?;
                return Ok(Vals::new());
            }
            Method::Counter { up } => {
                if *self.counters.entry(h.resource).or_insert(up) != up {
                    return Err(self.report.error(at, 4595, format_args!("RWStructuredBuffers may increment or decrement their counters, but not both.")));
                }
                return Ok(Vals::from([self.c.one(Op::Counter { view: h.bound, add: up })]));
            }
            Method::Append => {
                let v = self.values(args, 0)?;
                let element = self.c.one(Op::Counter { view: h.bound, add: true });
                return Ok(self.element_at(&h, element, Some(&v)));
            }
            Method::Consume => {
                let element = self.c.one(Op::Counter { view: h.bound, add: false });
                self.element_at(&h, element, None)
            }
            _ => self.sample(at, &h, which, args, &more, ty)?,
        };
        self.mapped(more.status)?;
        Ok(got)
    }

    /// fxc's errors where a stage or profile does not have a method.
    fn can(&mut self, at: Span, which: Method, h: &Handle, args: &[E]) -> Got<()> {
        let kind = h.object.kind;
        let (pixel, old, first) = (self.stage == Stage::Pixel, self.model < (5, 0), self.model < (4, 1));
        let lacks = match which {
            Method::Sample | Method::SampleBias | Method::SampleCmp => !pixel,
            Method::LevelOfDetail { .. } => !pixel || first,
            Method::SamplePosition => first,
            Method::SampleCmpLevelZero => first && kind.is_array(),
            Method::Gather { compare: true, .. } => old,
            Method::GetDimensions => old && !kind.is_texture(),
            Method::Load => first && kind.is_multisampled() && !pixel,
            _ => false,
        };
        if lacks {
            return self.unmapped(at);
        }
        let color = |channel: u8| ["GatherRed", "GatherGreen", "GatherBlue", "GatherAlpha"][usize::from(channel & 3)];
        let name = match which {
            Method::Gather { channel, .. } => color(channel).into(),
            m => format!("{m:?}"),
        };
        if let Method::Gather { channel: 1.., .. } = which && old {
            return Err(self.report.error(at, 3535, format_args!("{name} requires shader model 5 or higher")));
        }
        let more = more(which, kind, args);
        let samples = !matches!(which, Method::Load | Method::GetDimensions) && kind.is_texture();
        let tiled = more.clamp.is_some() || more.status.is_some() && !(matches!(which, Method::Gather { .. }) && args.len() == which.fixed(kind) + 4);
        if samples && old && tiled {
            return Err(self.report.error(at, 3535, format_args!("{} {name} method for tiled resources requires shader model 5 or higher", kind.name())));
        }
        if samples && first && matches!(which, Method::Gather { .. }) {
            return self.unmapped(at);
        }
        let whole = self.p.types.numeric(h.object.of).is_some_and(|(s, _)| !s.is_float());
        if whole && matches!(which, Method::Sample | Method::SampleBias | Method::SampleLevel | Method::SampleGrad | Method::SampleCmp | Method::SampleCmpLevelZero) {
            return Err(self.report.error(at, 4582, format_args!("cannot sample from non-floating point texture formats.")));
        }
        Ok(())
    }

    // ---- Arguments ----

    /// The numbers of an argument; none if it is not there.
    fn values(&mut self, args: &[E], k: usize) -> Got<Vals> {
        args.get(k).map_or(Ok(Vals::new()), |&e| self.value(e))
    }

    fn first(&mut self, args: &[E], k: usize) -> Got<Value> {
        let v = self.values(args, k)?;
        Ok(v.first().copied().unwrap_or(Value(0)))
    }

    /// The sampler, always the first argument.
    fn sampler_of(&mut self, args: &[E]) -> Got<Bound> {
        match args.first() {
            Some(&e) => Ok(self.handle(e)?.bound),
            None => Err(crate::report::Stop),
        }
    }

    /// The status that says whether all texels were there.
    fn mapped(&mut self, to: Option<E>) -> Got<()> {
        let all = self.c.u32(MAPPED);
        self.give(to.as_ref(), &[all])
    }

    /// An offset, from -8 to 7, which has to be known; a loop around it is unrolled for that.
    fn offset(&mut self, at: Span, e: Option<E>) -> Got<[i8; 3]> {
        let mut by = [0; 3];
        let Some(e) = e else { return Ok(by) };
        for (to, v) in by.iter_mut().zip(self.value(e)?) {
            if self.c.known(v).is_none() && self.loops > 0 {
                self.literal(at, v, "the offset has to be a literal expression")?;
            }
            match self.c.known(v).map(|k| k as i32) {
                Some(k @ -8..=7) => *to = k as i8,
                _ => return Err(self.report.error(at, 4566, format_args!("offset texture instructions must take offset which can resolve to integer literal in the range -8 to 7"))),
            }
        }
        Ok(by)
    }

    // ---- Texels ----

    fn sample(&mut self, at: Span, h: &Handle, which: Method, args: &[E], more: &More, ty: Ty) -> Got<Vals> {
        let kind = h.object.kind;
        let (sampler, place) = (self.sampler_of(args)?, self.values(args, 1)?);
        let place = self.spread(kind, &place);
        let compares = matches!(which, Method::SampleCmp | Method::SampleCmpLevelZero);
        let compare = if compares { Some(self.first(args, 2)?) } else { None };
        let lod = match which {
            Method::SampleBias => Lod::Bias(self.first(args, 2)?),
            Method::SampleLevel => Lod::Exact(self.first(args, 2)?),
            Method::SampleCmpLevelZero => Lod::Exact(self.c.f32(0.0)),
            Method::SampleGrad => {
                let (x, y) = (self.values(args, 2)?, self.values(args, 3)?);
                self.gradient(&x, &y)
            }
            _ => Lod::Auto,
        };
        let offset = self.offset(at, more.offset)?;
        // No mip lies below 0: nothing to hold back.
        let least = match more.clamp {
            Some(e) => Some(self.first(&[e], 0)?).filter(|&v| self.c.known(v) != Some(0)),
            None => None,
        };
        let got = self.c.op(4, Op::Sample { view: h.bound, sampler, at: place, lod, least, offset, compare });
        Ok(if compares { Vals::from([got[0]]) } else { self.from_texel(got, ty) })
    }

    fn gradient(&mut self, x: &[Value], y: &[Value]) -> Lod {
        let zero = self.c.f32(0.0);
        let three = |v: &[Value]| core::array::from_fn(|k| v.get(k).copied().unwrap_or(zero));
        Lod::Gradient(three(x), three(y))
    }

    /// `Load` of a typed buffer or texture: the mip stands behind the place.
    fn fetch(&mut self, at: Span, h: &Handle, args: &[E], more: &More, ty: Ty) -> Got<Vals> {
        let kind = h.object.kind;
        let v = self.values(args, 0)?;
        let mut place = self.spread(kind, &v);
        let by = self.offset(at, more.offset)?;
        for (to, by) in place.iter_mut().zip(by).filter(|(_, by)| *by != 0) {
            let by = self.c.i32(by.into());
            *to = self.c.bin(Bin::Add, *to, by);
        }
        let zero = self.c.i32(0);
        let has_mips = kind.is_texture() && !kind.is_access() && !kind.is_multisampled();
        let lod = if has_mips { v.last().copied().unwrap_or(zero) } else { zero };
        let sample = if kind.is_multisampled() { self.first(args, 1)? } else { zero };
        if kind.is_multisampled() && self.model < (4, 1) && self.c.known(sample).is_none() {
            return Err(self.report.error(at, 4566, format_args!("MSAA Sample Index must be a literal")));
        }
        let mut got = self.c.op_as(Some(Type::I32), 4, Op::Fetch { view: h.bound, at: place, lod, sample });
        if kind == Kind::RWBuffer && more.status.is_some() {
            got[0] = got[3]; // fxc mixes them up, and programs get what it gives
        }
        Ok(self.from_texel(got, ty))
    }

    fn gather(&mut self, at: Span, h: &Handle, (channel, compares): (u8, bool), args: &[E], ty: Ty) -> Got<Vals> {
        let (sampler, place) = (self.sampler_of(args)?, self.values(args, 1)?);
        let place = self.spread(h.object.kind, &place);
        let compare = if compares { Some(self.first(args, 2)?) } else { None };
        let rest = args.get(2 + usize::from(compares)..).unwrap_or(&[]);
        let (offsets, status) = match *rest {
            [] => (vec![], None),
            [status] if is_cube(h.object.kind) => (vec![], Some(status)),
            [a, b, c, d, ref more @ ..] => (vec![a, b, c, d], more.first().copied()),
            [one, ref more @ ..] => (vec![one], more.first().copied()),
        };
        let mut moved = Vec::with_capacity(4);
        for &e in &offsets {
            moved.push(self.moved_by(at, h.bound, place, e)?);
        }
        if moved.is_empty() {
            moved.push((place, [0; 3]));
        }
        let all: Vec<[Value; 4]> = moved.into_iter().map(|(at, offset)| self.c.op_as(Some(Type::I32), 4, Op::Gather { view: h.bound, sampler, at, channel, offset, compare })).collect();
        // With four offsets each has a texel of its own.
        let got = match all[..] {
            [a, b, c, d] => [a[0], b[1], c[2], d[3]],
            _ => all.first().copied().unwrap_or([Value(0); 4]),
        };
        let got = self.from_texel(got, ty);
        self.mapped(status)?;
        Ok(got)
    }

    /// The offset of a Gather: from 5.0 on it may be anything, then the place itself moves.
    fn moved_by(&mut self, at: Span, view: Bound, mut place: [Value; 4], e: E) -> Got<([Value; 4], [i8; 3])> {
        if self.model < (5, 0) {
            return Ok((place, self.offset(at, Some(e))?));
        }
        let by = self.value(e)?;
        let &[x, y] = &by[..] else { return Ok((place, [0; 3])) };
        // Six bits of it count, one the sign.
        if let (Some(x), Some(y)) = (self.c.known(x), self.c.known(y)) {
            return Ok((place, [x, y, 0].map(|v| ((v as i32) << 26 >> 26) as i8)));
        }
        let (lod, width) = (self.c.i32(0), self.c.i32(6));
        let size = self.c.op_as(Some(Type::I32), 4, Op::Size { view, lod });
        for ((to, v), size) in place.iter_mut().zip([x, y]).zip(size) {
            let v = self.c.tri(Tri::Bits, v, lod, width);
            let (v, size) = (self.c.convert(Conv::IntToFloat, Type::F32, v), self.c.convert(Conv::UintToFloat, Type::F32, size));
            let far = self.c.bin(Bin::Div, v, size);
            *to = self.c.bin(Bin::Add, *to, far);
        }
        Ok((place, [0; 3]))
    }

    // ---- What a resource is ----

    fn dimensions(&mut self, h: &Handle, args: &[E]) -> Got<()> {
        let (kind, view, zero) = (h.object.kind, h.bound, self.c.i32(0));
        let across = if is_cube(kind) { 2 } else { kind.coordinates() };
        let layered = kind.is_array();
        let plain = across + usize::from(layered) + usize::from(kind.is_multisampled());
        let has_level = kind.is_texture() && args.len() > plain;
        let lod = if has_level { self.first(args, 0)? } else { zero };
        let size = self.c.op(4, Op::Size { view, lod });
        let mut all: Vals = size.into_iter().take(across.min(3)).collect();
        if layered {
            all.push(size[2]);
        }
        if kind.is_multisampled() {
            all.push(self.c.one(Op::Samples { view: Some(view) }));
        }
        if has_level {
            all.push(size[3]);
        }
        if kind.is_structured() {
            let stride = layout::stride(&self.p.types, Layout::Tight, h.object.of);
            all.push(self.c.u32(stride));
        }
        for (e, v) in args.iter().skip(usize::from(has_level)).zip(all) {
            let v = if form(self.scalar(*e)) == Type::F32 { self.c.convert(Conv::UintToFloat, Type::F32, v) } else { v };
            self.give(Some(e), &[v])?;
        }
        Ok(())
    }

    /// Where sample `index` of `count` lies, from the pixel's middle.
    pub(super) fn sample_position(&mut self, count: Value, index: Value) -> [Value; 2] {
        // The pattern of n samples has the number n; the second half of 16 has 24.
        let (eight, zero) = (self.c.i32(8), self.c.i32(0));
        let half = self.c.bin(Bin::And, index, eight);
        let number = self.c.bin(Bin::Add, count, half);
        let mut words = [zero; 2];
        for (n, places) in STANDARD {
            let n = self.c.i32(n);
            let here = self.c.cmp(Cmp::Eq, number, n);
            for (axis, word) in words.iter_mut().enumerate() {
                let packed = places.iter().rev().fold(0, |w: u32, p| w << 4 | (p[axis] & 15) as u32);
                let packed = self.c.u32(packed);
                *word = self.c.select(here, packed, *word);
            }
        }
        let inside = self.c.cmp(Cmp::LtU, index, count);
        let (seven, four) = (self.c.i32(7), self.c.i32(4));
        let low = self.c.bin(Bin::And, index, seven);
        let first = self.c.bin(Bin::Mul, low, four);
        words.map(|w| {
            let v = self.c.tri(Tri::Bits, w, first, four);
            let v = self.c.select(inside, v, zero);
            let (v, sixteenth) = (self.c.convert(Conv::IntToFloat, Type::F32, v), self.c.f32(1.0 / 16.0));
            self.c.bin(Bin::Mul, v, sixteenth)
        })
    }

    // ---- Memory ----

    /// Reads an element of a structured buffer, or writes it.
    fn element_at(&mut self, h: &Handle, element: Value, write: Option<&[Value]>) -> Vals {
        let stride = layout::stride(&self.p.types, Layout::Tight, h.object.of);
        let stride = self.c.u32(stride);
        let byte = self.c.bin(Bin::Mul, element, stride);
        match write {
            None => self.load(h.bound, byte, h.object.of),
            Some(v) => {
                self.save(h.bound, byte, h.object.of, v);
                Vals::new()
            }
        }
    }

    fn raw_atomic(&mut self, h: &Handle, which: Intrinsic, args: &[E]) -> Got<()> {
        let at = self.first(args, 0)?;
        let rest = args.get(1..).unwrap_or(&[]);
        let (value, compare, original) = self.atomic_values(which, rest)?;
        // The memory has no sign of its own.
        let unsigned = rest.first().is_some_and(|&e| self.scalar(e) == Scalar::Uint);
        let old = self.c.one(Op::Atomic { op: Self::atomic_op(which, unsigned), on: Memory::View(h.bound), at, value, compare });
        self.give_word(original, old)
    }

    // ---- Direct3D 9 ----

    /// `tex2D(s, at)` and its like. A one-dimensional texture is one of two
    /// dimensions, taken along its middle.
    pub(super) fn old_sample(&mut self, which: Intrinsic, args: &[E], ty: Ty) -> Got<Vals> {
        let Some(&sampler) = args.first() else { return Ok(Vals::new()) };
        let (texture, sampler) = self.both(sampler)?;
        let name = which.name();
        let count: usize = match name.get(3..5) {
            Some("1D") => 1,
            Some("2D") => 2,
            _ => 3,
        };
        let v = self.values(args, 1)?;
        let (zero, middle) = (self.c.f32(0.0), self.c.f32(0.5));
        let w = v.last().copied().unwrap_or(zero);
        let mut place: [Value; 4] = core::array::from_fn(|k| match k {
            1 if count == 1 => middle,
            _ if k < count => v.get(k).copied().unwrap_or(zero),
            _ => zero,
        });
        let lod = match name {
            _ if name.ends_with("lod") => Lod::Exact(w),
            _ if name.ends_with("bias") => Lod::Bias(w),
            _ if args.len() == 4 => {
                let (x, y) = (self.values(args, 2)?, self.values(args, 3)?);
                self.gradient(&x, &y)
            }
            _ => Lod::Auto,
        };
        if name.ends_with("proj") {
            for v in place.iter_mut().take(count) {
                *v = self.c.bin(Bin::Div, *v, w);
            }
        }
        let got = self.c.op(4, Op::Sample { view: texture.bound, sampler: sampler.bound, at: place, lod, least: None, offset: [0; 3], compare: None });
        Ok(self.from_texel(got, ty))
    }
}
