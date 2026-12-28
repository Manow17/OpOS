//! Shaders of our own do through this compiler and the interpreter what
//! Microsoft's compiler made of them does on WARP: as the front gives them, and
//! as `opos-dxbc` reads the DXBC that is written of them.
//!
//! `win/tests/d3d/hlsl/README.md` says how ours were recorded; the shaders of
//! `opos-dxbc` (`gpu/d3d/dxbc/windows/README.md`), whose world all of them find,
//! are compiled here too.

mod common;
#[path = "../../../../gpu/d3d/dxbc/tests/common/mod.rs"]
mod recorded;
#[path = "common/same.rs"]
mod same;

use common::{Asked, all, folder, profiles_of, read_packed};
use same::{compare, shader};
use recorded::record::{Case, Chunks, cases_of, unpack, world_of};
use recorded::run::{play, stride};
use recorded::world::{DATA, World};
use opos_gputypes::front::{Class, Front, Places, Where};
use opos_hlsl::Unit;
use std::path::{Path, PathBuf};

fn dxbc() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../gpu/d3d/dxbc")
}

/// The world, where a unit looks for it.
fn run(unit: Unit, case: &Case, start: &Chunks) -> Chunks {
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

/// The same after it was DXBC.
fn written(unit: &Unit) -> Result<Unit, String> {
    let bytes = opos_hlsl::write(unit)?;
    let program = opos_dxbc::parse(&bytes).map_err(|e| format!("not read again: {e:?}"))?;
    let bindings = unit.bindings();
    let front = program.translate(&Places { bindings: &bindings, zero: None, data: Some(opos_hlsl::DATA), fused: false }).map_err(|e| format!("not translated: {e:?}"))?;
    Ok(Unit { shader: front.shader, patch: front.patch, data: front.data, ..unit.clone() })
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
    let again = match written(&unit) {
        Ok(again) => again,
        Err(e) => return Some(format!("{}: written: {}", case.name, e.trim_end())),
    };
    compare(all, case, run(unit, case, start), start).or_else(|| compare(all, case, run(again, case, start), start).map(|e| format!("written: {e}")))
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

/// What was DXBC in between does the same, bit for bit.
#[test]
fn random_shaders() {
    let start = world_of(&unpack(&dxbc().join("tests/data/world.z")));
    let packed = read_packed("random");
    let sources: Vec<(usize, &[u8])> = packed.split(|&b| b == 0).enumerate().collect();
    assert!(sources.len() >= 60);
    let wrong = all(&sources, |&(n, source)| {
        let one = |profile: String| {
            let case = Case { name: format!("{n} {profile}"), samples: 1, inexact: false, code: Vec::new(), chunks: Chunks::new() };
            let (unit, _) = Asked::text(Path::new("random.hlsl"), source.to_vec(), &profile).read()?;
            let again = written(&unit)?;
            let [front, dxbc] = [unit, again].map(|u| run(u, &case, &start));
            assert!(!front.is_empty());
            if front == dxbc { Ok(()) } else { Err("DXBC does something else".to_string()) }.map_err(|e| format!("{}: {e}", case.name))
        };
        profiles_of(source).into_iter().find_map(|p| one(p).err())
    });
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn shaders_of_dxbc() {
    let packed = |name| unpack(&dxbc().join("tests/data").join(name));
    same_as_warp(&dxbc().join("windows/shaders"), &world_of(&packed("world.z")), &cases_of(&packed("records.z")));
}
