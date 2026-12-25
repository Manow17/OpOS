//! Random functions: graphs of blocks with every kind of jump, values that
//! cross blocks, phis, and variables in memory. What the translation of each
//! computes is what a plain walk over its blocks does.

mod common;

use common::{World, bindings, entries, on_threads, places};
use opos_dxil::module::{Binary, Body, Constant, Inst, Kind, Module, Predicate, Size, Step, Type, Value, ValueId};
use opos_dxil::{Program, parse};
use opos_gputypes::front::Refused;
use std::collections::HashMap;

const THREADS: u32 = 64;
const PROGRAMS: u64 = 1500;
/// So many blocks run before every jump goes forward.
const TURNS: u64 = 50;

struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(0x5851_f42d_4c95_7f2d).wrapping_add(0x1405_7b7e_f767_814f);
        ((self.0 >> 33) % n as u64) as usize
    }
}

/// Writes one function's body.
struct Pen<'a> {
    base: u32,
    word: u32, // the type
    body: Body,
    known: HashMap<u64, ValueId>, // constants
    r: &'a mut Random,
}

impl Pen<'_> {
    fn value(&mut self, kind: Kind, of: u32) -> ValueId {
        self.body.values.push(Value { kind, of });
        self.base + self.body.values.len() as u32 - 1
    }

    fn int(&mut self, v: u64) -> ValueId {
        if let Some(&id) = self.known.get(&v) {
            return id;
        }
        let id = self.value(Kind::Constant(Constant::Int(v)), self.word);
        self.known.insert(v, id);
        id
    }

    fn make(&mut self, block: usize, of: u32, inst: Inst) -> ValueId {
        let id = self.value(Kind::Made(block as u32), of);
        self.body.blocks[block].push(Step { gives: Some(id), inst });
        id
    }

    fn does(&mut self, block: usize, inst: Inst) {
        self.body.blocks[block].push(Step { gives: None, inst });
    }
}

/// Which blocks each one lies behind on every way.
fn dominators(targets: &[Vec<u32>]) -> Vec<Vec<bool>> {
    let n = targets.len();
    let mut over = vec![vec![true; n]; n];
    over[0] = (0..n).map(|i| i == 0).collect();
    loop {
        let mut same = true;
        for b in 1..n {
            let mut new = vec![true; n];
            for from in (0..n).filter(|&f| targets[f].contains(&(b as u32))) {
                (0..n).for_each(|i| new[i] &= over[from][i]);
            }
            new[b] = true;
            same &= new == over[b];
            over[b] = new;
        }
        if same {
            return over;
        }
    }
}

const OPS: [Binary; 6] = [Binary::Add, Binary::Sub, Binary::Mul, Binary::Xor, Binary::And, Binary::Or];
const COMPARES: [Predicate; 4] = [Predicate::Ult, Predicate::Slt, Predicate::Eq, Predicate::Uge];

/// Replaces the function behind its first three calls (two handles and the
/// thread's number), and gives the body and the number's value.
fn write(m: &mut Module, seed: u64) -> (Body, ValueId, u32) {
    let find = |m: &Module, t: Type| m.types.iter().position(|o| *o == t).unwrap() as u32;
    let (word, bit) = (find(m, Type::Int(32)), find(m, Type::Int(1)));
    let pointer = m.types.len() as u32;
    m.types.push(Type::Pointer { to: word, space: 0 });
    m.sizes.push(Size { bytes: 4, align: 4, scalars: 1 });
    let base = m.values.len() as u32;
    let old = m.functions.iter().find_map(|f| f.body.clone()).unwrap();
    let store = old.blocks[0].iter().rev().find(|s| matches!(s.inst, Inst::Call { .. })).unwrap().inst.clone();

    let mut r = Random(seed);
    let n = 3 + r.below(if seed.is_multiple_of(10) { 30 } else { 9 });
    let last = n - 1;
    let forward = |r: &mut Random, i: usize| (i + 1 + r.below(3)).min(last) as u32;
    // Jumps back only where the turns are counted.
    let targets: Vec<Vec<u32>> = (0..n)
        .map(|i| match r.below(7) {
            _ if i == last => vec![],
            0 | 1 => vec![forward(&mut r, i)],
            2..6 => vec![forward(&mut r, i), 1 + r.below(last) as u32],
            _ => {
                let first = forward(&mut r, i);
                [first].into_iter().chain((0..4).map(|_| 1 + r.below(last) as u32)).collect()
            }
        })
        .collect();
    let over = dominators(&targets);

    let mut p = Pen { base, word, body: Body { values: old.values, blocks: vec![Vec::new(); n] }, known: HashMap::new(), r: &mut r };
    p.body.blocks[0] = old.blocks[0][..3].to_vec();
    let number = p.body.blocks[0][2].gives.unwrap();
    let one = p.int(1);
    let (turns, trace) = (p.make(0, pointer, Inst::Alloca { of: word, count: one }), p.make(0, pointer, Inst::Alloca { of: word, count: one }));
    let zero = p.int(0);
    for to in [turns, trace] {
        p.does(0, Inst::Store { to, value: zero });
    }
    let mut mine: Vec<Vec<ValueId>> = vec![Vec::new(); n]; // the words each block makes
    let mut phis: Vec<(usize, usize)> = Vec::new();
    mine[0].push(number);
    for b in 0..n {
        if b > 0 {
            for _ in 0..p.r.below(4) {
                let phi = p.make(b, word, Inst::Phi(Vec::new()));
                phis.push((b, p.body.blocks[b].len() - 1));
                mine[b].push(phi);
            }
        }
        for _ in 0..p.r.below(5) {
            let any = |p: &mut Pen, mine: &[Vec<ValueId>]| {
                let all: Vec<ValueId> = (0..=b).filter(|&d| over[b][d]).flat_map(|d| mine[d].clone()).collect();
                if p.r.below(6) == 0 {
                    let v = [2, 3, 7, 0x7fff_ffff, 0xffff_ffff][p.r.below(5)];
                    p.int(v)
                } else {
                    all[p.r.below(all.len())]
                }
            };
            let (x, y) = (any(&mut p, &mine), any(&mut p, &mine));
            let v = if p.r.below(4) == 0 {
                let c = COMPARES[p.r.below(4)];
                let on = p.make(b, bit, Inst::Compare(c, x, y));
                let (then, other) = (any(&mut p, &mine), any(&mut p, &mine));
                p.make(b, word, Inst::Select { on, then, other })
            } else {
                let op = OPS[p.r.below(6)];
                p.make(b, word, Inst::Binary(op, x, y))
            };
            mine[b].push(v);
        }
        // What the block knows, written into the trace.
        let seen: Vec<ValueId> = (0..=b).filter(|&d| over[b][d]).flat_map(|d| mine[d].clone()).collect();
        let v = seen[p.r.below(seen.len())];
        let old = p.make(b, word, Inst::Load { from: trace });
        let k = p.int(31 + 2 * b as u64);
        let new = p.make(b, word, Inst::Binary(Binary::Mul, old, k));
        let new = p.make(b, word, Inst::Binary(Binary::Add, new, v));
        p.does(b, Inst::Store { to: trace, value: new });
        let turn = p.make(b, word, Inst::Load { from: turns });
        let next = p.make(b, word, Inst::Binary(Binary::Add, turn, one));
        p.does(b, Inst::Store { to: turns, value: next });
        let limit = p.int(TURNS);
        match &targets[b][..] {
            [] => {
                let four = p.int(4);
                let at = p.make(b, word, Inst::Binary(Binary::Shl, number, four));
                let Inst::Call { callee, mut args } = store.clone() else { unreachable!() };
                args[2] = at;
                args[4..8].copy_from_slice(&[new, next, v, seen[0]]);
                p.does(b, Inst::Call { callee, args });
                p.does(b, Inst::Return(None));
            }
            [to] => p.does(b, Inst::Jump(*to)),
            [away, back] => {
                let few = p.make(b, bit, Inst::Compare(Predicate::Ult, turn, limit));
                let c = COMPARES[p.r.below(4)];
                let w = seen[p.r.below(seen.len())];
                let on = p.make(b, bit, Inst::Compare(c, v, w));
                let on = p.make(b, bit, Inst::Binary(Binary::And, few, on));
                p.does(b, Inst::Branch { on, then: *back, other: *away });
            }
            [away, ways @ ..] => {
                let few = p.make(b, bit, Inst::Compare(Predicate::Ult, turn, limit));
                let seven = p.int(7);
                let low = p.make(b, word, Inst::Binary(Binary::And, new, seven));
                let far = p.int(99);
                let on = p.make(b, word, Inst::Select { on: few, then: low, other: far });
                let cases = ways.iter().enumerate().map(|(i, to)| (p.int(i as u64), *to)).collect();
                p.does(b, Inst::Switch { on, default: *away, cases });
            }
        }
    }
    // What the phis are, now that all is made: many of them phis of the same
    // block, which must change places at once.
    for (b, i) in phis {
        let mut list = Vec::new();
        for from in (0..n).filter(|&f| targets[f].contains(&(b as u32))) {
            let all: Vec<ValueId> = (0..n).filter(|&d| over[from][d]).flat_map(|d| mine[d].clone()).collect();
            list.push((all[p.r.below(all.len())], from as u32));
        }
        p.body.blocks[b][i].inst = Inst::Phi(list);
    }
    let body = p.body;
    m.functions.iter_mut().find(|f| f.body.is_some()).unwrap().body = Some(body.clone());
    (body, number, base)
}

/// What the function stores for a thread.
fn walk(body: &Body, number: ValueId, base: u32, thread: u32) -> [u32; 4] {
    let mut now: Vec<u32> = body.values.iter().map(|v| if let Kind::Constant(Constant::Int(v)) = v.kind { v as u32 } else { 0 }).collect();
    let own = |v: ValueId| (v - base) as usize;
    now[own(number)] = thread;
    let mut memory: HashMap<ValueId, u32> = HashMap::new();
    let (mut b, mut from) = (0, u32::MAX);
    loop {
        let list = &body.blocks[b as usize];
        let phis: Vec<(usize, u32)> = list.iter().map_while(|s| if let Inst::Phi(l) = &s.inst { Some((own(s.gives.unwrap()), now[own(l.iter().find(|w| w.1 == from).unwrap().0)])) } else { None }).collect();
        phis.iter().for_each(|&(to, v)| now[to] = v);
        let mut next = None;
        for step in &list[phis.len()..] {
            let of = |v: &ValueId| now[own(*v)];
            let v = match &step.inst {
                Inst::Binary(op, x, y) => {
                    let (x, y) = (of(x), of(y));
                    match op {
                        Binary::Add => x.wrapping_add(y),
                        Binary::Sub => x.wrapping_sub(y),
                        Binary::Mul => x.wrapping_mul(y),
                        Binary::Shl => x << (y & 31),
                        Binary::Xor => x ^ y,
                        Binary::And => x & y,
                        _ => x | y,
                    }
                }
                Inst::Compare(c, x, y) => {
                    let (x, y) = (of(x), of(y));
                    u32::from(match c {
                        Predicate::Ult => x < y,
                        Predicate::Slt => (x as i32) < y as i32,
                        Predicate::Eq => x == y,
                        _ => x >= y,
                    })
                }
                Inst::Select { on, then, other } => if of(on) == 1 { of(then) } else { of(other) },
                Inst::Load { from } => memory[from],
                Inst::Store { to, value } => {
                    memory.insert(*to, of(value));
                    0
                }
                Inst::Call { args, .. } if b as usize == body.blocks.len() - 1 => return core::array::from_fn(|k| of(&args[4 + k])),
                Inst::Jump(to) => {
                    next = Some(*to);
                    0
                }
                Inst::Branch { on, then, other } => {
                    next = Some(if of(on) == 1 { *then } else { *other });
                    0
                }
                Inst::Switch { on, default, cases } => {
                    next = Some(cases.iter().find(|c| of(&c.0) == of(on)).map_or(*default, |c| c.1));
                    0
                }
                _ => continue,
            };
            if let Some(gives) = step.gives {
                now[own(gives)] = v;
            }
        }
        (from, b) = (b, next.unwrap());
    }
}

#[test]
fn functions_do_what_a_plain_walk_does() {
    let list = entries();
    let host: Program = parse(&list.iter().find(|e| e.name == "text/conditions").unwrap().shaders[0]).unwrap();
    let seeds: Vec<u64> = (0..PROGRAMS).collect();
    let results = on_threads(&seeds, |&seed| {
        let mut written = None;
        let program = host.with(|m| written = Some(write(m, seed))).unwrap();
        let (body, number, base) = written.unwrap();
        let front = match program.translate(&places(&bindings(), true)) {
            Ok(front) => front,
            Err(Refused::Large(_)) => return false,
            Err(e) => panic!("seed {seed}: {e:?}"),
        };
        let world = World::new();
        world.dispatch(&front, [1, 1, 1]).unwrap();
        let out = world.output(0);
        for thread in 0..THREADS {
            let ours: [u32; 4] = core::array::from_fn(|k| u32::from_le_bytes(out[(thread as usize * 4 + k) * 4..][..4].try_into().unwrap()));
            assert_eq!(ours, walk(&body, number, base, thread), "seed {seed}, thread {thread}");
        }
        true
    });
    let ran = results.iter().filter(|&&r| r).count();
    println!("{ran} of {PROGRAMS} programs ran");
    assert!(ran as u64 > PROGRAMS * 9 / 10);
}
