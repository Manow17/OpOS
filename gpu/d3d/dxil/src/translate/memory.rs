//! Pointers, and memory of every kind read and written as words.
//!
//! A pointer is a byte offset into a memory that is known beforehand: a lane's
//! scratch (`alloca`), the group's memory, or a table of constants. Scalars lie
//! as the module's layout says: with native 16-bit types in two bytes, else in
//! four.

use super::*;
use opos_gputypes::front::limit;
use opos_shader::check::{SCRATCH, SHARED};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Memory {
    Scratch,
    Shared,
    /// A global's constants.
    Table(u32),
}

/// A global's constants.
pub struct Table {
    words: Vec<u32>,
    /// Byte offset in `Front::data`, if it lies there.
    at: Option<u32>,
}

/// So few words are chosen from one by one.
const FEW: usize = 16;
/// More than that are not, for want of `Places::data`.
const MANY: usize = 64;

/// Memory as the form reads it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Space {
    View(Bound),
    /// An address in root words: `bytes` of it are there, 0: nobody checks.
    Address { word: u32, bytes: u32 },
    /// Root words themselves.
    Roots { word: u32, words: u32 },
    Memory(Memory),
}

impl<'a> Cx<'a> {
    // Where pointers point to.

    /// What a pointer made of constants names.
    fn fixed(&mut self, mut v: ValueId) -> Result<(Memory, u32)> {
        let (m, body) = (self.m, &self.plan.body);
        let mut at = 0u32;
        for _ in 0..64 {
            match m.value(v, Some(body)).map(|v| &v.kind) {
                Some(Kind::Constant(Constant::Cast(Cast::Bitcast | Cast::AddressSpace, from))) => v = *from,
                Some(Kind::Constant(Constant::Gep { of, base, indices })) => {
                    let offset = self.offset(*of, indices)?;
                    let Some(offset) = self.e.known(offset) else { return lacks("a constant made of others") };
                    at = at.wrapping_add(offset as u32);
                    v = *base;
                }
                Some(Kind::Global(g)) => {
                    let (memory, start) = self.global(*g)?;
                    return Ok((memory, at.wrapping_add(start)));
                }
                Some(Kind::Constant(Constant::Null | Constant::Undef)) => return Ok((Memory::Scratch, 0)),
                _ => break,
            }
        }
        lacks("a pointer made of other constants")
    }

    fn global(&mut self, g: u32) -> Result<(Memory, u32)> {
        let global = &self.m.globals[g as usize];
        match global.space {
            3 => {
                if let Some(&at) = self.shared.get(&g) {
                    return Ok((Memory::Shared, at));
                }
                let size = self.m.size(global.of);
                let at = u64::from(self.e.shader.shared).next_multiple_of(u64::from(size.align.max(4)));
                let end = at.saturating_add(size.bytes);
                if end > u64::from(SHARED) {
                    return Err(Refused::Large("the memory of a group"));
                }
                self.e.shader.shared = (end as u32).next_multiple_of(4);
                self.shared.insert(g, at as u32);
                Ok((Memory::Shared, at as u32))
            }
            _ if global.start.is_some() && global.constant => Ok((Memory::Table(g), 0)),
            _ => lacks("a global variable"),
        }
    }

    /// Finds out where each pointer and handle belongs, following them through
    /// the function.
    pub fn describe(&mut self) -> Result<()> {
        let base = self.base;
        let own = move |v: ValueId| v.checked_sub(base);
        let mut users: BTreeMap<u32, Vec<&'a Step>> = BTreeMap::new();
        let mut list: Vec<(u32, What)> = Vec::new();
        for step in self.plan.body.blocks.iter().flatten() {
            let Some(v) = step.gives else { continue };
            let of = self.type_id(v)?;
            let pointer = matches!(self.m.of(of), Ir::Pointer { .. });
            if !pointer && !self.is_handle(of) {
                continue;
            }
            let made = v - self.base;
            let mut from: Vec<ValueId> = Vec::new();
            match &step.inst {
                Inst::Alloca { of, count } if pointer => {
                    let size = self.m.size(*of);
                    let count = self.number(*count).ok_or(Refused::Unsupported("a variable of a size not known"))?;
                    let at = u64::from(self.e.shader.scratch).next_multiple_of(u64::from(size.align.max(4)));
                    let end = at.saturating_add(size.bytes.saturating_mul(count));
                    if end > u64::from(SCRATCH) {
                        return Err(Refused::Large("the memory of a lane"));
                    }
                    self.e.shader.scratch = (end as u32).next_multiple_of(4);
                    self.allocas.insert(made, at as u32);
                    list.push((made, What::Memory(Memory::Scratch)));
                }
                Inst::Gep { base, .. } if pointer => from.push(*base),
                Inst::Cast(Cast::Bitcast | Cast::AddressSpace, a) if pointer => from.push(*a),
                Inst::Phi(all) => from.extend(all.iter().map(|e| e.0)),
                Inst::Select { then, other, .. } => from.extend([*then, *other]),
                Inst::Call { args, .. } if !pointer => match self.handle(args)? {
                    Some(h) => list.push((made, What::Handle(h))),
                    None => match args.get(1) {
                        Some(a) if self.number(args[0]) == Some(u64::from(crate::op::ANNOTATE_HANDLE)) => from.push(*a),
                        _ => return broken("a handle made by nothing"),
                    },
                },
                _ if pointer => return lacks("a pointer from memory"),
                _ => return lacks("a handle from memory"),
            }
            for v in from {
                match own(v) {
                    Some(o) if matches!(self.plan.body.values[o as usize].kind, Kind::Made(_)) => users.entry(o).or_default().push(step),
                    _ if pointer && !self.undefined(v) => list.push((made, What::Memory(self.fixed(v)?.0))),
                    _ => {}
                }
            }
        }
        // Each is told at most a few times: what is known only grows.
        while let Some((v, new)) = list.pop() {
            self.spend(1)?;
            let known = self.what[v as usize];
            let both = self.merge(known, new)?;
            if both == known {
                continue;
            }
            self.what[v as usize] = both;
            for step in users.get(&v).into_iter().flatten() {
                self.spend(1)?;
                let Some(to) = step.gives else { continue };
                let gives = match (&step.inst, both) {
                    (Inst::Call { args, .. }, What::Handle(h)) => What::Handle(self.annotated(h, args)?),
                    (Inst::Phi(_) | Inst::Select { .. }, What::Handle(h)) => What::Handle(h.chosen()),
                    _ => both,
                };
                list.push((to - self.base, gives));
            }
        }
        Ok(())
    }

    fn merge(&self, a: What, b: What) -> Result<What> {
        Ok(match (a, b) {
            (What::Unknown, new) => new,
            (What::Handle(a), What::Handle(b)) => What::Handle(a.merge(b)?),
            (a, b) if a == b => a,
            _ => return lacks("a pointer to one of several memories"),
        })
    }

    /// A pointer's memory and its offset there.
    pub fn pointer(&mut self, v: ValueId) -> Result<(Memory, Value)> {
        let Some(own) = v.checked_sub(self.base).filter(|&o| matches!(self.plan.body.values[o as usize].kind, Kind::Made(_))) else {
            let (memory, at) = self.fixed(v)?;
            return Ok((memory, self.e.int(at)));
        };
        if let Some(&at) = self.allocas.get(&own) {
            return Ok((Memory::Scratch, self.e.int(at)));
        }
        let What::Memory(memory) = self.what[own as usize] else { return broken("a pointer to nothing") };
        match self.made(v)? {
            Val::One(at) => Ok((memory, at)),
            _ => broken("a scalar is missing"),
        }
    }

    /// How far `indices` go from a pointer to `of`.
    pub fn offset(&mut self, mut of: TypeId, indices: &[ValueId]) -> Result<Value> {
        let mut at = self.e.int(0);
        for (k, &i) in indices.iter().enumerate() {
            if k > 0 {
                let m = self.m;
                match m.of(of) {
                    Ir::Array { of: one, .. } | Ir::Vector { of: one, .. } => of = *one,
                    Ir::Struct { parts, packed, .. } => {
                        let which = self.number(i).and_then(|n| usize::try_from(n).ok()).filter(|&n| n < parts.len());
                        let which = which.ok_or(Refused::Broken("no such part"))?;
                        at = self.sum(at, m.places(parts, *packed)[which] as u32);
                        of = parts[which];
                        continue;
                    }
                    _ => return broken("a pointer moved into what has no parts"),
                }
            }
            let num = self.num_of(i)?;
            let Num::Int(bits) = num else { return broken("a pointer moved by no number") };
            let index = self.one(i)?;
            let index = match bits {
                64 => self.e.convert(Conv::Narrow, Type::I32, index),
                _ => self.signed(index, bits),
            };
            let step = self.times(index, self.m.size(of).bytes as u32);
            at = self.bin(Bin::Add, at, step);
        }
        Ok(at)
    }

    // Constants in memory.

    fn table(&mut self, g: u32) -> Result<Rc<Table>> {
        if let Some(t) = self.tables.get(&g) {
            return Ok(t.clone());
        }
        let m = self.m;
        let global = &m.globals[g as usize];
        let size = m.size(global.of).bytes;
        if size > 4 * limit::DATA as u64 {
            return Err(Refused::Large("a table of constants"));
        }
        let mut bytes = vec![0u8; (size as usize).next_multiple_of(4)];
        if let Some(start) = global.start {
            self.fill(start, global.of, &mut bytes, 0)?;
        }
        let words: Vec<u32> = bytes.chunks_exact(4).map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]])).collect();
        let mut at = None;
        if words.len() > FEW && self.places.data.is_some() {
            if self.data.len() + words.len() > limit::DATA {
                return Err(Refused::Large("the tables of constants"));
            }
            at = Some(4 * self.data.len() as u32);
            self.data.extend(&words);
        }
        let table = Rc::new(Table { words, at });
        self.tables.insert(g, table.clone());
        Ok(table)
    }

    fn fill(&mut self, v: ValueId, of: TypeId, bytes: &mut [u8], depth: u32) -> Result<()> {
        self.spend(1)?;
        if depth > NEST {
            return Err(Refused::Large("types inside types"));
        }
        let m = self.m;
        let value = &m.values[v as usize];
        let Kind::Constant(c) = &value.kind else { return lacks("a table that is not of numbers") };
        if value.of != of {
            return broken("a constant's part has another type");
        }
        if let Some(num) = self.num(of) {
            let bits = match c {
                Constant::Int(n) => *n,
                Constant::Float(n) => *n,
                Constant::Null | Constant::Undef => 0,
                _ => return lacks("a constant made of others"),
            };
            self.put(num, of, bits, bytes);
            return Ok(());
        }
        let step = |one: TypeId| m.size(one).bytes as usize;
        match (c, m.of(of)) {
            (Constant::Null | Constant::Undef, _) => {}
            (Constant::Data(list), Ir::Array { of: one, .. } | Ir::Vector { of: one, .. }) => {
                let Some(num) = self.num(*one) else { return broken("a constant's part has another type") };
                self.spend(list.len())?;
                for (part, &n) in bytes.chunks_exact_mut(step(*one).max(1)).zip(list) {
                    self.put(num, *one, n, part);
                }
            }
            (Constant::Aggregate(list), Ir::Array { of: one, .. } | Ir::Vector { of: one, .. }) => {
                for (part, &v) in bytes.chunks_exact_mut(step(*one).max(1)).zip(list) {
                    self.fill(v, *one, part, depth + 1)?;
                }
            }
            (Constant::Aggregate(list), Ir::Struct { parts, packed, .. }) => {
                for ((&v, &part), at) in list.iter().zip(parts).zip(m.places(parts, *packed)) {
                    let at = at as usize;
                    self.fill(v, part, &mut bytes[at..at + step(part)], depth + 1)?;
                }
            }
            _ => return lacks("a constant made of others"),
        }
        Ok(())
    }

    /// A number as it lies in memory: a half in four bytes is a float.
    fn put(&self, num: Num, of: TypeId, bits: u64, bytes: &mut [u8]) {
        let size = (self.m.size(of).bytes as usize).min(bytes.len());
        let bits = if num == Num::Half && size == 4 { constant_bits(num, bits) } else { bits };
        bytes[..size].copy_from_slice(&bits.to_le_bytes()[..size]);
    }

    // Words.

    /// So many words from byte `at` on, a multiple of 4. `row`: from a
    /// multiple of 16, so that one look at the bounds is enough for four.
    pub fn words(&mut self, space: Space, at: Value, count: usize, row: bool) -> Result<Vec<Value>> {
        let mut out = Vec::with_capacity(count);
        match space {
            Space::View(_) | Space::Address { bytes: 0, .. } | Space::Memory(Memory::Scratch | Memory::Shared) => {
                let from = place(space);
                for k in (0..count).step_by(4) {
                    let n = (count - k).min(4);
                    let at = self.sum(at, 4 * k as u32);
                    let first = self.e.make(Type::I32, n as u8, Op::Load { from, at });
                    out.extend((0..n as u32).map(|i| Value(first.0 + i)));
                }
            }
            Space::Address { word, bytes } => return self.bounded(Place::Root(word), 0, bytes, at, count, row),
            Space::Roots { word, words } => {
                if let Some(at) = self.e.known(at) {
                    let word = |k: usize| match at / 4 + k as u64 {
                        w if w < words.into() => self.e.root(word + w as u32),
                        _ => self.e.int(0),
                    };
                    return Ok((0..count).map(word).collect());
                }
                for k in 0..count as u32 {
                    // Of a row's words only every fourth can be this one.
                    let (index, first, step) = if row { (self.with(Bin::ShrU, at, 4), k, 4) } else { (self.with(Bin::ShrU, at, 2), 0, 1) };
                    let index = if row { index } else { self.sum(index, k) };
                    let list: Vec<Value> = (first..words).step_by(step).map(|w| self.e.root(word + w)).collect();
                    out.push(self.pick(index, &list));
                }
            }
            Space::Memory(Memory::Table(g)) => {
                let table = self.table(g)?;
                let there = table.words.len();
                if let Some(at) = self.e.known(at) {
                    let word = |k: usize| table.words.get((at / 4) as usize + k).copied().unwrap_or(0);
                    return Ok((0..count).map(|k| self.e.int(word(k))).collect());
                }
                if let (Some(start), Some(data)) = (table.at, self.places.data) {
                    return self.bounded(Place::Root(data), start, 4 * there as u32, at, count, false);
                }
                if there > MANY {
                    return lacks("a table of constants without a place for it");
                }
                let list: Vec<Value> = table.words.iter().map(|&w| self.e.int(w)).collect();
                self.spend(count * there)?;
                for k in 0..count as u32 {
                    let index = self.with(Bin::ShrU, at, 2);
                    let index = self.sum(index, k);
                    out.push(self.pick(index, &list));
                }
            }
        }
        Ok(out)
    }

    /// The value of that number, 0 if there is none.
    pub fn pick(&mut self, index: Value, list: &[Value]) -> Value {
        let mut got = self.e.int(0);
        for (i, &v) in list.iter().enumerate() {
            let is = self.is(Cmp::Eq, index, i as u32);
            got = self.e.select(is, v, got);
        }
        got
    }

    /// Words of a memory that does not look at its bounds: `bytes` from byte
    /// `start` on are there, the rest reads as 0.
    fn bounded(&mut self, from: Place, start: u32, bytes: u32, at: Value, count: usize, row: bool) -> Result<Vec<Value>> {
        let load = |cx: &mut Self, at: Value, n: usize| -> Vec<Value> {
            let at = cx.sum(at, start);
            let first = cx.e.make(Type::I32, n as u8, Op::Load { from, at });
            (0..n as u32).map(|i| Value(first.0 + i)).collect()
        };
        let zero = self.e.int(0);
        let mut out = Vec::with_capacity(count);
        if let Some(at) = self.e.known(at) {
            // What is wholly there is one load.
            let there = (u64::from(bytes / 4).saturating_sub(at / 4)).min(count as u64) as usize;
            for k in (0..there).step_by(4) {
                let at = self.e.int(at as u32 + 4 * k as u32);
                out.extend(load(self, at, (there - k).min(4)));
            }
            out.resize(count, zero);
            return Ok(out);
        }
        let together = row && bytes.is_multiple_of(16) && count <= 4;
        let mut k = 0;
        while k < count {
            let n = if together { count } else { 1 };
            let here = self.sum(at, 4 * k as u32);
            let inside = self.is(Cmp::LtU, here, bytes & !3);
            let safe = self.e.select(inside, here, zero);
            for v in if bytes < 4 { vec![zero; n] } else { load(self, safe, n) } {
                out.push(self.e.select(inside, v, zero));
            }
            k += n;
        }
        Ok(out)
    }

    /// Writes words from byte `at` on, a multiple of 4.
    pub fn put_words(&mut self, space: Space, at: Value, words: &[Value]) -> Result<()> {
        if let Space::Roots { .. } | Space::Memory(Memory::Table(_)) = space {
            return broken("a store to constants");
        }
        let to = place(space);
        for (k, part) in words.chunks(4).enumerate() {
            let at = self.sum(at, 16 * k as u32);
            if let Space::Address { bytes: 1.., .. } = space {
                for (j, &v) in part.iter().enumerate() {
                    let at = self.sum(at, 4 * j as u32);
                    self.inside(space, at, 4, |cx, at| cx.e.act(Op::Store { to, at, values: [v; 4], count: 1 }));
                }
                continue;
            }
            let values = core::array::from_fn(|j| part[j.min(part.len() - 1)]);
            self.e.act(Op::Store { to, at, values, count: part.len() as u8 });
        }
        Ok(())
    }

    /// Does something to `size` bytes at `at`, but nothing outside of an
    /// address's bounds.
    fn inside(&mut self, space: Space, at: Value, size: u32, act: impl FnOnce(&mut Self, Value)) {
        let Space::Address { bytes: bytes @ 1.., .. } = space else { return act(self, at) };
        let on = self.is(Cmp::LtU, at, (bytes + 1).saturating_sub(size));
        self.e.open();
        act(self, at);
        self.e.when(on);
    }

    // Scalars.

    /// Bytes a scalar takes in memory.
    fn bytes_of(&self, num: Num) -> u32 {
        match num {
            Num::Int(64) | Num::Double => 8,
            Num::Half | Num::Int(16) if self.entry.native => 2,
            Num::Int(8) if self.entry.native => 1,
            _ => 4,
        }
    }

    /// So many scalars, one behind the other.
    pub fn load(&mut self, space: Space, at: Value, num: Num, count: usize, row: bool) -> Result<Vec<Value>> {
        let size = self.bytes_of(num);
        if size >= 4 {
            let words = self.words(space, at, count * size as usize / 4, row)?;
            return Ok(words.chunks_exact(size as usize / 4).map(|w| self.from_words(num, w)).collect());
        }
        // Parts of words: two at a time where that is sure.
        let sure = self.e.known(at).is_some() || row;
        let mut out = Vec::with_capacity(count);
        if sure {
            let skip = self.e.known(at).map_or(0, |at| at as u32 % 4);
            let words = self.words(space, at, (skip + size * count as u32).div_ceil(4) as usize, row)?;
            for k in 0..count as u32 {
                let byte = skip + size * k;
                let shift = self.e.int(8 * (byte % 4));
                out.push(self.from_part(num, words[byte as usize / 4], shift));
            }
            return Ok(out);
        }
        for k in 0..count as u32 {
            let at = self.sum(at, size * k);
            let word = self.with(Bin::And, at, !3);
            let word = self.words(space, word, 1, false)?[0];
            let shift = self.shift(at);
            out.push(self.from_part(num, word, shift));
        }
        Ok(out)
    }

    /// How many bits into its word a byte stands.
    fn shift(&mut self, at: Value) -> Value {
        let byte = self.with(Bin::And, at, 3);
        self.times(byte, 8)
    }

    fn from_part(&mut self, num: Num, word: Value, shift: Value) -> Value {
        let v = self.bin(Bin::ShrU, word, shift);
        let v = self.with(Bin::And, v, if num == Num::Int(8) { 0xff } else { 0xffff });
        if num == Num::Half { self.e.convert(Conv::HalfToFloat, Type::F32, v) } else { v }
    }

    /// A scalar from the one or two words it fills.
    pub fn from_words(&mut self, num: Num, words: &[Value]) -> Value {
        match (num, words) {
            (Num::Bool, [w, ..]) => self.is(Cmp::Ne, *w, 0),
            (Num::Int(64) | Num::Double, [low, high, ..]) => {
                let v = self.wide(*low, *high);
                if num == Num::Double { self.e.convert(Conv::Bits, Type::F64, v) } else { v }
            }
            (Num::Half | Num::Float, [w, ..]) => self.e.convert(Conv::Bits, Type::F32, *w),
            (Num::Int(8), [w, ..]) => self.with(Bin::And, *w, 0xff),
            (Num::Int(16), [w, ..]) => self.with(Bin::And, *w, 0xffff),
            (_, [w, ..]) => *w,
            _ => self.e.int(0),
        }
    }

    pub fn wide(&mut self, low: Value, high: Value) -> Value {
        let (low, high) = (self.e.convert(Conv::WidenU, Type::I64, low), self.e.convert(Conv::WidenU, Type::I64, high));
        let by = self.e.constant(Type::I64, 32);
        let high = self.bin(Bin::Shl, high, by);
        self.bin(Bin::Or, low, high)
    }

    /// The low and the high word of an I64 or F64.
    pub fn split(&mut self, v: Value) -> [Value; 2] {
        let v = if self.e.type_of(v) == Type::F64 { self.e.convert(Conv::Bits, Type::I64, v) } else { v };
        let by = self.e.constant(Type::I64, 32);
        let high = self.bin(Bin::ShrU, v, by);
        [self.e.convert(Conv::Narrow, Type::I32, v), self.e.convert(Conv::Narrow, Type::I32, high)]
    }

    /// The words of a scalar that fills them.
    pub fn to_words(&mut self, num: Num, v: Value) -> Vec<Value> {
        match num {
            Num::Bool => vec![self.bit(v)],
            Num::Int(64) | Num::Double => self.split(v).to_vec(),
            // At least 16 bits: what reads more finds the number, signed.
            Num::Int(bits @ (8 | 16)) => vec![self.signed(v, bits)],
            _ => vec![v],
        }
    }

    /// Stores scalars one behind the other.
    pub fn store(&mut self, space: Space, at: Value, num: Num, values: &[Value]) -> Result<()> {
        let size = self.bytes_of(num);
        if size >= 4 {
            let words: Vec<Value> = values.iter().flat_map(|&v| self.to_words(num, v)).collect();
            return self.put_words(space, at, &words);
        }
        let mask = if size == 1 { 0xff } else { 0xffff };
        for (k, &v) in values.iter().enumerate() {
            let v = if num == Num::Half { self.e.convert(Conv::FloatToHalf, Type::I32, v) } else { v };
            let at = self.sum(at, size * k as u32);
            let (word, shift) = (self.with(Bin::And, at, !3), self.shift(at));
            let mask = self.e.int(mask);
            let hole = self.bin(Bin::Shl, mask, shift);
            let hole = self.e.un(Un::Not, hole);
            let bits = self.bin(Bin::Shl, v, shift);
            if space == Space::Memory(Memory::Scratch) {
                let old = self.words(space, word, 1, false)?[0];
                let kept = self.bin(Bin::And, old, hole);
                let new = self.bin(Bin::Or, kept, bits);
                self.put_words(space, word, &[new])?;
                continue;
            }
            if let Space::Roots { .. } | Space::Memory(Memory::Table(_)) = space {
                return broken("a store to constants");
            }
            // Another lane may write the other half: no store of the whole.
            let on = place(space);
            self.inside(space, word, 4, |cx, at| {
                for (op, value) in [(AtomicOp::And, hole), (AtomicOp::Or, bits)] {
                    cx.e.make(Type::I32, 1, Op::Atomic { op, on, at, value, compare: None });
                }
            });
        }
        Ok(())
    }

    /// An atomic operation on 4 or 8 bytes: what was there before.
    pub fn atomic(&mut self, space: Space, op: AtomicOp, at: Value, value: Value, compare: Option<Value>) -> Result<Value> {
        let t = self.e.type_of(value);
        if !matches!(t, Type::I32 | Type::I64) || matches!(space, Space::Roots { .. } | Space::Memory(Memory::Table(_))) {
            return broken("an atomic operation on what has none");
        }
        let on = place(space);
        if on == Place::Scratch {
            return lacks("an atomic operation on a lane's own memory");
        }
        if !matches!(space, Space::Address { bytes: 1.., .. }) {
            return Ok(self.e.make(t, 1, Op::Atomic { op, on, at, value, compare }));
        }
        let old = self.e.var(t);
        let zero = self.e.constant(t, 0);
        self.e.set(old, zero);
        self.inside(space, at, if t == Type::I64 { 8 } else { 4 }, |cx, at| {
            let v = cx.e.make(t, 1, Op::Atomic { op, on, at, value, compare });
            cx.e.set(old, v);
        });
        Ok(self.e.get(old))
    }

    // The instructions.

    pub fn load_from(&mut self, from: ValueId, of: TypeId) -> Result<Val> {
        let (memory, at) = self.pointer(from)?;
        let mut out = Vec::new();
        for (t, offset) in self.leaves(of)? {
            let Some(num) = self.num(t) else { return lacks("a pointer or handle from memory") };
            let at = self.sum(at, offset);
            out.extend(self.load(Space::Memory(memory), at, num, 1, false)?);
        }
        self.shape(of, &mut out.into_iter(), 0)
    }

    pub fn store_to(&mut self, to: ValueId, value: ValueId) -> Result<()> {
        if self.undefined(value) {
            return Ok(());
        }
        let (memory, at) = self.pointer(to)?;
        let of = self.type_id(value)?;
        let values = scalars(&self.val(value)?);
        for ((t, offset), v) in self.leaves(of)?.into_iter().zip(values) {
            let Some(num) = self.num(t) else { return lacks("a pointer or handle in memory") };
            let at = self.sum(at, offset);
            self.store(Space::Memory(memory), at, num, &[v])?;
        }
        Ok(())
    }

    pub fn change(&mut self, op: Rmw, at: ValueId, value: ValueId) -> Result<Value> {
        let (memory, at) = self.pointer(at)?;
        let mut v = self.one(value)?;
        let float = self.num_of(value)? == Num::Float;
        if float {
            v = self.e.convert(Conv::Bits, Type::I32, v);
        }
        let op = match op {
            Rmw::Swap => AtomicOp::Swap,
            _ if float => return broken("an atomic operation on what has none"),
            Rmw::Add => AtomicOp::Add,
            Rmw::Sub => {
                v = self.e.un(Un::Neg, v);
                AtomicOp::Add
            }
            Rmw::And => AtomicOp::And,
            Rmw::Nand => return lacks("an atomic nand"),
            Rmw::Or => AtomicOp::Or,
            Rmw::Xor => AtomicOp::Xor,
            Rmw::Max => AtomicOp::Max,
            Rmw::Min => AtomicOp::Min,
            Rmw::UMax => AtomicOp::MaxU,
            Rmw::UMin => AtomicOp::MinU,
        };
        self.whole(value)?;
        let old = self.atomic(Space::Memory(memory), op, at, v, None)?;
        Ok(if float { self.e.convert(Conv::Bits, Type::F32, old) } else { old })
    }

    /// Only whole words can be changed at once.
    fn whole(&self, v: ValueId) -> Result<()> {
        match self.num_of(v)? {
            Num::Int(32 | 64) | Num::Float => Ok(()),
            _ => lacks("an atomic operation on parts of a word"),
        }
    }

    /// What was there, and whether it was `compare`.
    pub fn swap(&mut self, at: ValueId, compare: ValueId, value: ValueId) -> Result<Vec<Value>> {
        let (memory, at) = self.pointer(at)?;
        self.whole(value)?;
        if self.num_of(value)? != self.num_of(compare)? {
            return broken("two sides differ in type");
        }
        let (compare, value) = (self.one(compare)?, self.one(value)?);
        let old = self.atomic(Space::Memory(memory), AtomicOp::CompareSwap, at, value, Some(compare))?;
        Ok(vec![old, self.e.cmp(Cmp::Eq, old, compare)])
    }
}

/// Only for memory that the form has a place for.
fn place(space: Space) -> Place {
    match space {
        Space::View(b) => Place::View(b),
        Space::Address { word, .. } => Place::Root(word),
        Space::Memory(Memory::Shared) => Place::Shared,
        _ => Place::Scratch,
    }
}
