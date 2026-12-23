//! Random shaders of exact operations give the interpreter's bits.

use opos_jit::compile;
use opos_shader::random::{Plan, World, shader};
use opos_shader::run::interpret;
use opos_shader::{Op, Shader, Stage, blocks, write};
use std::fmt::Write;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

const STAGES: [Stage; 3] = [Stage::Vertex, Stage::Pixel, Stage::Compute];

/// Whether no slope looks at lanes that have returned: `shader` only sees to
/// that where the `if` around a Return is in no other block.
fn defined(form: &Shader) -> bool {
    fn returns(form: &Shader, op: &Op) -> bool {
        *op == Op::Return || blocks(op).any(|b| form.blocks[b.0 as usize].iter().any(|i| returns(form, &i.op)))
    }
    let after = form.blocks[0].iter().skip_while(|i| !returns(form, &i.op));
    !after.into_iter().any(|i| matches!(i.op, Op::Slope { .. }))
}

/// Whether a block is in a loop, which might not end with less in it.
fn turns(form: &Shader, b: usize) -> bool {
    form.blocks.iter().enumerate().any(|(outer, list)| {
        list.iter().any(|i| {
            let mut inside = false;
            blocks(&i.op).for_each(|x| inside |= x.0 as usize == b);
            inside && (matches!(i.op, Op::Loop(_)) || turns(form, outer))
        })
    })
}

/// Takes out of a shader what it goes wrong without.
fn smaller(seed: u64, mut form: Shader) -> Shader {
    let wrong = |form: &Shader| opos_shader::check(form).is_ok() && defined(form) && compare(seed, form.clone()).is_err();
    for _ in 0..3 {
        for b in (0..form.blocks.len()).filter(|&b| !turns(&form, b)).collect::<Vec<_>>() {
            for k in (0..form.blocks[b].len()).rev() {
                let mut less = form.clone();
                let inst = &mut less.blocks[b][k];
                match inst.count {
                    0 => drop(less.blocks[b].remove(k)),
                    1 => inst.op = Op::Const(form.values[inst.first.0 as usize], 0),
                    _ => continue,
                }
                if wrong(&less) {
                    form = less;
                }
            }
        }
    }
    form
}

/// What differs, if something does.
fn compare(seed: u64, form: Shader) -> Result<(), String> {
    let text = write(&form);
    let program = compile(&form).map_err(|e| format!("seed {seed}: {e:?}\n{text}"))?;
    let mut world = World::new(seed, &form);
    let (ours, right) = (world.run(&*program), world.run(&*interpret(&Arc::new(form))));
    if ours == right {
        return Ok(());
    }
    let mut out = format!("seed {seed}\n{text}live {:#x}, helpers {:#x}; killed {:#x}, not {:#x}\n", world.live, world.helpers, ours.killed, right.killed);
    for (what, a, b) in [("output", ours.outputs.concat(), right.outputs.concat()), ("memory", ours.memory, right.memory)] {
        for (i, (a, b)) in a.iter().zip(&b).enumerate().filter(|(_, (a, b))| a != b).take(8) {
            writeln!(out, "{what} {i} (lane {} of {}): {a:#x}, not {b:#x}", i % 8, i / 8).unwrap();
        }
    }
    Err(out)
}

/// `OPOS_SHADERS` of them, from `OPOS_FIRST` on. Shows the shortest of the
/// first ones that differ.
fn many(standard: u64, plan: impl Fn(u64) -> Plan + Sync) {
    let from = |name: &str, or| std::env::var(name).ok().and_then(|n| n.parse().ok()).unwrap_or(or);
    let first: u64 = from("OPOS_FIRST", 0);
    let end = first + from("OPOS_SHADERS", standard);
    let next = AtomicU64::new(first);
    let wrong = Mutex::new(Vec::new());
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(8);
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| loop {
                let seed = next.fetch_add(1, Ordering::Relaxed);
                if seed >= end || wrong.lock().unwrap().len() >= 20 {
                    break;
                }
                let form = shader(seed, &plan(seed));
                if defined(&form) && compare(seed, form.clone()).is_err() {
                    let what = compare(seed, smaller(seed, form)).unwrap_err();
                    wrong.lock().unwrap().push(what);
                }
            });
        }
    });
    let wrong = wrong.into_inner().unwrap();
    if let Some(least) = wrong.iter().min_by_key(|w| w.lines().filter(|l| !l.contains("= const")).count()) {
        panic!("{} by shader {}; the shortest:\n{least}", wrong.len(), next.into_inner());
    }
}

#[test]
fn short_ones() {
    many(20_000, |seed| Plan { steps: 1 + seed as u32 / 1000 % 10, ..Plan::exact(STAGES[seed as usize % 3]) });
}

/// More values than registers, by far.
#[test]
fn long_ones() {
    many(500, |seed| Plan { inexact: false, steps: 300 + seed as u32 % 7 * 200, ..Plan::any(seed) });
}

#[test]
fn all_kinds() {
    many(20_000, |seed| Plan { inexact: false, ..Plan::any(seed) });
}
