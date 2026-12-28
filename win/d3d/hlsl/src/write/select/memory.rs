//! Buffers, constants, a group's memory and a lane's own; atomics. Addresses are
//! taken apart into what DXBC counts by: rows, elements, bytes.

use super::super::ins::{Arg, At, Base, Reg, Src, To};
use super::{Got, Select, Val};
use alloc::vec;
use alloc::vec::Vec;
use opos_dxbc::{Dimension, File, Opcode, Return};
use opos_gputypes::front::{Class, Kind, Resource};
use opos_shader::{AtomicOp, Bin, Bound, Inst, Op, Place, Tri, Type, Value};

/// How deep an address is taken apart.
const DEPTH: u32 = 12;

/// `more` and so many times each value, modulo 2^32.
#[derive(Clone, Default, Debug)]
pub struct Sum {
    pub terms: Vec<(Value, u32)>,
    pub more: u32,
}

impl Sum {
    fn add(&mut self, v: Value, times: u32) {
        match self.terms.iter_mut().find(|t| t.0 == v) {
            Some(t) => t.1 = t.1.wrapping_add(times),
            None => self.terms.push((v, times)),
        }
        self.terms.retain(|t| t.1 != 0);
    }
}

/// Where the operands of an instruction for raw or structured memory lie.
struct Spot {
    reg: Reg,
    /// Raw memory has none.
    element: Option<Src>,
    byte: Src,
    /// For the instruction's own words; group memory has none.
    kind: Option<(Dimension, u32)>,
}

pub const MIXED: [Return; 4] = [Return::Mixed; 4];

impl Select<'_> {
    // ---- Addresses ----

    pub fn linear(&self, v: Value) -> Sum {
        let mut s = Sum::default();
        if !self.split(v, 1, &mut s, 0) {
            s = Sum { terms: vec![(v, 1)], more: 0 };
        }
        s
    }

    /// Whether all that `v` is made of can still be read.
    fn split(&self, v: Value, times: u32, s: &mut Sum, depth: u32) -> bool {
        if let Some(n) = self.known(v) {
            s.more = s.more.wrapping_add(n.wrapping_mul(times));
            return true;
        }
        let factor = |a, b| self.known(b).map(|n| (a, n)).or_else(|| self.known(a).map(|n| (b, n)));
        let parts = match self.op(v) {
            // A register of the hardware is as good as it can be.
            _ if depth == DEPTH || matches!(self.vals[v.0 as usize], Val::One(Src { base: Base::Reg(..), .. })) => None,
            Some(&Op::Binary(Bin::Add, a, b)) => Some([(a, 1), (b, 1)]),
            Some(&Op::Binary(Bin::Sub, a, b)) => Some([(a, 1), (b, u32::MAX)]),
            Some(&Op::Binary(Bin::Mul, a, b)) => factor(a, b).map(|t| [t, (a, 0)]),
            Some(&Op::Binary(Bin::Shl, a, b)) => self.known(b).map(|n| [(a, 1 << (n & 31)), (a, 0)]),
            Some(&Op::Ternary(Tri::Mad, a, b, c)) => factor(a, b).map(|t| [t, (c, 1)]),
            _ => None,
        };
        let Some(parts) = parts else {
            s.add(v, times);
            return depth == 0 || self.holds(v);
        };
        let before = s.clone();
        if parts.iter().filter(|p| p.1 != 0).all(|p| self.split(p.0, times.wrapping_mul(p.1), s, depth + 1)) {
            return true;
        }
        *s = before;
        s.add(v, times);
        depth == 0 || self.holds(v)
    }

    /// The sum as a number.
    fn total(&mut self, terms: &[(Value, u32)], more: u32) -> Got<Src> {
        let mut sum: Option<Src> = None;
        for &(v, times) in terms {
            let s = self.src(v)?;
            sum = Some(match (sum, times) {
                (None, 1) => s,
                (Some(before), 1) => self.one(Opcode::IAdd, &[before, s]),
                (Some(before), u32::MAX) => self.one(Opcode::IAdd, &[before, s.minus()]),
                (None, _) if times.is_power_of_two() => self.one(Opcode::IShl, &[s, Src::word(times.trailing_zeros())]),
                (Some(before), _) => self.one(Opcode::IMad, &[s, Src::word(times), before]),
                (None, _) => {
                    let t = self.new();
                    self.ins(Opcode::IMul, vec![To::Nowhere, To::Temps(vec![t])], vec![Arg::Each(vec![s]), Arg::Each(vec![Src::word(times)])]);
                    Src::temp(t)
                }
            });
        }
        Ok(match sum {
            None => Src::word(more),
            Some(s) if more == 0 => s,
            Some(s) => self.one(Opcode::IAdd, &[s, Src::word(more)]),
        })
    }

    /// The sum as a register's number.
    fn at(&mut self, terms: &[(Value, u32)], more: u32) -> Got<At> {
        if terms.is_empty() {
            return Ok(At { base: more, plus: None });
        }
        // What stands beside the register counts up only.
        let (base, more) = if more as i32 >= 0 { (more, 0) } else { (0, more) };
        let s = self.total(terms, more)?;
        // The register is read when the instruction runs, the value perhaps later.
        let t = self.new();
        self.ins(Opcode::Mov, vec![To::Temps(vec![t])], vec![Arg::Each(vec![s])]);
        Ok(At { base, plus: Some(t) })
    }

    pub fn index(&mut self, v: Value) -> Got<At> {
        let s = self.linear(v);
        self.at(&s.terms, s.more)
    }

    /// The row of 16 bytes where a sum lies, and the component.
    fn row(&mut self, s: &Sum) -> Got<(At, u32)> {
        if s.terms.iter().any(|t| t.1 % 16 != 0) || s.more % 4 != 0 {
            return Err("memory of rows taken from within one");
        }
        let terms: Vec<_> = s.terms.iter().map(|&(v, times)| (v, (times as i32 / 16) as u32)).collect();
        Ok((self.at(&terms, (s.more as i32 >> 4) as u32)?, s.more % 16 / 4))
    }

    // ---- Views ----

    /// The register of a view, a sampler or a buffer, and what is said of it.
    pub fn bound(&mut self, b: &Bound) -> Got<(Reg, &'_ Resource)> {
        let unit = self.unit;
        let (class, nth) = crate::table(b.table);
        let mut spaces: Vec<u32> = unit.facts.resources.iter().map(|r| r.space).collect();
        spaces.sort_unstable();
        spaces.dedup();
        let space = *spaces.get(nth as usize).ok_or("a space of registers that is not there")?;
        let file = match class {
            Class::Constants => File::ConstantBuffer,
            Class::View => File::Resource,
            Class::Access => File::Storage,
            Class::Sampler => File::Sampler,
        };
        let sum = self.linear(b.index);
        let all = || unit.facts.resources.iter().filter(move |r| r.class == class).enumerate().filter(move |(_, r)| r.space == space);
        let inside = all().find(|(_, r)| sum.more.checked_sub(r.first).is_some_and(|k| k < r.count));
        // An index may begin outside of its range: `t[i - 1]`.
        let (id, r) = inside.or_else(|| all().filter(|(_, r)| r.first <= sum.more).max_by_key(|(_, r)| r.first)).or_else(|| all().next()).ok_or("a register that is not declared")?;
        let reg = if self.model() == (5, 1) {
            let at = self.at(&sum.terms, sum.more)?;
            let mut reg = Reg::of(file, id as u32).with(at);
            reg.varies = b.varies && at.plus.is_some();
            reg
        } else if sum.terms.is_empty() {
            Reg::of(file, sum.more)
        } else {
            return Err("a view taken by index before shader model 5.1");
        };
        Ok((reg, r))
    }

    /// Whether instructions say themselves what a view holds.
    pub fn says(&self) -> bool {
        self.model() == (5, 0)
    }

    fn spot(&mut self, place: &Place, at: Value) -> Got<Spot> {
        let (reg, stride, kind) = match place {
            Place::Shared => {
                let stride = shared_stride(self.shader, self.model());
                (Reg::of(File::Shared, 0), stride.unwrap_or(0), None)
            }
            Place::View(b) => {
                let (reg, r) = self.bound(b)?;
                match r.kind {
                    Kind::Raw => (reg, 0, Some((Dimension::Raw, 0))),
                    Kind::Structured { stride } => (reg, stride, Some((Dimension::Structured, stride))),
                    _ => return Err("bytes of a view that has texels"),
                }
            }
            _ => return Err("memory without a register"),
        };
        if stride == 0 {
            let byte = self.src(at)?;
            return Ok(Spot { reg, element: None, byte, kind });
        }
        let s = self.linear(at);
        if s.terms.iter().any(|t| t.1 % 4 != 0) {
            // Nobody knows where in an element that is.
            let whole = self.src(at)?;
            let [element, byte] = [self.new(), self.new()];
            self.ins(Opcode::UDiv, vec![To::Temps(vec![element]), To::Temps(vec![byte])], vec![Arg::Each(vec![whole]), Arg::Each(vec![Src::word(stride)])]);
            return Ok(Spot { reg, element: Some(Src::temp(element)), byte: Src::temp(byte), kind });
        }
        let (elements, bytes): (Vec<_>, Vec<_>) = s.terms.iter().copied().partition(|t| t.1 as i32 % stride as i32 == 0);
        let elements: Vec<_> = elements.into_iter().map(|(v, times)| (v, (times as i32 / stride as i32) as u32)).collect();
        let (more, rest) = ((s.more as i32).div_euclid(stride as i32), (s.more as i32).rem_euclid(stride as i32));
        let element = self.total(&elements, more as u32)?;
        let byte = self.total(&bytes, rest as u32)?;
        Ok(Spot { reg, element: Some(element), byte, kind })
    }

    // ---- Loads and stores ----

    /// The parts of a result that somebody asks for.
    pub fn asked(&self, i: &Inst) -> Vec<u32> {
        (0..u32::from(i.count)).filter(|k| self.is_used(Value(i.first.0 + k))).collect()
    }

    /// Temporaries for these parts.
    pub fn results(&mut self, i: &Inst, asked: &[u32]) -> To {
        let mut all = Vec::with_capacity(asked.len());
        for k in asked {
            let t = self.new();
            self.put(Value(i.first.0 + k), Val::One(Src::temp(t)), &[]);
            all.push(t);
        }
        To::Temps(all)
    }

    fn load(&mut self, i: &Inst, from: &Place, at: Value) -> Got<()> {
        let asked = self.asked(i);
        if asked.is_empty() {
            return Ok(());
        }
        let lanes = |reg: Reg, first: u32| Arg::Each(asked.iter().map(|k| Src::reg(reg, first + k)).collect());
        let rows = match from {
            Place::View(b) if crate::table(b.table).0 == Class::Constants => Some(self.bound(b)?.0),
            Place::Root(crate::DATA) => Some(Reg::new(File::ImmediateConstantBuffer, &[])),
            Place::Scratch => Some(Reg::of(File::IndexableTemp, 0)),
            Place::Root(_) => return Err("memory that DXBC does not have"),
            _ => None,
        };
        let Some(reg) = rows else {
            let s = self.spot(from, at)?;
            let to = self.results(i, &asked);
            let mut args: Vec<Arg> = s.element.into_iter().chain([s.byte]).map(Arg::One).collect();
            args.push(lanes(s.reg, 0));
            let op = if s.element.is_some() { Opcode::LdStructured } else { Opcode::LdRaw };
            let says = self.says();
            let ins = self.ins(op, vec![to], args);
            if says && s.kind.is_some() {
                (ins.resource, ins.returns) = (s.kind, Some(MIXED));
            }
            return Ok(());
        };
        let sum = self.linear(at);
        if sum.terms.is_empty() && reg.index().iter().all(|a| a.plus.is_none()) && reg.file != File::IndexableTemp {
            // It never changes: read where it is needed.
            for k in asked {
                let word = (sum.more / 4).wrapping_add(k);
                let s = match reg.file {
                    File::ImmediateConstantBuffer => Src::word(self.unit.data.get(word as usize).copied().unwrap_or(0)),
                    _ => Src::reg(reg.with(At { base: word / 4, plus: None }), word % 4),
                };
                self.put_one(Value(i.first.0 + k), s);
            }
            return Ok(());
        }
        let (row, first) = self.row(&sum)?;
        if asked.iter().any(|k| first + k > 3) {
            return Err("memory of rows taken across two");
        }
        let to = self.results(i, &asked);
        self.ins(Opcode::Mov, vec![to], vec![lanes(reg.with(row), first)]);
        Ok(())
    }

    fn store(&mut self, to: &Place, at: Value, values: &[Value]) -> Got<()> {
        let parts = |first: u32| (0..values.len() as u32).map(|k| (first + k) as u8).collect::<Vec<u8>>();
        if *to == Place::Scratch {
            let sum = self.linear(at);
            let (row, first) = self.row(&sum)?;
            if first as usize + values.len() > 4 {
                return Err("memory of rows written across two");
            }
            let all = values.iter().map(|&v| self.signed(v)).collect::<Got<Vec<Src>>>()?;
            self.ins(Opcode::Mov, vec![To::Reg(Reg::of(File::IndexableTemp, 0).with(row), parts(first))], vec![Arg::Each(all)]);
            return Ok(());
        }
        let s = self.spot(to, at)?;
        let mut args: Vec<Arg> = s.element.into_iter().chain([s.byte]).map(Arg::One).collect();
        args.push(Arg::Each(self.srcs(values)?));
        let op = if s.element.is_some() { Opcode::StoreStructured } else { Opcode::StoreRaw };
        self.ins(op, vec![To::Reg(s.reg, parts(0))], args);
        Ok(())
    }

    // ---- Atomics ----

    /// `reg` at `at` changes; the old value is given if somebody asks for it.
    pub fn change(&mut self, i: &Inst, op: AtomicOp, reg: Reg, at: Arg, value: Value, compare: Option<Value>) -> Got<()> {
        use Opcode as O;
        if self.ty(value) != Type::I32 {
            return Err("an atomic operation on something else than 32 bits");
        }
        let (gives, plain) = match op {
            AtomicOp::Add => (O::ImmAtomicIAdd, O::AtomicIAdd),
            AtomicOp::And => (O::ImmAtomicAnd, O::AtomicAnd),
            AtomicOp::Or => (O::ImmAtomicOr, O::AtomicOr),
            AtomicOp::Xor => (O::ImmAtomicXor, O::AtomicXor),
            AtomicOp::Min => (O::ImmAtomicIMin, O::AtomicIMin),
            AtomicOp::Max => (O::ImmAtomicIMax, O::AtomicIMax),
            AtomicOp::MinU => (O::ImmAtomicUMin, O::AtomicUMin),
            AtomicOp::MaxU => (O::ImmAtomicUMax, O::AtomicUMax),
            AtomicOp::Swap => (O::ImmAtomicExch, O::ImmAtomicExch),
            AtomicOp::CompareSwap => (O::ImmAtomicCmpExch, O::AtomicCmpStore),
        };
        let asked = self.asked(i);
        let mut from = vec![at];
        for v in compare.into_iter().chain([value]) {
            from.push(Arg::One(self.src(v)?));
        }
        let mut to = Vec::new();
        if op == AtomicOp::Swap || !asked.is_empty() {
            to.push(if asked.is_empty() { To::Nowhere } else { self.results(i, &asked) });
        }
        to.push(To::Whole(reg));
        self.ins(if asked.is_empty() { plain } else { gives }, to, from);
        Ok(())
    }

    /// Whether the operation was one of these.
    pub fn memory(&mut self, i: &Inst) -> Got<bool> {
        match &i.op {
            Op::Load { from, at } => self.load(i, from, *at)?,
            Op::Store { to, at, values, count } => self.store(to, *at, &values[..usize::from(*count).min(4)])?,
            Op::Atomic { op, on, at, value, compare } => {
                let s = self.spot(on, *at)?;
                let at = s.element.map_or(Arg::One(s.byte), |e| Arg::Four(vec![e, s.byte, e, e]));
                self.change(i, *op, s.reg, at, *value, *compare)?;
            }
            Op::Counter { view, add } => {
                let reg = self.bound(view)?.0;
                let asked = self.asked(i);
                let to = if asked.is_empty() { To::Nowhere } else { self.results(i, &asked) };
                self.ins(if *add { Opcode::ImmAtomicAlloc } else { Opcode::ImmAtomicConsume }, vec![to, To::Whole(reg)], vec![]);
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}

/// How a group's memory is cut into elements; `None`: it is bytes. Before model
/// 5 each thread writes to an element of its own only.
pub fn shared_stride(s: &opos_shader::Shader, (major, _): (u8, u8)) -> Option<u32> {
    if major >= 5 {
        return None;
    }
    let threads = s.group.iter().fold(1u32, |n, &g| n.saturating_mul(g)).max(1);
    let stride = s.shared / threads;
    Some(if s.shared % threads == 0 && stride % 4 == 0 && (4..=256).contains(&stride) { stride } else { 4 })
}
