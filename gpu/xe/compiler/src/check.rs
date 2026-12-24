//! Proves that every value an instruction reads has been waited for, whichever
//! way the thread comes. It reads finished instructions and knows nothing of how
//! their marks were chosen (`marks.rs`): a wrong mark would give wrong results
//! now and then on the chip, and none anywhere else.
//!
//! For each instruction it works out what may still be open when it runs, by
//! going through the program until nothing new comes up:
//!
//! * a register that a steady instruction writes, until a mark names that one or
//!   a later one;
//! * the registers a message or mathematics writes and reads, until its token is
//!   waited for: a wait for the result tells nothing of one that has none, and
//!   a token may stand for one of these on one way and not on another.
//!
//! An instruction may not read what is still being written, a message or
//! mathematics may not write it either, and nobody may write what a message has
//! still to read.

use crate::touch::{ALL, Pace, Set, Touch, pace, touch};
use alloc::vec;
use alloc::vec::Vec;
use opos_xe_isa::{Instr, Opcode, TokenUse, sync};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Wrong {
    pub at: usize, // the instruction
    pub what: &'static str,
}

/// Results on their way when an instruction begins.
#[derive(Clone, PartialEq)]
struct Pending {
    /// For each register the steady instructions since it was written; NEVER:
    /// it is there.
    age: [u8; ALL],
    comes: [Set; 16], // what each token's owner will write
    needs: [Set; 16], // and what it has yet to read, if it writes nothing
    holds: [Set; 16], // or if it does
}

const NEVER: u8 = u8::MAX;
/// Ages above this are all the same: no mark reaches so far.
const OLD: u8 = 100;

impl Pending {
    fn none() -> Pending {
        Pending { age: [NEVER; ALL], comes: [Set::EMPTY; 16], needs: [Set::EMPTY; 16], holds: [Set::EMPTY; 16] }
    }

    /// Adds what another way leaves open. True: that was more than before.
    fn join(&mut self, other: &Pending) -> bool {
        let before = self.clone();
        for r in 0..ALL {
            self.age[r] = self.age[r].min(other.age[r]);
        }
        for t in 0..16 {
            self.comes[t] = self.comes[t].or(&other.comes[t]);
            self.needs[t] = self.needs[t].or(&other.needs[t]);
            self.holds[t] = self.holds[t].or(&other.holds[t]);
        }
        *self != before
    }
}

/// Carries out the marks of an instruction, then what it does itself.
fn pass(p: &mut Pending, i: &Instr, t: &Touch) -> Result<(), &'static str> {
    let mut wrong = None;
    let mut find = |yes: bool, what| {
        if yes && wrong.is_none() {
            wrong = Some(what);
        }
    };
    let pace = pace(i.op);
    let end = i.message.is_some_and(|m| m.end);
    let d = i.depend;
    find(d.distance > 7 || d.token.is_some_and(|t| t.0 > 15), "a mark that does not exist");
    if d.distance > 0 {
        find(matches!(d.token, Some((_, TokenUse::WaitRead))), "a distance beside operands to be read");
        find(pace == Pace::Free && d.token.is_some_and(|t| t.1 != TokenUse::Set), "a message with a distance that waits for a token");
        find(i.op == Opcode::Math && d.token.is_some(), "mathematics with a distance beside its token");
        for age in &mut p.age {
            if *age != NEVER && *age >= d.distance {
                *age = NEVER;
            }
        }
    }
    let all = |sets: &mut [Set; 16]| *sets = [Set::EMPTY; 16];
    if i.op == Opcode::Sync {
        match i.function {
            sync::ALLRD => {
                all(&mut p.needs);
                all(&mut p.holds);
            }
            // Whoever has written has read before.
            sync::ALLWR => {
                all(&mut p.comes);
                all(&mut p.holds);
            }
            _ => {}
        }
    }
    let mut owner = None;
    if let Some((n, how)) = d.token {
        let n = usize::from(n & 15);
        match how {
            TokenUse::Set => {
                find(pace != Pace::Free, "a token for an instruction that needs none");
                find([&p.comes[n], &p.needs[n], &p.holds[n]].iter().any(|s| !s.is_empty()), "a token that is still in use");
                owner = Some(n);
            }
            TokenUse::WaitWrite => (p.comes[n], p.holds[n]) = (Set::EMPTY, Set::EMPTY),
            TokenUse::WaitRead => (p.needs[n], p.holds[n]) = (Set::EMPTY, Set::EMPTY),
        }
    }
    let free = pace == Pace::Free;
    find(free && !end && owner.is_none(), "a message or mathematics nobody can wait for");
    for r in 0..ALL {
        if p.age[r] != NEVER {
            find(t.reads.has(r), "it reads what is not worked out yet");
            find(free && t.writes.has(r), "it writes what is not worked out yet");
        }
    }
    for n in 0..16 {
        find(p.comes[n].meets(&t.reads), "it reads what has not come yet");
        find(p.comes[n].meets(&t.writes), "it writes what has not come yet");
        find(p.needs[n].meets(&t.writes) || p.holds[n].meets(&t.writes), "it writes what has yet to be read");
        find(end && !p.comes[n].is_empty(), "the thread ends before its answers are there");
    }
    if let Some(n) = owner {
        p.comes[n] = t.writes;
        *(if t.writes.is_empty() { &mut p.needs[n] } else { &mut p.holds[n] }) = t.reads.registers();
    } else if pace == Pace::Steady {
        for age in &mut p.age {
            if *age < OLD {
                *age += 1;
            }
        }
        for r in 0..ALL {
            if t.writes.has(r) {
                p.age[r] = 1;
            }
        }
    }
    wrong.map_or(Ok(()), Err)
}

/// Refuses a program with a mark too few, naming the first instruction that
/// goes wrong.
pub fn check(code: &[Instr]) -> Result<(), Wrong> {
    let touches: Vec<Touch> = code.iter().map(touch).collect();
    let mut at: Vec<Option<Pending>> = vec![None; code.len()];
    let Some(first) = at.first_mut() else { return Err(Wrong { at: 0, what: "no program" }) };
    *first = Some(Pending::none());
    let mut again = vec![false; code.len()];
    again[0] = true;
    let mut n = 0;
    let mut wrong: Option<Wrong> = None;
    while n < code.len() {
        if !core::mem::take(&mut again[n]) {
            n += 1;
            continue;
        }
        let i = &code[n];
        let mut p = at[n].clone().expect("somebody came here");
        if let Err(what) = pass(&mut p, i, &touches[n])
            && wrong.is_none_or(|w| w.at > n)
        {
            wrong = Some(Wrong { at: n, what });
        }
        let mut next = n + 1;
        if i.message.is_some_and(|m| m.end) {
            n = next;
            continue;
        }
        let jumps = matches!(i.op, Opcode::If | Opcode::Else | Opcode::Endif | Opcode::While | Opcode::Break | Opcode::Cont | Opcode::Halt);
        let ways = i.jump.iter().filter(|&&j| jumps && j != 0).map(|&j| n as i64 + i64::from(j) / 16).chain([n as i64 + 1]);
        for to in ways {
            let Some(place) = usize::try_from(to).ok().and_then(|to| at.get_mut(to)) else { return Err(Wrong { at: n, what: "it leads out of the program" }) };
            let new = match place {
                Some(o) => o.join(&p),
                none => {
                    *none = Some(p.clone());
                    true
                }
            };
            if new {
                again[to as usize] = true;
                next = next.min(to as usize);
            }
        }
        n = next;
    }
    wrong.map_or(Ok(()), Err)
}
