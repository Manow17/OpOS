//! The walk forward: writes the shader anew, instruction by instruction, with
//! what is known at each. An operation comes out shorter or not at all, and what
//! it made is then another value ([`Walk::now`]).
//!
//! All of it holds lane by lane: whoever runs an instruction ran those before it
//! in its block and those before that block. So a value that is seen is the
//! same number in each lane that sees it, and what a block's condition says is
//! true of every lane inside. ReadLane asks only lanes that are here as well, so
//! its operands change as all others do; where it and Ballot stand does not.

use crate::Passes;
use crate::common::Table;
use crate::fold::{New, Values};
use crate::kind::{effects, light, made, pure, reads, writes};
use crate::vars::{Held, Known, Turn, nothing, start};
use alloc::vec;
use alloc::vec::Vec;
use opos_shader::*;

/// Instructions that both blocks of an If may have to run for every lane. Its
/// own cost, masks and jumps, is about that of some additions.
const FLAT: usize = 6;

struct Walk<'a> {
    old: &'a Shader,
    on: Passes,
    values: Values,
    blocks: Vec<Vec<Inst>>,
    /// What each old value is now.
    now: Vec<Value>,
    /// New values that can be read here.
    seen: Vec<bool>,
    /// Bools that are the same for every lane here.
    truth: Known<Option<bool>>,
    vars: Known<Held>,
    table: Table,
    turns: Vec<Turn>,
    /// By old block: variables set and memory written, also further inside.
    effects: Vec<(Vec<Var>, u8)>,
}

/// Where instructions go.
#[derive(Clone, Copy)]
struct To {
    block: usize,
    /// For what may run before the block is entered: where that is.
    before: Option<usize>,
}

/// Places in the logs, to go back to.
struct Mark {
    truth: usize,
    vars: usize,
    table: usize,
}

pub fn walk(old: &Shader, on: Passes) -> Shader {
    let count = old.blocks.iter().map(Vec::len).sum();
    let mut values = Values::default();
    let vars = start(old.vars.iter().map(|&t| values.constant(t, 0)));
    let mut w = Walk {
        old,
        on,
        blocks: vec![Vec::new()],
        now: vec![Value(0); old.values.len()],
        seen: Vec::new(),
        truth: nothing(0),
        vars,
        table: Table::new(count),
        turns: Vec::new(),
        effects: effects(old),
        values,
    };
    w.block(Block(0), To { block: 0, before: None });
    let mut first = w.values.constants;
    first.append(&mut w.blocks[0]);
    w.blocks[0] = first;
    Shader { values: w.values.types, blocks: w.blocks, ..header(old) }
}

/// A shader with nothing in it that is otherwise as `old`.
pub fn header(old: &Shader) -> Shader {
    Shader { stage: old.stage, values: Vec::new(), vars: old.vars.clone(), blocks: Vec::new(), inputs: old.inputs.clone(), outputs: old.outputs.clone(), group: old.group, shared: old.shared, scratch: old.scratch, early: old.early, per_sample: old.per_sample, shape: old.shape.clone() }
}

impl Walk<'_> {
    /// Values of constants that were made since are seen everywhere.
    fn grow(&mut self) {
        while self.seen.len() < self.values.types.len() {
            self.seen.push(true);
            self.truth.push(None);
        }
    }

    /// Whether it can be read here. What is not in the list yet is a constant.
    fn sees(&self, v: Value) -> bool {
        self.seen.get(v.0 as usize).copied().unwrap_or(true)
    }

    fn mark(&self) -> Mark {
        Mark { truth: self.truth.mark(), vars: self.vars.mark(), table: self.table.mark() }
    }

    /// A new value as it is best read here.
    fn here(&mut self, v: Value) -> Value {
        self.grow();
        match self.truth.get(v.0) {
            Some(is) => self.values.constant(Type::Bool, is.into()),
            None => v,
        }
    }

    /// The condition is known from here on, and with it what it is made of.
    fn suppose(&mut self, on: Value, is: bool) {
        if !self.on.flow {
            return;
        }
        self.grow();
        let mut left = vec![(on, is)];
        while let Some((v, is)) = left.pop() {
            if self.values.bits(v).is_some() || self.truth.get(v.0).is_some() {
                continue;
            }
            self.truth.put(v.0, Some(is));
            match self.values.op(v) {
                Some(&Op::Unary(Un::Not, a)) => left.push((a, !is)),
                Some(&Op::Binary(Bin::And, a, b)) if is => left.extend([(a, true), (b, true)]),
                Some(&Op::Binary(Bin::Or, a, b)) if !is => left.extend([(a, false), (b, false)]),
                _ => {}
            }
        }
    }

    /// Writes a block's instructions; whether lanes come out at its end.
    fn block(&mut self, b: Block, to: To) -> bool {
        let old = self.old;
        old.blocks[b.0 as usize].iter().all(|i| self.inst(i, to))
    }

    fn push(&mut self, op: Op, to: To) {
        self.blocks[to.block].push(Inst { first: Value(0), count: 0, op });
    }

    /// What `op` gives, made here or found.
    fn make(&mut self, op: Op, types: &[Type], to: To) -> Value {
        let op = if !self.on.fold {
            op
        } else {
            match self.values.simplify(op) {
                New::Value(v) => return self.here(v),
                New::Op(op) => op,
            }
        };
        if let Op::Const(t, bits) = op {
            return self.values.constant(t, bits);
        }
        let known = self.on.common && pure(&op) && !matches!(op, Op::Get(_));
        if known && let Some(v) = self.table.find(&op, types, &self.values.types) {
            return self.here(v);
        }
        let fact = self.values.learn(&op);
        let first = types.iter().map(|&t| self.values.add(t, fact.clone())).fold(None, |f, v| f.or(Some(v))).unwrap_or(Value(0));
        self.grow();
        if known {
            self.table.add(&op, first, types.len() as u8);
        }
        self.blocks[to.before.unwrap_or(to.block)].push(Inst { first, count: types.len() as u8, op });
        first
    }

    /// Writes one instruction; whether lanes go on after it.
    fn inst(&mut self, inst: &Inst, to: To) -> bool {
        let mut op = inst.op.clone();
        uses_mut(&mut op, &mut |v| *v = self.here(self.now[v.0 as usize]));
        match op {
            Op::If { on, then, other } => return self.branch(on, then, other, to),
            Op::Loop(body) => return self.turn(body, to),
            Op::Break | Op::Continue => {
                if let Some(t) = self.turns.last_mut() {
                    if op == Op::Break { t.leave(&self.vars) } else { t.continues += 1 }
                }
                self.push(op, to);
                return false;
            }
            Op::Return => {
                self.push(op, to);
                return false;
            }
            Op::Set(var, a) => {
                if self.on.vars && self.vars.get(var.0) == Held::Is(a) {
                    return true;
                }
                self.vars.put(var.0, Held::Is(a));
                self.push(op, to);
            }
            Op::Get(var) => {
                let t = [self.old.vars[var.0 as usize]];
                let v = match self.vars.get(var.0) {
                    Held::Is(v) if self.on.vars => self.here(v),
                    Held::Either(on, a, b) if self.on.vars => {
                        let [on, a, b] = [on, a, b].map(|v| self.here(v));
                        self.make(Op::Select(on, a, b), &t, to)
                    }
                    _ => self.make(op, &t, to),
                };
                self.vars.put(var.0, Held::Is(v));
                self.now[inst.first.0 as usize] = v;
            }
            Op::Discard(on) if self.on.fold && self.values.bits(on) == Some(0) => {}
            _ if inst.count == 0 => {
                self.table.wrote(writes(&op));
                self.push(op, to);
            }
            _ => {
                let old = self.old;
                let types = &old.values[inst.first.0 as usize..][..inst.count.into()];
                self.table.wrote(writes(&op));
                let first = self.make(op, types, to);
                made(inst).enumerate().for_each(|(k, v)| self.now[v.0 as usize] = Value(first.0 + k as u32));
            }
        }
        true
    }

    /// Whether the block has only what may as well run for every lane, and how
    /// much of it.
    fn flat(&self, b: Block) -> Option<usize> {
        let list = &self.old.blocks[b.0 as usize];
        let free = |op: &Op| matches!(op, Op::Set(..) | Op::Const(..));
        // A Get that stays one may not pass the Set before it.
        let may = |op: &Op| free(op) || light(self.old, op) && reads(op) == 0 && (self.on.vars || !matches!(op, Op::Get(_)));
        list.iter().all(|i| may(&i.op)).then(|| list.iter().filter(|i| !free(&i.op)).count())
    }

    /// Forgets what is only known or seen in a new block. What its variables
    /// held at its end comes back.
    fn close(&mut self, block: usize, mark: &Mark, hoisted: bool) -> Vec<(u32, Held)> {
        self.truth.back(mark.truth);
        if !hoisted {
            self.table.back(mark.table);
        }
        for v in self.blocks[block].iter().flat_map(made) {
            self.seen[v.0 as usize] = false;
        }
        self.vars.take(mark.vars)
    }

    fn branch(&mut self, on: Value, then: Block, other: Option<Block>, to: To) -> bool {
        if self.on.flow && let Some(is) = self.values.bits(on) {
            // What it makes is seen longer than it was; nobody minds.
            return if is != 0 { self.block(then, to) } else { other.is_none_or(|b| self.block(b, to)) };
        }
        let flat = self.on.flat && [Some(then), other].into_iter().flatten().try_fold(0, |n, b| Some(n + self.flat(b)?)).is_some_and(|n| n <= FLAT);
        let before = flat.then_some(to.block);
        let one = |w: &mut Self, b: Option<Block>, is| {
            let Some(b) = b else { return (None, true, Vec::new()) };
            let (mark, block) = (w.mark(), w.blocks.len());
            w.blocks.push(Vec::new());
            w.suppose(on, is);
            let goes_on = w.block(b, To { block, before });
            (Some(block), goes_on, w.close(block, &mark, flat))
        };
        let (a, a_goes_on, a_held) = one(self, Some(then), true);
        let (b, b_goes_on, b_held) = one(self, other, false);

        let full = |b: Option<usize>| b.filter(|&b| !self.on.flow || !self.blocks[b].is_empty()).map(|b| Block(b as u32));
        if let (Some(a), other) = (a, full(b))
            && full(Some(a)).or(other).is_some()
        {
            self.push(Op::If { on, then: Block(a as u32), other }, to);
        }
        let seen = |w: &Self, h: Held| h.only(|v| w.sees(v));
        match (a_goes_on, b_goes_on) {
            (false, false) => return false,
            (true, true) => self.meet(on, &a_held, &b_held),
            // Whoever is still here went the other way.
            (_, one) => {
                for (v, held) in if one { b_held } else { a_held } {
                    self.vars.put(v, seen(self, held));
                }
                self.suppose(on, a_goes_on);
            }
        }
        true
    }

    /// What variables hold behind an If, by what they held at the ends of both
    /// blocks.
    fn meet(&mut self, on: Value, a: &[(u32, Held)], b: &[(u32, Held)]) {
        let of = |list: &[(u32, Held)], v: u32| list.binary_search_by_key(&v, |c| c.0).ok().map(|i| list[i].1);
        let mut all: Vec<u32> = a.iter().chain(b).map(|c| c.0).collect();
        all.sort_unstable();
        all.dedup();
        for v in all {
            let before = self.vars.get(v);
            let [x, y] = [a, b].map(|list| of(list, v).unwrap_or(before).only(|v| self.sees(v)));
            let held = match (x, y) {
                _ if x == y => x,
                (Held::Is(x), Held::Is(y)) => Held::Either(on, x, y),
                _ => Held::Unknown,
            };
            self.vars.put(v, held);
        }
    }

    fn turn(&mut self, body: Block, to: To) -> bool {
        let (sets, wrote) = self.effects[body.0 as usize].clone();
        // The second turn finds what the first one left.
        self.table.wrote(wrote);
        let (mark, block) = (self.mark(), self.blocks.len());
        self.blocks.push(Vec::new());
        sets.iter().for_each(|v| self.vars.put(v.0, Held::Unknown));
        self.turns.push(Turn::new(sets));
        self.block(body, To { block, before: None });
        let turn = self.turns.pop();
        self.close(block, &mark, false);
        let Some(Turn { sets, out: Some(out), breaks, continues }) = turn else {
            // Nobody leaves it.
            self.push(Op::Loop(Block(block as u32)), to);
            return false;
        };
        if self.on.flow && breaks == 1 && continues == 0 && self.blocks[block].last().is_some_and(|i| i.op == Op::Break) {
            // It turns once.
            let mut list = core::mem::take(&mut self.blocks[block]);
            list.pop();
            for v in list.iter().flat_map(made) {
                self.seen[v.0 as usize] = true;
            }
            self.blocks[to.block].append(&mut list);
        } else {
            self.push(Op::Loop(Block(block as u32)), to);
        }
        for (v, held) in sets.iter().zip(out) {
            let held = held.only(|v| self.sees(v));
            self.vars.put(v.0, held);
        }
        true
    }
}
