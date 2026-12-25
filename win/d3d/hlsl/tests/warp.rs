//! Shaders of our own do through this compiler and the interpreter what
//! Microsoft's compiler made of them does on WARP.
//!
//! `win/tests/d3d/hlsl/README.md` says how ours were recorded; the shaders of
//! `opos-dxbc` (`gpu/d3d/dxbc/windows/README.md`), whose world all of them find,
//! are compiled here too.

mod common;
#[path = "../../../../gpu/d3d/dxbc/tests/common/mod.rs"]
mod recorded;

use common::{Asked, all, folder, read_packed};
use recorded::compare::differences;
use recorded::record::{Case, Chunks, cases_of, unpack, world_of};
use recorded::run::{WAITS, play, stride};
use recorded::world::{DATA, World};
use opos_gputypes::front::{Class, Front, Where};
use opos_hlsl::Unit;
use std::path::{Path, PathBuf};

/// Shaders that the interpreter cannot run yet; every other one must run.
const WAITING: [&str; 8] = ["cs mapped-sample", "cs size-more", "ps evaluate", "ps sample-clamp", "ps scene-layer", "ps scene-viewport", "ps target-sample", "ps target-samples"];

/// Where fxc's ways to compile a shader differ from each other: a word is right
/// if one of them has it. 90 words in all.
const EITHER: [&str; 4] = [
    "cs float-compare", // optimized, `!(a < b)` is `a >= b`, of a NaN too
    "cs float-dot",     // the sign of a 0
    "cs half",          // the sign of a 0
    "cs int-compare",   // optimized, `a < b || !(u < v)` is always true, as if both had signs
];

fn dxbc() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../gpu/d3d/dxbc")
}

/// The world, where a unit looks for it.
fn run(unit: Unit, case: &Case, start: &Chunks) -> Result<Chunks, String> {
    let mut world = World::new(start, stride(&unit.facts));
    let old = world.root;
    for b in world.bindings(true) {
        let Where::Table { word, first } = b.to else { continue };
        world.root[b.class as usize] = old[word as usize] + first;
    }
    assert!(unit.bindings().iter().all(|b| b.to == Where::Table { word: b.class as u32, first: 0 }), "{}: one space", case.name);
    assert!(Class::Sampler as u32 == 3);
    world.data(&unit.data);
    let data = [0, 1].map(|n| world.root[DATA as usize + n]);
    world.root[opos_hlsl::DATA as usize..][..2].copy_from_slice(&data);
    play(Front { shader: unit.shader, patch: unit.patch, data: unit.data }, &unit.facts, world, case, start)
}

/// Stage, name and model of a case, whatever way it was compiled.
fn shader(case: &Case) -> [&str; 3] {
    let mut words = case.name.split(' ');
    [(); 3].map(|_| words.next().unwrap_or_default())
}

fn check(shaders: &Path, all: &[Case], case: &Case, start: &Chunks) -> Option<String> {
    let [stage, name, model] = shader(case);
    let file = format!("{stage}-{name}.hlsl");
    // Not in either: bytecode that no HLSL says.
    let file = [shaders.join(&file), folder().join("programs").join(file)].into_iter().find(|f| f.exists())?;
    let unit = match Asked::of(&file, &format!("{stage}_{model}")).read() {
        Ok((unit, _)) => unit,
        Err(e) => return Some(format!("{}: {}", case.name, e.trim_end())),
    };
    match run(unit, case, start) {
        Err(e) if e == WAITS && WAITING.contains(&&format!("{stage} {name}")[..]) => None,
        Err(e) => Some(format!("{}: {e}", case.name)),
        Ok(ours) => {
            let mut d = differences(case, &ours, start);
            let either = EITHER.contains(&&format!("{stage} {name}")[..]);
            for other in all.iter().filter(|c| either && shader(c)[..2] == shader(case)[..2] && c.samples == case.samples) {
                if d.is_empty() {
                    break;
                }
                let wrong = differences(other, &ours, start);
                d.retain(|x| wrong.iter().any(|y| (x.0, x.1, x.2) == (y.0, y.1, y.2)));
            }
            let first = d.iter().take(4).map(|&(kind, n, k, a, b)| format!(" {kind}{n}[{k}] {a:#x} not {b:#x} ({} {})", f32::from_bits(a), f32::from_bits(b)));
            (!d.is_empty()).then(|| format!("{}: {} words differ:{}", case.name, d.len(), first.collect::<String>()))
        }
    }
}

fn same_as_warp(shaders: &Path, start: &Chunks, cases: &[Case]) {
    let wrong = all(cases, |case| check(shaders, cases, case, start));
    assert!(wrong.is_empty(), "{} of {} cases:\n{}", wrong.len(), cases.len(), wrong.join("\n"));
}

/// Or others, freshly recorded: those of `OPOS_HLSL_SHADERS`, of which the judge
/// wrote what is in the folder `OPOS_HLSL_WARP`.
#[test]
fn our_shaders() {
    let shaders = std::env::var_os("OPOS_HLSL_SHADERS").map_or(folder().join("shaders"), PathBuf::from);
    let (start, cases) = match std::env::var_os("OPOS_HLSL_WARP") {
        Some(warp) => {
            let read = |name| std::fs::read(Path::new(&warp).join(name)).expect("the judge's file");
            (read("world.bin"), read("records.bin"))
        }
        None => (unpack(&dxbc().join("tests/data/world.z")), read_packed("warp")),
    };
    same_as_warp(&shaders, &world_of(&start), &cases_of(&cases));
}

#[test]
fn shaders_of_dxbc() {
    let packed = |name| unpack(&dxbc().join("tests/data").join(name));
    same_as_warp(&dxbc().join("windows/shaders"), &world_of(&packed("world.z")), &cases_of(&packed("records.z")));
}
