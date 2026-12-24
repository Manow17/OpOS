//! Which marks a run needed, by what its instructions really touched: said
//! without the compiler's own idea of that.

use super::eu::{Did, Places, Registers, Send, watched};
use opos_xe_isa::{Depend, Instr, Opcode, TokenUse, sync};
use std::cell::RefCell;

thread_local! {
    static RUN: RefCell<Vec<Did>> = const { RefCell::new(Vec::new()) };
}

/// Enough of a run: loops only do the same again.
const LONG: usize = 4_000;

/// Runs a thread and keeps what it did, for [`run`].
pub fn keep(code: &[Instr], lanes: u32, regs: &mut Registers, send: Send) {
    let mut all = Vec::new();
    watched(code, lanes, regs, send, &mut |d| {
        if all.len() < LONG {
            all.push(d);
        }
    });
    RUN.set(all);
}

/// Runs a thread, and goes wrong if it uses something too early.
pub fn checked(code: &[Instr], lanes: u32, regs: &mut Registers, send: Send) {
    keep(code, lanes, regs, send);
    assert_eq!(early(code, &run()), None, "used before it was there");
}

/// What the last thread did.
pub fn run() -> Vec<Did> {
    RUN.take()
}

/// The instruction of a run that used something before it was there.
pub fn early(code: &[Instr], run: &[Did]) -> Option<usize> {
    let mut steady = 0usize; // how many instructions that end in their order began
    let mut done = 0; // so many of them are certainly done
    let mut last = [0usize; 192]; // which one wrote a register last
    let mut open = [(Places::default(), Places::default()); 16]; // a token's reads and writes
    let none = Places::default();
    for d in run {
        let i = &code[d.at];
        let Depend { distance, token, .. } = i.depend;
        if distance > 0 {
            done = done.max((steady + 1).saturating_sub(distance.into()));
        }
        match (i.op, i.function) {
            (Opcode::Sync, sync::ALLRD) => open.iter_mut().for_each(|o| o.0 = none),
            (Opcode::Sync, sync::ALLWR) => open.iter_mut().filter(|o| o.1.each().next().is_some()).for_each(|o| *o = (none, none)),
            _ => {}
        }
        match token {
            // Of what has no result it tells nothing.
            Some((n, TokenUse::WaitWrite)) if open[usize::from(n)].1.each().next().is_some() => open[usize::from(n)] = (none, none),
            Some((n, TokenUse::WaitRead)) => open[usize::from(n)].0 = none,
            _ => {}
        }
        let free = matches!(i.op, Opcode::Send | Opcode::Sendc | Opcode::Math);
        let late = |p: &Places| p.each().any(|r| last[r] > done);
        if late(&d.reads) || free && late(&d.writes) || open.iter().any(|(reads, writes)| writes.meets(&d.reads) || writes.meets(&d.writes) || reads.meets(&d.writes)) {
            return Some(d.at);
        }
        if let Some((n, TokenUse::Set)) = token {
            open[usize::from(n)] = (d.reads.registers(), d.writes);
        } else if !free && !matches!(i.op, Opcode::Sync | Opcode::If | Opcode::Else | Opcode::Endif | Opcode::While | Opcode::Cont | Opcode::Halt) {
            steady += 1;
            d.writes.each().for_each(|r| last[r] = steady);
        }
    }
    None
}

/// An instruction without each of its marks in turn; not without its own token,
/// which is no wait.
pub fn without(i: &Instr) -> Vec<Instr> {
    let mut all = Vec::new();
    if i.depend.distance > 0 {
        all.push(Instr { depend: Depend { distance: 0, ..i.depend }, ..*i });
    }
    if matches!(i.depend.token, Some((_, TokenUse::WaitWrite | TokenUse::WaitRead))) {
        all.push(Instr { depend: Depend { token: None, ..i.depend }, ..*i });
    }
    if i.op == Opcode::Sync && i.function != sync::NOP {
        all.push(Instr { function: sync::NOP, ..*i });
    }
    all
}
