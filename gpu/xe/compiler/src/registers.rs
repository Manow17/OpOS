//! Real registers for the code's groups, and memory for those that find none.
//!
//! One pass in the order of the lines gives each group the first free registers
//! for as long as it is needed. Where there are none, the group that is needed
//! longest and used least goes to the thread's memory: each use then reads it
//! into registers of its own, and the pass starts again.

use crate::code::{Arg, Code, GRF, Group, Label, Line, Step};
use crate::message::DATA0;
use crate::touch::{reach, size};
use alloc::vec;
use alloc::vec::Vec;
use opos_gputypes::Error;
use opos_xe_isa::{Desc, File, Instr, Num, Opcode, Operand, Region};

const COUNT: usize = 128;
/// How many registers a message's 12 bits reach in the thread's memory.
const MEMORY: u32 = 4096;

/// A line whose registers are settled.
#[derive(Clone, Debug)]
pub enum Settled {
    Do(Instr, [Option<Label>; 2]),
    Here(Label),
    Turn(Label),
}

/// When a group is needed, and how often it is used.
#[derive(Clone, Copy)]
struct Life {
    from: usize,
    to: usize,
    uses: u32,
}

/// The registers of its group an operand touches: the first and the last.
fn part(step: &Step, k: usize) -> Option<(u32, u8, u8)> {
    let (a, dst) = if k == 3 { (Some(step.dst), true) } else { (step.src[k], false) };
    let Arg::Reg { reg, at, num, region, .. } = a? else { return None };
    let first = (at / GRF) as u8;
    let last = match &step.instr.message {
        Some(m) => first + (if dst { step.gets } else { m.length[k] }).max(1) - 1,
        None => ((at + reach(region, step.instr.lanes, num, dst)) / GRF) as u8,
    };
    Some((reg, first, last))
}

fn lives(code: &Code) -> Vec<Option<Life>> {
    let mut lives: Vec<Option<Life>> = code.groups.iter().map(|g| g.given.then_some(Life { from: 0, to: 0, uses: 0 })).collect();
    let mut loops = Vec::new();
    let mut turns = vec![0; code.labels as usize];
    let mut deep = 0u32;
    for (i, line) in code.lines.iter().enumerate() {
        match line {
            Line::Turn(label) => {
                turns[*label as usize] = i;
                deep += 1;
            }
            Line::Here(_) => {}
            Line::Do(step) => {
                if step.instr.op == Opcode::While {
                    loops.push((turns[step.to[0].expect("it goes back") as usize], i));
                    deep -= 1;
                }
                for (reg, ..) in (0..4).filter_map(|k| part(step, k)) {
                    let life = lives[reg as usize].get_or_insert(Life { from: i, to: i, uses: 0 });
                    life.to = i;
                    life.uses = life.uses.saturating_add(8u32.pow(deep.min(4)));
                }
            }
        }
    }
    // What a loop reads again it needs to its end. Inner loops end first.
    for (from, to) in loops {
        for life in lives.iter_mut().flatten() {
            if life.from < from && life.to >= from && life.to < to {
                life.to = to;
            }
        }
    }
    lives
}

/// Where each group lies, or the ones that have to go.
fn place(groups: &[Group], lives: &[Option<Life>]) -> Result<Vec<u8>, Vec<u32>> {
    let mut order: Vec<(usize, Life)> = lives.iter().enumerate().filter_map(|(g, l)| Some((g, (*l)?))).collect();
    order.sort_by_key(|&(g, l)| (l.from, !groups[g].given));
    let set: Vec<(usize, usize, Life)> = order.iter().filter_map(|&(g, l)| Some((groups[g].at?.into(), groups[g].size.into(), l))).collect();
    let mut at = vec![0u8; groups.len()];
    let mut held: [Option<usize>; COUNT] = [None; COUNT];
    let mut gone = Vec::new();
    for &(g, life) in &order {
        let size = usize::from(groups[g].size);
        for h in &mut held {
            if h.is_some_and(|h| lives[h].is_some_and(|l| l.to < life.from)) {
                *h = None;
            }
        }
        if let Some(own) = groups[g].at {
            at[g] = own;
            held[usize::from(own)..][..size].fill(Some(g));
            continue;
        }
        loop {
            // Not where another has to be before this one ends.
            let taken = |r: usize| set.iter().find(|&&(from, size, l)| l.from > life.from && l.from <= life.to && r >= from && r < from + size).is_some();
            let mut run = 0;
            let found = (0..COUNT).find(|&r| {
                run = if held[r].is_none() && !taken(r) { run + 1 } else { 0 };
                run == size
            });
            if let Some(last) = found {
                at[g] = (last + 1 - size) as u8;
                held[last + 1 - size..=last].fill(Some(g));
                break;
            }
            // Longest needed and least used goes first; this one may be it.
            let worth = |v: usize| {
                let l = lives[v].expect("it is held");
                (l.to - life.from + 1) as u64 * 1000 * u64::from(groups[v].size) / u64::from(l.uses.max(1))
            };
            let all = held.iter().flatten().copied().chain([g]).filter(|&v| !groups[v].keep);
            let Some(v) = all.max_by_key(|&v| worth(v)) else {
                // Nothing left to move: what has gone may make room next time.
                return Err(gone);
            };
            gone.push(v as u32);
            if v == g {
                break;
            }
            held.iter_mut().filter(|h| **h == Some(v)).for_each(|h| *h = None);
        }
    }
    if gone.is_empty() { Ok(at) } else { Err(gone) }
}

/// Between registers and the thread's memory, in as few messages as it takes.
fn moves(lines: &mut Vec<Line>, header: u32, group: u32, slot: u32, mut from: u8, to: u8, write: bool) {
    let first = from;
    while from <= to {
        let bits = (to - from + 1).ilog2().min(3);
        let count = 1u8 << bits;
        let descriptor = 1 << 19 | 1 << 18 | u32::from(write) << 17 | bits << 12 | (slot + u32::from(from));
        let own = Arg::each(group, u16::from(from - first) * GRF, Num::Ud);
        let header = Arg::each(header, 0, Num::Ud);
        let lanes = if count == 1 { 8 } else { 16 };
        lines.push(Line::Do(if write {
            Step::send(DATA0, lanes, descriptor, Desc::Imm(0), [1, count], 0).all().from(&[header, own]).lasting()
        } else {
            Step::send(DATA0, lanes, descriptor, Desc::Imm(0), [1, 0], count).all().to(own).from(&[header])
        }));
        from += count;
    }
}

/// Moves the groups `gone` into memory from register `next` of it on.
fn spill(code: &mut Code, header: u32, gone: &[u32], next: &mut u32) -> Result<(), Error> {
    let mut slots = vec![None; code.groups.len()];
    for &g in gone {
        slots[g as usize] = Some(*next);
        *next += u32::from(code.groups[g as usize].size);
    }
    if *next > MEMORY {
        return Err(Error::Invalid("a shader that needs more memory than a thread can have"));
    }
    // How often each register of them is written: what is written once is
    // written whole for every lane that reads it.
    let mut written: Vec<[u8; 32]> = vec![[0; 32]; code.groups.len()];
    for line in &code.lines {
        if let Line::Do(step) = line
            && let Some((reg, first, last)) = part(step, 3)
        {
            (first..=last).for_each(|r| written[reg as usize][usize::from(r) % 32] = written[reg as usize][usize::from(r) % 32].saturating_add(1));
        }
    }
    let old = core::mem::take(&mut code.lines);
    let mut lines = Vec::with_capacity(old.len() * 2);
    for &g in gone {
        let group = code.groups[g as usize];
        if group.given {
            // The thread starts with it: it goes to memory first of all.
            let start = code.group_at(group.size, group.at.expect("it has a place"), true);
            code.groups[start as usize].keep = true;
            code.groups[g as usize].given = false;
            code.groups[g as usize].at = None;
            moves(&mut lines, header, start, slots[g as usize].expect("set above"), 0, group.size - 1, true);
        }
    }
    for line in old {
        let Line::Do(mut step) = line else {
            lines.push(line);
            continue;
        };
        let mut own: Vec<(u32, u8, u8, u32)> = Vec::new();
        let mut after = Vec::new();
        for k in 0..4 {
            let Some((reg, first, last)) = part(&step, k) else { continue };
            let Some(slot) = slots.get(reg as usize).copied().flatten() else { continue };
            let known = own.iter().find(|o| (o.0, o.1, o.2) == (reg, first, last)).map(|o| o.3);
            let group = known.unwrap_or_else(|| {
                let group = code.group(last - first + 1);
                code.groups[group as usize].keep = true;
                own.push((reg, first, last, group));
                group
            });
            let again = k == 3 && (first..=last).any(|r| written[reg as usize][usize::from(r) % 32] > 1);
            if known.is_none() && (k < 3 || again) {
                moves(&mut lines, header, group, slot, first, last, false);
            }
            if k == 3 {
                moves(&mut after, header, group, slot, first, last, true);
            }
            let a = if k == 3 { &mut step.dst } else { step.src[k].as_mut().expect("it has a part") };
            if let Arg::Reg { reg, at, .. } = a {
                *reg = group;
                *at -= u16::from(first) * GRF;
            }
        }
        lines.push(Line::Do(step));
        lines.append(&mut after);
    }
    code.lines = lines;
    Ok(())
}

/// The operand as the instruction can say it: `k` counts the sources, 3 is
/// where the result goes.
fn real(a: Arg, k: usize, i: &Instr, at: &[u8]) -> Operand {
    let Arg::Reg { reg, at: byte, num, region, negate, abs } = a else {
        let Arg::Fixed(mut o) = a else { unreachable!() };
        if let (3, Operand::Reg { region, .. }) = (k, &mut o) {
            *region = Region::to(1);
        }
        return o;
    };
    let reg = at[reg as usize] + (byte / GRF) as u8;
    if i.message.is_some() {
        return Operand::whole(reg);
    }
    let region = match (k, i.lanes) {
        (3, _) => Region::to(region.h.max(1)),
        (_, 1) => Region::SCALAR,
        (_, lanes) if region.h == 1 && region.w > lanes => Region { v: lanes, w: lanes, h: 1 },
        _ => region,
    };
    Operand::Reg { file: File::Grf, reg, sub: (byte % GRF / size(num)) as u8, num, region, negate, abs }
}

/// Settles all registers. `used`: registers' worth of the thread's memory that
/// is taken already; gives how much is in the end.
pub fn settle(mut code: Code, header: u32, used: u32) -> Result<(Vec<Settled>, u32), Error> {
    let mut next = used;
    let at = loop {
        let lives = lives(&code);
        match place(&code.groups, &lives) {
            Ok(at) => break at,
            Err(gone) if gone.is_empty() => return Err(Error::Invalid("a shader whose one instruction needs too many registers")),
            Err(gone) => spill(&mut code, header, &gone, &mut next)?,
        }
    };
    let lines = code.lines.into_iter().map(|line| match line {
        Line::Here(l) => Settled::Here(l),
        Line::Turn(l) => Settled::Turn(l),
        Line::Do(step) => {
            let mut instr = step.instr;
            instr.dst = real(step.dst, 3, &step.instr, &at);
            instr.src = [0, 1, 2].map(|k| step.src[k].map(|a| real(a, k, &step.instr, &at)));
            Settled::Do(instr, step.to)
        }
    });
    Ok((lines.collect(), next))
}
