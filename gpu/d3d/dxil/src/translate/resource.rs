//! Handles, and what is done to buffers, textures and samplers through them.

use super::memory::Space;
use super::*;
use crate::facts::{CLASSES, resource as kind};
use crate::op;
use opos_gputypes::front::{Class, Where};

/// Where a handle's resource is found, but for the index into its table.
#[derive(Clone, Copy, PartialEq, Debug)]
enum To {
    /// The heap from `root[word]` on; the handle's value counts from there.
    Table { word: u32 },
    Address { word: u32, bytes: u32 },
    Roots { word: u32, words: u32 },
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Handle {
    to: To,
    /// 0: not said yet.
    kind: u8,
    about: u32, // `Range::about`
    varies: bool,
}

impl Handle {
    /// One of two, chosen while the shader runs.
    pub fn merge(self, other: Handle) -> Result<Handle> {
        if self.to != other.to && !matches!((self.to, other.to), (To::Table { .. }, To::Table { .. })) {
            return lacks("a root descriptor chosen while the shader runs");
        }
        let (kind, about) = if self.kind == 0 { (other.kind, other.about) } else { (self.kind, self.about) };
        if other.kind != 0 && (other.kind, other.about) != (kind, about) {
            return lacks("a handle to one of two kinds of resource");
        }
        Ok(Handle { to: self.to, kind, about, varies: self.varies || other.varies })
    }

    pub fn chosen(self) -> Handle {
        Handle { varies: true, ..self }
    }

    fn texture(&self) -> bool {
        (kind::TEXTURE_1D..=kind::CUBE_ARRAY).contains(&self.kind)
    }

    fn cube(&self) -> bool {
        matches!(self.kind, kind::CUBE | kind::CUBE_ARRAY)
    }

    fn samples(&self) -> bool {
        matches!(self.kind, kind::TEXTURE_2D_MS | kind::TEXTURE_2D_MS_ARRAY)
    }

    /// Which coordinate is the layer.
    fn layer(&self) -> Option<usize> {
        match self.kind {
            kind::TEXTURE_1D_ARRAY => Some(1),
            kind::TEXTURE_2D_ARRAY | kind::TEXTURE_2D_MS_ARRAY => Some(2),
            kind::CUBE_ARRAY => Some(3),
            _ => None,
        }
    }

    /// Coordinates within a layer.
    fn axes(&self) -> usize {
        match self.kind {
            kind::TEXTURE_1D | kind::TEXTURE_1D_ARRAY | kind::TYPED | kind::TEXTURE_BUFFER => 1,
            kind::TEXTURE_3D | kind::CUBE | kind::CUBE_ARRAY => 3,
            _ => 2,
        }
    }
}

/// A register's place: its handle, and what is to be added to the register's
/// number to get the index.
struct Found {
    to: To,
    add: u32,
}

impl<'a> Cx<'a> {
    fn find(&self, class: Class, space: u32, register: u32) -> Result<Found> {
        let holds = |b: &&opos_gputypes::front::Binding| b.class == class && b.space == space && register >= b.first && (b.count == u32::MAX || register - b.first < b.count);
        let b = self.places.bindings.iter().find(holds).ok_or(Refused::Unbound(class, space, register))?;
        Ok(match b.to {
            Where::Table { word, first } => Found { to: To::Table { word }, add: first.wrapping_sub(b.first) },
            Where::Address { word, bytes } => Found { to: To::Address { word, bytes }, add: 0 },
            Where::Root { word, words } => Found { to: To::Roots { word, words }, add: 0 },
        })
    }

    /// The range a handle is made from: its class, space, first register, and
    /// what is known of it.
    fn range(&self, args: &[ValueId]) -> Result<(Class, u32, u32, u32, u8, u32)> {
        let number = |i: usize| args.get(i).and_then(|&a| self.number(a));
        let class = |n: u64| CLASSES.get(n as usize).copied().ok_or(Refused::Broken("no such class of resource"));
        if number(0) == Some(op::CREATE_HANDLE.into()) {
            let (c, id) = (number(1).ok_or(Refused::Broken("no such class of resource"))?, number(2));
            let id = id.ok_or(Refused::Unsupported("a range of resources chosen while the shader runs"))?;
            let ranges = self.entry.ranges.get(c as usize).ok_or(Refused::Broken("no such class of resource"))?;
            let r = ranges.get(id as usize).ok_or(Refused::Broken("no such range of resources"))?;
            return Ok((class(c)?, r.space, r.first, r.count, r.kind, r.about));
        }
        // From a binding: lower and upper bound, space, class.
        let [low, high, space, c] = self.fields(args.get(1).copied())?;
        Ok((class(c.into())?, space, low, high.wrapping_sub(low).saturating_add(1), 0, 0))
    }

    /// The numbers of a constant struct.
    fn fields<const N: usize>(&self, v: Option<ValueId>) -> Result<[u32; N]> {
        let v = v.and_then(|v| self.m.value(v, Some(&self.plan.body)));
        let mut out = [0; N];
        match v.map(|v| &v.kind) {
            Some(Kind::Constant(Constant::Aggregate(list))) => {
                for (to, &v) in out.iter_mut().zip(list) {
                    *to = self.number(v).ok_or(Refused::Broken("a property that is no number"))? as u32;
                }
                Ok(out)
            }
            Some(Kind::Constant(Constant::Null)) => Ok(out),
            _ => broken("a handle's properties are not constant"),
        }
    }

    /// Of a call that makes a handle from nothing: what is known beforehand.
    pub fn handle(&self, args: &[ValueId]) -> Result<Option<Handle>> {
        let number = |i: usize| args.get(i).and_then(|&a| self.number(a));
        let varies = |i: usize| number(i) != Some(0);
        Ok(match number(0).map(|n| n as u32) {
            Some(op::CREATE_HANDLE | op::HANDLE_FROM_BINDING) => {
                let (class, space, first, count, kind, about) = self.range(args)?;
                let at = if number(0) == Some(op::CREATE_HANDLE.into()) { 3 } else { 2 };
                let register = number(at).map_or(first, |r| r as u32);
                if register.wrapping_sub(first) >= count && count != u32::MAX {
                    return broken("a register outside of its range");
                }
                let found = self.find(class, space, register)?;
                if !matches!(found.to, To::Table { .. }) && number(at).is_none() && count != 1 {
                    return lacks("a root descriptor chosen while the shader runs");
                }
                Some(Handle { to: found.to, kind, about, varies: number(at).is_none() && varies(at + 1) })
            }
            Some(op::HANDLE_FROM_HEAP) => {
                let word = self.places.zero.ok_or(Refused::Unsupported("the heaps by number without a place for them"))?;
                Some(Handle { to: To::Table { word }, kind: 0, about: 0, varies: number(1).is_none() && varies(3) })
            }
            _ => None,
        })
    }

    /// The handle with what `annotateHandle` says of it.
    pub fn annotated(&self, h: Handle, args: &[ValueId]) -> Result<Handle> {
        if args.first().and_then(|&a| self.number(a)) != Some(op::ANNOTATE_HANDLE.into()) {
            return Ok(h);
        }
        let [basic, about] = self.fields(args.get(2).copied())?;
        let kind = basic as u8;
        let about = match kind {
            kind::STRUCTURED | kind::CONSTANTS => about,
            kind::SAMPLER => basic >> 15 & 1,
            _ => about & 0xff,
        };
        match kind {
            1..=15 => Ok(Handle { kind, about, ..h }),
            16 => lacks("ray tracing"),
            17 | 18 => lacks("sampler feedback"),
            _ => broken("no such kind of resource"),
        }
    }

    /// The index of a call that makes a handle.
    pub fn make_handle(&mut self, args: &[ValueId]) -> Result<Value> {
        let number = args.first().and_then(|&a| self.number(a)).unwrap_or(0) as u32;
        let zero = self.e.int(0);
        Ok(match number {
            op::CREATE_HANDLE | op::HANDLE_FROM_BINDING => {
                let (class, space, first, ..) = self.range(args)?;
                let at = self.arg(args, if number == op::CREATE_HANDLE { 3 } else { 2 })?;
                let register = self.number(at).map_or(first, |r| r as u32);
                let found = self.find(class, space, register)?;
                match found.to {
                    To::Table { .. } => {
                        let register = self.typed(at, Num::Int(32))?;
                        self.sum(register, found.add)
                    }
                    _ => zero,
                }
            }
            op::HANDLE_FROM_HEAP => self.typed(self.arg(args, 1)?, Num::Int(32))?,
            _ => {
                let from = self.arg(args, 1)?;
                let h = self.known_handle(from)?;
                self.index_in(from, &h)?
            }
        })
    }

    pub fn arg(&self, args: &[ValueId], i: usize) -> Result<ValueId> {
        args.get(i).copied().ok_or(Refused::Broken("a call without its arguments"))
    }

    fn known_handle(&self, v: ValueId) -> Result<Handle> {
        match v.checked_sub(self.base).map(|own| self.what[own as usize]) {
            Some(What::Handle(h)) => Ok(h),
            _ => broken("a handle to nothing"),
        }
    }

    /// A handle's index as one of `to`'s table.
    pub fn index_in(&mut self, v: ValueId, to: &Handle) -> Result<Value> {
        let h = self.known_handle(v)?;
        let Val::One(index) = self.made(v)? else { return broken("a scalar is missing") };
        Ok(match (h.to, to.to) {
            (To::Table { word: from }, To::Table { word: to }) if from != to => {
                let (from, to) = (self.e.root(from), self.e.root(to));
                let index = self.bin(Bin::Add, index, from);
                self.bin(Bin::Sub, index, to)
            }
            _ => index,
        })
    }

    /// A handle that is used, where a view or a sampler is wanted.
    fn bound(&mut self, v: ValueId) -> Result<(Handle, Bound)> {
        let h = self.known_handle(v)?;
        let To::Table { word } = h.to else { return lacks("a texture or typed buffer as a root descriptor") };
        let Val::One(index) = self.made(v)? else { return broken("a scalar is missing") };
        Ok((h, Bound { table: word, index, varies: h.varies }))
    }

    /// A handle that is used, as memory.
    fn space(&mut self, v: ValueId) -> Result<(Handle, Space)> {
        let h = self.known_handle(v)?;
        Ok(match h.to {
            To::Table { .. } => {
                let (h, bound) = self.bound(v)?;
                (h, Space::View(bound))
            }
            To::Address { word, bytes } => (h, Space::Address { word, bytes }),
            To::Roots { word, words } => (h, Space::Roots { word, words }),
        })
    }

    fn sampler(&mut self, v: ValueId) -> Result<Bound> {
        let (h, bound) = self.bound(v)?;
        if matches!(h.kind, 0 | kind::SAMPLER) { Ok(bound) } else { broken("a sampler is something else") }
    }

    /// An argument that may be left out: 0 then.
    fn or_zero(&mut self, args: &[ValueId], i: usize, num: Num) -> Result<Value> {
        let v = self.arg(args, i)?;
        if self.undefined(v) { Ok(self.e.constant(num.form(), 0)) } else { self.typed(v, num) }
    }

    // Constant buffers.

    pub fn cbuffer_row(&mut self, args: &[ValueId], num: Num) -> Result<Vec<Value>> {
        let (_, space) = self.space(self.arg(args, 1)?)?;
        let row = self.typed(self.arg(args, 2)?, Num::Int(32))?;
        let at = self.times(row, 16);
        let count = match num {
            Num::Int(64) | Num::Double => 2,
            Num::Half | Num::Int(8 | 16) if self.entry.native => 8,
            _ => 4,
        };
        self.load(space, at, num, count, true)
    }

    pub fn cbuffer(&mut self, args: &[ValueId], num: Num) -> Result<Vec<Value>> {
        let (_, space) = self.space(self.arg(args, 1)?)?;
        let at = self.typed(self.arg(args, 2)?, Num::Int(32))?;
        self.load(space, at, num, 1, false)
    }

    // Buffers.

    /// The byte that coordinates name in a raw or structured buffer.
    fn byte(&mut self, h: &Handle, args: &[ValueId], i: usize) -> Result<Value> {
        let first = self.typed(self.arg(args, i)?, Num::Int(32))?;
        if h.kind != kind::STRUCTURED {
            return Ok(first);
        }
        let element = self.times(first, h.about);
        let inside = self.or_zero(args, i + 1, Num::Int(32))?;
        Ok(self.bin(Bin::Add, element, inside))
    }

    /// `parts`: which of the results are used, the last of them says how many
    /// are read.
    pub fn buffer_load(&mut self, args: &[ValueId], num: Num, parts: u32) -> Result<Vec<Value>> {
        let v = self.arg(args, 1)?;
        let h = self.known_handle(v)?;
        if matches!(h.kind, kind::TYPED | kind::TEXTURE_BUFFER) {
            let (_, view) = self.bound(v)?;
            let zero = self.e.int(0);
            let at = [self.typed(self.arg(args, 2)?, Num::Int(32))?, zero, zero, zero];
            return Ok(self.fetch(view, at, zero, zero, num));
        }
        let (h, space) = self.space(v)?;
        if !matches!(h.kind, kind::RAW | kind::STRUCTURED) {
            return broken("a load from what is no buffer");
        }
        let at = self.byte(&h, args, 2)?;
        let count = 32 - (parts & 15).leading_zeros();
        self.load(space, at, num, count as usize, false)
    }

    pub fn buffer_store(&mut self, args: &[ValueId]) -> Result<()> {
        let v = self.arg(args, 1)?;
        let h = self.known_handle(v)?;
        let num = self.num_of(self.arg(args, 4)?)?;
        let mask = self.number(self.arg(args, 8)?).ok_or(Refused::Broken("a mask that is not constant"))? as u32 & 15;
        if h.kind == kind::TYPED {
            let (h, view) = self.bound(v)?;
            let zero = self.e.int(0);
            let at = [self.typed(self.arg(args, 2)?, Num::Int(32))?, zero, zero, zero];
            return self.write(&h, view, at, &args[4..8], num);
        }
        let (h, space) = self.space(v)?;
        if !matches!(h.kind, kind::RAW | kind::STRUCTURED) {
            return broken("a store to what is no buffer");
        }
        let at = self.byte(&h, args, 2)?;
        let size = if self.entry.native && matches!(num, Num::Half | Num::Int(16)) { 2 } else if matches!(num, Num::Int(64) | Num::Double) { 8 } else { 4 };
        // Parts that follow each other go together.
        let mut k = 0;
        while k < 4 {
            let n = (mask >> k).trailing_ones();
            if n > 0 {
                let values = (k..k + n).map(|k| self.typed(args[4 + k as usize], num)).collect::<Result<Vec<_>>>()?;
                let at = self.sum(at, size * k);
                self.store(space, at, num, &values)?;
            }
            k += n.max(1);
        }
        Ok(())
    }

    pub fn counter(&mut self, args: &[ValueId]) -> Result<Value> {
        let (_, view) = self.bound(self.arg(args, 1)?)?;
        let add = self.number(self.arg(args, 2)?).ok_or(Refused::Broken("a counter moved by what is not constant"))?;
        Ok(self.e.make(Type::I32, 1, Op::Counter { view, add: add == 1 }))
    }

    /// The operation's coordinates are at `i`, or, of buffers, the byte there.
    pub fn atomic_op(&mut self, args: &[ValueId], op: AtomicOp, i: usize, value: ValueId, compare: Option<ValueId>) -> Result<Value> {
        let v = self.arg(args, 1)?;
        let h = self.known_handle(v)?;
        let num = self.num_of(value)?;
        if !matches!(num, Num::Int(32 | 64)) {
            return lacks("an atomic operation on parts of a word");
        }
        let value = self.one(value)?;
        let compare = compare.map(|c| self.typed(c, num)).transpose()?;
        if matches!(h.kind, kind::RAW | kind::STRUCTURED) {
            let (h, space) = self.space(v)?;
            let at = self.byte(&h, args, i)?;
            return self.atomic(space, op, at, value, compare);
        }
        let (h, view) = self.bound(v)?;
        let c = [self.or_zero(args, i, Num::Int(32))?, self.or_zero(args, i + 1, Num::Int(32))?, self.or_zero(args, i + 2, Num::Int(32))?];
        let zero = self.e.int(0);
        let at = arrange(&h, [c[0], c[1], c[2], zero], zero);
        Ok(self.e.make(num.form(), 1, Op::AtomicTexel { op, view, at, value, compare }))
    }

    // Texels.

    /// Four components as `num`, or two of 64 bits.
    fn fetch(&mut self, view: Bound, at: [Value; 4], lod: Value, sample: Value, num: Num) -> Vec<Value> {
        let float = matches!(num, Num::Half | Num::Float);
        let got = self.e.four(if float { Type::F32 } else { Type::I32 }, Op::Fetch { view, at, lod, sample });
        match num {
            Num::Int(64) | Num::Double => got.chunks_exact(2).map(|w| self.from_words(num, w)).collect(),
            Num::Half => got.map(|v| self.round(Num::Half, v)).to_vec(),
            Num::Int(8 | 16) | Num::Bool => got.iter().map(|w| self.from_words(num, &[*w])).collect(),
            _ => got.to_vec(),
        }
    }

    fn write(&mut self, h: &Handle, view: Bound, at: [Value; 4], values: &[ValueId], num: Num) -> Result<()> {
        let mut words = Vec::new();
        for &v in values {
            if self.undefined(v) {
                words.extend(if matches!(num, Num::Int(64) | Num::Double) { vec![self.e.int(0); 2] } else { vec![self.e.constant(if num.float() { Type::F32 } else { Type::I32 }, 0)] });
                continue;
            }
            let v = self.typed(v, num)?;
            // Unsigned ones must not look like negative ones.
            let unsigned = num == Num::Int(16) && h.about != 2 && h.about != 4;
            words.extend(if unsigned { vec![v] } else { self.to_words(num, v) });
        }
        let values = core::array::from_fn(|k| words[k]);
        self.e.act(Op::Write { view, at, values });
        Ok(())
    }

    pub fn texture_load(&mut self, args: &[ValueId], num: Num) -> Result<Vec<Value>> {
        let (h, view) = self.bound(self.arg(args, 1)?)?;
        if !h.texture() {
            return broken("a texel of what is no texture");
        }
        let zero = self.e.int(0);
        let first = self.or_zero(args, 2, Num::Int(32))?;
        let (lod, sample) = if h.samples() { (zero, first) } else { (first, zero) };
        let mut c = [zero; 4];
        for (k, c) in c.iter_mut().enumerate().take(3) {
            *c = self.or_zero(args, 3 + k, Num::Int(32))?;
            if k < h.axes() {
                let offset = self.or_zero(args, 6 + k, Num::Int(32))?;
                *c = self.bin(Bin::Add, *c, offset);
            }
        }
        Ok(self.fetch(view, arrange(&h, c, zero), lod, sample, num))
    }

    pub fn texture_store(&mut self, args: &[ValueId]) -> Result<()> {
        let (h, view) = self.bound(self.arg(args, 1)?)?;
        if !h.texture() {
            return broken("a texel of what is no texture");
        }
        let zero = self.e.int(0);
        let c = [self.or_zero(args, 2, Num::Int(32))?, self.or_zero(args, 3, Num::Int(32))?, self.or_zero(args, 4, Num::Int(32))?, zero];
        let values = args.get(5..9).ok_or(Refused::Broken("a call without its arguments"))?;
        let num = self.num_of(values[0])?;
        self.write(&h, view, arrange(&h, c, zero), values, num)
    }

    pub fn dimensions(&mut self, args: &[ValueId]) -> Result<Vec<Value>> {
        let v = self.arg(args, 1)?;
        let h = self.known_handle(v)?;
        if !matches!(h.to, To::Table { .. }) {
            return lacks("the size of a root descriptor");
        }
        let (h, view) = self.bound(v)?;
        let lod = self.or_zero(args, 2, Num::Int(32))?;
        let [width, height, depth, mips] = self.e.four(Type::I32, Op::Size { view, lod });
        let last = if h.samples() { self.e.make(Type::I32, 1, Op::Samples { view: Some(view) }) } else { mips };
        Ok(match h.kind {
            kind::TEXTURE_1D_ARRAY => vec![width, depth, depth, last],
            _ => vec![width, height, depth, last],
        })
    }

    /// `x` and `y` of a sample, in pixels from the middle. None: the targets'.
    pub fn sample_position(&mut self, view: Option<ValueId>, sample: Value) -> Result<Vec<Value>> {
        let view = view.map(|v| self.bound(v)).transpose()?.map(|(_, b)| b);
        let count = self.e.make(Type::I32, 1, Op::Samples { view });
        // Counts are powers of two, so that count + number tells both.
        let inside = self.e.cmp(Cmp::LtU, sample, count);
        let key = self.bin(Bin::Add, count, sample);
        let zero = self.e.int(0);
        let key = self.e.select(inside, key, zero);
        let list: Vec<Value> = SAMPLES.iter().map(|&[x, y]| self.e.int(u32::from(x as u8) | u32::from(y as u8) << 8)).collect();
        let both = self.pick(key, &list);
        Ok([0, 8]
            .map(|bit| {
                let (bit, width) = (self.e.int(bit), self.e.int(8));
                let v = self.e.tri(Tri::Bits, both, bit, width);
                let v = self.e.convert(Conv::IntToFloat, Type::F32, v);
                let part = self.e.float(1.0 / 16.0);
                self.bin(Bin::Mul, v, part)
            })
            .to_vec())
    }

    // Sampling.

    /// Coordinates from argument 3 on, as the form orders them.
    fn coordinates(&mut self, h: &Handle, args: &[ValueId]) -> Result<[Value; 4]> {
        let mut c = [self.e.float(0.0); 4];
        for (k, c) in c.iter_mut().enumerate() {
            *c = self.or_zero(args, 3 + k, Num::Float)?;
        }
        let zero = self.e.float(0.0);
        Ok(arrange(h, c, zero))
    }

    /// Offsets as far as they are constant; the rest, for the coordinates.
    fn offsets(&mut self, h: &Handle, args: &[ValueId], first: usize, count: usize) -> Result<([i8; 3], [Option<Value>; 3])> {
        let (mut fixed, mut moving) = ([0; 3], [None; 3]);
        for k in 0..if h.cube() { 0 } else { h.axes().min(count) } {
            let v = self.arg(args, first + k)?;
            if self.undefined(v) {
                continue;
            }
            match self.number(v) {
                Some(n) => fixed[k] = (n as u32 as i32).clamp(-128, 127) as i8,
                None => moving[k] = Some(self.typed(v, Num::Int(32))?),
            }
        }
        Ok((fixed, moving))
    }

    fn sampled(&mut self, got: [Value; 4], num: Num) -> Vec<Value> {
        got.map(|v| self.round(num, v)).to_vec()
    }

    pub fn sample(&mut self, number: u32, args: &[ValueId], num: Num) -> Result<Vec<Value>> {
        let (h, view) = self.bound(self.arg(args, 1)?)?;
        if !h.texture() || h.samples() {
            return broken("a sample of what is no texture");
        }
        let sampler = self.sampler(self.arg(args, 2)?)?;
        let at = self.coordinates(&h, args)?;
        let (offset, moving) = self.offsets(&h, args, 7, 3)?;
        if moving != [None; 3] {
            return lacks("a sample at an offset known only while the shader runs");
        }
        let float = |cx: &mut Self, i: usize| cx.typed(cx.arg(args, i)?, Num::Float);
        let gradient = |cx: &mut Self, first: usize| -> Result<Lod> {
            let mut g = [[cx.e.float(0.0); 3]; 2];
            for (k, v) in g.iter_mut().flatten().enumerate() {
                *v = cx.or_zero(args, first + k, Num::Float)?;
            }
            Ok(Lod::Gradient(g[0], g[1]))
        };
        let zero = self.e.float(0.0);
        // The level, what is compared with, and which argument is the least mip.
        let (lod, compare, least) = match number {
            op::SAMPLE => (Lod::Auto, None, Some(10)),
            op::SAMPLE_BIAS => (Lod::Bias(float(self, 10)?), None, Some(11)),
            op::SAMPLE_LEVEL => (Lod::Exact(float(self, 10)?), None, None),
            op::SAMPLE_GRAD => (gradient(self, 10)?, None, Some(16)),
            op::SAMPLE_CMP => (Lod::Auto, Some(float(self, 10)?), Some(11)),
            op::SAMPLE_CMP_ZERO => (Lod::Exact(zero), Some(float(self, 10)?), None),
            op::SAMPLE_CMP_LEVEL => (Lod::Exact(float(self, 11)?), Some(float(self, 10)?), None),
            op::SAMPLE_CMP_GRAD => (gradient(self, 11)?, Some(float(self, 10)?), Some(17)),
            _ => (Lod::Bias(float(self, 11)?), Some(float(self, 10)?), Some(12)),
        };
        let lod = if self.e.shader.stage == Stage::Pixel { lod } else { self.own_lod(&h, at, lod)? };
        let least = match least {
            Some(i) => Some(self.or_zero(args, i, Num::Float)?).filter(|&v| self.e.known(v) != Some(0)),
            None => None,
        };
        let got = self.e.four(Type::F32, Op::Sample { view, sampler, at, lod, least, offset, compare });
        Ok(self.sampled(got, num))
    }

    /// The level that a compute shader's sample finds by itself, from the
    /// slopes in its square: the form has it only for pixels.
    fn own_lod(&mut self, h: &Handle, at: [Value; 4], lod: Lod) -> Result<Lod> {
        let bias = match lod {
            Lod::Auto => None,
            Lod::Bias(by) => Some(self.e.un(Un::Exp2, by)),
            _ => return Ok(lod),
        };
        let mut slopes = self.slopes(h, at)?;
        if let Some(by) = bias {
            for v in slopes.iter_mut().flat_map(|s| &mut s[..h.axes()]) {
                *v = self.bin(Bin::Mul, *v, by);
            }
        }
        Ok(Lod::Gradient(slopes[0], slopes[1]))
    }

    /// How coordinates differ in a compute shader's square, across and down.
    fn slopes(&mut self, h: &Handle, at: [Value; 4]) -> Result<[[Value; 3]; 2]> {
        let mut slopes = [[self.e.float(0.0); 3]; 2];
        for (down, axes) in slopes.iter_mut().enumerate() {
            for (v, &c) in axes.iter_mut().zip(&at[..h.axes()]) {
                *v = self.slope(down == 1, false, c)?;
            }
        }
        Ok(slopes)
    }

    pub fn gather(&mut self, args: &[ValueId], num: Num, compare: bool) -> Result<Vec<Value>> {
        let (h, view) = self.bound(self.arg(args, 1)?)?;
        if !h.texture() || h.samples() {
            return broken("a sample of what is no texture");
        }
        let sampler = self.sampler(self.arg(args, 2)?)?;
        let mut at = self.coordinates(&h, args)?;
        let (offset, moving) = self.offsets(&h, args, 7, 2)?;
        if moving != [None; 3] {
            // Moved by so many texels of the first mip.
            let lod = self.e.int(0);
            let size = self.e.four(Type::I32, Op::Size { view, lod });
            for (k, by) in moving.into_iter().enumerate().take(2) {
                let Some(by) = by else { continue };
                // Only the low six bits count.
                let (first, width) = (self.e.int(0), self.e.int(6));
                let by = self.e.tri(Tri::Bits, by, first, width);
                let by = self.e.convert(Conv::IntToFloat, Type::F32, by);
                let size = self.e.convert(Conv::UintToFloat, Type::F32, size[k]);
                let by = self.bin(Bin::Div, by, size);
                at[k] = self.bin(Bin::Add, at[k], by);
            }
        }
        let channel = self.number(self.arg(args, 9)?).filter(|&c| c < 4).ok_or(Refused::Broken("no such channel"))? as u8;
        let compare = if compare { Some(self.typed(self.arg(args, 10)?, Num::Float)?) } else { None };
        let float = num.float();
        let got = self.e.four(if float { Type::F32 } else { Type::I32 }, Op::Gather { view, sampler, at, channel, offset, compare });
        Ok(if float { self.sampled(got, num) } else { got.iter().map(|w| self.from_words(num, &[*w])).collect() })
    }

    /// Clamped or not.
    pub fn level(&mut self, args: &[ValueId]) -> Result<Value> {
        let (h, view) = self.bound(self.arg(args, 1)?)?;
        let sampler = self.sampler(self.arg(args, 2)?)?;
        let mut at = [self.e.float(0.0); 4];
        for (k, c) in at.iter_mut().enumerate().take(h.axes()) {
            *c = self.or_zero(args, 3 + k, Num::Float)?;
        }
        let clamped = self.number(self.arg(args, 6)?).ok_or(Refused::Unsupported("a level that is clamped or not, as the shader says"))?;
        let slopes = match self.e.shader.stage {
            Stage::Pixel => None,
            _ => Some(self.slopes(&h, at)?),
        };
        let first = self.e.make(Type::F32, 2, Op::LodOf { view, sampler, at, slopes });
        Ok(if clamped == 1 { first } else { Value(first.0 + 1) })
    }
}

/// x, y, z and the layer.
fn arrange(h: &Handle, c: [Value; 4], zero: Value) -> [Value; 4] {
    let axis = |k: usize| if k < h.axes() { c[k] } else { zero };
    [axis(0), axis(1), axis(2), h.layer().map_or(zero, |l| c[l])]
}

/// Where the samples of a pixel are, in sixteenths from its middle: those of
/// `n` samples from number `n` on. Direct3D's standard patterns.
const SAMPLES: [[i8; 2]; 32] = [
    [0, 0], [0, 0],
    [4, 4], [-4, -4],
    [-2, -6], [6, -2], [-6, 2], [2, 6],
    [1, -3], [-1, 3], [5, 1], [-3, -5], [-5, 5], [-7, -1], [3, 7], [7, -7],
    [1, 1], [-1, -3], [-3, 2], [4, -1], [-5, -2], [2, 5], [5, 3], [3, -5], [-2, 6], [0, -7], [-4, -6], [-6, 4], [-8, 0], [7, -4], [6, 7], [-7, -8],
];
