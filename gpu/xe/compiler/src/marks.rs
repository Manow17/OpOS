//! The marks by which instructions wait for each other: the hardware checks
//! nothing by itself.
//!
//! What is worked out steadily ends in its order, so an instruction names how
//! many such ones back the last lies that it needs (`@n`, 1 to 7; the seventh
//! being done, all before it are). A message or mathematics ends when it likes:
//! it carries one of 16 tokens, and who needs its result, or its operands'
//! registers for something new, waits for the token. What one instruction cannot
//! say goes into a `sync` before it.
//!
//! Waiting for a result says that the operands were read, too, but only of a
//! message that has a result. Where paths meet a token can stand for one of
//! each kind, so the operands of the two are kept apart.
//!
//! Where paths meet, whatever is open on one of them is open. Before a loop, and
//! before it turns, everything is waited for: nothing open comes round, and one
//! pass over the lines does.

use crate::code::Label;
use crate::registers::Settled;
use crate::touch::{ALL, Pace, Set, pace, touch};
use alloc::vec;
use alloc::vec::Vec;
use opos_xe_isa::{Depend, Instr, Opcode, Operand, TokenUse, sync};

/// The longest distance a mark can say.
pub const FAR: u8 = 7;

#[derive(Clone, Copy, Default)]
struct Token {
    /// Operands of what has no result.
    reads: Set,
    /// Operands of what has one, and its result.
    held: Set,
    writes: Set,
    since: u32,
}

impl Token {
    fn open(&self) -> bool {
        !self.reads.is_empty() || !self.held.is_empty() || !self.writes.is_empty()
    }

    fn wait(&mut self, how: TokenUse) {
        self.held = Set::EMPTY;
        *(if how == TokenUse::WaitWrite { &mut self.writes } else { &mut self.reads }) = Set::EMPTY;
    }
}

/// What is not done yet.
#[derive(Clone)]
struct Open {
    /// How many steady instructions back each register was written.
    steady: [Option<u8>; ALL],
    tokens: [Token; 16],
}

impl Open {
    const NONE: Open = Open { steady: [None; ALL], tokens: [Token { reads: Set::EMPTY, held: Set::EMPTY, writes: Set::EMPTY, since: 0 }; 16] };

    fn meet(&mut self, other: &Open) {
        for (a, b) in self.steady.iter_mut().zip(&other.steady) {
            *a = match (*a, *b) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
        }
        for (a, b) in self.tokens.iter_mut().zip(&other.tokens) {
            *a = Token { reads: a.reads.or(&b.reads), held: a.held.or(&b.held), writes: a.writes.or(&b.writes), since: a.since.min(b.since) };
        }
    }
}

/// A `sync` of one kind.
fn wait(function: u8, depend: Depend) -> Instr {
    Instr { function, no_mask: true, depend, ..Instr::new(Opcode::Sync, 1, Operand::NOTHING, &[]) }
}

struct Marker {
    out: Vec<Settled>,
    open: Open,
    met: Vec<Option<Open>>, // by label
    now: u32,
}

impl Marker {
    fn put(&mut self, i: Instr, to: [Option<Label>; 2]) {
        self.out.push(Settled::Do(i, to));
    }

    /// Waits for everything that is open.
    fn settle(&mut self) {
        let distance = self.open.steady.iter().flatten().min().map_or(0, |&back| back.min(FAR));
        let writes = self.open.tokens.iter().any(|t| !t.writes.is_empty());
        // Held without a result that is open cannot be: waiting for it ends both.
        let reads = self.open.tokens.iter().any(|t| !t.reads.is_empty());
        if distance > 0 || writes {
            let what = if writes { sync::ALLWR } else { sync::NOP };
            self.put(wait(what, Depend::on(distance)), [None; 2]);
        }
        if reads {
            self.put(wait(sync::ALLRD, Depend::default()), [None; 2]);
        }
        self.open = Open::NONE;
    }

    fn reach(&mut self, label: Label) {
        if let Some(o) = &self.met[label as usize] {
            self.open.meet(o);
        }
    }

    fn step(&mut self, mut i: Instr, to: [Option<Label>; 2]) {
        self.now += 1;
        let t = touch(&i);
        let pace = pace(i.op);
        let end = i.message.is_some_and(|m| m.end);
        let own = pace == Pace::Free && !end;

        // How far back the nearest lies that has to be done.
        let mut distance = 0u8;
        for (r, back) in self.open.steady.iter().enumerate() {
            let Some(back) = *back else { continue };
            // Steady ones write in their order by themselves.
            if t.reads.has(r) || t.writes.has(r) && pace == Pace::Free {
                let back = back.min(FAR);
                distance = if distance == 0 { back } else { distance.min(back) };
            }
        }
        // The tokens it waits for: for results, or until operands are read.
        let mut waits: Vec<(u8, TokenUse)> = Vec::new();
        for (n, token) in self.open.tokens.iter().enumerate() {
            if token.writes.meets(&t.reads) || token.writes.meets(&t.writes) || end && !token.writes.is_empty() {
                waits.push((n as u8, TokenUse::WaitWrite));
            } else if token.held.meets(&t.writes) {
                waits.push((n as u8, TokenUse::WaitRead));
                continue;
            }
            if token.reads.meets(&t.writes) {
                waits.push((n as u8, TokenUse::WaitRead));
            }
        }
        let mut mine = None;
        if own {
            let done = |n: usize| {
                let mut token = self.open.tokens[n];
                waits.iter().filter(|w| usize::from(w.0) == n).for_each(|w| token.wait(w.1));
                !token.open()
            };
            let free = (0..16).find(|&n| done(n));
            let n = free.unwrap_or_else(|| {
                // The oldest is the likeliest to be done.
                let n = (0..16).min_by_key(|&n| self.open.tokens[n].since).expect("there are 16");
                waits.retain(|w| usize::from(w.0) != n);
                let token = &self.open.tokens[n];
                if !token.writes.is_empty() {
                    waits.push((n as u8, TokenUse::WaitWrite));
                }
                if !token.reads.is_empty() {
                    waits.push((n as u8, TokenUse::WaitRead));
                }
                n
            });
            mine = Some(n as u8);
        }

        // An instruction says one distance and one token it waits for, but no
        // distance beside operands to be read, and the last message no distance
        // beside any. One with a token of its own waits for no other;
        // mathematics then says no distance either.
        let carries = |w: &(u8, TokenUse), distance: u8| w.1 == TokenUse::WaitWrite && pace != Pace::Free || distance == 0;
        let mut last = None;
        if !own
            && let Some(k) = waits.iter().position(|w| carries(w, distance))
        {
            last = Some(waits.remove(k));
        }
        let mut before = if i.op == Opcode::Math { core::mem::take(&mut distance) } else { 0 };
        let said = distance.max(before);
        for w in &waits {
            let with = if w.1 == TokenUse::WaitWrite { core::mem::take(&mut before) } else { 0 };
            self.put(wait(sync::NOP, Depend { distance: with, pipe: 0, token: Some(*w) }), [None; 2]);
        }
        if before > 0 {
            self.put(wait(sync::NOP, Depend { distance: before, ..Depend::default() }), [None; 2]);
        }
        for (n, how) in waits.into_iter().chain(last) {
            self.open.tokens[usize::from(n)].wait(how);
        }
        if said > 0 {
            self.open.steady.iter_mut().filter(|b| b.is_some_and(|b| b >= said)).for_each(|b| *b = None);
        }
        i.depend = Depend { distance, pipe: 0, token: mine.map(|n| (n, TokenUse::Set)).or(last) };
        self.put(i, to);

        if let Some(n) = mine {
            let reads = t.reads.registers();
            let (reads, held) = if t.writes.is_empty() { (reads, Set::EMPTY) } else { (Set::EMPTY, reads) };
            self.open.tokens[usize::from(n)] = Token { reads, held, writes: t.writes, since: self.now };
        } else if pace == Pace::Steady {
            self.open.steady.iter_mut().flatten().for_each(|b| *b = b.saturating_add(1));
            (0..ALL).filter(|&r| t.writes.has(r)).for_each(|r| self.open.steady[r] = Some(1));
        }
        for label in to.into_iter().flatten() {
            let open = self.open.clone();
            match &mut self.met[label as usize] {
                Some(o) => o.meet(&open),
                none => *none = Some(open),
            }
        }
    }
}

/// Settles the jumps: bytes from the instruction itself.
fn jumps(lines: &[Settled], labels: usize) -> Vec<Instr> {
    let mut at = vec![0i32; labels];
    let mut n = 0;
    for line in lines {
        match line {
            Settled::Do(..) => n += 1,
            Settled::Here(l) | Settled::Turn(l) => at[*l as usize] = n,
        }
    }
    let mut out: Vec<Instr> = Vec::new();
    for line in lines {
        if let Settled::Do(i, to) = line {
            let from = out.len() as i32;
            // These two lead to one place.
            let to = if matches!(i.op, Opcode::While | Opcode::Endif) { [to[0], None] } else { *to };
            out.push(Instr { jump: to.map(|l| l.map_or(0, |l| (at[l as usize] - from) * 16)), ..*i });
        }
    }
    out
}

/// Puts the marks in, and gives the finished instructions.
pub fn mark(lines: Vec<Settled>, labels: u32) -> Vec<Instr> {
    let labels = labels as usize;
    let mut m = Marker { out: Vec::with_capacity(lines.len() * 2), open: Open::NONE, met: vec![None; labels], now: 0 };
    for line in lines {
        match line {
            Settled::Do(i, to) => {
                if i.op == Opcode::While {
                    m.settle();
                }
                m.step(i, to);
            }
            Settled::Here(l) => {
                m.reach(l);
                m.out.push(Settled::Here(l));
            }
            Settled::Turn(l) => {
                m.settle();
                m.out.push(Settled::Turn(l));
            }
        }
    }
    jumps(&m.out, labels)
}
