//! Where things are bound; constants, buffers, shared memory, atomics.

use super::value::{At, Four, Raw, components, known, runs, span, store};
use super::{Body, Result};
use crate::Opcode::{self, *};
use crate::declared::Seen;
use crate::token::{Dimension, File, Inst, Operand, sync};
use opos_gputypes::front::Refused::{Broken, Large, Unbound, Unsupported};
use opos_gputypes::front::{Class, Kind, Where};
use opos_shader::{AtomicOp, Bin, Bound, Builder, Cmp, Op, Place, Tri, Type, Value};

/// Rows of constants that are chosen one by one, where a buffer for them would
/// cost more; and as many as that may be where nobody offers a buffer.
const FEW_ROWS: u32 = 4;
const MANY_ROWS: u32 = 256;
/// Registers of a constant buffer.
const ROWS: u32 = 4096;
/// A byte no view reaches.
const OUTSIDE: i32 = -4;

/// Memory an instruction names: in a view, or shared by a group.
struct Memory {
    place: Place,
    at: u32,
    stride: u32, // 0: raw
}

fn change(op: Opcode) -> Option<(AtomicOp, bool)> {
    Some(match op {
        AtomicIAdd => (AtomicOp::Add, false),
        AtomicAnd => (AtomicOp::And, false),
        AtomicOr => (AtomicOp::Or, false),
        AtomicXor => (AtomicOp::Xor, false),
        AtomicIMin => (AtomicOp::Min, false),
        AtomicIMax => (AtomicOp::Max, false),
        AtomicUMin => (AtomicOp::MinU, false),
        AtomicUMax => (AtomicOp::MaxU, false),
        AtomicCmpStore => (AtomicOp::CompareSwap, false),
        ImmAtomicIAdd => (AtomicOp::Add, true),
        ImmAtomicAnd => (AtomicOp::And, true),
        ImmAtomicOr => (AtomicOp::Or, true),
        ImmAtomicXor => (AtomicOp::Xor, true),
        ImmAtomicIMin => (AtomicOp::Min, true),
        ImmAtomicIMax => (AtomicOp::Max, true),
        ImmAtomicUMin => (AtomicOp::MinU, true),
        ImmAtomicUMax => (AtomicOp::MaxU, true),
        ImmAtomicExch => (AtomicOp::Swap, true),
        ImmAtomicCmpExch => (AtomicOp::CompareSwap, true),
        _ => return None,
    })
}

/// The class of registers an operand belongs to.
pub fn class(file: File) -> Result<Class> {
    match file {
        File::Resource => Ok(Class::View),
        File::Storage => Ok(Class::Access),
        File::ConstantBuffer => Ok(Class::Constants),
        File::Sampler => Ok(Class::Sampler),
        _ => Err(Broken("an operand that is no resource")),
    }
}

impl Body<'_> {
    /// What is declared for an operand, and where it is bound.
    fn found(&mut self, b: &mut Builder, o: &Operand) -> Result<(Seen, Where, At)> {
        let class = class(o.file)?;
        let id = known(o, 0)?;
        let seen = self.p.declared.find(class, id).ok_or(Broken("a resource that is not declared"))?.clone();
        let range = seen.range;
        let register = if self.p.code().has_ranges() { self.index_of(b, o, 1)? } else { At::Known(id) };
        let first = match register {
            At::Known(r) if r < range.low || r > range.high => return Err(Broken("a register beyond its range")),
            At::Known(r) => r,
            At::Found(_) => range.low,
        };
        let fits = |p: &&opos_gputypes::front::Binding| p.class == class && p.space == range.space && first.checked_sub(p.first).is_some_and(|k| k < p.count);
        let binding = *self.places.bindings.iter().find(fits).ok_or(Unbound(class, range.space, first))?;
        if matches!((register, binding.to), (At::Found(_), Where::Address { .. } | Where::Root { .. })) {
            return Err(Unsupported("constant buffers taken by index that are in no table"));
        }
        let at = match (register, binding.to) {
            (At::Known(r), Where::Table { first, .. }) => At::Known(first.wrapping_add(r - binding.first)),
            (At::Found(v), Where::Table { first, .. }) => {
                let more = b.i32(first.wrapping_sub(binding.first) as i32);
                At::Found(b.bin(Bin::Add, v, more))
            }
            (at, _) => at,
        };
        Ok((seen, binding.to, at))
    }

    /// A view or sampler, and what is declared of it.
    pub fn view(&mut self, b: &mut Builder, o: &Operand) -> Result<(Bound, Seen)> {
        let (seen, to, at) = self.found(b, o)?;
        let Where::Table { word: table, .. } = to else { return Err(Unsupported("a view or sampler that is not in a table")) };
        let varies = matches!(at, At::Found(_)) && o.index.get(1).is_some_and(|i| o.non_uniform || i.plus.as_ref().is_some_and(|p| p.non_uniform));
        Ok((Bound { table, index: at.value(b), varies }, seen))
    }

    pub fn constants(&mut self, b: &mut Builder, o: &Operand, need: u8) -> Result<Four> {
        let mut out = [None; 4];
        let Some((first, count)) = span(need) else { return Ok(out) };
        let (seen, to, at) = self.found(b, o)?;
        let row = self.index_of(b, o, o.index.len().saturating_sub(1))?;
        if o.index.len() != if self.p.code().has_ranges() { 3 } else { 2 } || !matches!(seen.fact.kind, Kind::Constants { .. }) {
            return Err(Broken("a constant without its number"));
        }
        // No buffer has more, and so no address wraps around.
        let row = match row {
            At::Known(r) if r >= ROWS => return Ok([Some(Raw::Word(0)); 4]),
            At::Known(r) => At::Known(r),
            At::Found(v) => {
                let most = b.i32(ROWS as i32);
                At::Found(b.bin(Bin::MinU, v, most))
            }
        };
        let start = |b: &mut Builder| match row {
            At::Known(r) => b.i32((r * 16 + 4 * first as u32) as i32),
            At::Found(v) => {
                let (sixteen, more) = (b.i32(16), b.i32(4 * first as i32));
                b.tri(Tri::Mad, v, sixteen, more)
            }
        };
        let last = first as u32 + u32::from(count); // words of the row
        let mut take = |b: &mut Builder, from: Place, at: Value, on: Option<Value>| {
            let got = b.op(count, Op::Load { from, at });
            let zero = b.i32(0);
            for k in 0..usize::from(count) {
                out[first + k] = Some(Raw::Int(on.map_or(got[k], |on| b.select(on, got[k], zero))));
            }
        };
        match (to, row) {
            (Where::Table { word: table, .. }, _) => {
                let index = at.value(b);
                let varies = matches!(at, At::Found(_)) && (o.non_uniform || o.index[1].plus.as_ref().is_some_and(|p| p.non_uniform));
                let at = start(b);
                take(b, Place::View(Bound { table, index, varies }), at, None);
            }
            (Where::Address { word, bytes: 0 }, _) => {
                let at = start(b);
                take(b, Place::Root(word), at, None);
            }
            (Where::Address { word, bytes }, At::Known(r)) => {
                if r * 16 + last * 4 <= bytes {
                    let at = start(b);
                    take(b, Place::Root(word), at, None);
                } else {
                    // Some of it may lie inside all the same.
                    for c in components(need) {
                        let at = r * 16 + 4 * c as u32;
                        out[c] = Some(if at + 4 <= bytes {
                            let at = b.i32(at as i32);
                            Raw::Int(b.op(1, Op::Load { from: Place::Root(word), at })[0])
                        } else {
                            Raw::Word(0)
                        });
                    }
                }
            }
            (Where::Address { word, bytes }, At::Found(v)) => {
                if bytes < last * 4 {
                    return Ok([Some(Raw::Word(0)); 4]);
                }
                let most = b.i32(((bytes - last * 4) / 16) as i32);
                let on = b.cmp(Cmp::LeU, v, most);
                let (at, zero) = (start(b), b.i32(0));
                let at = b.select(on, at, zero);
                take(b, Place::Root(word), at, Some(on));
            }
            (Where::Root { word, words }, At::Known(r)) => {
                for c in components(need) {
                    let at = r * 4 + c as u32;
                    out[c] = Some(if at < words { Raw::Int(b.one(Op::RootWord(word.wrapping_add(at)))) } else { Raw::Word(0) });
                }
            }
            (Where::Root { word, words }, At::Found(v)) => {
                components(need).for_each(|c| out[c] = Some(Raw::Word(0)));
                self.room(b, words.saturating_mul(4))?;
                for r in 0..words.div_ceil(4) {
                    let n = b.i32(r as i32);
                    let here = b.cmp(Cmp::Eq, v, n);
                    for c in components(need).filter(|&c| r * 4 + (c as u32) < words) {
                        let (new, old) = (b.one(Op::RootWord(word.wrapping_add(r * 4 + c as u32))), out[c].unwrap_or(Raw::Word(0)).int(b));
                        out[c] = Some(Raw::Int(b.select(here, new, old)));
                    }
                }
            }
        }
        Ok(out)
    }

    /// The constants the shader carries itself.
    pub fn own_constants(&mut self, b: &mut Builder, row: At, need: u8) -> Result<Four> {
        let words = &self.p.declared.constants;
        let rows = (words.len() / 4) as u32;
        let word = |r: u32, c: usize| words.get(r as usize * 4 + c).copied().unwrap_or(0);
        let mut out = [None; 4];
        let v = match row {
            At::Known(r) => {
                components(need).for_each(|c| out[c] = Some(Raw::Word(if r < rows { word(r, c) } else { 0 })));
                return Ok(out);
            }
            At::Found(v) => v,
        };
        match self.places.data {
            Some(place) if rows > FEW_ROWS => {
                let Some((first, count)) = span(need) else { return Ok(out) };
                self.uses_data = true;
                let (rows, zero) = (b.i32(rows as i32), b.i32(0));
                let on = b.cmp(Cmp::LtU, v, rows);
                let (row, sixteen, more) = (b.select(on, v, zero), b.i32(16), b.i32(4 * first as i32));
                let at = b.tri(Tri::Mad, row, sixteen, more);
                let got = b.op(count, Op::Load { from: Place::Root(place), at });
                (0..usize::from(count)).for_each(|k| out[first + k] = Some(Raw::Int(b.select(on, got[k], zero))));
            }
            _ if rows > MANY_ROWS => return Err(Large("constants taken by index, and no place for them")),
            _ => {
                components(need).for_each(|c| out[c] = Some(Raw::Word(0)));
                self.room(b, rows * 16)?;
                for r in 0..rows {
                    let n = b.i32(r as i32);
                    let here = b.cmp(Cmp::Eq, v, n);
                    for c in components(need) {
                        let (new, old) = (b.i32(word(r, c) as i32), out[c].unwrap_or(Raw::Word(0)).int(b));
                        out[c] = Some(Raw::Int(b.select(here, new, old)));
                    }
                }
            }
        }
        Ok(out)
    }

    /// Raw or structured memory; None: it is typed.
    fn region(&mut self, b: &mut Builder, o: &Operand) -> Result<Option<Memory>> {
        if o.file == File::Shared {
            let s = *self.p.declared.shared.get(&known(o, 0)?).ok_or(Broken("shared memory that is not declared"))?;
            return Ok(Some(Memory { place: Place::Shared, at: s.at, stride: s.stride }));
        }
        let (view, seen) = self.view(b, o)?;
        Ok(match seen.dimension {
            Dimension::Raw => Some(Memory { place: Place::View(view), at: 0, stride: 0 }),
            Dimension::Structured => Some(Memory { place: Place::View(view), at: 0, stride: seen.stride }),
            _ => None,
        })
    }

    /// The byte `offset` of element `element`, or of raw memory.
    fn byte(&mut self, b: &mut Builder, m: &Memory, element: Option<Value>, offset: Value, more: u32) -> Value {
        let more = b.i32((m.at + more) as i32);
        let offset = b.bin(Bin::Add, offset, more);
        let Some(element) = element else { return offset };
        let stride = b.i32(m.stride as i32);
        let at = b.tri(Tri::Mad, element, stride, offset);
        // An element so far out that its address would come round again.
        let (most, outside) = (b.i32(((1u64 << 32) / u64::from(m.stride)) as u32 as i32), b.i32(OUTSIDE));
        let on = b.cmp(Cmp::LtU, element, most);
        b.select(on, at, outside)
    }

    /// The operands `at` and, of structures, `offset`.
    fn memory_of(&mut self, b: &mut Builder, i: &Inst, structured: bool, at: usize, what: usize) -> Result<(Memory, Option<Value>, Value)> {
        let m = self.region(b, &i.operands[what])?.filter(|m| (m.stride != 0) == structured).ok_or(Broken("the wrong kind of buffer"))?;
        let first = self.source(b, &i.operands[at], 1)?.int(b, 0);
        if !structured {
            return Ok((m, None, first));
        }
        let offset = self.source(b, &i.operands[at + 1], 1)?.int(b, 0);
        Ok((m, Some(first), offset))
    }

    fn load(&mut self, b: &mut Builder, i: &Inst, structured: bool, status: bool) -> Result<()> {
        let from = i.operands.len() - 1;
        let (m, element, offset) = self.memory_of(b, i, structured, 1 + usize::from(status), from)?;
        let (to, from) = (&i.operands[0], &i.operands[from]);
        let need = components(to.mask()).fold(0, |n, c| n | 1 << from.component(c));
        let mut read: Four = [None; 4];
        if let Some((first, count)) = span(need) {
            let at = self.byte(b, &m, element, offset, 4 * first as u32);
            let got = b.op(count, Op::Load { from: m.place, at });
            (0..usize::from(count)).for_each(|k| read[first + k] = Some(Raw::Int(got[k])));
        }
        self.write(b, to, core::array::from_fn(|c| read[from.component(c)]))?;
        self.mapped(b, i, status)
    }

    fn save(&mut self, b: &mut Builder, i: &Inst, structured: bool) -> Result<()> {
        let (m, element, offset) = self.memory_of(b, i, structured, 1, 0)?;
        let mask = i.operands[0].mask();
        let from = &i.operands[i.operands.len() - 1];
        let values = self.source(b, from, mask)?;
        let mut words = [None; 4];
        components(mask).for_each(|c| words[c] = Some(values.moved(b, c)));
        for run in runs(mask) {
            let at = self.byte(b, &m, element, offset, 4 * run.start as u32);
            store(b, m.place, at, &words[run]);
        }
        Ok(())
    }

    fn atomic(&mut self, b: &mut Builder, i: &Inst, op: AtomicOp, gives: bool) -> Result<()> {
        let first = usize::from(gives);
        let on = &i.operands[first];
        let last = i.operands.len() - 1;
        let value = self.source(b, &i.operands[last], 1)?.int(b, 0);
        let compare = if op == AtomicOp::CompareSwap { Some(self.source(b, &i.operands[last - 1], 1)?.int(b, 0)) } else { None };
        let old = match self.region(b, on)? {
            Some(m) => {
                let at = self.source(b, &i.operands[first + 1], 3)?;
                let (x, y) = (at.int(b, 0), at.int(b, 1));
                let at = if m.stride != 0 { self.byte(b, &m, Some(x), y, 0) } else { self.byte(b, &m, None, x, 0) };
                b.one(Op::Atomic { op, on: m.place, at, value, compare })
            }
            None => {
                let (view, seen) = self.view(b, on)?;
                let at = self.texel(b, &i.operands[first + 1], seen.dimension, None)?;
                b.one(Op::AtomicTexel { op, view, at, value, compare })
            }
        };
        if gives { self.write(b, &i.operands[0], [Some(Raw::Int(old)); 4]) } else { Ok(()) }
    }

    /// Whether the instruction was one of these.
    pub fn memory(&mut self, b: &mut Builder, i: &Inst) -> Result<bool> {
        if let Some((op, gives)) = change(i.op) {
            self.atomic(b, i, op, gives)?;
            return Ok(true);
        }
        match i.op {
            LdRaw => self.load(b, i, false, false)?,
            LdRawS => self.load(b, i, false, true)?,
            LdStructured => self.load(b, i, true, false)?,
            LdStructuredS => self.load(b, i, true, true)?,
            StoreRaw => self.save(b, i, false)?,
            StoreStructured => self.save(b, i, true)?,
            ImmAtomicAlloc | ImmAtomicConsume => {
                let (view, seen) = self.view(b, &i.operands[1])?;
                if seen.dimension != Dimension::Structured {
                    return Err(Broken("the wrong kind of buffer"));
                }
                let n = b.one(Op::Counter { view, add: i.op == ImmAtomicAlloc });
                self.write(b, &i.operands[0], [Some(Raw::Int(n)); 4])?;
            }
            BufInfo => {
                let from = &i.operands[1];
                let (view, seen) = self.view(b, from)?;
                let lod = b.i32(0);
                let size = b.op_as(Type::I32, 4, Op::Size { view, lod })[0];
                let all = [Raw::Int(size), Raw::Word(seen.stride), Raw::Word(0), Raw::Word(0)];
                self.write(b, &i.operands[0], core::array::from_fn(|c| Some(all[from.component(c)])))?;
            }
            Sync => {
                let bits = i.sync();
                b.op(0, Op::Barrier { group: bits & sync::THREADS != 0, memory: bits & !sync::THREADS != 0 });
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}
