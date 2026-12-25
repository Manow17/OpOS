//! Reading and writing operands. Registers hold 32 bits of no type; what an
//! instruction takes them for is said where it reads.

use super::{Array, Body, Half, Result};
use crate::Reads;
use crate::links::{Spot, Table};
use crate::token::{File, Index, Inst, Operand};
use opos_gputypes::front::Refused::{Broken, Unsupported};
use opos_gputypes::front::slot;
use opos_gputypes::shader::Stage;
use opos_shader::{Bin, Builder, Cmp, Conv, Op, Place, SysValue, Type, Un, Value};

/// 32 bits as they came.
#[derive(Clone, Copy)]
pub enum Raw {
    Word(u32),
    Int(Value),
    Float(Value),
}

impl Raw {
    pub fn int(self, b: &mut Builder) -> Value {
        match self {
            Raw::Word(w) => b.i32(w as i32),
            Raw::Int(v) => v,
            Raw::Float(v) => b.convert(Conv::Bits, Type::I32, v),
        }
    }

    pub fn float(self, b: &mut Builder) -> Value {
        match self {
            Raw::Word(w) => b.f32(f32::from_bits(w)),
            Raw::Int(v) => b.convert(Conv::Bits, Type::F32, v),
            Raw::Float(v) => v,
        }
    }
}

/// Four components, those that are there.
pub type Four = [Option<Raw>; 4];

/// An operand that was read, by the instruction's components.
pub struct Source {
    raw: Four,
    negate: bool,
    absolute: bool,
}

impl Source {
    pub fn raw(&self, c: usize) -> Raw {
        self.raw[c & 3].unwrap_or(Raw::Word(0))
    }

    pub fn float(&self, b: &mut Builder, c: usize) -> Value {
        let mut v = self.raw(c).float(b);
        if self.absolute {
            v = b.un(Un::Abs, v);
        }
        if self.negate { b.un(Un::Neg, v) } else { v }
    }

    pub fn int(&self, b: &mut Builder, c: usize) -> Value {
        let v = self.raw(c).int(b);
        if self.negate { b.un(Un::Neg, v) } else { v }
    }

    /// As it is moved: every bit stays, unless a sign is changed.
    pub fn moved(&self, b: &mut Builder, c: usize) -> Raw {
        if self.negate || self.absolute { Raw::Float(self.float(b, c)) } else { self.raw(c) }
    }

    /// The double in the components `2 * pair` and the next.
    pub fn double(&self, b: &mut Builder, pair: usize) -> Value {
        let (low, high) = (self.raw(2 * pair).int(b), self.raw(2 * pair + 1).int(b));
        let mut v = join(b, low, high);
        if self.absolute {
            v = b.un(Un::Abs, v);
        }
        if self.negate { b.un(Un::Neg, v) } else { v }
    }

    /// The number, where the shader says it.
    pub fn known(&self, c: usize) -> Option<u32> {
        match self.raw(c) {
            Raw::Word(w) if !self.negate && !self.absolute => Some(w),
            _ => None,
        }
    }
}

fn join(b: &mut Builder, low: Value, high: Value) -> Value {
    let (low, high) = (b.convert(Conv::WidenU, Type::I64, low), b.convert(Conv::WidenU, Type::I64, high));
    let shift = b.one(Op::Const(Type::I64, 32));
    let high = b.bin(Bin::Shl, high, shift);
    let bits = b.bin(Bin::Or, low, high);
    b.convert(Conv::Bits, Type::F64, bits)
}

/// A double's low and high word.
pub fn split(b: &mut Builder, v: Value) -> [Raw; 2] {
    let bits = b.convert(Conv::Bits, Type::I64, v);
    let shift = b.one(Op::Const(Type::I64, 32));
    let high = b.bin(Bin::ShrU, bits, shift);
    [bits, high].map(|v| Raw::Int(b.convert(Conv::Narrow, Type::I32, v)))
}

/// An index: a number, or one that is found while the shader runs.
#[derive(Clone, Copy)]
pub enum At {
    Known(u32),
    Found(Value),
}

impl At {
    pub fn value(self, b: &mut Builder) -> Value {
        match self {
            At::Known(n) => b.i32(n as i32),
            At::Found(v) => v,
        }
    }
}

/// The components of a mask, or of four.
pub fn components(mask: u8) -> impl DoubleEndedIterator<Item = usize> {
    (0..4).filter(move |c| mask >> c & 1 != 0)
}

/// The number of the index `i`, which nothing may add to.
pub fn known(o: &Operand, i: usize) -> Result<u32> {
    match o.index.get(i) {
        Some(Index { base, plus: None, .. }) => Ok(*base),
        _ => Err(Broken("a register has no number")),
    }
}

impl Body<'_> {
    pub fn index(&mut self, b: &mut Builder, i: &Index) -> Result<At> {
        let Some(p) = &i.plus else { return Ok(At::Known(i.base)) };
        let plus = self.source(b, p, 1)?;
        if let Some(w) = plus.known(0) {
            return Ok(At::Known(w.wrapping_add(i.base)));
        }
        let mut v = plus.int(b, 0);
        if i.base != 0 {
            let base = b.i32(i.base as i32);
            v = b.bin(Bin::Add, v, base);
        }
        Ok(At::Found(v))
    }

    /// Index `k` of an operand; a missing one is a mistake.
    pub fn index_of(&mut self, b: &mut Builder, o: &Operand, k: usize) -> Result<At> {
        self.index(b, o.index.get(k).ok_or(Broken("a register has no number"))?)
    }

    /// Reads what the instruction's components `mask` take from `o`.
    pub fn source(&mut self, b: &mut Builder, o: &Operand, mask: u8) -> Result<Source> {
        let need = components(mask).fold(0, |m, c| m | 1 << o.component(c));
        let read = self.read(b, o, need)?;
        let raw = core::array::from_fn(|c| if mask >> c & 1 != 0 { read[o.component(c)] } else { None });
        Ok(Source { raw, negate: o.negate, absolute: o.absolute })
    }

    /// What an instruction that calculates reads.
    pub fn argument(&mut self, b: &mut Builder, i: &Inst, o: &Operand, mask: u8) -> Result<Source> {
        if o.absolute && i.op.reads() == Reads::Int {
            return Err(Broken("the absolute value of a whole number"));
        }
        let s = self.source(b, o, mask)?;
        Ok(Source { negate: s.negate && !i.op.reads_unsigned(), ..s })
    }

    /// The register components `need`.
    fn read(&mut self, b: &mut Builder, o: &Operand, need: u8) -> Result<Four> {
        let mut out = [None; 4];
        let system = |b: &mut Builder, v| Some(Raw::Int(b.one(Op::System(v))));
        match o.file {
            File::Immediate32 | File::Immediate64 => {
                for c in components(need) {
                    out[c] = o.words.get(if o.words.len() == 1 { 0 } else { c }).map(|&w| Raw::Word(w));
                }
            }
            File::Temp => {
                let register = known(o, 0)?;
                for c in components(need) {
                    let v = self.keep(b, File::Temp, 0, register, c);
                    out[c] = Some(Raw::Int(b.get(v)));
                }
            }
            File::IndexableTemp => return self.read_array(b, o, need),
            File::Input | File::InputControlPoint | File::OutputControlPoint | File::PatchConstant => return self.read_input(b, o, need),
            File::ConstantBuffer => return self.constants(b, o, need),
            File::ImmediateConstantBuffer => {
                let at = self.index_of(b, o, 0)?;
                return self.own_constants(b, at, need);
            }
            File::PrimitiveId => components(need).for_each(|c| out[c] = system(b, SysValue::PrimitiveId)),
            File::InputCoverage => components(need).for_each(|c| out[c] = system(b, SysValue::Coverage)),
            File::OutputControlPointId | File::GsInstanceId => components(need).for_each(|c| out[c] = system(b, SysValue::InvocationId)),
            File::ForkInstanceId | File::JoinInstanceId => components(need).for_each(|c| out[c] = Some(Raw::Word(self.instance))),
            File::ThreadGroupId => components(need & 7).for_each(|c| out[c] = system(b, [SysValue::GroupX, SysValue::GroupY, SysValue::GroupZ][c])),
            File::ThreadIdInGroup => components(need & 7).for_each(|c| out[c] = system(b, [SysValue::LocalX, SysValue::LocalY, SysValue::LocalZ][c])),
            File::ThreadId => {
                for c in components(need & 7) {
                    let group = b.one(Op::System([SysValue::GroupX, SysValue::GroupY, SysValue::GroupZ][c]));
                    let local = b.one(Op::System([SysValue::LocalX, SysValue::LocalY, SysValue::LocalZ][c]));
                    let threads = b.i32(self.p.declared.group[c] as i32);
                    out[c] = Some(Raw::Int(b.tri(opos_shader::Tri::Mad, group, threads, local)));
                }
            }
            File::ThreadIndexInGroup => {
                let [x, y, _] = self.p.declared.group;
                let (row, slice) = (b.i32(x as i32), b.i32(y as i32));
                let [lx, ly, lz] = [SysValue::LocalX, SysValue::LocalY, SysValue::LocalZ].map(|v| b.one(Op::System(v)));
                let rows = b.tri(opos_shader::Tri::Mad, lz, slice, ly);
                let index = b.tri(opos_shader::Tri::Mad, rows, row, lx);
                components(need).for_each(|c| out[c] = Some(Raw::Int(index)));
            }
            File::DomainPoint => {
                for c in components(need & 7) {
                    out[c] = Some(Raw::Float(b.one(Op::System([SysValue::DomainX, SysValue::DomainY, SysValue::DomainZ][c]))));
                }
            }
            File::CycleCounter => return Err(Unsupported("cycle counter")),
            File::InnerCoverage => return Err(Unsupported("inner coverage")),
            File::This | File::Interface | File::FunctionBody | File::FunctionTable | File::FunctionInput | File::FunctionOutput => return Err(Unsupported("class linkage")),
            _ => return Err(Broken("an operand that cannot be read")),
        }
        Ok(out)
    }

    fn array(&self, o: &Operand) -> Result<(u32, Array)> {
        let id = known(o, 0)?;
        self.arrays.get(&id).map(|&a| (id, a)).ok_or(Broken("an array that is not declared"))
    }

    /// The byte of the scratch where a register of an array begins.
    fn array_at(&mut self, b: &mut Builder, o: &Operand, from: u32, component: usize) -> Result<Value> {
        let start = (from + 4 * component as u32) as i32;
        Ok(match self.index_of(b, o, 1)? {
            At::Known(n) => b.i32(start.wrapping_add(n.wrapping_mul(16) as i32)),
            At::Found(v) => {
                let four = b.i32(4);
                let bytes = b.bin(Bin::Shl, v, four);
                let start = b.i32(start);
                b.bin(Bin::Add, bytes, start)
            }
        })
    }

    fn read_array(&mut self, b: &mut Builder, o: &Operand, need: u8) -> Result<Four> {
        let mut out = [None; 4];
        match self.array(o)? {
            (id, Array::Variables) => {
                let register = known(o, 1)?;
                for c in components(need) {
                    let v = self.keep(b, File::IndexableTemp, id, register, c);
                    out[c] = Some(Raw::Int(b.get(v)));
                }
            }
            (_, Array::Scratch(from)) => {
                let Some((first, count)) = span(need) else { return Ok(out) };
                let at = self.array_at(b, o, from, first)?;
                let got = b.op(count, Op::Load { from: Place::Scratch, at });
                (0..usize::from(count)).for_each(|k| out[first + k] = Some(Raw::Int(got[k])));
            }
        }
        Ok(out)
    }

    /// The registers an index may mean: `from` and how many.
    pub fn reach(&self, file: File, base: u32) -> (u32, u32) {
        let found = self.p.declared.indexed.iter().find(|r| r.file == file && (r.first..r.first + r.count).contains(&base));
        found.map_or((0, 32), |r| (r.first, r.count))
    }

    fn read_input(&mut self, b: &mut Builder, o: &Operand, need: u8) -> Result<Four> {
        let last = o.index.len().checked_sub(1).ok_or(Broken("a register has no number"))?;
        let vertex = if last > 0 { Some(self.index_of(b, o, 0)?.value(b)) } else { None };
        match self.index_of(b, o, last)? {
            At::Known(register) => {
                let mut out = [None; 4];
                for c in components(need) {
                    out[c] = Some(self.input(b, o.file, vertex, register, c)?);
                }
                Ok(out)
            }
            At::Found(v) => {
                let (from, count) = self.reach(o.file, o.index[last].base);
                let mut out = [Some(Raw::Word(0)); 4];
                self.room(b, count.saturating_mul(16))?;
                for register in from..from + count {
                    let n = b.i32(register as i32);
                    let here = b.cmp(Cmp::Eq, v, n);
                    for c in components(need) {
                        // Between the registers of a range there may be holes.
                        let Ok(x) = self.input(b, o.file, vertex, register, c) else { continue };
                        let (x, other) = (x.int(b), out[c].unwrap_or(Raw::Word(0)).int(b));
                        out[c] = Some(Raw::Int(b.select(here, x, other)));
                    }
                }
                Ok(out)
            }
        }
    }

    /// One component of an input register; `vertex`: of which vertex or point.
    pub fn input(&mut self, b: &mut Builder, file: File, vertex: Option<Value>, register: u32, c: usize) -> Result<Raw> {
        let missing = Broken("an input that is not declared");
        let links = &self.p.links;
        let stage = self.stage();
        if file == File::PatchConstant && stage == Stage::Hull {
            links.patch.at(register, c).ok_or(missing)?;
            let v = self.keep(b, File::PatchConstant, 0, register, c);
            return Ok(Raw::Int(b.get(v)));
        }
        let table: &Table = match file {
            File::PatchConstant => &links.patch,
            File::OutputControlPoint => &links.outputs[0],
            _ => &links.inputs,
        };
        let (slot, component, kind, system) = match table.at(register, c).ok_or(missing)? {
            Spot::System(v) => {
                let v = (v, b.one(Op::System(v)));
                return Ok(match v.0 {
                    SysValue::PositionX | SysValue::PositionY | SysValue::PositionZ | SysValue::PositionW => Raw::Float(v.1),
                    SysValue::FrontFace => Raw::Int(truth(b, v.1)),
                    _ => Raw::Int(v.1),
                });
            }
            Spot::Slot { slot, component, kind, system } => (slot, component, kind, system),
        };
        let op = match (stage, file, vertex) {
            (Stage::Vertex | Stage::Pixel, File::Input, None) | (Stage::Domain, File::PatchConstant, None) => Op::Input { slot, component },
            (Stage::Geometry, File::Input, Some(vertex)) => Op::InputOf { vertex, slot, component },
            (Stage::Hull, File::Input | File::InputControlPoint, Some(vertex)) => Op::InputOf { vertex, slot, component },
            // The points a shader sees are declared in its shape.
            (Stage::Hull, File::OutputControlPoint, Some(point)) if self.half == Half::Patch => return Ok(Raw::Int(b.op_as(Type::I32, 1, Op::PointOf { point, slot, component })[0])),
            (Stage::Domain, File::InputControlPoint, Some(point)) => return Ok(Raw::Int(b.op_as(Type::I32, 1, Op::PointOf { point, slot, component })[0])),
            _ => return Err(Broken("an input this kind of shader does not have")),
        };
        b.declare(slot, 1 << component, kind, system);
        Ok(Raw::Int(b.op_as(Type::I32, 1, op)[0]))
    }

    /// Writes the components of `values` that `o` takes.
    pub fn write(&mut self, b: &mut Builder, o: &Operand, values: Four) -> Result<()> {
        let mask = o.mask();
        let values: Four = core::array::from_fn(|c| values[c].filter(|_| mask >> c & 1 != 0));
        let there = |c: &usize| values[*c].is_some();
        match o.file {
            File::Null => {}
            File::Temp => {
                let register = known(o, 0)?;
                for (c, v) in values.into_iter().enumerate() {
                    let Some(v) = v else { continue };
                    let (to, v) = (self.keep(b, File::Temp, 0, register, c), v.int(b));
                    b.set(to, v);
                }
            }
            File::IndexableTemp => match self.array(o)? {
                (id, Array::Variables) => {
                    let register = known(o, 1)?;
                    for (c, v) in values.into_iter().enumerate() {
                        let Some(v) = v else { continue };
                        let (to, v) = (self.keep(b, File::IndexableTemp, id, register, c), v.int(b));
                        b.set(to, v);
                    }
                }
                (_, Array::Scratch(from)) => {
                    for run in runs(mask) {
                        let at = self.array_at(b, o, from, run.start)?;
                        store(b, Place::Scratch, at, &values[run]);
                    }
                }
            },
            File::Output => match self.index_of(b, o, 0)? {
                At::Known(register) => {
                    for c in (0..4).filter(there) {
                        self.output(b, register, c, values[c].unwrap_or(Raw::Word(0)))?;
                    }
                }
                At::Found(v) => {
                    let (from, count) = self.reach(File::Output, o.index[0].base);
                    self.room(b, count.saturating_mul(16))?;
                    for register in from..from + count {
                        if !(0..4).filter(there).any(|c| self.is_output(register, c)) {
                            continue;
                        }
                        let n = b.i32(register as i32);
                        let here = b.cmp(Cmp::Eq, v, n);
                        self.when(b, here, |t, b| {
                            for c in (0..4).filter(there) {
                                if t.is_output(register, c) {
                                    t.output(b, register, c, values[c].unwrap_or(Raw::Word(0)))?;
                                }
                            }
                            Ok(())
                        })?;
                    }
                }
            },
            File::OutputDepth | File::OutputDepthGe | File::OutputDepthLe | File::OutputCoverage | File::OutputStencil if self.stage() == Stage::Pixel => {
                let Some(v) = values.into_iter().flatten().next() else { return Ok(()) };
                let (slot, v) = match o.file {
                    File::OutputCoverage => (9, v.int(b)),
                    File::OutputStencil => (10, v.int(b)),
                    _ => (8, v.float(b)),
                };
                b.output(slot, 0, None, v);
            }
            File::FunctionOutput => return Err(Unsupported("class linkage")),
            _ => return Err(Broken("an operand that cannot be written")),
        }
        Ok(())
    }

    fn output_tables(&self) -> &[Table] {
        match (self.stage(), self.half) {
            (Stage::Hull, Half::Patch) => core::slice::from_ref(&self.p.links.patch),
            (Stage::Geometry, _) => &self.p.links.outputs,
            _ => &self.p.links.outputs[..1],
        }
    }

    fn is_output(&self, register: u32, c: usize) -> bool {
        self.output_tables().iter().any(|t| t.at(register, c).is_some())
    }

    /// One component of an output register. In a geometry shader all streams
    /// share the registers: each that has this one gets the value.
    pub fn output(&mut self, b: &mut Builder, register: u32, c: usize, v: Raw) -> Result<()> {
        if !self.is_output(register, c) {
            return Err(Broken("an output that is not declared"));
        }
        let pixel = self.stage() == Stage::Pixel;
        if pixel && register >= 8 {
            return Err(Broken("there are eight targets"));
        }
        let spots: [Option<Spot>; 4] = core::array::from_fn(|n| self.output_tables().get(n).and_then(|t| t.at(register, c)));
        let word = match v {
            Raw::Word(_) => v.int(b),
            Raw::Int(v) | Raw::Float(v) => v,
        };
        for (stream, s) in spots.into_iter().enumerate() {
            if let Some(Spot::Slot { slot, component, system, .. }) = s {
                b.output(slot + slot::STREAM * stream as u32, component, system, word);
            }
        }
        if self.half == Half::Patch && self.reads_patch {
            let to = self.keep(b, File::PatchConstant, 0, register, c);
            let v = v.int(b);
            b.set(to, v);
        }
        Ok(())
    }

    /// Computes each component that the first operand takes and writes them,
    /// after all is read.
    pub fn each(&mut self, b: &mut Builder, i: &Inst, mut f: impl FnMut(&mut Builder, &[Source], usize) -> Raw) -> Result<()> {
        let to = &i.operands[0];
        let mask = to.mask();
        let mut from = alloc::vec::Vec::with_capacity(i.operands.len());
        for o in &i.operands[1..] {
            from.push(self.argument(b, i, o, mask)?);
        }
        let mut out = [None; 4];
        for c in components(mask) {
            out[c] = Some(f(b, &from, c));
        }
        self.finish(b, i, to, out)
    }

    /// Writes results, cut to 0 to 1 where the instruction says so.
    pub fn finish(&mut self, b: &mut Builder, i: &Inst, to: &Operand, mut out: Four) -> Result<()> {
        if i.saturate() {
            for v in out.iter_mut().flatten() {
                let f = v.float(b);
                *v = Raw::Float(b.un(Un::Saturate, f));
            }
        }
        self.write(b, to, out)
    }
}

/// All ones where it holds, else 0: what Direct3D calls true.
pub fn truth(b: &mut Builder, on: Value) -> Value {
    b.convert(Conv::BoolToInt, Type::I32, on)
}

/// The first component of a mask and how many up to its last.
pub fn span(mask: u8) -> Option<(usize, u8)> {
    let (first, last) = (components(mask).next()?, components(mask).next_back()?);
    Some((first, (last - first + 1) as u8))
}

/// Components that stand side by side.
pub fn runs(mask: u8) -> impl Iterator<Item = core::ops::Range<usize>> {
    let is = move |c: usize| c < 4 && mask >> c & 1 != 0;
    (0..4).filter(move |&c| is(c) && (c == 0 || !is(c - 1))).map(move |c| c..(c..5).find(|&e| !is(e)).unwrap_or(4))
}

/// Writes 32-bit values side by side.
pub fn store(b: &mut Builder, to: Place, at: Value, values: &[Option<Raw>]) {
    let all: alloc::vec::Vec<Value> = values.iter().map(|v| v.unwrap_or(Raw::Word(0)).int(b)).collect();
    if let Some(&last) = all.last() {
        let values = core::array::from_fn(|k| all.get(k).copied().unwrap_or(last));
        b.op(0, Op::Store { to, at, values, count: all.len() as u8 });
    }
}
