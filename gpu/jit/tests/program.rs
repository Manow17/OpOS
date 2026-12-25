//! `win/tests/c/helpers/jitcode.h`: compiled shaders and what the interpreter
//! gives for them, which `win/tests/c/jitcode.c` runs in OpOS. The test says
//! whether the file is what comes out today; `OPOS_WRITE=1` writes it.

use opos_jit::code;
use opos_shader::random::{Plan, World, shader};
use opos_shader::run::{Call, Lanes, Program, SoftView, interpret};
use opos_shader::{Shader, Stage};
use std::fmt::Write;
use std::sync::{Arc, Mutex};

const PROGRAMS: usize = 12;
const PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../win/tests/c/helpers/jitcode.h");

/// Whether the code calls functions of this process, whose addresses it holds
/// (`mov r10, imm64`).
fn stays_here(code: &[u8]) -> bool {
    code.windows(2).any(|w| w == [0x49, 0xba])
}

/// Looks at how `World` lays things out, and runs nothing.
struct Look {
    views: Mutex<Vec<u64>>,
}

const VIEWS: usize = 8;
const SHARED_AT: u64 = 3072; // where in a world's memory the group's starts

impl Program for Look {
    unsafe fn run(&self, call: &mut Call) {
        let start = call.shared.expose_provenance() as u64 - SHARED_AT;
        // SAFETY: a world has so many views.
        let views = unsafe { std::slice::from_raw_parts(call.views.cast::<SoftView>(), VIEWS) };
        let mut out = self.views.lock().unwrap();
        for view in views {
            // Addresses as distances, one more so that 0 stays none.
            let far = |a: u64| if a == 0 { 0 } else { a - start + 1 };
            let view = SoftView { base: far(view.base), counter: far(view.counter), ..*view };
            // SAFETY: 64 bytes without gaps.
            out.extend(unsafe { std::mem::transmute::<SoftView, [u64; 8]>(view) });
        }
    }
}

fn mix(hash: u32, x: u32) -> u32 {
    (hash ^ x).wrapping_mul(0x0100_0193).rotate_left(5)
}

fn array(out: &mut String, name: &str, words: impl IntoIterator<Item = u64>, digits: usize) {
    let kind = if digits == 16 { "unsigned long long" } else { "unsigned" };
    let words: Vec<_> = words.into_iter().map(|w| format!("0x{w:x}")).collect();
    writeln!(out, "static const {kind} {name}[{}] = {{", words.len()).unwrap();
    words.chunks(if digits == 16 { 8 } else { 14 }).for_each(|line| writeln!(out, "{},", line.join(",")).unwrap());
    out.push_str("};\n");
}

fn lanes(list: &[Lanes]) -> impl Iterator<Item = u64> {
    list.iter().flatten().map(|&x| x.into())
}

fn header() -> String {
    let stages = [Stage::Vertex, Stage::Pixel, Stage::Compute];
    let plan = |seed: u64| Plan { steps: 30, textures: false, inexact: false, later: false, ..Plan::exact(stages[seed as usize % 3]) };
    let mut chosen: Vec<(Shader, Vec<u8>)> = Vec::new();
    for seed in 7_000.. {
        let form = shader(seed, &plan(seed));
        let code = code(&form).unwrap();
        // Something of everything, and not too long.
        if form.stage == stages[chosen.len() % 3] && form.blocks.len() > 4 && code.len() < 6_000 && !stays_here(&code) {
            chosen.push((form, code));
        }
        if chosen.len() == PROGRAMS {
            break;
        }
    }
    let common = World::new(1, &chosen[0].0);
    let look = Look { views: Mutex::default() };
    World::new(1, &chosen[0].0).run(&look);

    let mut out = String::from("/* Compiled shaders, what they look at and what the interpreter gives.\n   Written by gpu/jit/tests/program.rs: OPOS_WRITE=1 cargo test -p opos-jit --test program */\n");
    array(&mut out, "jit_memory", common.first.iter().map(|&x| x.into()), 8);
    array(&mut out, "jit_system", lanes(&common.system), 8);
    array(&mut out, "jit_inputs", lanes(&common.inputs), 8);
    array(&mut out, "jit_root", common.root.iter().map(|&x| x.into()), 8);
    array(&mut out, "jit_views", look.views.into_inner().unwrap(), 16);
    let mut list = String::new();
    for (i, (form, code)) in chosen.into_iter().enumerate() {
        let mut world = World::new(i as u64, &form);
        (world.first, world.system, world.root) = (common.first.clone(), common.system.clone(), common.root);
        assert!(world.inputs.len() <= common.inputs.len());
        world.inputs = common.inputs.clone();
        let (live, helpers, outputs) = (world.live, world.helpers & world.live, form.outputs.len() * 4);
        let right = world.run(&*interpret(&Arc::new(form)));
        let all = [&[right.killed], &right.outputs.concat()[..], &right.memory].concat();
        array(&mut out, &format!("jit_code_{i}"), code.chunks(8).map(|c| c.iter().rev().fold(0, |x, &b| x << 8 | u64::from(b))), 16);
        writeln!(list, "    {{jit_code_{i}, {}, {live:#x}, {helpers:#x}, {outputs}, {:#x}}},", code.len(), all.into_iter().fold(0, mix)).unwrap();
    }
    write!(out, "static const struct {{ const unsigned long long *code; unsigned bytes, live, helpers, outputs, right; }} jit_programs[{PROGRAMS}] = {{\n{list}}};\n").unwrap();
    out
}

#[test]
fn the_c_programs_code_is_todays() {
    let new = header();
    if std::env::var_os("OPOS_WRITE").is_some() {
        std::fs::write(PATH, &new).unwrap();
    }
    let old = std::fs::read_to_string(PATH).unwrap_or_default();
    assert!(old == new, "win/tests/c/helpers/jitcode.h is old: OPOS_WRITE=1 cargo test -p opos-jit --test program");
}
