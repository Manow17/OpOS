//! Leaves out what nobody asks for: instructions whose values are not used,
//! variables that are not read, blocks without anything in them. Nothing is
//! moved or put together: that is for the passes.

use alloc::collections::BTreeMap;
use alloc::vec;
use alloc::vec::Vec;
use opos_shader::{Block, Op, Place, Shader, Value, Var, blocks, uses, uses_mut};

/// The number of nothing.
const NONE: u32 = u32::MAX;

/// Which value, of those before, is which of those that are left.
pub type Moved = BTreeMap<u32, u32>;

/// An instruction: its block, and which of it.
type At = (u32, u32);

struct Walk<'a> {
    s: &'a Shader,
    /// The instruction a value comes from.
    maker: Vec<At>,
    /// The instruction a block belongs to.
    owner: Vec<At>,
    sets: Vec<Vec<At>>,
    /// Stores to the shader's own memory.
    stores: Vec<At>,
    /// `Break` and `Continue` of each loop's block.
    jumps: BTreeMap<u32, Vec<At>>,
    live: Vec<Vec<bool>>,
    vars: Vec<bool>,
    scratch: bool,
    list: Vec<At>,
}

/// Whether it is kept for its own sake.
fn acts(op: &Op) -> bool {
    match op {
        Op::Store { to, .. } => *to != Place::Scratch,
        _ => matches!(op, Op::Write { .. } | Op::Atomic { .. } | Op::AtomicTexel { .. } | Op::Counter { .. } | Op::Emit(_) | Op::Cut(_) | Op::Output { .. } | Op::Barrier { .. } | Op::Discard(_) | Op::Return),
    }
}

impl Walk<'_> {
    fn keep(&mut self, at: At) {
        if at.0 != NONE && !core::mem::replace(&mut self.live[at.0 as usize][at.1 as usize], true) {
            self.list.push(at);
        }
    }

    /// `around`: the block of the loop that is open.
    fn read(&mut self) {
        let mut open = vec![(0u32, NONE)];
        while let Some((b, around)) = open.pop() {
            for (k, i) in self.s.blocks[b as usize].iter().enumerate() {
                let at = (b, k as u32);
                for n in 0..u32::from(i.count) {
                    self.maker[(i.first.0 + n) as usize] = at;
                }
                match &i.op {
                    Op::Set(v, _) => self.sets[v.0 as usize].push(at),
                    Op::Store { to: Place::Scratch, .. } => self.stores.push(at),
                    Op::Break | Op::Continue => self.jumps.entry(around).or_default().push(at),
                    _ => {}
                }
                for inner in blocks(&i.op) {
                    self.owner[inner.0 as usize] = at;
                    open.push((inner.0, if matches!(i.op, Op::Loop(_)) { inner.0 } else { around }));
                }
            }
        }
    }

    fn mark(&mut self) {
        for b in 0..self.s.blocks.len() {
            // Blocks that belong to nobody are not reached.
            if b != 0 && self.owner[b].0 == NONE {
                continue;
            }
            for k in 0..self.s.blocks[b].len() {
                if acts(&self.s.blocks[b][k].op) {
                    self.keep((b as u32, k as u32));
                }
            }
        }
        while let Some(at) = self.list.pop() {
            self.keep(self.owner[at.0 as usize]);
            let op = &self.s.blocks[at.0 as usize][at.1 as usize].op;
            let mut wanted = Vec::new();
            uses(op, &mut |v| wanted.push(self.maker[v.0 as usize]));
            match op {
                Op::Get(v) if !core::mem::replace(&mut self.vars[v.0 as usize], true) => wanted.extend(&self.sets[v.0 as usize]),
                Op::Load { from: Place::Scratch, .. } if !core::mem::replace(&mut self.scratch, true) => wanted.extend(&self.stores),
                Op::Loop(b) => wanted.extend(self.jumps.get(&b.0).into_iter().flatten()),
                _ => {}
            }
            wanted.into_iter().for_each(|at| self.keep(at));
        }
    }
}

/// The shader with only what does something, and where each value went.
pub fn shorten(s: &Shader) -> (Shader, Moved) {
    let mut w = Walk {
        s,
        maker: vec![(NONE, 0); s.values.len()],
        owner: vec![(NONE, 0); s.blocks.len()],
        sets: vec![Vec::new(); s.vars.len()],
        stores: Vec::new(),
        jumps: BTreeMap::new(),
        live: s.blocks.iter().map(|b| vec![false; b.len()]).collect(),
        vars: vec![false; s.vars.len()],
        scratch: false,
        list: Vec::new(),
    };
    w.read();
    w.mark();
    let mut to = Shader { values: Vec::new(), vars: Vec::new(), blocks: Vec::new(), scratch: if w.scratch { s.scratch } else { 0 }, ..s.clone() };
    let mut vars = vec![NONE; s.vars.len()];
    for (k, &t) in s.vars.iter().enumerate().filter(|(k, _)| w.vars[*k]) {
        vars[k] = to.vars.len() as u32;
        to.vars.push(t);
    }
    let mut moved = Moved::new();
    // Blocks in the order they are met, each after the one around it.
    to.blocks.push(Vec::new());
    let mut open = vec![(0u32, 0u32, 0usize)]; // the old block, the new, the next instruction
    while let Some((old, new, k)) = open.pop() {
        let Some(i) = s.blocks[old as usize].get(k) else { continue };
        open.push((old, new, k + 1));
        if !w.live[old as usize][k] {
            continue;
        }
        let mut i = i.clone();
        uses_mut(&mut i.op, &mut |v| *v = Value(moved.get(&v.0).copied().unwrap_or(0)));
        if i.count > 0 {
            let first = to.values.len() as u32;
            for n in 0..u32::from(i.count) {
                moved.insert(i.first.0 + n, first + n);
                to.values.push(s.values[(i.first.0 + n) as usize]);
            }
            i.first = Value(first);
        }
        match &mut i.op {
            Op::Get(v) | Op::Set(v, _) => *v = Var(vars[v.0 as usize]),
            Op::Store { values, count, .. } => {
                let last = values[usize::from(*count) - 1];
                values[usize::from(*count)..].fill(last);
            }
            Op::If { then, other, .. } => {
                let mut fresh = |b: &mut Block| {
                    let old = b.0;
                    to.blocks.push(Vec::new());
                    *b = Block(to.blocks.len() as u32 - 1);
                    (old, b.0, 0)
                };
                let empty = other.is_some_and(|b| !w.live[b.0 as usize].contains(&true));
                if empty {
                    *other = None;
                }
                let first = fresh(then);
                let second = other.as_mut().map(fresh);
                open.extend(second);
                open.push(first);
            }
            Op::Loop(b) => {
                to.blocks.push(Vec::new());
                let old = b.0;
                *b = Block(to.blocks.len() as u32 - 1);
                open.push((old, b.0, 0));
            }
            _ => {}
        }
        to.blocks[new as usize].push(i);
    }
    (to, moved)
}
