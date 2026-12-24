//! What the tests share: running two shaders in one world, many of them, and
//! the shortest that goes wrong.
#![allow(dead_code)]

use opos_shader::random::{Outcome, Plan, World, shader};
use opos_shader::run::interpret;
use opos_shader::{Op, Shader, Stage, blocks, check, write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

pub const STAGES: [Stage; 3] = [Stage::Vertex, Stage::Pixel, Stage::Compute];

/// Instructions, without the constants, which are part of others.
pub fn length(s: &Shader) -> usize {
    s.blocks.iter().flatten().filter(|i| !matches!(i.op, Op::Const(..))).count()
}

pub fn run(world: &mut World, s: &Shader) -> Outcome {
    world.run(&*interpret(&Arc::new(s.clone())))
}

/// What `after` does otherwise than `before`, if something.
pub fn compare(seed: u64, before: &Shader, after: &Shader) -> Result<(), String> {
    check(after).map_err(|e| format!("{e:?}"))?;
    let mut world = World::new(seed, before);
    let (right, ours) = (run(&mut world, before), run(&mut world, after));
    if right == ours {
        return Ok(());
    }
    let mut out = format!("live {:#x}, helpers {:#x}; killed {:#x}, not {:#x}\n", world.live, world.helpers, ours.killed, right.killed);
    for (what, a, b) in [("output", ours.outputs.concat(), right.outputs.concat()), ("memory", ours.memory, right.memory)] {
        for (i, (a, b)) in a.iter().zip(&b).enumerate().filter(|(_, (a, b))| a != b).take(8) {
            out += &format!("{what} {i} (lane {} of {}): {a:#x}, not {b:#x}\n", i % 8, i / 8);
        }
    }
    Err(out)
}

/// Whether a block is in a loop, which might not end with less in it.
fn turns(form: &Shader, b: usize) -> bool {
    form.blocks.iter().enumerate().any(|(outer, list)| {
        list.iter().any(|i| blocks(&i.op).any(|x| x.0 as usize == b) && (matches!(i.op, Op::Loop(_)) || turns(form, outer)))
    })
}

/// Takes out of a shader what it goes wrong without.
fn smaller(mut form: Shader, wrong: impl Fn(&Shader) -> bool) -> Shader {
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
                // Blocks that nothing names are not valid: the sweep drops them.
                let less = opos_shader_passes::once(&less, opos_shader_passes::Passes::NONE);
                if check(&less).is_ok() && less != form && wrong(&less) {
                    form = less;
                    break;
                }
            }
        }
    }
    form
}

/// Tries `test` on `OPOS_SHADERS` random shaders, from `OPOS_FIRST` on, on
/// `OPOS_THREADS` threads (eight at most by themselves), and shows the shortest of the first ones that go wrong (as they are with
/// `OPOS_SHRINK=0`).
pub fn many(standard: u64, plan: impl Fn(u64) -> Plan + Sync, test: impl Fn(u64, &Shader) -> Result<(), String> + Sync) {
    let from = |name: &str, or| std::env::var(name).ok().and_then(|n| n.parse().ok()).unwrap_or(or);
    let first: u64 = from("OPOS_FIRST", 0);
    let end = first + from("OPOS_SHADERS", standard);
    let shrink = from("OPOS_SHRINK", 1) == 1;
    let next = AtomicU64::new(first);
    let wrong = Mutex::new(Vec::new());
    let threads = from("OPOS_THREADS", std::thread::available_parallelism().map_or(1, |n| n.get() as u64).min(8));
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| loop {
                let seed = next.fetch_add(1, Ordering::Relaxed);
                if seed >= end || wrong.lock().unwrap().len() >= 4 {
                    break;
                }
                let form = shader(seed, &plan(seed));
                if test(seed, &form).is_err() {
                    let form = if shrink { smaller(form, |s| test(seed, s).is_err()) } else { form };
                    let what = test(seed, &form).unwrap_err();
                    wrong.lock().unwrap().push((write(&form).lines().count(), format!("seed {seed}\n{}{what}", write(&form))));
                }
            });
        }
    });
    let wrong = wrong.into_inner().unwrap();
    if let Some((_, least)) = wrong.iter().min() {
        panic!("{} by shader {}; the shortest:\n{least}", wrong.len(), next.into_inner());
    }
}
