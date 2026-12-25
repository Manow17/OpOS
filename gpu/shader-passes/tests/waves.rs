//! What lanes say to each other, and the vertices they emit: no pass changes
//! which lanes run a Ballot, a ReadLane, an Emit or a Cut, nor how often.

mod common;

use common::{STAGES, lines, many, numbered};
use opos_shader::random::{HELP, Outcome, Plan, Random, World};
use opos_shader::run::{Call, Help, Lanes, Program, interpret};
use opos_shader::*;
use opos_shader_passes::{Passes, once, optimize};
use std::cell::RefCell;
use std::sync::Arc;

// ------------------------------------------------------- listening to it ----

/// What begins the event of a Write; that of an Emit or a Cut begins with its
/// stream.
const WRITE: u32 = u32::MAX;

thread_local! {
    /// How many Lanes of outputs the shader has, and what it wrote and emitted,
    /// in order: by which lanes, and what of each.
    static HEARD: RefCell<(usize, Vec<Vec<u32>>)> = const { RefCell::new((0, Vec::new())) };
}

fn lanes(live: u32) -> impl Iterator<Item = usize> {
    (0..8).filter(move |i| live >> i & 1 == 1)
}

unsafe extern "C" fn wrote(call: *const Call, view: *const Lanes, at: *const Lanes, values: *const Lanes, live: u32) {
    let mut event = vec![WRITE, live];
    // SAFETY: as `Help` says: `at` and `values` have four Lanes.
    unsafe {
        for i in lanes(live) {
            (0..4).for_each(|k| event.extend([(*at.add(k))[i], (*values.add(k))[i]]));
        }
        (HELP.write)(call, view, at, values, live);
    }
    HEARD.with_borrow_mut(|h| h.1.push(event));
}

/// Leaves in the outputs of these lanes what the form promises: anything.
unsafe extern "C" fn emitted(call: *const Call, stream: u32, cut: u32, live: u32) {
    let number = |x: u32| if f32::from_bits(x).is_nan() { 0x7fc0_0000 } else { x };
    let mut event = vec![stream, cut, live];
    HEARD.with_borrow_mut(|(count, events)| {
        // SAFETY: the shader has so many Lanes of outputs, as `Listener` was told.
        unsafe {
            (HELP.emit)(call, stream, cut, live);
            if cut == 0 {
                for out in std::slice::from_raw_parts_mut((*call).outputs, *count) {
                    event.extend(lanes(live).map(|i| number(out[i])));
                    lanes(live).for_each(|i| out[i] = 0x0bad_beef);
                }
            }
        }
        events.push(event);
    });
}

static LISTENING: Help = Help { write: wrote, emit: emitted, ..HELP };

/// A program, and how many Lanes of outputs it has.
struct Listener(Arc<dyn Program>, usize);

impl Program for Listener {
    unsafe fn run(&self, call: &mut Call) {
        call.help = &LISTENING;
        HEARD.set((self.1, Vec::new()));
        // SAFETY: the caller's promise.
        unsafe { self.0.run(call) };
    }
}

fn hear(world: &mut World, s: &Shader) -> (Outcome, Vec<Vec<u32>>) {
    let out = world.run(&Listener(interpret(&Arc::new(s.clone())), 4 * s.outputs.len()));
    (out, HEARD.take().1)
}

/// Whether `after` writes and emits what `before` does, by the same lanes and in
/// the same order.
fn same(seed: u64, before: &Shader, after: &Shader) -> Result<(), String> {
    check(after).map_err(|e| format!("{e:?}"))?;
    let mut world = World::new(seed, before);
    let (right, ours) = (hear(&mut world, before), hear(&mut world, after));
    if right == ours {
        return Ok(());
    }
    let at = right.1.iter().zip(&ours.1).take_while(|(a, b)| a == b).count();
    Err(format!("live {:#x}, event {at} of {}: {:x?}, not {:x?}\n", world.live, right.1.len(), ours.1.get(at), right.1.get(at)))
}

// ------------------------------------------------------------ small ones ----

/// A shader whose v0 is 0; `say v1` writes v1 for all to hear.
fn form(head: &str, body: &str) -> Shader {
    let line = |l: &str| match l.trim().strip_prefix("say ") {
        Some(v) => format!("write t2[v0] v0 v0 v0 v0 {v} {v} {v} {v}\n"),
        None => format!("{l}\n"),
    };
    let body: String = body.lines().map(line).collect();
    read(&format!("shader {head}\n0 {{\nv0 i32 = const 0\n{body}}}")).unwrap()
}

/// The shader after the passes, which does the same.
#[track_caller]
fn passed(head: &str, body: &str) -> Shader {
    let before = form(head, body);
    let mut after = before.clone();
    optimize(&mut after);
    assert_eq!(after.shape, before.shape);
    for seed in 0..32 {
        same(seed, &before, &after).unwrap_or_else(|e| panic!("{e}{}", write(&after)));
    }
    after
}

/// The passes make `want` of `body`, but for the numbers of values.
#[track_caller]
fn becomes(head: &str, body: &str, want: &str) -> Shader {
    let after = passed(head, body);
    assert_eq!(lines(&numbered(&after)), lines(&numbered(&form(head, want))));
    after
}

#[track_caller]
fn stays(head: &str, body: &str) -> Shader {
    becomes(head, body, body)
}

const GROUP: &str = "compute group 8 1 1\nvar i32\nvar i32";
const POINTS: &str = "geometry\ngeometry point points 8 1\nout 0 x flat\nvar i32";

/// All these Ballots are equal, and count other lanes each.
#[test]
fn a_ballot_stays_on_its_side_of_a_branch() {
    // Lane k leaves the loop in turn k.
    let s = stays(
        GROUP,
        "v1 i32 = system local_x
        v2 bool = const true
        v3 i32 = const 1
        v4 i32 = ballot v2
        say v4
        loop 1 {
            v5 i32 = get x0
            v6 i32 = ballot v2
            say v6
            v7 bool = le v1 v5
            if v7 2 {
                v8 i32 = ballot v2
                say v8
                break
            }
            v9 i32 = ballot v2
            say v9
            v10 i32 = add v5 v3
            set x0 v10
        }
        v11 i32 = ballot v2
        say v11",
    );
    let mut want = vec![0xff];
    for k in 0..8 {
        want.extend([0xff << k & 0xff, 1 << k, 0xff << (k + 1) & 0xff]);
    }
    want.pop(); // nobody is left after the last turn
    want.push(0xff);
    let mut world = World::new(0, &s);
    world.live = 0xff;
    let said: Vec<u32> = hear(&mut world, &s).1.iter().map(|event| event[3]).collect();
    assert_eq!(said, want);

    // Some leave by a Break, some by a Return, between two in one block.
    stays(
        GROUP,
        "v1 i32 = system local_x
        v2 bool = const true
        v3 i32 = const 3
        v4 bool = lt v1 v3
        v5 i32 = ballot v2
        say v5
        loop 1 {
            v6 i32 = ballot v2
            say v6
            if v4 2 {
                break
            }
            v7 i32 = ballot v2
            say v7
            break
        }
        v8 i32 = ballot v2
        say v8
        if v4 3 {
            return
        }
        v9 i32 = ballot v2
        say v9",
    );
    // Lane k goes on to the next turn k times.
    stays(
        GROUP,
        "v1 i32 = system local_x
        v2 bool = const true
        v3 i32 = const 1
        loop 1 {
            v4 i32 = get x0
            v5 i32 = ballot v2
            say v5
            v6 i32 = add v4 v3
            set x0 v6
            v7 bool = lt v4 v1
            if v7 2 {
                continue
            }
            v8 i32 = ballot v2
            say v8
            break
        }",
    );
    // Both blocks of an If ask the same, and so does another with its condition.
    stays(
        GROUP,
        "v1 i32 = system local_x
        v2 bool = const true
        v3 i32 = const 3
        v4 bool = lt v1 v3
        if v4 1 {
            v5 i32 = ballot v2
            say v5
        } else 2 {
            v6 i32 = ballot v2
            say v6
        }
        if v4 3 {
            v7 i32 = ballot v2
            say v7
        }",
    );
}

/// The same of ReadLane: lane 0 is here before the If and not after it.
#[test]
fn a_lane_is_asked_where_it_stands() {
    stays(
        GROUP,
        "v1 i32 = system local_x
        v2 i32 = const 3
        v3 bool = lt v1 v2
        v4 i32 = read_lane v1 v0
        say v4
        v5 i32 = read_lane v1 v0
        say v5
        if v3 1 {
            return
        }
        v6 i32 = read_lane v1 v0
        say v6",
    );
}

/// Blocks as short as those that are run for every lane.
#[test]
fn short_blocks_that_ask_stay_blocks() {
    stays(
        GROUP,
        "v1 i32 = system local_x
        v2 bool = const true
        v3 i32 = const 3
        v4 bool = lt v1 v3
        if v4 1 {
            v5 i32 = ballot v2
            set x0 v5
        }
        v6 i32 = get x0
        say v6
        if v4 2 {
            v7 i32 = read_lane v1 v0
            set x0 v7
        }
        v8 i32 = get x0
        say v8",
    );
}

/// A block that all lanes run and a loop that all leave after one turn go into
/// the block around them, the Ballots with them, each for itself.
#[test]
fn flow_that_is_one_for_all() {
    becomes(
        GROUP,
        "v1 i32 = system local_x
        v2 bool = const true
        v3 i32 = const 3
        v4 bool = lt v1 v3
        v5 i32 = ballot v4
        say v5
        if v2 1 {
            v6 i32 = ballot v4
            say v6
        }
        loop 2 {
            if v4 3 {
                return
            }
            v7 i32 = ballot v2
            say v7
            break
        }
        v8 i32 = ballot v2
        say v8",
        "v1 i32 = system local_x
        v2 bool = const true
        v3 i32 = const 3
        v4 bool = lt v1 v3
        v5 i32 = ballot v4
        say v5
        v6 i32 = ballot v4
        say v6
        if v4 1 {
            return
        }
        v7 i32 = ballot v2
        say v7
        v8 i32 = ballot v2
        say v8",
    );
}

/// The condition is true of all that are inside, and false of all that are left:
/// so operands may say so, and lanes are still counted.
#[test]
fn operands_that_are_known_here() {
    becomes(
        GROUP,
        "v1 i32 = system local_x
        v2 i32 = const 3
        v3 bool = lt v1 v2
        v4 i32 = ballot v3
        say v4
        if v3 1 {
            v5 i32 = ballot v3
            say v5
            v6 bool = read_lane v3 v0
            v7 i32 = convert bool_to_int v6
            say v7
            return
        }
        v8 i32 = ballot v3
        say v8",
        "v1 i32 = system local_x
        v2 i32 = const 3
        v3 bool = lt v1 v2
        v9 bool = const true
        v10 bool = const false
        v4 i32 = ballot v3
        say v4
        if v3 1 {
            v5 i32 = ballot v9
            say v5
            v6 bool = read_lane v9 v0
            v7 i32 = convert bool_to_int v6
            say v7
            return
        }
        v8 i32 = ballot v10
        say v8",
    );
}

/// Nobody reads them, and they stay, as does the loop around one.
#[test]
fn answers_that_nobody_reads() {
    stays(
        GROUP,
        "v1 i32 = system local_x
        v2 bool = const true
        v3 i32 = const 1
        v4 i32 = ballot v2
        v5 i32 = read_lane v1 v0
        loop 1 {
            v6 i32 = get x0
            v7 i32 = ballot v2
            v8 bool = le v1 v6
            if v8 2 {
                break
            }
            v9 i32 = add v6 v3
            set x0 v9
        }",
    );
}

/// Each lane adds its number to what the one below has, turn by turn, and leaves
/// in a turn of its own: what the others see of it is what it set last.
#[test]
fn a_variable_as_other_lanes_see_it() {
    let sums = |first: &str| {
        format!(
            "v1 i32 = system local_x
            v2 i32 = const 1
            v3 i32 = const -1
            v4 i32 = add v1 v3
            loop 1 {{
                v5 i32 = get x0
                v6 i32 = read_lane v5 v4
                v7 i32 = add v1 v6
                {first}
                set x0 v7
                v8 i32 = get x1
                v9 i32 = add v8 v2
                set x1 v9
                v10 bool = le v1 v8
                if v10 2 {{
                    break
                }}
            }}
            v11 i32 = get x0
            v12 i32 = read_lane v11 v2
            say v12"
        )
    };
    becomes(GROUP, &sums("set x0 v1"), &sums(""));
    // Of two blocks: the lane asked went one way, those who ask perhaps the other.
    becomes(
        GROUP,
        "v1 i32 = system local_x
        v2 i32 = const 3
        v3 bool = lt v1 v2
        if v3 1 {
            set x0 v1
        }
        v4 i32 = get x0
        v5 i32 = read_lane v4 v2
        say v5
        v6 i32 = read_lane v4 v1
        say v6",
        "v1 i32 = system local_x
        v2 i32 = const 3
        v3 bool = lt v1 v2
        v4 i32 = select v3 v1 v0
        v5 i32 = read_lane v4 v2
        say v5
        v6 i32 = read_lane v4 v1
        say v6",
    );
}

/// An Emit reads what was stored before it and leaves anything: what is stored
/// once more is not there already.
#[test]
fn outputs_are_stored_for_each_emit() {
    stays(
        POINTS,
        "v1 i32 = system lane_index
        v2 i32 = const 3
        v3 bool = lt v1 v2
        output 0 x v1
        emit 0
        output 0 x v1
        emit 0
        if v3 1 {
            output 0 x v2
            emit 0
        }
        output 0 x v2
        emit 0
        cut 0
        cut 0",
    );
}

/// Stored twice before an Emit, and twice after it.
#[test]
fn outputs_that_are_overwritten() {
    let s = passed(
        POINTS,
        "v1 i32 = system lane_index
        v2 i32 = const 3
        output 0 x v1
        output 0 x v2
        emit 0
        output 0 x v2
        output 0 x v1
        emit 0
        output 0 x v2",
    );
    let mut world = World::new(0, &s);
    world.live = 0xff;
    let x: Vec<Vec<u32>> = hear(&mut world, &s).1.iter().map(|event| event[3..11].to_vec()).collect();
    assert_eq!(x, [vec![3; 8], (0..8).collect()]);
}

/// Lane k emits k vertices in a loop that gives nothing else, then ends its strip.
#[test]
fn a_loop_that_emits() {
    stays(
        POINTS,
        "v1 i32 = system lane_index
        v2 i32 = const 1
        loop 1 {
            v3 i32 = get x0
            v4 bool = le v1 v3
            if v4 2 {
                cut 0
                break
            }
            output 0 x v3
            emit 0
            v5 i32 = add v3 v2
            set x0 v5
        }",
    );
}

/// What a lane reads of its own is read once, if it is the same.
#[test]
fn inputs_are_joined() {
    const DOMAIN: &str = "domain\ndomain quad 4\npoint 0 xy flat";
    const HULL: &str = "hull\nhull 3 4 quad odd clockwise 64.0\nin 0 xy flat";
    const PIXEL: &str = "pixel\nin 0 xy smooth";
    for (head, t, one, other) in [
        (DOMAIN, "f32", "point_of v1 0 x", "point_of v1 0 y"),
        (DOMAIN, "f32", "system domain_x", "system domain_y"),
        (HULL, "f32", "input_of v1 0 y", "input_of v0 0 y"),
        (HULL, "i32", "system invocation_id", "system lane_index"),
        ("hull\npatch 3 4\npoint 0 x flat\nin 0 x flat", "f32", "point_of v1 0 x", "input_of v1 0 x"),
        ("geometry\ngeometry line points 2 1\nin 0 x flat", "f32", "input_of v1 0 x", "input_of v0 0 x"),
        (PIXEL, "f32", "input_at 0 x centroid", "input 0 x"),
        (PIXEL, "f32", "input_at 0 x sample v1", "input_at 0 x sample v0"),
        (PIXEL, "f32", "input_at 0 x offset v1 v0", "input_at 0 x offset v0 v1"),
        (PIXEL, "f32", "input_at 0 x vertex 1", "input_at 0 x vertex 2"),
        (PIXEL, "i32", "samples targets", "samples t2[v1]"),
        // Other compilers have other counts.
        ("compute", "i32", "system lane_count", "const 8"),
        ("compute", "i32", "system lane_index", "system lane_count"),
    ] {
        becomes(
            head,
            &format!("v1 i32 = const 1\nv2 {t} = {one}\nv3 {t} = {one}\nv4 {t} = {other}\nsay v2\nsay v3\nsay v4"),
            &format!("v1 i32 = const 1\nv2 {t} = {one}\nv3 {t} = {other}\nsay v2\nsay v2\nsay v3"),
        );
    }
}

/// The least mip and the slopes are part of the question.
#[test]
fn samples_with_a_least_mip() {
    stays(
        "compute",
        "v1 f32 = root 1
        v2 f32 = const 0.0
        v3 f32 f32 f32 f32 = sample t2[v0] t3[v0] v1 v1 v1 v1 exact v1
        v7 f32 f32 f32 f32 = sample t2[v0] t3[v0] v1 v1 v1 v1 exact v1 least v2
        v11 f32 f32 f32 f32 = sample t2[v0] t3[v0] v1 v1 v1 v1 exact v1 least v1
        v15 f32 f32 = lod_of t2[v0] t3[v0] v1 v1 v1 v1 slopes v1 v1 v1 v1 v1 v2
        v17 f32 f32 = lod_of t2[v0] t3[v0] v1 v1 v1 v1 slopes v1 v1 v1 v1 v1 v1
        say v3
        say v7
        say v11
        say v15
        say v17",
    );
}

// ----------------------------------------------------------- random ones ----

struct Strew {
    r: Random,
    out: Shader,
    seen: Vec<Value>, // from here
}

impl Strew {
    fn add(&mut self, list: &mut Vec<Inst>, t: Type, op: Op) -> Value {
        self.out.values.push(t);
        let first = Value(self.out.values.len() as u32 - 1);
        list.push(Inst { first, count: 1, op });
        first
    }

    /// A value of this type that is seen, or 1.
    fn any(&mut self, list: &mut Vec<Inst>, t: Type) -> Value {
        let all: Vec<Value> = self.seen.iter().copied().filter(|v| self.out.values[v.0 as usize] == t).collect();
        if all.is_empty() { self.add(list, t, Op::Const(t, 1)) } else { all[self.r.below(all.len() as u64) as usize] }
    }

    /// Writes out which lanes are here and hold something true, and a number that
    /// one of them has.
    fn ask(&mut self, list: &mut Vec<Inst>) {
        let [zero, seven] = [0, 7].map(|n| self.add(list, Type::I32, Op::Const(Type::I32, n)));
        let on = self.any(list, Type::Bool);
        let [value, lane] = [(); 2].map(|()| self.any(list, Type::I32));
        let lane = self.add(list, Type::I32, Op::Binary(Bin::And, lane, seven));
        let ballot = self.add(list, Type::I32, Op::Ballot(on));
        let read = self.add(list, Type::I32, Op::ReadLane { value, lane });
        let view = Bound { table: 2, index: zero, varies: false };
        list.push(Inst { first: Value(0), count: 0, op: Op::Write { view, at: [zero; 4], values: [ballot, read, zero, zero] } });
    }

    fn block(&mut self, b: Block) {
        let before = self.seen.len();
        let mut list = Vec::new();
        for i in std::mem::take(&mut self.out.blocks[b.0 as usize]) {
            if self.r.below(4) == 0 {
                self.ask(&mut list);
            }
            blocks(&i.op).for_each(|b| self.block(b));
            self.seen.extend((i.first.0..i.first.0 + u32::from(i.count)).map(Value));
            list.push(i);
        }
        self.seen.truncate(before);
        self.out.blocks[b.0 as usize] = list;
    }
}

/// Random shaders that ask at every fourth instruction or so who is here.
#[test]
fn strewn_in_random_shaders() {
    const SOME: [Passes; 4] = [
        Passes { common: true, ..Passes::NONE },
        Passes { flow: true, fold: true, ..Passes::NONE },
        Passes { flat: true, vars: true, ..Passes::NONE },
        Passes { dead: true, vars: true, ..Passes::NONE },
    ];
    let plan = |seed: u64| Plan { steps: 5 + seed as u32 % 40, ..Plan::exact(STAGES[seed as usize % STAGES.len()]) };
    many(10_000, plan, |seed, s| {
        let mut strew = Strew { r: Random(seed), out: s.clone(), seen: Vec::new() };
        strew.block(Block(0));
        let s = strew.out;
        let mut all = s.clone();
        optimize(&mut all);
        let passes = SOME[seed as usize / STAGES.len() % SOME.len()];
        for (what, after) in [(Passes::ALL, &all), (passes, &once(&s, passes))] {
            same(seed, &s, after).map_err(|e| format!("strewn:\n{}{what:?} make:\n{}{e}", write(&s), write(after)))?;
        }
        Ok(())
    });
}
