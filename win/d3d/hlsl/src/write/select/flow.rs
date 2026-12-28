//! When each operation comes, and until when its values are asked for; blocks,
//! jumps and variables.

use super::super::ins::{Arg, Base, NONZERO, Src, To};
use super::{Got, Select, Val, wide};
use alloc::vec;
use alloc::vec::Vec;
use opos_dxbc::{Opcode, sync};
use opos_shader::{Block, Cmp, Op, Shader, Stage, Type, Un, Value, Var, uses};

/// Operations are numbered as they are written, from 1 on.
#[derive(Default)]
pub struct Times {
    /// Of each value: when it is made, by which operation, and its last use. In a
    /// loop that it does not begin in, that is the loop's end. 0: none.
    made: Vec<(u32, u32, u32)>,
    pub last: Vec<u32>,
    /// Of each variable: when it is written.
    sets: Vec<Vec<u32>>,
    /// The first and the last of a loop, by its block.
    loops: Vec<(u32, u32)>,
    /// The loops that are open.
    open: Vec<(u32, u32)>,
}

impl Times {
    pub fn of(s: &Shader) -> Times {
        let mut t = Times { made: vec![(0, 0, 0); s.values.len()], last: vec![0; s.values.len()], sets: vec![Vec::new(); s.vars.len()], loops: vec![(0, 0); s.blocks.len()], open: Vec::new() };
        t.number(s, 0, &mut 0);
        t.read(s, 0, &mut 0);
        t
    }

    fn number(&mut self, s: &Shader, block: u32, now: &mut u32) {
        for (n, i) in s.blocks[block as usize].iter().enumerate() {
            *now += 1;
            for k in 0..u32::from(i.count) {
                self.made[(i.first.0 + k) as usize] = (*now, block, n as u32);
            }
            match &i.op {
                Op::Set(v, _) => self.sets[v.0 as usize].push(*now),
                Op::If { then, other, .. } => [Some(*then), *other].into_iter().flatten().for_each(|b| self.number(s, b.0, now)),
                Op::Loop(b) => {
                    let first = *now;
                    self.number(s, b.0, now);
                    self.loops[b.0 as usize] = (first, *now);
                }
                _ => {}
            }
        }
    }

    fn read(&mut self, s: &Shader, block: u32, now: &mut u32) {
        for i in &s.blocks[block as usize] {
            *now += 1;
            uses(&i.op, &mut |v| {
                let at = self.reach(v, *now);
                let last = &mut self.last[v.0 as usize];
                *last = at.max(*last);
            });
            match &i.op {
                Op::If { then, other, .. } => [Some(*then), *other].into_iter().flatten().for_each(|b| self.read(s, b.0, now)),
                Op::Loop(b) => {
                    self.enter(*b);
                    self.read(s, b.0, now);
                    self.open.pop();
                }
                _ => {}
            }
        }
    }

    fn enter(&mut self, b: Block) {
        self.open.push(self.loops[b.0 as usize]);
    }

    /// Until when `v` has to stay if it is read now.
    pub fn reach(&self, v: Value, now: u32) -> u32 {
        let made = self.made[v.0 as usize].0;
        self.open.iter().find(|l| l.0 > made).map_or(now, |l| l.1)
    }

    pub fn made<'a>(&self, s: &'a Shader, v: Value) -> Option<&'a Op> {
        let (at, block, n) = self.made[v.0 as usize];
        if at == 0 { None } else { s.blocks[block as usize].get(n as usize).map(|i| &i.op) }
    }

    /// When a variable is written next.
    fn next_set(&self, v: Var, now: u32) -> u32 {
        let all = &self.sets[v.0 as usize];
        all.get(all.partition_point(|&at| at <= now)).copied().unwrap_or(u32::MAX)
    }
}

impl Select<'_> {
    pub fn block(&mut self, block: u32) -> Got<()> {
        let s = self.shader;
        for i in &s.blocks[block as usize] {
            self.now += 1;
            match &i.op {
                Op::If { on, then, other } => self.when(*on, *then, *other)?,
                Op::Loop(b) => {
                    self.wall(Opcode::Loop);
                    self.times.enter(*b);
                    self.block(b.0)?;
                    self.times.open.pop();
                    self.wall(Opcode::EndLoop);
                }
                Op::Break => self.wall(Opcode::Break),
                Op::Continue => self.wall(Opcode::Continue),
                Op::Return => self.wall(Opcode::Ret),
                Op::Discard(v) => {
                    let (on, nonzero) = self.condition(*v)?;
                    self.ins(Opcode::Discard, vec![], vec![Arg::One(on)]).controls = nonzero;
                }
                &Op::Get(v) => self.get(i.first, v),
                &Op::Set(v, value) => self.set(v, value)?,
                &Op::Barrier { group, memory } => {
                    let threads = if group { sync::THREADS } else { 0 };
                    let shared = if s.stage == Stage::Compute && s.shared > 0 { sync::SHARED } else { 0 };
                    // Which memory is meant is not in the form: all that there is.
                    let written = self.unit.facts.resources.iter().any(|r| r.class == opos_gputypes::front::Class::Access);
                    let storage = if written || shared == 0 { sync::STORAGE } else { 0 };
                    let memory = if memory { shared | storage } else { 0 };
                    if threads | memory != 0 {
                        self.ins(Opcode::Sync, vec![], vec![]).controls = (threads | memory) << 11;
                    }
                }
                _ => {
                    if !(self.arith(i)? || self.memory(i)? || self.texture(i)? || self.stage(i)?) {
                        return Err("an operation that DXBC does not have");
                    }
                }
            }
        }
        Ok(())
    }

    /// Behind a wall nothing is joined to what stands before it.
    pub fn halves_end(&mut self) {
        self.halves.clear();
    }

    fn wall(&mut self, op: Opcode) {
        self.halves_end();
        self.ins(op, vec![], vec![]);
    }

    /// Passes over operations that are written another way.
    fn skip(&mut self, block: Block) {
        self.now += self.shader.blocks[block.0 as usize].len() as u32;
    }

    fn when(&mut self, on: Value, then: Block, other: Option<Block>) -> Got<()> {
        let (on, nonzero) = self.condition(on)?;
        self.halves_end();
        let jump = match (&self.shader.blocks[then.0 as usize][..], other) {
            ([i], None) => match i.op {
                Op::Break => Some(Opcode::BreakC),
                Op::Continue => Some(Opcode::ContinueC),
                Op::Return => Some(Opcode::RetC),
                _ => None,
            },
            _ => None,
        };
        self.ins(jump.unwrap_or(Opcode::If), vec![], vec![Arg::One(on)]).controls = nonzero;
        if jump.is_some() {
            self.skip(then);
            return Ok(());
        }
        self.block(then.0)?;
        if let Some(other) = other {
            self.wall(Opcode::Else);
            self.block(other.0)?;
        }
        self.wall(Opcode::EndIf);
        Ok(())
    }

    /// 32 bits that are not 0 where a Bool holds, or are: `NONZERO` or 0.
    pub fn condition(&mut self, v: Value) -> Got<(Src, u32)> {
        match self.op(v) {
            Some(&Op::Unary(Un::Not, x)) if self.holds(x) => {
                let (s, nonzero) = self.condition(x)?;
                return Ok((s, nonzero ^ NONZERO));
            }
            Some(&Op::Compare(op @ (Cmp::Ne | Cmp::Eq), x, zero)) if self.ty(x) == Type::I32 && self.known(zero) == Some(0) && self.holds(x) => {
                let s = self.signed(x)?;
                if !s.changed() {
                    return Ok((s, if op == Cmp::Ne { NONZERO } else { 0 }));
                }
            }
            _ => {}
        }
        Ok((self.src(v)?, NONZERO))
    }

    fn get(&mut self, to: Value, v: Var) {
        let (next, last) = (self.times.next_set(v, self.now), self.times.last[to.0 as usize]);
        let val = self.vars[v.0 as usize];
        if last < next {
            self.vals[to.0 as usize] = val;
            self.until[to.0 as usize] = next;
            return;
        }
        let val = match val {
            Val::One(s) => Val::One(self.moved(s)),
            Val::Two(a, b) => self.copy(a, b),
            Val::Nowhere => val,
        };
        self.put(to, val, &[]);
    }

    /// Two halves in a place of their own.
    pub(super) fn copy(&mut self, a: Src, b: Src) -> Val {
        let (t, val) = self.pair();
        self.fill(t, a, b);
        val
    }

    fn fill(&mut self, t: [u32; 2], a: Src, b: Src) {
        if a.changed() {
            let from = self.whole(a, b);
            self.ins(Opcode::DMov, vec![To::Temps(t.into())], vec![from]);
        } else {
            self.ins(Opcode::Mov, vec![To::Temps(t.into())], vec![Arg::Each(vec![a, b])]);
        }
    }

    fn set(&mut self, v: Var, value: Value) -> Got<()> {
        let to = self.vars[v.0 as usize];
        if wide(self.shader.vars[v.0 as usize]) {
            let (a, b) = self.two(value)?;
            if let Val::Two(Src { base: Base::Temp(low), .. }, Src { base: Base::Temp(high), .. }) = to {
                self.fill([low, high], a, b);
            }
        } else if let Val::One(Src { base: Base::Temp(t), .. }) = to {
            let s = self.signed(value)?;
            self.ins(Opcode::Mov, vec![To::Temps(vec![t])], vec![Arg::Each(vec![s])]);
        }
        Ok(())
    }
}
