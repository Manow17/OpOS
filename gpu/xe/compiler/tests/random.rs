//! Random shaders of exact operations give the interpreter's bits:
//! `17-random-shaders-in-the-simulator`.

mod common;

use common::textures::{Among, KINDS, Kind, SUM};
use common::thread::Runs;
use common::{key, smaller, thread, waits, widths, zero};
use opos_shader::random::{Plan, World, shader};
use opos_shader::run::{Program, interpret};
use opos_shader::{Inst, Op, Shader, Stage, Type, Value, write};
use std::fmt::Write;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

const STAGES: [Stage; 3] = [Stage::Vertex, Stage::Pixel, Stage::Compute];
/// The heap's place of the one view that may be any texture.
const TEXTURE: usize = 6;

/// The shader as one that knows what texture its view is: the coordinates that
/// such a one does not have are constants of 0.
fn told(seed: u64, form: &Shader) -> (Kind, Shader) {
    let all = || form.blocks.iter().flatten();
    let zero = |v| zero(form, v);
    let mut kind = KINDS[seed as usize / 7 % KINDS.len()];
    // A cube's direction has three numbers.
    if kind.dimension == 5 && all().any(|i| matches!(&i.op, Op::Sample { at, .. } | Op::Gather { at, .. } | Op::LodOf { at, .. } if zero(at[2]))) {
        kind = KINDS[0];
    }
    let mut form = form.clone();
    let none = [Type::F32, Type::I32].map(|t| {
        form.values.push(t);
        let first = Value(form.values.len() as u32 - 1);
        form.blocks[0].insert(0, Inst { first, count: 1, op: Op::Const(t, 0) });
        first
    });
    for i in form.blocks.iter_mut().flatten() {
        let (at, none, cube) = match &mut i.op {
            Op::Sample { at, .. } | Op::Gather { at, .. } | Op::LodOf { at, .. } => (at, none[0], false),
            Op::Fetch { at, .. } | Op::Write { at, .. } | Op::AtomicTexel { at, .. } => (at, none[1], kind.dimension == 5),
            _ => continue,
        };
        match kind.dimension {
            2 => (at[1], at[2]) = (none, none),
            3 => at[2] = none,
            4 => at[3] = none,
            // Direct3D reads no cube by numbers, only its sides as an array's:
            // the fourth is 0, whatever folding makes of the third.
            _ if cube => at[3] = none,
            _ => {}
        }
    }
    (kind, form)
}

/// What differs, if something does.
fn compare(seed: u64, form: &Shader, how: Runs) -> Result<(), String> {
    let mut world = World::new(seed, form);
    thread::tame(form, &mut world.inputs, &mut world.system);
    let (kind, form) = &told(seed, form);
    let kind = *kind;
    let mut run = |program: Arc<dyn Program>| (world.run(&Among { program, views: vec![TEXTURE], kind, outputs: form.outputs.len() * 4 }), SUM.with(|s| s.get()));
    let (right, sum) = run(interpret(&Arc::new(form.clone())));
    for &lanes in widths(form) {
        let head = || format!("seed {seed} at {lanes}, {kind:?}\n{}", write(form));
        let ours = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match thread::compile(form, key(form, 1), lanes, how) {
            Ok(mut p) => {
                p.reach = vec![(4, 2048)];
                Ok(run(Arc::new(p)))
            }
            Err(e) => Err(format!("{e:?}")),
        }));
        let (ours, theirs) = match ours {
            Ok(Ok(r)) => r,
            Ok(Err(e)) => return Err(head() + &e),
            Err(e) => return Err(head() + e.downcast_ref::<String>().map(|s| &s[..]).or(e.downcast_ref::<&str>().copied()).unwrap_or("a panic")),
        };
        if ours == right && theirs == sum {
            continue;
        }
        let mut out = format!("{}killed {:#x}, not {:#x}; textures {theirs:#x}, not {sum:#x}\n", head(), ours.killed, right.killed);
        for (what, a, b) in [("output", ours.outputs.concat(), right.outputs.concat()), ("memory", ours.memory, right.memory)] {
            for (i, (a, b)) in a.iter().zip(&b).enumerate().filter(|(_, (a, b))| a != b).take(8) {
                writeln!(out, "{what} {i} (lane {} of {}): {a:#x}, not {b:#x}", i % 8, i / 8).unwrap();
            }
        }
        if std::env::var_os("OPOS_CODE").is_some() {
            let p = opos_xe_compiler::program(form, &key(form, 1), lanes).unwrap();
            p.code.iter().enumerate().for_each(|(n, i)| writeln!(out, "{n:4} {}", opos_xe_isa::show(i)).unwrap());
        }
        return Err(out);
    }
    Ok(())
}

/// `OPOS_SHADERS` of them, from `OPOS_FIRST` on. Shows the shortest of the
/// first ones that differ.
fn many(standard: u64, how: Runs, plan: impl Fn(u64) -> Plan + Sync) {
    let from = |name: &str, or| std::env::var(name).ok().and_then(|n| n.parse().ok()).unwrap_or(or);
    let first: u64 = from("OPOS_FIRST", 0);
    let end = first + from("OPOS_SHADERS", standard);
    let next = AtomicU64::new(first);
    let wrong = Mutex::new(Vec::new());
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(8);
    std::panic::set_hook(Box::new(|_| {}));
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| loop {
                let seed = next.fetch_add(1, Ordering::Relaxed);
                if seed >= end || wrong.lock().unwrap().len() >= 12 {
                    break;
                }
                let form = shader(seed, &Plan { doubles: false, inexact: false, ..plan(seed) });
                if let Err(said) = compare(seed, &form, how) {
                    wrong.lock().unwrap().push((write(&form).len(), seed, form, said));
                }
            });
        }
    });
    let mut wrong = wrong.into_inner().unwrap();
    wrong.sort_by_key(|w| (w.0, w.1));
    let count = wrong.len();
    let shown: Vec<String> = wrong.into_iter().take(2).map(|(_, seed, form, said)| compare(seed, &smaller(form, &|f| compare(seed, f, how).is_err()), how).err().unwrap_or(format!("only once: {said}"))).collect();
    let _ = std::panic::take_hook();
    assert!(count == 0, "{count} by shader {}; some:\n{}", next.into_inner(), shown.join("\n"));
}

fn short(seed: u64) -> Plan {
    Plan { steps: 1 + seed as u32 / 300 % 10, later: false, ..Plan::exact(STAGES[seed as usize % 3]) }
}

/// More values than registers, by far.
fn long(seed: u64) -> Plan {
    Plan { steps: 300 + seed as u32 % 7 * 200, ..Plan::early(seed) }
}

#[test]
fn short_ones() {
    many(6_000, waits::checked, short);
}

#[test]
fn long_ones() {
    many(100, waits::checked, long);
}

#[test]
fn all_kinds() {
    many(5_000, waits::checked, Plan::early);
}

#[test]
#[ignore = "waits: 16, 24"]
fn short_ones_in_the_simulator() {
    many(6_000, thread::simulator, short);
}

#[test]
#[ignore = "waits: 16, 24"]
fn long_ones_in_the_simulator() {
    many(100, thread::simulator, long);
}

#[test]
#[ignore = "waits: 16, 24"]
fn all_kinds_in_the_simulator() {
    many(5_000, thread::simulator, Plan::early);
}
