//! What the compiler knows of a shader before it writes a line of code: which
//! values share a place, when each is used, and what is true of all lanes.
//!
//! Instructions are counted in the order they are written, blocks inside where
//! they stand; the end of a loop counts as one more. The first is number 1.

use alloc::vec;
use alloc::vec::Vec;
use opos_shader::*;

/// Something that needs a register or a place in memory: a value's 32 bits a
/// lane, or half the lanes of a 64-bit one (its second half is the next).
pub type Ent = u32;
pub const NONE: u32 = u32::MAX;

#[derive(Clone, Copy, Default)]
pub struct Facts {
    pub uniform: bool, // the same in every lane
    pub number: bool,  // never a NaN
    pub clean: bool,   // never a denormal f32
    pub constant: Option<u64>,
}

#[derive(Clone, Default)]
pub struct BlockFacts {
    pub sets: Vec<Var>, // here or inside
    pub weight: u32,    // instructions, here and inside
    pub heavy: bool,    // worth jumping over
    pub leaves: bool,   // the loop around it
    pub continues: bool,
    pub returns: bool,
    pub end: u32, // of a loop's body
}

pub struct Plan {
    pub ents: Vec<Ent>, // of values
    pub vars: Vec<Ent>,
    pub count: u32,
    pub facts: Vec<Facts>,
    pub blocks: Vec<BlockFacts>,
    uses: Vec<u32>,
    starts: Vec<u32>, // in `uses`, by ent, and one more
}

pub fn wide(t: Type) -> bool {
    matches!(t, Type::I64 | Type::F64)
}

/// Whether nobody notices when it does not run.
pub fn pure(op: &Op) -> bool {
    !matches!(op, Op::Output { .. } | Op::Set(..) | Op::Store { .. } | Op::Atomic { .. } | Op::Write { .. } | Op::AtomicTexel { .. } | Op::Counter { .. } | Op::Barrier { .. } | Op::Discard(_) | Op::Emit(_) | Op::Cut(_))
        && !matches!(op, Op::If { .. } | Op::Loop(_) | Op::Break | Op::Continue | Op::Return)
}

/// Whether it is not cheaper to run it for no lane than to jump over it.
fn heavy(s: &Shader, op: &Op) -> bool {
    match op {
        Op::Binary(Bin::Div | Bin::Rem | Bin::DivU | Bin::RemU, ..) | Op::Unary(Un::Exp2 | Un::Log2 | Un::Sin | Un::Cos, _) => true,
        Op::Convert(_, t, a) => wide(*t) || wide(s.values[a.0 as usize]),
        Op::Binary(_, a, _) | Op::Unary(_, a) | Op::Compare(_, a, _) | Op::Ternary(_, a, ..) => wide(s.values[a.0 as usize]),
        Op::Loop(_) | Op::Barrier { .. } | Op::Store { .. } => true,
        _ => !pure(op) && !matches!(op, Op::Set(..) | Op::Output { .. } | Op::Discard(_) | Op::If { .. } | Op::Break | Op::Continue | Op::Return) || matches!(op, Op::Load { .. } | Op::Sample { .. } | Op::Gather { .. } | Op::Fetch { .. } | Op::Size { .. } | Op::LodOf { .. } | Op::InputAt { .. } | Op::Samples { .. }),
    }
}

enum Event<'a> {
    Start, // so that no instruction has the number 0
    Inst(&'a Inst),
    LoopEnd,
}

struct Walk<'a> {
    s: &'a Shader,
    events: Vec<Event<'a>>,
    blocks: Vec<BlockFacts>,
}

impl<'a> Walk<'a> {
    fn block(&mut self, b: Block) {
        let s = self.s;
        let mut f = BlockFacts::default();
        for inst in &s.blocks[b.0 as usize] {
            self.events.push(Event::Inst(inst));
            f.weight += 1;
            f.heavy |= heavy(s, &inst.op);
            match inst.op {
                Op::Set(v, _) => f.sets.push(v),
                Op::Break => f.leaves = true,
                Op::Continue => (f.leaves, f.continues) = (true, true),
                Op::Return => f.returns = true,
                _ => {}
            }
            for inner in blocks(&inst.op) {
                self.block(inner);
                let looped = matches!(inst.op, Op::Loop(_));
                if looped {
                    self.blocks[inner.0 as usize].end = self.events.len() as u32;
                    self.events.push(Event::LoopEnd);
                }
                let i = &self.blocks[inner.0 as usize];
                f.sets.extend_from_slice(&i.sets);
                f.weight += i.weight;
                f.heavy |= i.heavy;
                f.leaves |= i.leaves && !looped;
                f.continues |= i.continues && !looped;
                f.returns |= i.returns;
            }
        }
        f.sets.sort_unstable_by_key(|v| v.0);
        f.sets.dedup();
        self.blocks[b.0 as usize] = f;
    }
}

/// Which instructions are needed: what they make is read, or they do something.
fn needed(s: &Shader, events: &[Event]) -> Vec<bool> {
    let mut read = vec![false; s.values.len()];
    let mut got = vec![false; s.vars.len()];
    for e in events {
        if let Event::Inst(Inst { op: Op::Get(v), .. }) = e {
            got[v.0 as usize] = true;
        }
    }
    let mut out = vec![true; events.len()];
    for (e, out) in events.iter().zip(&mut out).rev() {
        let Event::Inst(i) = e else { continue };
        *out = match i.op {
            Op::Set(v, _) => got[v.0 as usize],
            _ if pure(&i.op) => made(i).any(|v| read[v as usize]),
            _ => true,
        };
        if *out {
            uses(&i.op, &mut |v| read[v.0 as usize] = true);
        }
    }
    out
}

fn made(i: &Inst) -> core::ops::Range<u32> {
    i.first.0..i.first.0 + u32::from(i.count)
}

/// Uses by ent: its reads, and the ends of the loops it must outlive.
struct Uses {
    list: Vec<u32>,
    starts: Vec<u32>,
}

impl Uses {
    /// `depth`: how many loops are around what makes an ent.
    fn new(s: &Shader, events: &[Event], needed: &[bool], (vars, ents): (&[Ent], &[Ent]), depth: &[u32]) -> Uses {
        let mut found: Vec<(Ent, u32)> = Vec::new();
        let mut loops: Vec<Vec<Ent>> = Vec::new();
        for (p, e) in events.iter().enumerate() {
            let p = p as u32;
            match e {
                Event::Inst(i) => {
                    if needed[p as usize] {
                        let mut read = |e: Ent, t: Type| {
                            for e in e..=e + u32::from(wide(t)) {
                                found.push((e, p));
                                loops.iter_mut().skip(depth[e as usize] as usize).for_each(|l| l.push(e));
                            }
                        };
                        match i.op {
                            Op::Get(v) => read(vars[v.0 as usize], s.vars[v.0 as usize]),
                            _ => uses(&i.op, &mut |v| read(ents[v.0 as usize], s.values[v.0 as usize])),
                        }
                    }
                    if matches!(i.op, Op::Loop(_)) {
                        loops.push(Vec::new());
                    }
                }
                Event::Start => {}
                Event::LoopEnd => found.extend(loops.pop().into_iter().flatten().map(|e| (e, p))),
            }
        }
        found.sort_unstable();
        found.dedup();
        let mut starts = vec![0; depth.len() + 1];
        found.iter().for_each(|&(e, _)| starts[e as usize + 1] += 1);
        (1..starts.len()).for_each(|i| starts[i] += starts[i - 1]);
        Uses { list: found.into_iter().map(|(_, p)| p).collect(), starts }
    }

    fn last(&self, e: Ent) -> Option<u32> {
        let [a, b] = [self.starts[e as usize], self.starts[e as usize + 1]];
        (a < b).then(|| self.list[b as usize - 1])
    }
}

fn facts(s: &Shader, i: &Inst, all: &[Facts]) -> Facts {
    let f = |v: &Value| all[v.0 as usize];
    let mut uniform = true;
    uses(&i.op, &mut |v| uniform &= f(&v).uniform);
    let float = |t: Type| t == Type::F32;
    let of = |v: &Value| s.values[v.0 as usize];
    let plain = Facts { uniform, ..Facts::default() };
    match &i.op {
        Op::Const(t, v) => {
            let x = f32::from_bits(*v as u32);
            let number = !if *t == Type::F64 { f64::from_bits(*v).is_nan() } else { x.is_nan() };
            Facts { uniform: true, number, clean: !x.is_subnormal(), constant: Some(*v) }
        }
        Op::System(SysValue::LaneCount) => Facts { uniform: true, number: true, clean: true, constant: Some(run::LANES as u64) },
        Op::Ballot(_) => Facts { uniform: true, ..Facts::default() },
        Op::ReadLane { lane, .. } => Facts { uniform: f(lane).uniform, ..Facts::default() },
        Op::RootWord(_) => plain,
        Op::Unary(op, a) if float(of(a)) => Facts { number: *op == Un::Saturate || matches!(op, Un::Neg | Un::Abs | Un::Floor | Un::Ceil | Un::Trunc | Un::RoundEven) && f(a).number, clean: true, ..plain },
        Op::Binary(op, a, b) if float(of(a)) => Facts { number: matches!(op, Bin::Min | Bin::Max) && (f(a).number || f(b).number), clean: true, ..plain },
        Op::Ternary(_, a, ..) => Facts { clean: float(of(a)), ..plain },
        Op::Convert(Conv::IntToFloat | Conv::UintToFloat, ..) => Facts { number: true, clean: true, ..plain },
        Op::Convert(Conv::HalfToFloat, ..) => Facts { clean: true, ..plain },
        Op::Unary(..) | Op::Binary(..) | Op::Compare(..) | Op::Select(..) | Op::Convert(..) => plain,
        Op::Load { from, .. } => Facts { uniform: uniform && !matches!(from, Place::Scratch), ..Facts::default() },
        Op::Slope { .. } => Facts { clean: true, ..Facts::default() },
        _ => Facts::default(),
    }
}

impl Plan {
    pub fn new(s: &Shader) -> Plan {
        let mut w = Walk { s, events: vec![Event::Start], blocks: vec![BlockFacts::default(); s.blocks.len()] };
        w.block(Block(0));
        let Walk { events, blocks, .. } = w;
        let needed = needed(s, &events);

        // One ent, or two, for each variable and value; what only looks at the
        // same bits in another way shares one.
        let (mut ents, mut vars, mut count, mut depth) = (vec![NONE; s.values.len()], Vec::new(), 0, Vec::new());
        let mut one = |t: Type, d: u32| {
            let e = count;
            for _ in 0..=u32::from(wide(t)) {
                depth.push(d);
                count += 1;
            }
            e
        };
        vars.extend(s.vars.iter().map(|&t| one(t, 0)));
        let mut known = vec![Facts::default(); s.values.len()];
        let mut sets: Vec<Vec<u32>> = vec![Vec::new(); s.vars.len()];
        let mut gets = Vec::new();
        let mut inside = 0;
        for (p, e) in events.iter().enumerate() {
            let i = match e {
                Event::Inst(i) => i,
                Event::LoopEnd => {
                    inside -= 1;
                    continue;
                }
                Event::Start => continue,
            };
            match i.op {
                Op::Loop(_) => inside += 1,
                Op::Set(v, _) => sets[v.0 as usize].push(p as u32),
                Op::Get(v) => gets.push((p as u32, i.first, v)),
                _ => {}
            }
            let f = facts(s, i, &known);
            for v in made(i) {
                known[v as usize] = f;
                ents[v as usize] = match i.op {
                    Op::Convert(c @ (Conv::Bits | Conv::BoolToInt), _, a) => {
                        let bits = known[a.0 as usize].constant;
                        known[v as usize].constant = if c == Conv::Bits { bits } else { bits.map(|b| b * u64::from(u32::MAX)) };
                        ents[a.0 as usize]
                    }
                    _ => one(s.values[v as usize], inside),
                };
            }
        }

        // A value read from a variable is the variable, as long as nobody
        // writes to it before the value's last use.
        let first = Uses::new(s, &events, &needed, (&vars, &ents), &depth);
        let mut same: Vec<Ent> = (0..count).collect();
        for (p, v, var) in gets {
            let e = ents[v.0 as usize];
            let sets = &sets[var.0 as usize];
            let next = sets.partition_point(|&q| q < p);
            let halves = 0..=u32::from(wide(s.vars[var.0 as usize]));
            if halves.clone().all(|h| first.last(e + h).is_none_or(|l| sets.get(next).is_none_or(|&q| l <= q))) {
                halves.for_each(|h| same[(e + h) as usize] = vars[var.0 as usize] + h);
            }
        }
        ents.iter_mut().filter(|e| **e != NONE).for_each(|e| *e = same[*e as usize]);
        let uses = Uses::new(s, &events, &needed, (&vars, &ents), &depth);
        Plan { ents, vars, count, facts: known, blocks, uses: uses.list, starts: uses.starts }
    }

    pub fn uses(&self, e: Ent) -> &[u32] {
        &self.uses[self.starts[e as usize] as usize..self.starts[e as usize + 1] as usize]
    }

    /// The last instruction that reads it, or that it must outlive; 0 for one
    /// that nobody reads.
    pub fn last(&self, e: Ent) -> u32 {
        self.uses(e).last().copied().unwrap_or(0)
    }
}
