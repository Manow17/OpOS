//! How long values live. A ReadLane is a use as any other: the lane it asks made
//! the value before, and has it as long.

use crate::kind::made;
use alloc::vec;
use alloc::vec::Vec;
use opos_shader::*;

struct Walk<'a> {
    s: &'a Shader,
    at: u32,
    last: Vec<u32>,
    depth: Vec<u32>, // by value: loops around what makes it
    turns: Vec<Vec<Value>>, // of the loops around: values from before it that are read inside
}

impl Walk<'_> {
    fn block(&mut self, b: Block) {
        let s = self.s;
        for i in &s.blocks[b.0 as usize] {
            self.at += 1;
            uses(&i.op, &mut |v| {
                self.last[v.0 as usize] = self.at;
                // The outermost loop that turns while it lives.
                if let Some(t) = self.turns.get_mut(self.depth[v.0 as usize] as usize) {
                    t.push(v);
                }
            });
            made(i).for_each(|v| self.depth[v.0 as usize] = self.turns.len() as u32);
            let turns = matches!(i.op, Op::Loop(_));
            if turns {
                self.turns.push(Vec::new());
            }
            blocks(&i.op).for_each(|b| self.block(b));
            if turns {
                self.at += 1;
                self.turns.pop().into_iter().flatten().for_each(|v| self.last[v.0 as usize] = self.at);
            }
        }
    }
}

/// See [`facts`](crate::facts).
pub fn last_use(s: &Shader) -> Vec<u32> {
    let mut w = Walk { s, at: 0, last: vec![0; s.values.len()], depth: vec![0; s.values.len()], turns: Vec::new() };
    w.block(Block(0));
    w.last
}
