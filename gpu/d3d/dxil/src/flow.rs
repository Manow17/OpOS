//! A graph of blocks made into nested choices and loops, without a goto.
//!
//! * Each strongly connected part that is entered at one block is a loop. What
//!   follows a loop stands behind it, never in it: so lanes that left it at
//!   different turns run on together, and slopes behind it are right.
//! * What remains at each level has no cycle and is written along its tree of
//!   dominators: a block with one way in stands in that way's arm, one where
//!   ways meet behind the choice whose arms lead to it. A jump over such a
//!   meeting point makes it conditional, with a flag of its own.
//! * A cycle entered at several blocks, which DXIL forbids, becomes a loop
//!   with a flag for each of its blocks. A level that nests too deep is written
//!   in the same flat way.
//!
//! No block is ever written twice, so the result is as large as the graph.

use alloc::vec;
use alloc::vec::Vec;

/// Which way a [`Node::Choose`] goes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Source {
    /// As this block's last instruction says.
    Block(u32),
    /// By this loop's goal.
    Goal(u32),
}

#[derive(Clone, PartialEq, Debug)]
pub enum Node {
    /// What the block does, but for its last instruction.
    Block(u32),
    /// The variables of `to` get what they have when it follows `from`.
    Enter { from: u32, to: u32 },
    /// One arm for each target (of a block: `targets[i]`; of a goal: its number i).
    Choose(Source, Vec<Vec<Node>>),
    Loop(Vec<Node>),
    Set(u32, bool),
    When(u32, Vec<Node>),
    /// Loop `.0` will be left for its way number `.1`.
    Goal(u32, u32),
    Break,
    Continue,
    Return,
}

pub struct Structure {
    pub nodes: Vec<Node>,
    pub flags: u32,
    pub loops: u32,
    /// For each block the targets of its [`Node::Choose`], each once.
    pub targets: Vec<Vec<u32>>,
}

/// Nested deeper than this, a level is written flat.
const DEPTH: u32 = 56;
/// Calls within calls at most: arms and meeting points inside each other.
const CALLS: u32 = 200;
const NONE: u32 = u32::MAX;

/// It nests too deep, however it is written.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TooDeep;

enum What {
    Block(u32),
    /// Its blocks, the first is where it begins.
    Loop(Vec<u32>),
    /// A cycle with several ways in.
    Tangle(Vec<u32>),
}

/// One level: its parts in an order in which none leads to an earlier one.
struct Level {
    parts: Vec<What>,
    /// Behind which other part each stands as a meeting point, or in whose arm.
    meets: Vec<Vec<u32>>,
    single: Vec<bool>,
    of: Vec<(u32, u32)>, // blocks and their parts, sorted
}

enum Pending {
    Part { blocks: Vec<u32>, flag: u32 },
    /// The end of a loop's body; what lies below is outside. `begins`: NONE for a tangle.
    Loop { begins: u32, inside: Vec<u32>, exits: Vec<u32>, number: u32 },
}

struct Shaper<'a> {
    ways: &'a [Vec<u32>], // each target once
    bare: &'a [bool],     // blocks that only return
    run: Vec<u32>,        // the flag of a block in a tangle
    flat: Vec<bool>,      // levels, by their first block, that are written flat; the last: the whole
    pending: Vec<Pending>,
    used: Vec<bool>, // flags that something passes
    loops: u32,
    calls: u32,
    regions: Vec<u32>, // the levels being written
}

/// `targets`: of each block, those of its last instruction; none: it returns.
/// `bare`: whether a block does nothing but return. The first block begins.
pub fn structure(targets: &[Vec<u32>], bare: &[bool]) -> Result<Structure, TooDeep> {
    let ways: Vec<Vec<u32>> = targets
        .iter()
        .map(|t| {
            let mut once: Vec<u32> = Vec::with_capacity(t.len());
            let mut seen = alloc::collections::BTreeSet::new();
            once.extend(t.iter().copied().filter(|&t| seen.insert(t)));
            once
        })
        .collect();
    let mut flat = vec![false; ways.len() + 1];
    let all = reachable(&ways, bare);
    // Each turn writes one more level flat; after a few all of them.
    for turn in 0..10 {
        if turn == 8 {
            flat.fill(true);
        }
        let mut s = Shaper { ways: &ways, bare, run: vec![NONE; ways.len()], flat, pending: Vec::new(), used: Vec::new(), loops: 0, calls: 0, regions: Vec::new() };
        let mut nodes = Vec::new();
        if ways.is_empty() || s.region(&all, 0, ways.len() as u32, &mut nodes, 0).is_ok() {
            tidy(&mut nodes, &s.used);
            return Ok(Structure { nodes, flags: s.used.len() as u32, loops: s.loops, targets: ways });
        }
        flat = s.flat;
        // The innermost level around the place that is not flat yet.
        match s.regions.iter().rev().find(|&&r| !flat[r as usize]) {
            Some(&r) => flat[r as usize] = true,
            None => return Err(TooDeep),
        }
    }
    Err(TooDeep)
}

/// The blocks that the first leads to.
fn reachable(ways: &[Vec<u32>], bare: &[bool]) -> Vec<u32> {
    let mut seen = vec![false; ways.len()];
    let mut list = Vec::new();
    if !ways.is_empty() {
        list.push(0u32);
        seen[0] = true;
    }
    let mut i = 0;
    while i < list.len() {
        for &t in &ways[list[i] as usize] {
            if !bare[t as usize] && !core::mem::replace(&mut seen[t as usize], true) {
                list.push(t);
            }
        }
        i += 1;
    }
    list
}

/// Takes out the flags that nobody asks for.
fn tidy(nodes: &mut Vec<Node>, used: &[bool]) {
    nodes.retain_mut(|n| {
        match n {
            Node::Set(flag, _) => return used[*flag as usize],
            Node::Choose(_, arms) => arms.iter_mut().for_each(|a| tidy(a, used)),
            Node::Loop(body) | Node::When(_, body) => tidy(body, used),
            _ => {}
        }
        true
    });
}

impl Shaper<'_> {
    /// The targets of a block that are places to go to, not plain returns.
    fn next(&self, block: u32) -> impl Iterator<Item = u32> + '_ {
        self.ways[block as usize].iter().copied().filter(|&t| !self.bare[t as usize])
    }

    /// Splits blocks into strongly connected parts, in an order in which none
    /// leads to an earlier one. Ways back to `begins` do not count when
    /// `looped`.
    fn level(&self, blocks: &[u32], begins: u32, looped: bool) -> Level {
        // Tarjan's method, with a stack of its own.
        const NEW: u32 = u32::MAX;
        let mut of: Vec<(u32, u32)> = blocks.iter().map(|&b| (b, 0)).collect();
        of.sort_unstable();
        let place = |b: u32| of.binary_search_by_key(&b, |e| e.0).ok();
        let next: Vec<Vec<usize>> = of.iter().map(|&(b, _)| self.next(b).filter(|&t| !(looped && t == begins)).filter_map(place).collect()).collect();
        let (mut number, mut low) = (vec![NEW; of.len()], vec![0u32; of.len()]);
        let (mut open, mut is_open) = (Vec::new(), vec![false; of.len()]);
        let mut groups: Vec<Vec<usize>> = Vec::new();
        let mut count = 0;
        let start = place(begins).unwrap_or(0);
        let mut walk = vec![(start, 0usize)];
        while let Some(&mut (v, ref mut way)) = walk.last_mut() {
            if *way == 0 {
                (number[v], low[v]) = (count, count);
                count += 1;
                open.push(v);
                is_open[v] = true;
            }
            if let Some(&t) = next[v].get(*way) {
                *way += 1;
                if number[t] == NEW {
                    walk.push((t, 0));
                } else if is_open[t] {
                    low[v] = low[v].min(number[t]);
                }
                continue;
            }
            *way = usize::MAX;
            walk.pop();
            if let Some(&(up, _)) = walk.last() {
                low[up] = low[up].min(low[v]);
            }
            if low[v] == number[v] {
                let from = open.iter().rposition(|&o| o == v).unwrap_or(0);
                let mut group = open.split_off(from);
                group.iter().for_each(|&g| is_open[g] = false);
                group.sort_unstable_by_key(|&g| number[g]);
                groups.push(group);
            }
        }
        groups.reverse();
        let mut part = vec![0u32; of.len()];
        for (i, g) in groups.iter().enumerate() {
            g.iter().for_each(|&v| part[v] = i as u32);
        }
        let mut entered = vec![false; of.len()];
        entered[start] = true;
        for (v, list) in next.iter().enumerate() {
            list.iter().filter(|&&t| part[t] != part[v]).for_each(|&t| entered[t] = true);
        }
        let parts: Vec<What> = groups
            .iter()
            .map(|g| {
                if let [v] = g[..]
                    && !next[v].contains(&v)
                {
                    return What::Block(of[v].0);
                }
                let mut ways_in = g.iter().filter(|&&v| entered[v]);
                let first = ways_in.next().copied().unwrap_or(g[0]);
                let begin = core::iter::once(first).chain(g.iter().copied().filter(|&v| v != first));
                let list = begin.map(|v| of[v].0).collect();
                if ways_in.next().is_some() { What::Tangle(list) } else { What::Loop(list) }
            })
            .collect();
        // The dominators of the parts: in this order one pass finds them.
        let mut into: Vec<Vec<u32>> = vec![Vec::new(); parts.len()];
        for (i, g) in groups.iter().enumerate() {
            let mut out: Vec<usize> = g.iter().flat_map(|&v| next[v].iter().copied()).filter(|&t| part[t] != i as u32).collect();
            // A part with several ways out to one block leads there once.
            out.sort_unstable();
            out.dedup();
            out.iter().for_each(|&t| into[part[t] as usize].push(i as u32));
        }
        let mut above = vec![0u32; parts.len()];
        let mut meets = vec![Vec::new(); parts.len()];
        let mut single = vec![false; parts.len()];
        for i in 1..parts.len() {
            let mut up = into[i].first().copied().unwrap_or(0);
            for &p in &into[i] {
                let mut p = p;
                while p != up {
                    if p > up { p = above[p as usize] } else { up = above[up as usize] }
                }
            }
            above[i] = up;
            single[i] = into[i].len() == 1;
            if !single[i] {
                meets[up as usize].push(i as u32);
            }
        }
        of.iter_mut().zip(&part).for_each(|(e, &p)| e.1 = p);
        Level { parts, meets, single, of }
    }

    fn flag(&mut self) -> u32 {
        self.used.push(false);
        self.used.len() as u32 - 1
    }

    /// Writes one level. `name` is its number in `flat`.
    fn region(&mut self, blocks: &[u32], begins: u32, name: u32, out: &mut Vec<Node>, depth: u32) -> Result<(), TooDeep> {
        self.regions.push(name);
        let level = self.level(blocks, begins, name != self.ways.len() as u32);
        if self.flat[name as usize] {
            self.flat(&level, begins, out, depth)?;
        } else {
            self.part(&level, 0, out, depth)?;
        }
        self.regions.pop();
        Ok(())
    }

    /// Every part behind a flag of its own.
    fn flat(&mut self, level: &Level, begins: u32, out: &mut Vec<Node>, depth: u32) -> Result<(), TooDeep> {
        let from = self.used.len() as u32;
        for part in &level.parts {
            let flag = self.flag();
            self.used[flag as usize] = true;
            out.push(Node::Set(flag, false));
            let blocks = match part {
                What::Block(b) => vec![*b],
                What::Loop(list) => vec![list[0]],
                What::Tangle(list) => list.clone(),
            };
            self.pending.push(Pending::Part { blocks, flag });
        }
        let first = self.pending.len() - level.parts.len();
        self.pending[first..].reverse();
        self.jump(begins, out);
        for i in 0..level.parts.len() as u32 {
            self.pending.pop();
            let mut body = Vec::new();
            self.write(level, i, &mut body, depth + 1, false)?;
            out.push(Node::When(from + i, body));
        }
        Ok(())
    }

    /// Writes a part and all that it dominates.
    fn part(&mut self, level: &Level, mut i: u32, out: &mut Vec<Node>, depth: u32) -> Result<(), TooDeep> {
        self.calls += 1;
        if self.calls > CALLS {
            return Err(TooDeep);
        }
        // The last meeting point needs no call: a long shader is a long list.
        'on: loop {
            let meets = &level.meets[i as usize];
            for &m in meets.iter().rev() {
                let flag = self.flag();
                let blocks = match &level.parts[m as usize] {
                    What::Block(b) => vec![*b],
                    What::Loop(list) => vec![list[0]],
                    What::Tangle(list) => list.clone(),
                };
                self.pending.push(Pending::Part { blocks, flag });
            }
            let start = out.len();
            if let Some(next) = self.write(level, i, out, depth, true)? {
                i = next;
                continue 'on;
            }
            for (k, &m) in meets.iter().enumerate() {
                let Some(Pending::Part { flag, .. }) = self.pending.pop() else { return Err(TooDeep) };
                if self.used[flag as usize] {
                    out.insert(start, Node::Set(flag, false));
                    let mut body = Vec::new();
                    self.part(level, m, &mut body, depth + 1)?;
                    out.push(Node::When(flag, body));
                } else if k + 1 == meets.len() {
                    i = m;
                    continue 'on;
                } else {
                    self.part(level, m, out, depth)?;
                }
            }
            self.calls -= 1;
            return Ok(());
        }
    }

    /// Writes a part and its ways out. `nest`: parts with one way in stand in
    /// its arm. Gives the part to go on with where there is nothing to choose.
    fn write(&mut self, level: &Level, i: u32, out: &mut Vec<Node>, depth: u32, nest: bool) -> Result<Option<u32>, TooDeep> {
        if depth > DEPTH {
            return Err(TooDeep);
        }
        let (source, exits) = match &level.parts[i as usize] {
            What::Block(b) => {
                out.push(Node::Block(*b));
                (Source::Block(*b), self.ways[*b as usize].clone())
            }
            What::Loop(list) => self.cycle(list, false, out, depth)?,
            What::Tangle(list) => self.cycle(list, true, out, depth)?,
        };
        let part_of = |t: u32| level.of.binary_search_by_key(&t, |e| e.0).ok().map(|at| level.of[at].1);
        let inside = |s: &Self, t: u32| part_of(t).filter(|&p| nest && !s.bare[t as usize] && level.single[p as usize]);
        // A tangle asks which of its blocks was meant.
        let into = |s: &Self, t: u32, out: &mut Vec<Node>| {
            if s.run[t as usize] != NONE {
                out.push(Node::Set(s.run[t as usize], true));
            }
        };
        if let [t] = exits[..] {
            if let Source::Block(from) = source {
                out.push(Node::Enter { from, to: t });
            }
            if let Some(p) = inside(self, t) {
                self.name(level, p);
                into(self, t, out);
                return Ok(Some(p));
            }
            self.jump(t, out);
        } else if exits.is_empty() {
            // A loop that nothing leaves needs no return behind it.
            if matches!(source, Source::Block(_)) && !self.pending.is_empty() {
                out.push(Node::Return);
            }
        } else {
            let mut arms = Vec::with_capacity(exits.len());
            for t in exits {
                let mut arm = Vec::new();
                if let Source::Block(from) = source {
                    arm.push(Node::Enter { from, to: t });
                }
                match inside(self, t) {
                    Some(p) => {
                        self.name(level, p);
                        into(self, t, &mut arm);
                        self.part(level, p, &mut arm, depth + 1)?;
                    }
                    None => self.jump(t, &mut arm),
                }
                arms.push(arm);
            }
            out.push(Node::Choose(source, arms));
        }
        Ok(None)
    }

    /// Gives a tangle's blocks their flags, if the part is one.
    fn name(&mut self, level: &Level, part: u32) {
        if let What::Tangle(list) = &level.parts[part as usize] {
            self.name_all(list);
        }
    }

    fn name_all(&mut self, list: &[u32]) {
        for &b in list {
            if self.run[b as usize] == NONE {
                let flag = self.flag();
                self.used[flag as usize] = true;
                self.run[b as usize] = flag;
            }
        }
    }

    /// Writes a loop, and tells where it leads.
    fn cycle(&mut self, list: &[u32], tangle: bool, out: &mut Vec<Node>, depth: u32) -> Result<(Source, Vec<u32>), TooDeep> {
        let mut inside = list.to_vec();
        inside.sort_unstable();
        let mut exits: Vec<u32> = Vec::new();
        for &b in list {
            exits.extend(self.next(b).filter(|t| inside.binary_search(t).is_err()));
        }
        exits.sort_unstable();
        exits.dedup();
        let number = self.loops;
        self.loops += 1;
        let begins = if tangle { NONE } else { list[0] };
        self.pending.push(Pending::Loop { begins, inside, exits: exits.clone(), number });
        let mut body = Vec::new();
        if tangle {
            self.name_all(list);
            for &b in list {
                let flag = self.run[b as usize];
                let mut one = vec![Node::Set(flag, false)];
                let level = Level { parts: vec![What::Block(b)], meets: Vec::new(), single: Vec::new(), of: Vec::new() };
                self.write(&level, 0, &mut one, depth + 2, false)?;
                body.push(Node::When(flag, one));
            }
        } else {
            self.region(list, begins, begins, &mut body, depth + 1)?;
        }
        self.pending.pop();
        out.push(Node::Loop(body));
        Ok((Source::Goal(number), exits))
    }

    /// Goes to a block that does not stand here.
    fn jump(&mut self, t: u32, out: &mut Vec<Node>) {
        if self.bare[t as usize] {
            if !self.pending.is_empty() {
                out.push(Node::Return);
            }
            return;
        }
        let mut passed = Vec::new();
        for p in self.pending.iter().rev() {
            match p {
                Pending::Part { blocks, flag } => {
                    if blocks.contains(&t) {
                        out.push(Node::Set(*flag, true));
                        if blocks.len() > 1 {
                            let blocks = blocks.clone();
                            self.name_all(&blocks);
                            out.push(Node::Set(self.run[t as usize], true));
                        }
                        passed.iter().for_each(|&f| self.used[f as usize] = true);
                        return;
                    }
                    passed.push(*flag);
                }
                Pending::Loop { begins, inside, exits, number } => {
                    if *begins == t {
                        // Nothing follows: the next turn comes by itself.
                        if !passed.is_empty() {
                            out.push(Node::Continue);
                        }
                    } else if inside.binary_search(&t).is_ok() {
                        // Of a tangle: only parts behind flags are passed.
                        out.push(Node::Set(self.run[t as usize], true));
                    } else {
                        if exits.len() > 1
                            && let Ok(way) = exits.binary_search(&t)
                        {
                            out.push(Node::Goal(*number, way as u32));
                        }
                        out.push(Node::Break);
                    }
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Random(u64);
    impl Random {
        fn below(&mut self, n: u32) -> u32 {
            self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let z = (self.0 ^ self.0 >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            let z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
            ((z ^ z >> 31) % u64::from(n)) as u32
        }
    }

    const STEPS: usize = 400;

    /// Which way a block goes the `n`-th time something is decided.
    fn choice(seed: u64, n: usize, ways: usize) -> usize {
        Random(seed ^ (n as u64) << 20).below(ways as u32) as usize
    }

    fn plain(targets: &[Vec<u32>], seed: u64) -> Vec<(u32, u32)> {
        let (mut at, mut trace) = (0u32, Vec::new());
        while trace.len() < STEPS {
            let ways = &targets[at as usize];
            if ways.is_empty() {
                trace.push((at, NONE));
                break;
            }
            let to = ways[choice(seed, trace.len(), ways.len())];
            trace.push((at, to));
            at = to;
        }
        trace
    }

    enum End { On, Break, Continue, Stop }

    struct Walk<'a> {
        s: &'a Structure,
        targets: &'a [Vec<u32>],
        seed: u64,
        flags: Vec<bool>,
        goals: Vec<u32>,
        trace: Vec<(u32, u32)>,
        last: Option<u32>,
        fuel: u32,
    }

    impl Walk<'_> {
        fn list(&mut self, nodes: &[Node]) -> End {
            for (i, n) in nodes.iter().enumerate() {
                if self.fuel == 0 {
                    return End::Stop;
                }
                self.fuel -= 1;
                match n {
                    Node::Block(b) => {
                        if self.trace.len() >= STEPS {
                            return End::Stop;
                        }
                        self.last = Some(*b);
                        if self.targets[*b as usize].is_empty() {
                            self.trace.push((*b, NONE));
                        }
                    }
                    Node::Enter { from, to } => {
                        assert_eq!(self.last, Some(*from));
                        let ways = &self.targets[*from as usize];
                        assert_eq!(ways[choice(self.seed, self.trace.len(), ways.len())], *to);
                        self.trace.push((*from, *to));
                        if self.targets[*to as usize].is_empty() && !matches!(nodes.get(i + 1), Some(Node::Block(b)) if b == to) {
                            self.last = Some(*to);
                        }
                    }
                    Node::Choose(Source::Block(b), arms) => {
                        let ways = &self.targets[*b as usize];
                        let to = ways[choice(self.seed, self.trace.len(), ways.len())];
                        let arm = self.s.targets[*b as usize].iter().position(|&t| t == to).unwrap();
                        match self.list(&arms[arm]) {
                            End::On => {}
                            end => return end,
                        }
                    }
                    Node::Choose(Source::Goal(l), arms) => {
                        let arm = self.goals[*l as usize] as usize;
                        match self.list(&arms[arm]) {
                            End::On => {}
                            end => return end,
                        }
                    }
                    Node::Loop(body) => loop {
                        match self.list(body) {
                            End::On | End::Continue => {}
                            End::Break => break,
                            End::Stop => return End::Stop,
                        }
                    },
                    Node::Set(f, v) => self.flags[*f as usize] = *v,
                    Node::When(f, body) => {
                        if self.flags[*f as usize] {
                            match self.list(body) {
                                End::On => {}
                                end => return end,
                            }
                        }
                    }
                    Node::Goal(l, way) => self.goals[*l as usize] = *way,
                    Node::Break => return End::Break,
                    Node::Continue => return End::Continue,
                    Node::Return => return End::Stop,
                }
            }
            End::On
        }
    }

    fn measure(nodes: &[Node], depth: u32, blocks: &mut Vec<u32>) -> (usize, u32) {
        let mut all = (nodes.len(), depth);
        let mut add = |list: &[Node], blocks: &mut Vec<u32>| {
            let (n, d) = measure(list, depth + 1, blocks);
            all = (all.0 + n, all.1.max(d));
        };
        for n in nodes {
            match n {
                Node::Block(b) => blocks.push(*b),
                Node::Choose(_, arms) => arms.iter().for_each(|a| add(a, blocks)),
                Node::Loop(b) | Node::When(_, b) => add(b, blocks),
                _ => {}
            }
        }
        all
    }

    fn check(targets: &[Vec<u32>], seeds: u64) -> Structure {
        let bare: Vec<bool> = targets.iter().enumerate().map(|(i, t)| t.is_empty() && i % 3 == 0 && i > 0).collect();
        let s = structure(targets, &bare).unwrap();
        let mut blocks = Vec::new();
        let (size, depth) = measure(&s.nodes, 0, &mut blocks);
        let edges: usize = targets.iter().map(Vec::len).sum();
        assert!(depth <= DEPTH + 3, "{depth} deep");
        assert!(size <= 12 * (targets.len() + edges) + 8, "{size} nodes of {} blocks", targets.len());
        blocks.sort_unstable();
        assert!(blocks.windows(2).all(|w| w[0] != w[1]), "a block is written twice");
        for seed in 0..seeds {
            let mut w = Walk { s: &s, targets, seed, flags: vec![true; s.flags as usize], goals: vec![9; s.loops as usize], trace: Vec::new(), last: None, fuel: 1 << 20 };
            // Flags of a tangle must begin as false; the others say so themselves.
            w.flags.fill(false);
            w.list(&s.nodes);
            assert!(w.fuel > 0, "it walks for ever");
            let mut right = plain(targets, seed);
            // A bare return is no block of the result.
            if right.last().is_some_and(|l| l.1 == NONE && bare[l.0 as usize]) {
                right.pop();
            }
            assert_eq!(w.trace, right, "{targets:?}\n{:?}", s.nodes);
        }
        s
    }

    fn count(nodes: &[Node], what: &dyn Fn(&Node) -> bool) -> usize {
        nodes
            .iter()
            .map(|n| {
                usize::from(what(n))
                    + match n {
                        Node::Choose(_, arms) => arms.iter().map(|a| count(a, what)).sum(),
                        Node::Loop(b) | Node::When(_, b) => count(b, what),
                        _ => 0,
                    }
            })
            .sum()
    }

    #[test]
    fn known_shapes_need_no_flags() {
        // if and else; a loop with a break in its middle; two loops, one in the other.
        for g in [
            vec![vec![1, 2], vec![3], vec![3], vec![]],
            vec![vec![1], vec![2, 3], vec![1], vec![]],
            vec![vec![1], vec![2, 5], vec![3, 4], vec![2], vec![1], vec![]],
        ] {
            assert_eq!(count(&check(&g, 50).nodes, &|n| matches!(n, Node::When(..) | Node::Set(..) | Node::Goal(..))), 0);
        }
        // `if (a || b) then else`: one flag.
        let s = check(&[vec![2, 1], vec![2, 4], vec![5], vec![], vec![5], vec![]], 50);
        assert_eq!(count(&s.nodes, &|n| matches!(n, Node::When(..))), 1);
    }

    #[test]
    fn what_follows_a_loop_stands_behind_it() {
        let s = check(&[vec![1], vec![2, 4], vec![1, 5], vec![], vec![7], vec![7], vec![], vec![]], 50);
        let Some(Node::Loop(body)) = s.nodes.iter().find(|n| matches!(n, Node::Loop(_))) else { panic!("no loop") };
        assert_eq!(count(body, &|n| matches!(n, Node::Block(4 | 5 | 7))), 0);
    }

    #[test]
    fn a_cycle_with_two_ways_in() {
        check(&[vec![1, 2], vec![2, 3], vec![1, 4], vec![], vec![]], 200);
        check(&[vec![1, 2], vec![2], vec![1, 3], vec![0, 4], vec![]], 200);
    }

    #[test]
    fn long_and_deep_graphs() {
        // A thousand ifs in a row; a thousand nested; early ways out to one end.
        let row: Vec<Vec<u32>> = (0..3000).map(|i| if i == 2999 { vec![] } else if i % 3 == 0 { vec![i + 1, i + 3 - u32::from(i + 3 > 2999)] } else { vec![(i / 3 + 1).min(999) * 3 + 2 * u32::from(i / 3 + 1 > 999)] }).collect();
        check(&row, 3);
        let n = 1000;
        let nested: Vec<Vec<u32>> = (0..2 * n).map(|i| if i < n { vec![i + 1, 2 * n - 1 - i] } else if i + 1 < 2 * n { vec![i + 1] } else { vec![] }).collect();
        check(&nested, 20);
        let out: Vec<Vec<u32>> = (0..n).map(|i| if i + 2 < n { vec![i + 1, n - 1] } else if i + 1 < n { vec![n - 1] } else { vec![] }).collect();
        check(&out, 20);
        // Loops in loops: twenty-four, all of which one jump leaves; and far more.
        let loops = |n: u32| -> Vec<Vec<u32>> { (0..2 * n + 1).map(|i| if i < n { vec![i + 1, 2 * n] } else if i < 2 * n { vec![2 * n - 1 - i, i + 1] } else { vec![] }).collect() };
        check(&loops(24), 20);
        assert!(structure(&loops(500), &vec![false; 1001]).is_err());
    }

    #[test]
    fn random_graphs_walk_the_same() {
        for seed in 0..6000 {
            let mut r = Random(seed);
            let n = 2 + r.below(if seed % 10 == 0 { 60 } else { 12 });
            let far = 1 + r.below(n);
            let targets: Vec<Vec<u32>> = (0..n)
                .map(|i| {
                    let ways = [0, 1, 1, 2, 2, 2, 2, 5][r.below(8) as usize];
                    let ways = if i == 0 { ways.max(1) } else { ways };
                    (0..ways)
                        .map(|_| match r.below(10) {
                            0..6 => (i + 1 + r.below(far)).min(n - 1),
                            6..8 => (i + 1).saturating_sub(r.below(far + 1)).min(n - 1),
                            _ => r.below(n),
                        })
                        .collect()
                })
                .collect();
            check(&targets, 6);
        }
    }
}
