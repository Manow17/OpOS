//! The walk back: what nobody reads goes. Needed is what does something, what
//! that reads, and the blocks around it; a variable is written for the reads
//! that come after, up to the next write. Those are its own lane's: ReadLane takes
//! what another lane has read already.
//!
//! A loop that is needed keeps each Break and Continue, and they the Ifs around
//! them, so the lanes in what is left are those that were there.

use crate::forward::header;
use crate::kind::{Bits, made, pure};
use alloc::vec;
use alloc::vec::Vec;
use opos_shader::*;

const NONE: u32 = u32::MAX;

/// Drops a Return at the end of the shader, or a Continue at the end of a
/// loop's body, also at the ends of the blocks that end it.
fn trim(s: &mut Shader, b: Block, what: &Op) {
    let list = &mut s.blocks[b.0 as usize];
    while list.last().is_some_and(|i| i.op == *what) {
        list.pop();
    }
    if let Some(Inst { op: op @ Op::If { .. }, .. }) = list.last() {
        blocks(op).for_each(|b| trim(s, b, what));
    }
}

/// An instruction and what is around it.
#[derive(Clone, Copy)]
struct Place<'a> {
    inst: &'a Inst,
    around: u32, // the If or Loop
}

struct Marks<'a> {
    s: &'a Shader,
    list: Vec<Place<'a>>, // block by block
    starts: Vec<u32>,     // by block: its first instruction in `list`
    after: Vec<u32>,      // by block: what comes after it and what is inside
    made: Vec<u32>,       // by value: who makes it
    sets: Vec<Vec<u32>>,  // by variable
    ends: Vec<(u32, u32)>, // a loop, and a Break or Continue of it
    needed: Vec<bool>,
}

impl<'a> Marks<'a> {
    fn list(&mut self, b: Block, around: u32, turning: u32) {
        let s = self.s;
        // A block's instructions lie together, those inside after them.
        let first = self.list.len() as u32;
        self.starts[b.0 as usize] = first;
        self.list.extend(s.blocks[b.0 as usize].iter().map(|inst| Place { inst, around }));
        for (at, inst) in (first..).zip(&s.blocks[b.0 as usize]) {
            made(inst).for_each(|v| self.made[v.0 as usize] = at);
            match inst.op {
                Op::Set(v, _) => self.sets[v.0 as usize].push(at),
                Op::Break | Op::Continue => self.ends.push((turning, at)),
                _ => {}
            }
            let turning = if matches!(inst.op, Op::Loop(_)) { at } else { turning };
            blocks(&inst.op).for_each(|b| self.list(b, at, turning));
        }
        self.after[b.0 as usize] = self.list.len() as u32;
    }

    /// Marks what is needed, whatever variables are written for.
    fn spread(&mut self) {
        self.ends.sort_unstable();
        self.needed = self.list.iter().map(|p| !pure(&p.inst.op) && !matches!(p.inst.op, Op::Set(..) | Op::If { .. } | Op::Loop(_) | Op::Break | Op::Continue)).collect();
        let mut left: Vec<u32> = (0..self.list.len() as u32).filter(|&i| self.needed[i as usize]).collect();
        let mut read = Bits::new(self.sets.len());
        while let Some(at) = left.pop() {
            let mut more = Vec::new();
            let Place { inst, around } = self.list[at as usize];
            uses(&inst.op, &mut |v| more.push(self.made[v.0 as usize]));
            match inst.op {
                Op::Get(v) if !read.has(v.0) => {
                    read.put(v.0, true);
                    more.extend_from_slice(&self.sets[v.0 as usize]);
                }
                // A loop needs its ends.
                Op::Loop(_) => {
                    let first = self.ends.partition_point(|e| e.0 < at);
                    more.extend(self.ends[first..].iter().take_while(|e| e.0 == at).map(|e| e.1));
                }
                _ => {}
            }
            if around != NONE {
                more.push(around);
            }
            for m in more {
                if !core::mem::replace(&mut self.needed[m as usize], true) {
                    left.push(m);
                }
            }
        }
    }
}

/// Which variables are read later on.
struct Later<'a> {
    marks: Marks<'a>,
    turns: Vec<(Bits, Bits)>, // of the loops around: what is read after it, and from its start on
}

impl Later<'_> {
    /// Adds what is read in a block and inside.
    fn gets(&self, b: Block, read: &mut Bits) {
        let m = &self.marks;
        let all = m.starts[b.0 as usize] as usize..m.after[b.0 as usize] as usize;
        for (place, _) in m.list[all.clone()].iter().zip(&m.needed[all]).filter(|(_, needed)| **needed) {
            if let Op::Get(v) = place.inst.op {
                read.put(v.0, true);
            }
        }
    }

    /// `read`: what is read after the block; then what is from its start on.
    /// A Set for nobody is not needed after all.
    fn block(&mut self, b: Block, read: &mut Bits) {
        let s = self.marks.s;
        let first = self.marks.starts[b.0 as usize] as usize;
        for (k, i) in s.blocks[b.0 as usize].iter().enumerate().rev() {
            if !self.marks.needed[first + k] {
                continue;
            }
            match i.op {
                Op::Set(v, _) => {
                    self.marks.needed[first + k] = read.has(v.0);
                    read.put(v.0, false);
                }
                Op::Get(v) => read.put(v.0, true),
                Op::If { then, other, .. } => {
                    let mut there = read.clone();
                    self.block(then, &mut there);
                    if let Some(other) = other {
                        self.block(other, read);
                    }
                    read.join(&there);
                }
                Op::Loop(body) => {
                    let after = read.clone();
                    self.gets(body, read);
                    self.turns.push((after, read.clone()));
                    self.block(body, read);
                    self.turns.pop();
                }
                Op::Break | Op::Continue => {
                    if let Some((after, again)) = self.turns.last() {
                        read.clone_from(if i.op == Op::Break { after } else { again });
                    }
                }
                Op::Return => *read = Bits::new(s.vars.len()),
                _ => {}
            }
        }
    }
}

/// Writes what is needed, with new numbers.
struct Copy<'a> {
    s: &'a Shader,
    needed: &'a [bool],
    starts: &'a [u32],
    out: Shader,
    values: Vec<Value>,
    vars: Vec<u32>,
}

impl Copy<'_> {
    fn block(&mut self, b: Block) -> Block {
        let s = self.s;
        let new = Block(self.out.blocks.len() as u32);
        self.out.blocks.push(Vec::new());
        let first = self.starts[b.0 as usize] as usize;
        for (k, i) in s.blocks[b.0 as usize].iter().enumerate() {
            if !self.needed[first + k] {
                continue;
            }
            let mut i = i.clone();
            uses_mut(&mut i.op, &mut |v| *v = self.values[v.0 as usize]);
            match &mut i.op {
                Op::If { then, other, .. } => {
                    *then = self.block(*then);
                    *other = other.map(|b| self.block(b)).filter(|b| !self.empty(*b));
                }
                Op::Loop(body) => *body = self.block(*body),
                Op::Get(v) | Op::Set(v, _) => {
                    let new = &mut self.vars[v.0 as usize];
                    if *new == NONE {
                        *new = self.out.vars.len() as u32;
                        self.out.vars.push(s.vars[v.0 as usize]);
                    }
                    *v = Var(*new);
                }
                // Those behind the count mean nothing.
                Op::Store { values, count, .. } => {
                    let last = values[usize::from(*count) - 1];
                    values[(*count).into()..].fill(last);
                }
                _ => {}
            }
            if i.count > 0 {
                let first = self.out.values.len() as u32;
                for (k, v) in made(&i).enumerate() {
                    self.values[v.0 as usize] = Value(first + k as u32);
                    self.out.values.push(s.values[v.0 as usize]);
                }
                i.first = Value(first);
            }
            self.out.blocks[new.0 as usize].push(i);
        }
        new
    }

    /// The last block written, if it is empty, goes again.
    fn empty(&mut self, b: Block) -> bool {
        let gone = b.0 as usize + 1 == self.out.blocks.len() && self.out.blocks[b.0 as usize].is_empty();
        if gone {
            self.out.blocks.pop();
        }
        gone
    }
}

/// The shader without the values, variables and blocks that nothing names, and
/// if `dead` without what nobody needs.
pub fn sweep(mut s: Shader, dead: bool) -> Shader {
    if dead {
        trim(&mut s, Block(0), &Op::Return);
        for b in 0..s.blocks.len() {
            let loops: Vec<Block> = s.blocks[b].iter().filter_map(|i| if let Op::Loop(body) = i.op { Some(body) } else { None }).collect();
            loops.into_iter().for_each(|body| trim(&mut s, body, &Op::Continue));
        }
    }
    let mut m = Marks { s: &s, list: Vec::new(), starts: vec![0; s.blocks.len()], after: vec![0; s.blocks.len()], made: vec![0; s.values.len()], sets: vec![Vec::new(); s.vars.len()], ends: Vec::new(), needed: Vec::new() };
    m.list(Block(0), NONE, NONE);
    if dead {
        m.spread();
        let mut l = Later { marks: m, turns: Vec::new() };
        l.block(Block(0), &mut Bits::new(s.vars.len()));
        m = l.marks;
    } else {
        m.needed = vec![true; m.list.len()];
    }
    let mut c = Copy { s: &s, needed: &m.needed, starts: &m.starts, out: Shader { vars: Vec::new(), ..header(&s) }, values: vec![Value(0); s.values.len()], vars: vec![NONE; s.vars.len()] };
    c.block(Block(0));
    c.out
}
