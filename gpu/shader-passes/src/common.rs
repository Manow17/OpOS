//! What was worked out already, and is still seen from here.

use crate::kind::{KINDS, reads};
use alloc::vec;
use alloc::vec::Vec;
use core::hash::{Hash, Hasher};
use core::mem::discriminant;
use opos_shader::*;

const NONE: u32 = u32::MAX;

struct Entry {
    hash: u64,
    next: u32, // the one before in the same chain
    first: Value,
    count: u8,
    when: u32, // how often what it reads had been written
    op: Op,
}

/// Operations and their results. Those of a block are forgotten with it.
pub struct Table {
    heads: Vec<u32>,
    entries: Vec<Entry>,
    written: [u32; KINDS],
}

struct Fnv(u64);

impl Hasher for Fnv {
    fn write(&mut self, bytes: &[u8]) {
        bytes.iter().for_each(|&b| self.0 = (self.0 ^ u64::from(b)).wrapping_mul(0x100_0000_01b3));
    }

    fn finish(&self) -> u64 {
        self.0 ^ self.0 >> 32
    }
}

fn hash(op: &Op) -> u64 {
    let mut h = Fnv(0xcbf2_9ce4_8422_2325);
    discriminant(op).hash(&mut h);
    uses(op, &mut |v| v.hash(&mut h));
    let kind = match op {
        Op::Unary(op, _) => *op as u32,
        Op::Binary(op, ..) => *op as u32,
        Op::Ternary(op, ..) => *op as u32,
        Op::Compare(op, ..) => *op as u32,
        Op::Convert(op, ..) => *op as u32,
        Op::System(v) => *v as u32,
        Op::Input { slot, component } | Op::InputOf { slot, component, .. } | Op::PointOf { slot, component, .. } | Op::InputAt { slot, component, .. } => slot * 4 + component,
        Op::RootWord(n) => *n,
        _ => 0,
    };
    kind.hash(&mut h);
    h.finish()
}

impl Table {
    /// For a shader of about so many instructions.
    pub fn new(size: usize) -> Table {
        Table { heads: vec![NONE; size.next_power_of_two().max(16)], entries: Vec::new(), written: [0; KINDS] }
    }

    /// What `op` reads was written so often (each kind counts up alone, so the
    /// sum tells).
    fn when(&self, op: &Op) -> u32 {
        let kinds = reads(op);
        (0..KINDS).filter(|k| kinds >> k & 1 == 1).map(|k| self.written[k]).sum()
    }

    /// The results of the same operation, if it gave these types.
    pub fn find(&self, op: &Op, types: &[Type], values: &[Type]) -> Option<Value> {
        let (hash, when) = (hash(op), self.when(op));
        let mut at = self.heads[hash as usize & (self.heads.len() - 1)];
        while at != NONE {
            let e = &self.entries[at as usize];
            let first = e.first.0 as usize;
            if e.hash == hash && e.when == when && usize::from(e.count) >= types.len() && e.op == *op && values[first..first + types.len()] == *types {
                return Some(e.first);
            }
            at = e.next;
        }
        None
    }

    pub fn add(&mut self, op: &Op, first: Value, count: u8) {
        let (hash, when) = (hash(op), self.when(op));
        let head = hash as usize & (self.heads.len() - 1);
        self.entries.push(Entry { hash, next: self.heads[head], first, count, when, op: op.clone() });
        self.heads[head] = self.entries.len() as u32 - 1;
    }

    /// These kinds of memory change ([`crate::kind::writes`]).
    pub fn wrote(&mut self, kinds: u8) {
        (0..KINDS).filter(|k| kinds >> k & 1 == 1).for_each(|k| self.written[k] += 1);
    }

    pub fn mark(&self) -> usize {
        self.entries.len()
    }

    /// Forgets what came after `mark`.
    pub fn back(&mut self, mark: usize) {
        while self.entries.len() > mark
            && let Some(e) = self.entries.pop()
        {
            let head = e.hash as usize & (self.heads.len() - 1);
            self.heads[head] = e.next;
        }
    }
}
