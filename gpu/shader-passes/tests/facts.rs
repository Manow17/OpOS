//! The analyses against what the interpreter sees.

mod common;

use common::{STAGES, compare, many, run};
use opos_shader::random::{HELP, Plan, World};
use opos_shader::run::{Call, Help, Lanes, Program, interpret};
use opos_shader::*;
use opos_shader_passes::{facts, optimize};
use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

fn exact(seed: u64) -> Plan {
    Plan { steps: 5 + seed as u32 % 60, ..Plan::exact(STAGES[seed as usize % STAGES.len()]) }
}

// ------------------------------------------------- what varies, watched ----

/// The sample number of a fetch that is none: it tells the bits of a value in
/// all lanes that made it.
const WATCH: u64 = 0x0b5e_55ed;

/// The shader, each value told to [`watch`] once it is made.
fn watched(s: &Shader) -> Shader {
    let mut out = s.clone();
    let make = |list: &mut Vec<Inst>, types: &mut Vec<Type>, t: Type, op: Op| {
        types.push(t);
        let first = Value(types.len() as u32 - 1);
        list.push(Inst { first, count: 1, op });
        first
    };
    for b in &mut out.blocks {
        let mut list = Vec::new();
        for i in std::mem::take(b) {
            let (first, count) = (i.first, i.count);
            list.push(i);
            for v in (first.0..first.0 + u32::from(count)).map(Value) {
                let mut one = |t, op| make(&mut list, &mut out.values, t, op);
                let long = |one: &mut dyn FnMut(Type, Op) -> Value, v| {
                    let by = one(Type::I64, Op::Const(Type::I64, 32));
                    let high = one(Type::I64, Op::Binary(Bin::ShrU, v, by));
                    [v, high].map(|v| one(Type::I32, Op::Convert(Conv::Narrow, Type::I32, v)))
                };
                let zero = one(Type::I32, Op::Const(Type::I32, 0));
                let [low, high] = match s.values[v.0 as usize] {
                    Type::Bool => [one(Type::I32, Op::Convert(Conv::BoolToInt, Type::I32, v)), zero],
                    Type::I32 => [v, zero],
                    Type::F32 => [one(Type::I32, Op::Convert(Conv::Bits, Type::I32, v)), zero],
                    Type::I64 => long(&mut one, v),
                    Type::F64 => {
                        let v = one(Type::I64, Op::Convert(Conv::Bits, Type::I64, v));
                        long(&mut one, v)
                    }
                };
                let who = one(Type::I32, Op::Const(Type::I32, v.0.into()));
                let sample = one(Type::I32, Op::Const(Type::I32, WATCH));
                let view = Bound { table: 0, index: zero, varies: false };
                let n = out.values.len() as u32;
                out.values.extend([Type::I32; 4]);
                list.push(Inst { first: Value(n), count: 4, op: Op::Fetch { view, at: [who, low, high, zero], lod: zero, sample } });
            }
        }
        *b = list;
    }
    out
}

thread_local! {
    /// By value: whether it was made, and whether it ever differed.
    static SEEN: RefCell<Vec<(bool, bool)>> = const { RefCell::new(Vec::new()) };
}

unsafe extern "C" fn watch(call: *const Call, view: *const Lanes, at: *const Lanes, lod: *const Lanes, sample: *const Lanes, live: u32, out: *mut Lanes) {
    let here: Vec<usize> = (0..8).filter(|i| live >> i & 1 == 1).collect();
    // SAFETY: as `Help` says: `at` has four Lanes, the others one.
    unsafe {
        if here.iter().any(|&i| u64::from((*sample)[i]) != WATCH) {
            return (HELP.fetch)(call, view, at, lod, sample, live, out);
        }
        let [who, low, high] = [0, 1, 2].map(|k| *at.add(k));
        SEEN.with_borrow_mut(|seen| {
            let s = &mut seen[who[here[0]] as usize];
            s.0 = true;
            s.1 |= here.iter().any(|&i| (low[i], high[i]) != (low[here[0]], high[here[0]]));
        });
    }
}

static WATCHING: Help = Help { fetch: watch, ..HELP };

struct Watcher(Arc<dyn Program>);

impl Program for Watcher {
    unsafe fn run(&self, call: &mut Call) {
        call.help = &WATCHING;
        // SAFETY: the caller's promise.
        unsafe { self.0.run(call) };
    }
}

/// What a call may count on besides: its lanes are of one compute group.
fn world(seed: u64, s: &Shader) -> World {
    let mut w = World::new(seed, s);
    for v in [SysValue::GroupX, SysValue::GroupY, SysValue::GroupZ] {
        let one = w.system[v as usize][0];
        w.system[v as usize] = [one; 8];
    }
    w
}

/// By value: whether it was made, and differed, in some worlds.
fn seen(seed: u64, s: &Shader) -> Vec<(bool, bool)> {
    SEEN.set(vec![(false, false); s.values.len()]);
    let w = watched(s);
    check(&w).unwrap();
    let program = Watcher(interpret(&Arc::new(w)));
    for k in 0..4 {
        world(seed ^ k << 40, s).run(&program);
    }
    SEEN.take()
}

fn never_wrong(count: u64, plan: impl Fn(u64) -> Plan + Sync) {
    let (same, found) = (AtomicU64::new(0), AtomicU64::new(0));
    many(count, plan, |seed, s| {
        let f = facts(s);
        for (v, (made, differs)) in seen(seed, s).into_iter().enumerate() {
            if differs && !f.varies[v] {
                return Err(format!("v{v} differs between lanes"));
            }
            if made && !differs {
                same.fetch_add(1, Ordering::Relaxed);
                found.fetch_add((!f.varies[v]).into(), Ordering::Relaxed);
            }
        }
        Ok(())
    });
    let [same, found] = [same, found].map(|n| n.into_inner());
    println!("the same in all lanes: {same} values as seen, {found} of them known");
    assert!(found * 4 > same, "it says of too many that they vary");
}

#[test]
fn what_varies() {
    never_wrong(20_000, exact);
}

#[test]
fn what_varies_in_long_ones() {
    never_wrong(400, |seed| Plan { steps: 300 + seed as u32 % 5 * 200, ..Plan::any(seed) });
}

/// What the random ones rarely have: loops whose counters are the same in all
/// lanes, and are not once they are left.
#[test]
fn counters_of_loops() {
    let text = "shader compute group 8 1 1
var i32
0 {
  v0 i32 = system local_x
  v1 i32 = const 0
  v2 i32 = const 1
  set x0 v1
  loop 1 {
    v3 i32 = get x0
    v4 bool = le v0 v3
    if v4 2 {
      break
    }
    v5 i32 = add v3 v2
    set x0 v5
  }
  v6 i32 = get x0
}";
    let s = read(text).unwrap();
    let f = facts(&s);
    assert_eq!(f.varies, [true, false, false, false, true, false, true]);
    // The loop is number 5, its end 12.
    assert_eq!(f.last_use, [12, 4, 12, 10, 8, 11, 0]);
    for (v, (made, differs)) in seen(1, &s).into_iter().enumerate() {
        assert!(made && differs == f.varies[v], "v{v}");
    }
}

/// Lanes that part: what is the same in all of those that made it, and is not
/// where they meet, by the last value of each.
#[test]
fn lanes_that_part() {
    let differs = |stage: &str, vars: &str, body: &str| {
        let s = read(&format!("shader {stage}\n{vars}\n0 {{\n{body}\n}}")).unwrap();
        let last = s.values.len() - 1;
        assert!(facts(&s).varies[last], "{body}");
        assert!((0..20).any(|seed| seen(seed, &s)[last] == (true, true)), "it was the same all the time:\n{body}");
    };
    // Set in one of two blocks, the second.
    differs(
        "compute group 8 1 1",
        "var i32",
        "v0 i32 = system local_x
        v1 i32 = const 4
        v2 bool = lt v0 v1
        if v2 1 {
        } else 2 {
            set x0 v1
        }
        v3 i32 = get x0",
    );
    // Some go on to the next turn from a block of their own: it is the second
    // turn for all, but not of the same lanes.
    differs(
        "compute group 8 1 1",
        "var i32
        var i32",
        "v0 i32 = system local_x
        v1 i32 = const 4
        v2 i32 = const 1
        v3 bool = lt v0 v1
        loop 1 {
            v4 i32 = get x0
            v5 i32 = get x1
            v6 bool = eq v5 v2
            if v6 2 {
                break
            }
            set x1 v2
            if v3 3 {
                set x0 v1
                continue
            }
        }
        v7 i32 = get x0",
    );
    // Those that are left after a Continue leave the loop before the others.
    differs(
        "compute group 8 1 1",
        "var i32",
        "v0 i32 = system local_x
        v1 i32 = const 1
        loop 1 {
            v2 i32 = get x0
            v3 i32 = add v2 v1
            set x0 v3
            v4 bool = lt v3 v0
            if v4 2 {
                continue
            }
            break
        }
        v5 i32 = get x0",
    );
    // The turns are counted in memory: nothing but the Continue says that the
    // rest leave the loop first.
    differs(
        "compute group 8 1 1 shared 64",
        "var i32",
        "v0 i32 = system local_x
        v1 i32 = const 4
        v2 i32 = const 0
        v3 i32 = const 1
        v4 bool = lt v0 v1
        store shared v2 1 v2 v2 v2 v2
        loop 1 {
            v5 i32 = load shared v2
            store shared v2 1 v3 v3 v3 v3
            v6 bool = eq v5 v2
            v7 bool = and v4 v6
            if v7 2 {
                continue
            }
            set x0 v5
            break
        }
        v8 i32 = get x0",
    );
    // A slope next to lanes that are not there.
    differs(
        "pixel",
        "",
        "v0 i32 = system sample_index
        v1 i32 = const 1
        v2 i32 = and v0 v1
        v3 bool = eq v2 v1
        if v3 1 {
            v4 f32 = root 0
            v5 f32 = slope x fine v4
        }",
    );
    // The same once some have gone on to the next turn.
    differs(
        "pixel",
        "var i32",
        "v0 i32 = system sample_index
        v1 i32 = const 1
        v2 i32 = and v0 v1
        v3 bool = eq v2 v1
        loop 1 {
            v4 i32 = get x0
            v5 bool = eq v4 v1
            if v5 2 {
                break
            }
            set x0 v1
            if v3 3 {
                continue
            }
            v6 f32 = root 0
            v7 f32 = slope x fine v6
        }",
    );
    // The same once some have returned.
    differs(
        "pixel",
        "",
        "v0 i32 = system sample_index
        v1 i32 = const 1
        v2 i32 = and v0 v1
        v3 bool = eq v2 v1
        if v3 1 {
            return
        }
        v4 f32 = root 0
        v5 f32 = slope x fine v4",
    );
}

/// Ballots and what one lane has are the same for all who ask together, also
/// where some are elsewhere; a loop that ends by a Ballot ends for all at once.
#[test]
fn what_other_lanes_say() {
    let text = "shader compute group 8 1 1
var i32
var i32
0 {
  v0 i32 = system lane_index
  v1 i32 = system lane_count
  v2 i32 = const 3
  v3 i32 = const 1
  v4 i32 = const 0
  v5 bool = lt v0 v2
  v6 i32 = ballot v5
  v7 i32 = read_lane v0 v2
  v8 i32 = add v0 v3
  v9 i32 = read_lane v2 v8
  if v5 1 {
    v10 i32 = ballot v5
    v11 i32 = read_lane v0 v3
    set x0 v10
  }
  v12 i32 = get x0
  loop 2 {
    v13 i32 = get x1
    v14 bool = lt v13 v0
    v15 i32 = ballot v14
    v16 bool = eq v15 v4
    if v16 3 {
      break
    }
    v17 i32 = add v13 v3
    set x1 v17
  }
  v18 i32 = get x1
}";
    let s = read(text).unwrap();
    let varies = facts(&s).varies;
    let differ: Vec<usize> = (0..varies.len()).filter(|&v| varies[v]).collect();
    assert_eq!(differ, [0, 5, 8, 9, 12, 14]);
    let runs: Vec<_> = (0..20).map(|seed| seen(seed, &s)).collect();
    let differed: Vec<usize> = (0..varies.len()).filter(|&v| runs.iter().any(|r| r[v].1)).collect();
    assert_eq!(differed, differ);
}

/// What only some kinds of shader have, by the last value of each.
#[test]
fn what_other_stages_read() {
    let varies = |head: &str, body: &str| {
        let s = read(&format!("shader {head}\n0 {{\nv0 i32 = const 0\nv1 i32 = system lane_index\nv2 f32 = const 1.0\nv3 f32 = convert int_to_float v1\nv4 bool = eq v1 v0\n{body}\n}}")).unwrap();
        *facts(&s).varies.last().unwrap()
    };
    for (head, body) in [
        ("geometry\ngeometry triangle points 3 1\nin 0 x flat", "v5 f32 = input_of v0 0 x"),
        ("hull\nhull 3 4 quad odd clockwise 64.0", "v5 i32 = system invocation_id"),
        ("hull\npatch 3 4\npoint 0 x flat", "v5 f32 = point_of v0 0 x"),
        ("domain\ndomain quad 4", "v5 f32 = system domain_x"),
        ("pixel\nin 0 x flat", "v5 f32 = input_at 0 x centroid"),
        ("compute", "v5 i32 = samples t0[v1*]"),
        ("compute", "v5 f32 f32 f32 f32 = sample t0[v0] t1[v0] v2 v2 v2 v2 exact v2 least v3"),
        ("compute", "v5 f32 f32 = lod_of t0[v0] t1[v0] v2 v2 v2 v2 slopes v2 v2 v2 v2 v2 v3"),
        ("pixel", "if v4 1 {\nv5 f32 f32 = lod_of t0[v0] t1[v0] v2 v2 v2 v2\n}"),
    ] {
        assert!(varies(head, body), "{body}");
    }
    for (head, body) in [
        ("pixel", "v5 i32 = samples targets"),
        ("compute", "v5 i32 = samples t0[v0]"),
        ("compute", "v5 f32 f32 f32 f32 = sample t0[v0] t1[v0] v2 v2 v2 v2 exact v2 least v2"),
        ("pixel", "if v4 1 {\nv5 f32 f32 = lod_of t0[v0] t1[v0] v2 v2 v2 v2 slopes v2 v2 v2 v2 v2 v2\n}"),
        ("compute", "if v4 1 {\nreturn\n}\nv5 i32 = ballot v4"),
    ] {
        assert!(!varies(head, body), "{body}");
    }
}

// ------------------------------------------------ last uses, lived after ----

/// The shader with its values in as few variables as their last uses allow: one
/// that is given away too early makes another result.
fn in_registers(s: &Shader) -> Shader {
    struct Make<'a> {
        s: &'a Shader,
        last: Vec<u32>,
        out: Shader,
        at: u32,
        place: Vec<Var>,             // by value
        free: Vec<(Type, Var)>,
        taken: Vec<(u32, Type, Var)>, // until when
    }
    impl Make<'_> {
        /// Gives back what ends before the instruction that is next, or with it.
        fn give(&mut self) {
            let at = self.at;
            let (ended, taken) = self.taken.iter().partition(|t| t.0 <= at);
            self.taken = taken;
            self.free.extend(Vec::<(u32, Type, Var)>::into_iter(ended).map(|(_, t, v)| (t, v)));
        }

        fn block(&mut self, b: Block) {
            let s = self.s;
            let mut list = Vec::new();
            for i in &s.blocks[b.0 as usize] {
                self.at += 1;
                let mut i = i.clone();
                uses_mut(&mut i.op, &mut |v| {
                    let t = s.values[v.0 as usize];
                    self.out.values.push(t);
                    let new = Value(self.out.values.len() as u32 - 1);
                    list.push(Inst { first: new, count: 1, op: Op::Get(self.place[v.0 as usize]) });
                    *v = new;
                });
                // Its operands are read: its results may take their places.
                self.give();
                let old = i.first.0;
                if i.count > 0 {
                    i.first = Value(self.out.values.len() as u32);
                    self.out.values.extend_from_slice(&s.values[old as usize..][..i.count.into()]);
                }
                let (op, first, count) = (i.op.clone(), i.first.0, u32::from(i.count));
                list.push(i);
                for k in 0..count {
                    let t = s.values[(old + k) as usize];
                    let until = self.last[(old + k) as usize].max(self.at);
                    let var = match self.free.iter().position(|f| f.0 == t) {
                        Some(n) => self.free.swap_remove(n).1,
                        None => {
                            self.out.vars.push(t);
                            Var(self.out.vars.len() as u32 - 1)
                        }
                    };
                    self.place[(old + k) as usize] = var;
                    self.taken.push((until, t, var));
                    list.push(Inst { first: Value(0), count: 0, op: Op::Set(var, Value(first + k)) });
                }
                blocks(&op).for_each(|b| self.block(b));
                if matches!(op, Op::Loop(_)) {
                    self.at += 1;
                    self.give();
                }
            }
            self.out.blocks[b.0 as usize] = list;
        }
    }
    let empty = Shader { values: Vec::new(), blocks: vec![Vec::new(); s.blocks.len()], ..s.clone() };
    let mut m = Make { s, last: facts(s).last_use, out: empty, at: 0, place: vec![Var(0); s.values.len()], free: Vec::new(), taken: Vec::new() };
    m.block(Block(0));
    m.out
}

fn live_long_enough(count: u64, plan: impl Fn(u64) -> Plan + Sync) {
    let (values, places) = (AtomicU64::new(0), AtomicU64::new(0));
    many(count, plan, |seed, s| {
        let tight = in_registers(s);
        values.fetch_add(s.values.len() as u64, Ordering::Relaxed);
        places.fetch_add((tight.vars.len() - s.vars.len()) as u64, Ordering::Relaxed);
        compare(seed, s, &tight)
    });
    println!("{} values in {} places", values.into_inner(), places.into_inner());
}

#[test]
fn last_uses() {
    live_long_enough(20_000, exact);
}

#[test]
fn last_uses_in_long_ones() {
    live_long_enough(400, |seed| Plan { steps: 300 + seed as u32 % 5 * 200, ..Plan::any(seed) });
}

/// Not only long enough: until an instruction that reads the value, or the end
/// of the outermost loop that began since it was made and reads it.
#[test]
fn not_longer_than_needed() {
    /// Each instruction's number and that of what is around; ends of loops.
    fn number(s: &Shader, b: Block, around: &[u32], list: &mut Vec<(Vec<u32>, Option<Inst>)>) {
        for i in &s.blocks[b.0 as usize] {
            list.push((around.to_vec(), Some(i.clone())));
            let turns = matches!(i.op, Op::Loop(_));
            let around = if turns { &[around, &[list.len() as u32]].concat() } else { around };
            blocks(&i.op).for_each(|b| number(s, b, around, list));
            if turns {
                list.push((around[..around.len() - 1].to_vec(), None));
            }
        }
    }
    many(5_000, exact, |_, s| {
        let mut list = Vec::new();
        number(s, Block(0), &[], &mut list);
        // By loop, named by its number: its end's.
        let end = |l: u32| {
            let around = &list[l as usize - 1].0;
            (l as usize..list.len()).find(|&k| list[k].1.is_none() && list[k].0 == *around).unwrap() as u32 + 1
        };
        let mut want = vec![0; s.values.len()];
        for (v, want) in want.iter_mut().enumerate() {
            let made = list.iter().find(|(_, i)| i.as_ref().is_some_and(|i| (i.first.0..i.first.0 + u32::from(i.count)).contains(&(v as u32))));
            let Some((home, _)) = made else { continue };
            for (k, (around, i)) in list.iter().enumerate() {
                let mut reads = false;
                i.iter().for_each(|i| uses(&i.op, &mut |u| reads |= u.0 as usize == v));
                if reads {
                    *want = (*want).max(around.get(home.len()).map_or(k as u32 + 1, |&l| end(l)));
                }
            }
        }
        if want == facts(s).last_use { Ok(()) } else { Err(format!("{want:?}, not {:?}", facts(s).last_use)) }
    });
}

/// Both hold as well of what the passes leave.
#[test]
fn after_the_passes() {
    many(10_000, exact, |seed, s| {
        let mut s = s.clone();
        optimize(&mut s);
        let f = facts(&s);
        if let Some(v) = seen(seed, &s).iter().zip(&f.varies).position(|((_, differs), varies)| *differs && !varies) {
            return Err(format!("v{v} differs between lanes\n{}", write(&s)));
        }
        let tight = in_registers(&s);
        compare(seed, &s, &tight)?;
        let mut w = world(seed, &s);
        if run(&mut w, &s) == run(&mut w, &tight) { Ok(()) } else { Err(write(&tight)) }
    });
}
