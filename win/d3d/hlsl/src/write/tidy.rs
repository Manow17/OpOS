//! Takes out what the selection wrote too much: moves of what could be written
//! where it goes at once, and what nobody reads. Then every variable that a
//! path reaches before it is written starts as 0, as the form says.

use super::ins::{Arg, Base, Ins, SATURATE, Src, Temp, To};
use super::place::Places;
use super::select::Body;
use alloc::vec;
use alloc::vec::Vec;
use opos_dxbc::{File, Opcode};

/// Instructions between a number and its move, at most.
const FAR: usize = 256;

/// Who reads and writes each temporary, and where walls are.
struct Known {
    reads: Vec<u32>,
    writes: Vec<u32>,
    /// Where it is written last.
    at: Vec<usize>,
    /// The other half of a double, and whether this one is the low one.
    half: Vec<Option<(Temp, bool)>>,
    /// Of each instruction: walls before it.
    part: Vec<u32>,
}

impl Known {
    fn of(b: &Body) -> Known {
        let n = b.temps as usize;
        let mut k = Known { reads: vec![0; n], writes: vec![0; n], at: vec![0; n], half: vec![None; n], part: Vec::with_capacity(b.code.len()) };
        let mut walls = 0;
        for (at, i) in b.code.iter().enumerate() {
            i.reads(&mut |t| k.reads[t as usize] += 1);
            i.writes(&mut |t| {
                k.writes[t as usize] += 1;
                k.at[t as usize] = at;
            });
            walls += u32::from(i.is_wall());
            k.part.push(walls);
        }
        for &[low, high] in &b.pairs {
            k.half[low as usize] = Some((high, true));
            k.half[high as usize] = Some((low, false));
        }
        k
    }

    /// The instruction before `at` that makes `t` for nobody but `at`.
    fn maker(&self, t: Temp, at: usize) -> Option<usize> {
        let (n, from) = (t as usize, self.at[t as usize]);
        (self.reads[n] == 1 && self.writes[n] == 1 && from < at && at - from <= FAR && self.part[from] == self.part[at]).then_some(from)
    }
}

fn touches(i: &Ins, t: Temp) -> bool {
    let mut found = false;
    i.reads(&mut |x| found |= x == t);
    i.writes(&mut |x| found |= x == t);
    found
}

/// Whether an instruction can cut its result to 0 to 1.
fn saturates(i: &Ins) -> bool {
    use Opcode::*;
    i.lanes() == 1 && i.to.len() == 1 && matches!(i.op, Add | Mul | Mad | Div | Min | Max | Rcp | Rsq | Sqrt | Exp | Log | Frc | RoundNe | RoundNi | RoundPi | RoundZ | Mov | MovC)
}

fn plain(s: &Src) -> Option<Temp> {
    match s {
        Src { base: Base::Temp(t), negate: false, absolute: false } => Some(*t),
        _ => None,
    }
}

fn rename(i: &mut Ins, from: Temp, to: Temp) {
    for t in &mut i.to {
        if let To::Temps(all) = t {
            all.iter_mut().filter(|t| **t == from).for_each(|t| *t = to);
        }
    }
}

/// `t = ...; v = t` becomes `v = ...`.
fn forward(b: &mut Body) {
    let mut k = Known::of(b);
    for at in 0..b.code.len() {
        if b.code[at].op != Opcode::Mov {
            continue;
        }
        let mut lane = 0;
        while let ([To::Temps(to)], [Arg::Each(from)]) = (&b.code[at].to[..], &b.code[at].from[..]) {
            let Some((&d, s)) = to.get(lane).zip(from.get(lane)) else { break };
            let cut = b.code[at].controls & SATURATE != 0;
            // Halves of a double stay together.
            let both = plain(s).map(|t| match k.half[t as usize] {
                None => Some(vec![(t, d)]),
                Some((other, low)) => {
                    let place = from.iter().position(|s| plain(s) == Some(other));
                    let goes = place.map(|p| to[p]);
                    let fits = goes.is_some_and(|g| k.half[d as usize] == Some((g, low)));
                    goes.filter(|_| fits).map(|g| vec![(t, d), (other, g)])
                }
            });
            let ok = |&(t, d): &(Temp, Temp)| {
                let from_at = k.maker(t, at)?;
                let own = &b.code[at];
                let mut read_here = false;
                own.reads(&mut |x| read_here |= x == d);
                let mut written = false;
                b.code[from_at].writes(&mut |x| written |= x == d);
                let free = !read_here && !written && !b.code[from_at + 1..at].iter().any(|i| touches(i, d)) && (!cut || saturates(&b.code[from_at]));
                free.then_some(from_at)
            };
            let Some(moves) = both.flatten().and_then(|m| m.iter().map(ok).collect::<Option<Vec<usize>>>().map(|f| (m, f))) else {
                lane += 1;
                continue;
            };
            for ((t, d), from_at) in moves.0.into_iter().zip(moves.1) {
                rename(&mut b.code[from_at], t, d);
                if cut {
                    b.code[from_at].controls |= SATURATE;
                }
                k.reads[t as usize] = 0;
                if k.writes[d as usize] == 1 {
                    k.at[d as usize] = from_at;
                }
                let own = &mut b.code[at];
                let place = own.from.iter().find_map(|a| if let Arg::Each(all) = a { all.iter().position(|s| plain(s) == Some(t)) } else { None });
                if let Some(p) = place {
                    own.drop_lane(p);
                }
            }
        }
    }
    b.code.retain(|i| i.op != Opcode::Mov || i.lanes() > 0);
}

/// Takes out numbers that nobody reads.
fn dead(b: &mut Body) {
    let mut k = Known::of(b);
    loop {
        let mut changed = false;
        for i in b.code.iter_mut().rev().filter(|i| !i.acts() && i.lanes() > 0) {
            let used = |i: &Ins, lane: usize| {
                i.to.iter().any(|t| match t {
                    To::Temps(all) => all.get(lane).is_some_and(|&t| k.reads[t as usize] > 0 || i.is_double() && k.half[t as usize].is_some_and(|h| k.reads[h.0 as usize] > 0)),
                    _ => false,
                })
            };
            let gone: Vec<usize> = (0..i.lanes()).rev().filter(|&l| !used(i, l)).collect();
            if gone.is_empty() {
                continue;
            }
            changed = true;
            i.reads(&mut |t| k.reads[t as usize] -= 1);
            gone.into_iter().for_each(|l| i.drop_lane(l));
            if i.lanes() == 0 {
                i.from.clear();
            }
            i.reads(&mut |t| k.reads[t as usize] += 1);
        }
        if !changed {
            break;
        }
        b.code.retain(|i| i.acts() || i.lanes() > 0);
    }
    // Of two results one may be for nobody.
    for i in b.code.iter_mut().filter(|i| i.to.len() == 2 && !i.acts()) {
        for t in &mut i.to {
            if matches!(t, To::Temps(all) if all.iter().all(|&t| k.reads[t as usize] == 0)) {
                *t = To::Nowhere;
            }
        }
    }
}

/// Variables that are surely written, a bit each; `None` where no lane comes.
type Surely = Option<Vec<u64>>;

fn meet(a: Surely, b: Surely) -> Surely {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.iter().zip(&b).map(|(a, b)| a & b).collect()),
        (a, b) => a.or(b),
    }
}

enum Open {
    If { before: Surely, then: Option<Surely> },
    Loop { left: Surely },
}

/// Variables that may be read before they are written are 0 at first.
fn start(b: &mut Body) {
    let vars = b.vars as usize;
    let mut now: Surely = Some(vec![0; vars.div_ceil(64)]);
    let mut open: Vec<Open> = Vec::new();
    let mut first: Vec<Option<usize>> = vec![None; vars];
    let mut unset = vec![false; vars];
    let mut top = 0;
    for (at, i) in b.code.iter().enumerate() {
        if open.is_empty() {
            top = at;
        }
        i.reads(&mut |t| {
            if let Some(slot) = first.get_mut(t as usize) {
                slot.get_or_insert(top);
                unset[t as usize] |= now.as_ref().is_some_and(|s| s[t as usize / 64] >> (t % 64) & 1 == 0);
            }
        });
        i.writes(&mut |t| {
            if let Some(slot) = first.get_mut(t as usize) {
                slot.get_or_insert(top);
                if let Some(s) = &mut now {
                    s[t as usize / 64] |= 1 << (t % 64);
                }
            }
        });
        let leave = |open: &mut Vec<Open>, now: &Surely| {
            if let Some(Open::Loop { left }) = open.iter_mut().rev().find(|o| matches!(o, Open::Loop { .. })) {
                *left = meet(left.take(), now.clone());
            }
        };
        match i.op {
            Opcode::If => open.push(Open::If { before: now.clone(), then: None }),
            Opcode::Else => {
                if let Some(Open::If { before, then }) = open.last_mut() {
                    *then = Some(core::mem::replace(&mut now, before.take()));
                }
            }
            Opcode::EndIf => {
                if let Some(Open::If { before, then }) = open.pop() {
                    now = meet(now, then.unwrap_or(before));
                }
            }
            Opcode::Loop => open.push(Open::Loop { left: None }),
            Opcode::EndLoop => {
                if let Some(Open::Loop { left }) = open.pop() {
                    now = left;
                }
            }
            Opcode::BreakC => leave(&mut open, &now),
            Opcode::Break => {
                leave(&mut open, &now);
                now = None;
            }
            Opcode::Continue | Opcode::Ret => now = None,
            _ => {}
        }
    }
    let mut more: Vec<(usize, Temp)> = (0..vars).filter(|&t| unset[t]).filter_map(|t| Some((first[t]?, t as Temp))).collect();
    if more.is_empty() {
        return;
    }
    more.sort_unstable();
    let mut more = more.into_iter().peekable();
    let old = core::mem::take(&mut b.code);
    for (at, i) in old.into_iter().enumerate() {
        while let Some((_, t)) = more.next_if(|m| m.0 == at) {
            b.code.push(Ins::new(Opcode::Mov, vec![To::Temps(vec![t])], vec![Arg::Each(vec![Src::word(0)])]));
        }
        b.code.push(i);
    }
}

pub fn tidy(b: &mut Body) {
    forward(b);
    dead(b);
    start(b);
}

/// Moves that end where they began, now that registers are known.
pub fn still(code: &mut Vec<Ins>, p: &Places) {
    for i in code.iter_mut().filter(|i| i.op == Opcode::Mov && i.controls == 0) {
        for lane in (0..i.lanes()).rev() {
            let ([To::Temps(to)], [Arg::Each(from)]) = (&i.to[..], &i.from[..]) else { break };
            if plain(&from[lane]).is_some_and(|t| p.of[t as usize] == p.of[to[lane] as usize]) {
                i.drop_lane(lane);
            }
        }
    }
    code.retain(|i| i.op != Opcode::Mov || i.lanes() > 0);
}

/// Results that only an output wants go there at once. After the joining: an
/// instruction writes to one register.
pub fn outputs(b: &mut Body) {
    let k = Known::of(b);
    let mut gone = vec![false; b.code.len()];
    for at in 0..b.code.len() {
        let i = &b.code[at];
        let ([To::Reg(reg, parts)], [Arg::Each(from)], Opcode::Mov, 0) = (&i.to[..], &i.from[..], i.op, i.controls) else { continue };
        let Some(temps) = from.iter().map(plain).collect::<Option<Vec<Temp>>>() else { continue };
        let Some(maker) = temps.first().and_then(|&t| k.maker(t, at)) else { continue };
        let made = &b.code[maker];
        let [To::Temps(all)] = &made.to[..] else { continue };
        if reg.file != File::Output || made.is_double() || all.len() != temps.len() || !all.iter().all(|t| temps.contains(t) && k.maker(*t, at) == Some(maker)) {
            continue;
        }
        let writes = |i: &Ins| i.to.iter().any(|t| matches!(t, To::Reg(r, _) if r == reg));
        if b.code[maker + 1..at].iter().any(writes) {
            continue;
        }
        let parts = all.iter().filter_map(|t| temps.iter().position(|x| x == t)).map(|p| parts[p]).collect();
        let to = To::Reg(*reg, parts);
        b.code[maker].to = vec![to];
        gone[at] = true;
    }
    let mut gone = gone.into_iter();
    b.code.retain(|_| !gone.next().unwrap_or(false));
}
