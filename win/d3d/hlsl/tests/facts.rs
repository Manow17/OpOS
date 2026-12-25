//! What this compiler says of a shader besides its code is what Microsoft's
//! says: signatures, bound resources, constant buffers, groups and warnings.
//!
//! `facts.txt` is the output of `win/d3d/hlsl/windows/facts.cpp`.

mod common;

use common::{Asked, all, folder, read_or};
use opos_gputypes::Dimension;
use opos_gputypes::front::{Kind, Number, Resource, Semantic};
use opos_hlsl::{Bound, ConstantBuffer, Unit, VariableKind};
use opos_shader::{Shape, Stage};
use std::collections::BTreeSet;
use std::fmt::Write;

fn semantic(out: &mut String, kind: &str, inputs: bool, s: &Semantic) {
    let number = match s.number {
        Number::Uint => 1,
        Number::Sint => 2,
        _ => 3,
    };
    // Of an output fxc says which components are never written.
    let used = if inputs { s.used } else { !s.used & 15 };
    // What a pixel shader gives has a number in the reflection only.
    let system = match (kind, &s.name.to_ascii_lowercase()[..]) {
        ("out", "sv_target") => 64,
        ("out", "sv_depth") => 65,
        ("out", "sv_coverage") => 66,
        ("out", "sv_depthgreaterequal") => 67,
        ("out", "sv_depthlessequal") => 68,
        ("out", "sv_stencilref") => 69,
        _ => s.system,
    };
    writeln!(out, "{kind} {} {} r{} m{} rw{used} sv{} t{number} s{} p{}", s.name, s.index, s.register as i32, s.mask, system, s.stream, s.precision).unwrap();
}

fn resource(out: &mut String, r: &Resource, b: &Bound) {
    let number = match r.number {
        Number::Unknown => 6,
        Number::Unorm => 1,
        Number::Snorm => 2,
        Number::Sint => 3,
        Number::Uint => 4,
        Number::Float => 5,
        Number::Double => 7,
    };
    let (returns, dimension) = match r.kind {
        Kind::Constants { .. } | Kind::Sampler { .. } => (0, 0),
        // A tbuffer.
        Kind::Buffer if b.kind == 1 => (0, 0),
        Kind::Buffer | Kind::Raw | Kind::Structured { .. } => (number, 1),
        Kind::Texture { dimension, array, samples } => {
            let of = match (dimension, samples) {
                (Dimension::D1, _) => 2,
                (Dimension::D2, false) => 4,
                (Dimension::D2, true) => 6,
                (Dimension::D3, _) => 8,
                _ => 9,
            };
            (number, of + u32::from(array))
        }
    };
    let count = if r.count == u32::MAX { 0 } else { r.count };
    writeln!(out, "bind {} type {} at {} count {count} space {} flags {} returns {returns} dimension {dimension} samples {}", b.name, b.kind, r.first, r.space, b.flags, b.samples as i32).unwrap();
}

fn kind(out: &mut String, name: &str, at: u32, k: &VariableKind, depth: usize) {
    writeln!(out, "{:1$}{name}: +{at} class {2} type {3} {4}x{5} [{6}] members {7} \"{8}\"", "", depth * 2, k.class, k.number, k.rows, k.columns, k.elements, k.members.len(), k.name).unwrap();
    k.members.iter().for_each(|(name, at, k)| kind(out, name, *at, k, depth + 1));
}

fn buffer(out: &mut String, b: &ConstantBuffer) {
    writeln!(out, "buffer {} type {} size {} flags 0 variables {}", b.name, b.kind, b.bytes, b.variables.len()).unwrap();
    for v in &b.variables {
        write!(out, "  var {} at {} size {} flags {}", v.name, v.offset, v.bytes, u32::from(v.used) * 2).unwrap();
        if !v.default.is_empty() {
            *out += " default ";
            v.default.iter().for_each(|b| write!(out, "{b:02x}").unwrap());
        }
        out.push('\n');
        kind(out, "type", 0, &v.kind, 2);
    }
}

/// What fxc says of loops, of variables without a value and of numbers that
/// cannot be NaN depends on how far its optimizer has come: that is its own.
const OPTIMIZER: [&str; 5] = [": warning X3550:", ": warning X3551:", ": warning X3557:", ": warning X3577:", ": warning X4000:"];

/// A unit's facts, as `facts.cpp` writes them.
fn text(u: &Unit) -> String {
    let (mut out, f) = (String::new(), &u.facts);
    f.inputs.iter().for_each(|s| semantic(&mut out, "in", true, s));
    f.outputs.iter().for_each(|s| semantic(&mut out, "out", false, s));
    f.patch.iter().for_each(|s| semantic(&mut out, "patch", f.stage == Stage::Domain, s));
    f.resources.iter().zip(&u.names).for_each(|(r, b)| resource(&mut out, r, b));
    u.constants.iter().for_each(|b| buffer(&mut out, b));
    if f.stage == Stage::Compute {
        writeln!(out, "group {} {} {}", f.group[0], f.group[1], f.group[2]).unwrap();
    }
    if let Shape::Geometry { most, instances, .. } = u.shader.shape {
        // 0: the source does not say how many.
        writeln!(out, "geometry vertices {most} instances {}", if instances == 1 { 0 } else { instances }).unwrap();
    }
    out
}

/// What `facts.txt` says beyond a unit: numbers of bindings, a structure's
/// textures, the primitives' numbers, flags of the whole shader.
fn plain(line: &str) -> Option<String> {
    let without = |line: &str, word: &str, count: usize| match line.find(word) {
        Some(at) => {
            let rest: Vec<&str> = line[at + word.len()..].split(' ').collect();
            let rest = rest[count.min(rest.len())..].join(" ");
            line[..at].to_string() + if rest.is_empty() { "" } else { " " } + &rest
        }
        None => line.to_string(),
    };
    match line.split(' ').next()? {
        "bind" => Some(without(line, " id ", 1)),
        "geometry" => Some(without(&without(line, " input ", 1), " topology ", 1)),
        "flags" | "hull" | "domain" => None,
        _ if line.starts_with("  var ") => Some(without(line, " textures ", 3)),
        _ => Some(line.to_string()),
    }
}

/// Files whose facts are not fxc's, and why.
const OTHERWISE: [&str; 2] = [
    "gs-inputs-copy.hlsl",   // fxc finds out that one component of an input is copied for nothing
    "gs-streams-mixed.hlsl", // a warning about the same semantic in two streams
];

fn differ(asked: &Asked, theirs: &str) -> Option<String> {
    let (unit, messages) = match asked.read() {
        Ok(made) => made,
        Err(e) => return Some(format!("{asked}: {}", e.trim_end())),
    };
    let ours = messages + &text(&unit);
    let [ours, theirs] = [&ours, theirs].map(|text| {
        // fxc says some warnings more than once.
        let (said, facts): (Vec<_>, Vec<_>) = text.lines().filter_map(plain).filter(|l| !l.is_empty() && !OPTIMIZER.iter().any(|w| l.contains(w))).partition(|l| l.contains("): "));
        (said.into_iter().collect::<BTreeSet<String>>(), facts)
    });
    if ours == theirs {
        return None;
    }
    let mut lines = format!("{asked}:");
    ours.0.symmetric_difference(&theirs.0).for_each(|l| lines += &format!("\n  {} {l}", if ours.0.contains(l) { "ours:" } else { "fxc: " }));
    let same = ours.1.iter().zip(&theirs.1).take_while(|(a, b)| a == b).count();
    let first = |of: &(_, Vec<String>)| of.1.get(same).cloned().unwrap_or_default();
    if ours.1 != theirs.1 {
        lines += &format!("\n  ours: {}\n  fxc:  {}", first(&ours), first(&theirs));
    }
    Some(lines)
}

#[test]
fn same_facts_as_fxc() {
    let facts = read_or("facts.txt", "OPOS_HLSL_FACTS");
    let facts = String::from_utf8(facts).unwrap().replace('\r', "");
    let parts: Vec<(Asked, &str)> = facts.split("== ").skip(1).map(|part| {
        let (head, rest) = part.split_once('\n').unwrap();
        let (file, profile) = head.split_once(' ').unwrap();
        let file = ["layouts", "programs"].map(|f| folder().join(f).join(file)).into_iter().find(|f| f.exists()).expect(head);
        (Asked::of(&file, profile), rest)
    }).collect();
    let wrong = all(&parts, |(asked, theirs)| differ(asked, theirs).filter(|_| !OTHERWISE.contains(&asked.name())));
    assert!(wrong.is_empty(), "{} of {}:\n{}", wrong.len(), parts.len(), wrong.join("\n"));
}
