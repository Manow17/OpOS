//! Joins instructions that do the same to several numbers. What one operand
//! names has to lie in one register: such temporaries make a bundle.

use super::ins::{Arg, Base, Ins, Src, Temp, To};
use super::select::Body;
use alloc::vec;
use alloc::vec::Vec;
use opos_dxbc::Opcode;

/// How far ahead a partner is looked for.
const FAR: usize = 48;

/// Temporaries by the register they share, four at most.
pub struct Bundles {
    parent: Vec<Temp>,
    pub members: Vec<Vec<Temp>>,
    /// What was joined since [`Bundles::mark`]: a bundle, and the one it went into.
    log: Vec<(Temp, Temp)>,
}

impl Bundles {
    fn new(temps: u32) -> Bundles {
        Bundles { parent: (0..temps).collect(), members: (0..temps).map(|t| vec![t]).collect(), log: Vec::new() }
    }

    fn add(&mut self, t: Temp) {
        while self.parent.len() <= t as usize {
            self.members.push(vec![self.parent.len() as Temp]);
            self.parent.push(self.parent.len() as Temp);
        }
    }

    pub fn root(&self, mut t: Temp) -> Temp {
        while self.parent[t as usize] != t {
            t = self.parent[t as usize];
        }
        t
    }

    fn join(&mut self, a: Temp, b: Temp) -> bool {
        let (mut a, mut b) = (self.root(a), self.root(b));
        if a == b {
            return true;
        }
        if self.members[a as usize].len() < self.members[b as usize].len() {
            (a, b) = (b, a);
        }
        if self.members[a as usize].len() + self.members[b as usize].len() > 4 {
            return false;
        }
        let more = core::mem::take(&mut self.members[b as usize]);
        self.members[a as usize].extend_from_slice(&more);
        self.members[b as usize] = more;
        self.parent[b as usize] = a;
        self.log.push((b, a));
        true
    }

    fn mark(&self) -> usize {
        self.log.len()
    }

    fn undo(&mut self, mark: usize) {
        while self.log.len() > mark {
            let Some((b, a)) = self.log.pop() else { return };
            let left = self.members[a as usize].len() - self.members[b as usize].len();
            self.members[a as usize].truncate(left);
            self.parent[b as usize] = b;
        }
    }

    /// Joins all of these or none.
    fn all(&mut self, temps: &[Temp]) -> bool {
        let mark = self.mark();
        let done = temps.windows(2).all(|w| self.join(w[0], w[1]));
        if !done {
            self.undo(mark);
        }
        done
    }
}

/// Whether two numbers can come from one operand, but for where temporaries lie.
fn alike(a: &Src, b: &Src) -> bool {
    match (&a.base, &b.base) {
        (Base::Word(_), Base::Word(_)) => true,
        (Base::Temp(_), Base::Temp(_)) => (a.negate, a.absolute) == (b.negate, b.absolute),
        (Base::Reg(r, _), Base::Reg(s, _)) => r == s && (a.negate, a.absolute) == (b.negate, b.absolute),
        _ => false,
    }
}

fn temps_of(all: &[Src]) -> Vec<Temp> {
    all.iter().filter_map(|s| if let Base::Temp(t) = s.base { Some(t) } else { None }).collect()
}

fn moves(to: Vec<Temp>, from: Vec<Src>) -> Ins {
    Ins::new(Opcode::Mov, vec![To::Temps(to)], vec![Arg::Each(from)])
}

struct Packing<'a> {
    b: &'a mut Body,
    bundles: Bundles,
    out: Vec<Ins>,
    /// Temporaries that hold a number the shader says, since the last wall.
    words: Vec<(Temp, u32)>,
}

impl Packing<'_> {
    fn new(&mut self) -> Temp {
        self.b.temps += 1;
        self.bundles.add(self.b.temps - 1);
        self.b.temps - 1
    }

    /// Makes one operand of these.
    fn source(&mut self, all: &mut [Src]) {
        let Some(&first) = all.first() else { return };
        let same = all.iter().all(|s| alike(&first, s));
        let temps = temps_of(all);
        if same && (temps.is_empty() || self.bundles.all(&temps)) {
            return;
        }
        // The rest comes to where the temporaries are.
        let mark = self.bundles.mark();
        let together = all.iter().all(|s| !matches!(s.base, Base::Temp(_)) || !s.changed()) && !temps.is_empty() && self.bundles.all(&temps);
        if !(together && self.fill(all, true)) {
            self.bundles.undo(mark);
            self.fill(all, false);
        }
    }

    /// Moves numbers into temporaries that share a register; `keep`: with those
    /// that are there.
    fn fill(&mut self, all: &mut [Src], keep: bool) -> bool {
        let home = temps_of(all).first().map(|&t| self.bundles.root(t)).filter(|_| keep);
        let stays = |s: &Src| keep && matches!(s.base, Base::Temp(_));
        let mut found: Vec<(Src, Temp)> = Vec::new();
        for s in all.iter().filter(|s| !stays(s)) {
            if !found.iter().any(|f| f.0 == *s) {
                let there = home.zip(s.known()).and_then(|(h, w)| self.words.iter().find(|k| k.1 == w && self.bundles.root(k.0) == h).map(|k| k.0));
                found.push((*s, there.unwrap_or(Temp::MAX)));
            }
        }
        let room = 4 - home.map_or(0, |h| self.bundles.members[h as usize].len());
        if found.iter().filter(|f| f.1 == Temp::MAX).count() > room {
            return false;
        }
        let mut before = home;
        let mut fresh: Vec<(Src, Temp)> = Vec::new();
        for f in found.iter_mut().filter(|f| f.1 == Temp::MAX) {
            f.1 = self.new();
            if let Some(b) = before {
                self.bundles.join(b, f.1);
            }
            before = Some(f.1);
            if let Some(w) = f.0.known() {
                self.words.push((f.1, w));
            }
            fresh.push(*f);
        }
        while let Some(&(first, _)) = fresh.first() {
            let near = |s: &Src| alike(&first, s) && match (first.base, s.base) {
                (Base::Temp(a), Base::Temp(b)) => self.bundles.root(a) == self.bundles.root(b),
                _ => true,
            };
            let (now, later): (Vec<_>, Vec<_>) = fresh.into_iter().partition(|f| near(&f.0));
            self.out.push(moves(now.iter().map(|f| f.1).collect(), now.iter().map(|f| f.0).collect()));
            fresh = later;
        }
        for s in all.iter_mut().filter(|s| !stays(s)) {
            if let Some(f) = found.iter().find(|f| f.0 == *s) {
                *s = Src::temp(f.1);
            }
        }
        true
    }

    /// What an instruction names of several numbers comes into one register.
    fn legal(&mut self, mut i: Ins) {
        if i.is_wall() {
            self.words.clear();
        }
        for a in &mut i.from {
            if let Arg::Each(all) | Arg::Four(all) = a {
                self.source(all);
            }
        }
        let mut after = Vec::new();
        for t in &mut i.to {
            let To::Temps(all) = t else { continue };
            if !self.bundles.all(all) {
                let fresh: Vec<Temp> = all.iter().map(|_| self.new()).collect();
                self.bundles.all(&fresh);
                after.extend(all.iter().zip(&fresh).map(|(&to, &from)| moves(vec![to], vec![Src::temp(from)])));
                *all = fresh;
            }
        }
        self.out.push(i);
        self.out.append(&mut after);
    }
}

/// Which temporaries and outputs the instructions between two touch.
struct Between {
    read: Vec<u32>,
    written: Vec<u32>,
    now: u32,
}

impl Between {
    fn see(&mut self, i: &Ins) {
        i.reads(&mut |t| self.read[t as usize] = self.now);
        i.writes(&mut |t| self.written[t as usize] = self.now);
    }

    /// Whether `i` can run before all that was seen.
    fn passes(&self, i: &Ins) -> bool {
        let mut free = true;
        i.reads(&mut |t| free &= self.written[t as usize] != self.now);
        i.writes(&mut |t| free &= self.written[t as usize] != self.now && self.read[t as usize] != self.now);
        free
    }
}

/// `b` goes into `a`, if their operands can be the same ones.
fn join(bundles: &mut Bundles, a: &Ins, b: &Ins) -> Option<Ins> {
    let mark = bundles.mark();
    let mut both = a.clone();
    let to = both.to.iter_mut().zip(&b.to).all(|(a, b)| match (a, b) {
        (To::Nowhere, To::Nowhere) => true,
        (To::Temps(a), To::Temps(b)) => {
            let fits = a.iter().all(|t| !b.contains(t)) && bundles.join(a[0], b[0]);
            a.extend_from_slice(b);
            fits
        }
        (To::Reg(r, a), To::Reg(s, b)) => {
            let fits = r == s && a.iter().all(|c| !b.contains(c));
            a.extend_from_slice(b);
            fits
        }
        _ => false,
    });
    let from = to && both.from.iter_mut().zip(&b.from).all(|(a, b)| match (a, b) {
        (Arg::Each(a), Arg::Each(b)) => {
            let fits = alike(&a[0], &b[0]) && match (a[0].base, b[0].base) {
                (Base::Temp(x), Base::Temp(y)) => bundles.join(x, y),
                _ => true,
            };
            a.extend_from_slice(b);
            fits
        }
        _ => false,
    });
    if from {
        return Some(both);
    }
    bundles.undo(mark);
    None
}

/// Whether other instructions may be joined to this one.
fn joins(i: &Ins) -> bool {
    i.is_each() && i.lanes() < 4 && i.to.iter().filter(|t| !matches!(t, To::Nowhere)).count() == 1
}

fn join_all(code: &mut Vec<Ins>, bundles: &mut Bundles, temps: u32) {
    let mut gone = vec![false; code.len()];
    let mut between = Between { read: vec![0; temps as usize], written: vec![0; temps as usize], now: 0 };
    for at in 0..code.len() {
        if gone[at] || !joins(&code[at]) {
            continue;
        }
        between.now += 1;
        let mut left = FAR;
        // Of outputs only the order of writes to the same one counts.
        let mut outputs: Vec<(super::ins::Reg, u8)> = Vec::new();
        for next in at + 1..code.len() {
            if gone[next] {
                continue;
            }
            if left == 0 || code[next].is_wall() || code[at].lanes() == 4 {
                break;
            }
            left -= 1;
            let (a, b) = (&code[at], &code[next]);
            let to_free = |i: &Ins| i.to.iter().all(|t| !matches!(t, To::Reg(r, all) if all.iter().any(|&c| outputs.contains(&(*r, c)))));
            // What `a` reads was read before `b` writes; what it writes `b` must not touch.
            let mut meets = false;
            let mut own = Vec::with_capacity(4);
            a.writes(&mut |t| own.push(t));
            b.reads(&mut |t| meets |= own.contains(&t));
            b.writes(&mut |t| meets |= own.contains(&t));
            if joins(b) && (a.op, a.controls) == (b.op, b.controls) && a.lanes() + b.lanes() <= 4 && !meets && between.passes(b) && to_free(b) {
                if let Some(both) = join(bundles, a, b) {
                    code[at] = both;
                    gone[next] = true;
                    continue;
                }
            }
            between.see(&code[next]);
            for t in &code[next].to {
                if let To::Reg(r, all) = t {
                    outputs.extend(all.iter().map(|&c| (*r, c)));
                }
            }
        }
    }
    let mut gone = gone.into_iter();
    code.retain(|_| !gone.next().unwrap_or(false));
}

pub fn pack(b: &mut Body) -> Bundles {
    let mut bundles = Bundles::new(b.temps);
    for p in &b.pairs {
        bundles.join(p[0], p[1]);
    }
    let code = core::mem::take(&mut b.code);
    let mut p = Packing { b, bundles, out: Vec::with_capacity(code.len()), words: Vec::new() };
    code.into_iter().for_each(|i| p.legal(i));
    let Packing { out: mut code, mut bundles, .. } = p;
    join_all(&mut code, &mut bundles, b.temps);
    b.code = code;
    bundles
}
