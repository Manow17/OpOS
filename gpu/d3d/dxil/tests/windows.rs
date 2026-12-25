//! Our shaders, as Windows' WARP and as our translation run them.
//!
//! The variable ONLY names some of them.

mod common;

use common::*;
use opos_dxil::{Program, parse};
use opos_gputypes::front::{Front, Refused};

/// What is refused, and why.
const REFUSED: &[(&str, Refused)] = &[
    ("draw/corners", Refused::Unsupported("two ways to interpolate one register")),
    ("draw/view", Refused::Unsupported("view instancing")),
    ("only/amplification", Refused::Unsupported("an amplification shader")),
    ("only/feedback", Refused::Unsupported("sampler feedback")),
    ("only/inner", Refused::Unsupported("the inner coverage")),
    ("only/layer", Refused::Unsupported("variable rate shading")),
    ("only/library", Refused::Unsupported("a library of shaders")),
    ("only/mesh", Refused::Unsupported("a mesh shader")),
    ("only/query", Refused::Unsupported("ray tracing")),
    ("text/cycles", Refused::Unsupported("the cycle counter")),
    ("text/registers", Refused::Unsupported("registers chosen while the shader runs")),
    ("texture/quads", Refused::Unsupported("a sample's level outside of a pixel shader")),
];

/// Where Windows is not the judge.
fn excuse(entry: &Entry, output: u8, fused: bool) -> Excuse {
    match &*entry.name {
        // WARP says of a null view that nothing is mapped. The interface says
        // that all always is: the sixth answer.
        "buffer/status" => Excuse::Bits(!0x40),
        // With both kinds of weights in one shader WARP forgets the corners' w
        // in those with perspective. `draw/weights` has them alone.
        "draw/corners" if output == 100 => Excuse::All,
        // The rasterizer's interpolation is not the translation's.
        "draw/plain" => Excuse::About(2e-5),
        // Which zero a difference, or the lesser of two zeros, is.
        "math/denormal" if entry.variant.contains("preserve") => Excuse::All, // the form cannot; `needs::DENORMALS` says so
        "wave/slopes" | "draw/differences" | "draw/helpers" | "math/denormal" | "math/half" => Excuse::Zeros,
        // Products added without rounding them before.
        "math/mad" if fused => Excuse::About(1e-6),
        // A NaN made an integer is 0; WARP's double gives the largest.
        "math/double" => Excuse::Words(&[178]),
        // An integer cut to one bit is its lowest; WARP asks whether it is 0.
        "text/conditions" => Excuse::Every(8, &[0]),
        // Rests of floats, WARP's not exact: `rests` looks at ours.
        "text/quotients" => Excuse::Every(8, &[4, 5]),
        // An unsigned number of 16 bits in a texel of 32: WARP takes it for a
        // signed one.
        "texture/short" if output == 6 => Excuse::Bits(0xffff),
        _ => Excuse::None,
    }
}

fn translate(program: &Program, fused: bool) -> Result<Front, Refused> {
    program.translate(&places(&bindings(), fused))
}

fn fronts(entry: &Entry, fused: bool) -> Result<(Vec<Program>, Vec<Front>), Refused> {
    let programs = entry.shaders.iter().map(|s| parse(s)).collect::<Result<Vec<_>, _>>()?;
    let fronts = programs.iter().map(|p| translate(p, fused)).collect::<Result<_, _>>()?;
    Ok((programs, fronts))
}

/// Runs an entry and says what is wrong.
fn compare(entry: &Entry, fused: bool) -> Result<(), String> {
    let refused = REFUSED.iter().find(|r| r.0 == entry.name).map(|r| r.1);
    let (programs, fronts) = match (fronts(entry, fused), refused) {
        (Err(e), Some(r)) if e == r => return Ok(()),
        (Err(e), _) => return Err(format!("{e:?}")),
        (Ok(_), Some(_)) => return Err("it should be refused".into()),
        (Ok(both), None) => both,
    };
    if entry.kind == Kind::Only || entry.outputs.is_empty() {
        return Ok(());
    }
    let mut world = World::new();
    match &fronts[..] {
        [f] => world.dispatch(f, entry.counts),
        [v, p] => world.draw(v, p, entry.counts, elements(&programs[0])),
        _ => unreachable!(),
    }
    .map_err(|e| format!("{e:?}"))?;
    let bad = entry.outputs.iter().find_map(|(which, theirs)| Some(format!("output {which}, {}", differs(&world.output(*which), theirs, entry, excuse(entry, *which, fused))?)));
    bad.map_or(Ok(()), Err)
}

#[test]
fn as_on_windows() {
    let list = entries();
    let only = std::env::var("ONLY").unwrap_or_default();
    let jobs: Vec<(&Entry, bool)> = list.iter().filter(|e| e.name.contains(&only)).flat_map(|e| [(e, false), (e, true)]).collect();
    let results = on_threads(&jobs, |(e, fused)| {
        let result = std::panic::catch_unwind(|| compare(e, *fused)).unwrap_or_else(|_| Err("it panicked".into()));
        (format!("{} ({}, fused {fused})", e.name, e.variant), result)
    });
    let bad: Vec<_> = results.iter().filter_map(|(name, r)| Some(format!("{name}: {}", r.as_ref().err()?))).collect();
    assert!(bad.is_empty(), "{} of {} differ:\n{}", bad.len(), jobs.len(), bad.join("\n"));
}

/// What `text/quotients` says of floats: the rest of w >> 20 and 3 to 10.
#[test]
fn rests() {
    let list = entries();
    let entry = list.iter().find(|e| e.name == "text/quotients").unwrap();
    let (_, fronts) = fronts(entry, true).unwrap();
    let world = World::new();
    world.dispatch(&fronts[0], entry.counts).unwrap();
    for (i, words) in world.output(0).chunks_exact(32).take(128).enumerate() {
        let word = |k: usize| u32::from_le_bytes(words[4 * k..][..4].try_into().unwrap());
        let (a, b) = (word(6) as i32, word(7) as i32);
        assert_eq!(b as usize, i % 8 + 3);
        assert_eq!(word(4) as i32, a % b, "{a} % {b}");
        assert_eq!(f32::from_bits(word(5)), -(a as f32 % b as f32), "{a} % {b}");
    }
}
