//! What variables hold, in every lane that is here.

use alloc::vec;
use alloc::vec::Vec;
use opos_shader::{Value, Var};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Held {
    Unknown,
    Is(Value),
    /// The first value where the condition holds, else the second.
    Either(Value, Value, Value),
}

impl Held {
    /// This, if `ok` of all its values.
    pub fn only(self, ok: impl Fn(Value) -> bool) -> Held {
        let keep = match self {
            Held::Unknown => true,
            Held::Is(a) => ok(a),
            Held::Either(on, a, b) => ok(on) && ok(a) && ok(b),
        };
        if keep { self } else { Held::Unknown }
    }
}

/// Things that are known here, and what was known before, to go back to.
pub struct Known<T> {
    now: Vec<T>,
    log: Vec<(u32, T)>,
}

impl<T: Copy + PartialEq> Known<T> {
    pub fn new(now: Vec<T>) -> Known<T> {
        Known { now, log: Vec::new() }
    }

    pub fn get(&self, i: u32) -> T {
        self.now[i as usize]
    }

    /// One more, known from here on for good.
    pub fn push(&mut self, new: T) {
        self.now.push(new);
    }

    pub fn put(&mut self, i: u32, new: T) {
        let old = core::mem::replace(&mut self.now[i as usize], new);
        if old != new {
            self.log.push((i, old));
        }
    }

    pub fn mark(&self) -> usize {
        self.log.len()
    }

    /// Goes back to `mark`.
    pub fn back(&mut self, mark: usize) {
        while self.log.len() > mark
            && let Some((i, old)) = self.log.pop()
        {
            self.now[i as usize] = old;
        }
    }

    /// Goes back to `mark`, and tells what was known of all that changed.
    pub fn take(&mut self, mark: usize) -> Vec<(u32, T)> {
        let mut changed: Vec<u32> = self.log[mark..].iter().map(|c| c.0).collect();
        changed.sort_unstable();
        changed.dedup();
        let last = changed.into_iter().map(|i| (i, self.get(i))).collect();
        self.back(mark);
        last
    }
}

/// A loop that is being walked.
pub struct Turn {
    pub sets: Vec<Var>, // in it, in order
    /// What they hold where it is left, once it is.
    pub out: Option<Vec<Held>>,
    pub breaks: u32,
    pub continues: u32,
}

impl Turn {
    pub fn new(sets: Vec<Var>) -> Turn {
        Turn { sets, out: None, breaks: 0, continues: 0 }
    }

    pub fn leave(&mut self, now: &Known<Held>) {
        self.breaks += 1;
        let here = self.sets.iter().map(|v| now.get(v.0));
        match &mut self.out {
            None => self.out = Some(here.collect()),
            Some(out) => out.iter_mut().zip(here).filter(|(a, b)| **a != *b).for_each(|(a, _)| *a = Held::Unknown),
        }
    }
}

/// How variables begin: all of them are 0.
pub fn start(zeros: impl Iterator<Item = Value>) -> Known<Held> {
    Known::new(zeros.map(Held::Is).collect())
}

/// Nothing is known of so many.
pub fn nothing<T: Copy + PartialEq + Default>(count: usize) -> Known<T> {
    Known::new(vec![T::default(); count])
}
