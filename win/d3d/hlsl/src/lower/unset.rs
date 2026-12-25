//! Variables that are read before anybody set them. The number is 0, but fxc
//! refuses to work with one that no lane has set, where the result is wanted.
//! A copy, or what a pixel shader gives, is no work.

use crate::report::Span;
use crate::tree::V;
use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use opos_shader::{Op, Place, Value, uses};

#[derive(Default)]
pub struct Unset {
    /// Each variable that was not set where it was declared, and where it was
    /// read first.
    pub all: Vec<(V, Option<Span>)>,
    /// By value: what it came from, and whether somebody worked with it.
    from: BTreeMap<u32, (usize, bool)>,
    /// The results of instructions that asked for one, or none: those that act.
    asked: Vec<(Option<u32>, usize)>,
}

impl Unset {
    pub fn new(&mut self, v: V) -> usize {
        self.all.push((v, None));
        self.all.len() - 1
    }

    pub fn is_empty(&self) -> bool {
        self.from.is_empty()
    }

    pub fn mark(&mut self, v: Value, n: usize, worked: bool) {
        self.from.insert(v.0, (n, worked));
    }

    pub fn of(&self, v: Value) -> Option<usize> {
        self.from.get(&v.0).map(|f| f.0)
    }

    pub fn worked(&self, v: Value) -> bool {
        self.from.get(&v.0).is_some_and(|f| f.1)
    }

    /// These are read here.
    pub fn read(&mut self, values: &[Value], at: Span) {
        if self.is_empty() {
            return;
        }
        for &v in values {
            if let Some(n) = self.of(v) {
                self.all[n].1.get_or_insert(at);
            }
        }
    }

    /// Whether an instruction works with something that is not set.
    pub fn asked_by(&self, op: &Op) -> Option<usize> {
        if matches!(op, Op::Store { to: Place::Scratch | Place::Shared, .. } | Op::Atomic { on: Place::Shared, .. }) {
            return None;
        }
        let copies = matches!(op, Op::Output { .. });
        let mut found = None;
        uses(op, &mut |v| found = found.or(self.of(v).filter(|_| !copies || self.worked(v))));
        found
    }

    pub fn used(&mut self, what: Option<usize>, by: Option<Value>) {
        self.asked.extend(what.map(|n| (by.map(|v| v.0), n)));
    }

    /// Values from this one on were taken back.
    pub fn back(&mut self, values: usize) {
        self.from.split_off(&(values as u32));
        self.asked.retain(|a| a.0.is_none_or(|v| (v as usize) < values));
    }

    /// The first that somebody asked for whose result is wanted, and where.
    pub fn wanted(&self, live: &dyn Fn(u32) -> bool) -> Option<(V, Span)> {
        self.asked.iter().filter(|a| a.0.is_none_or(live)).find_map(|a| {
            let (v, at) = self.all[a.1];
            Some((v, at?))
        })
    }
}
