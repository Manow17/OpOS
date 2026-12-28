//! Stages at random: whatever a stage reads after `link` is what stood in the
//! same register before, or 0.

use super::*;
use crate::tests::{Random, device};
use crate::{Gpu, Key};
use alloc::sync::Arc;
use opos_gputypes::front::{Binding, Class, Where};
use opos_gputypes::shader::{At, Domain, Primitive};
use opos_gputypes::{OutEntry, Topology};
use opos_shader::Builder;
use std::collections::BTreeMap;

/// What a stage writes to a component: a number of its own.
fn mark(slot: u32, component: u32) -> f32 {
    (slot * 4 + component + 1) as f32
}

const SYSTEMS: [(u32, Sys); 6] = [(slot::POSITION, Sys::Position), (slot::CLIP, Sys::ClipDistance), (slot::CLIP + 1, Sys::ClipDistance), (slot::CULL, Sys::CullDistance), (slot::LAYER, Sys::Layer), (slot::VIEWPORT, Sys::ViewportIndex)];

fn system(n: u32) -> Option<Sys> {
    SYSTEMS.iter().find(|(s, _)| *s == n).map(|(_, sys)| *sys)
}

/// A stage that writes some of its slots; a geometry shader for four streams,
/// each vertex with all of its own.
fn giver(r: &mut Random, stage: Stage) -> Shader {
    let mut b = Builder::new(stage);
    if stage == Stage::Geometry {
        b.shape(Shape::Geometry { input: Primitive::Point, output: Topology::Points, most: 8, instances: 1 });
    }
    for vertex in 0..if stage == Stage::Geometry { 8 } else { 1 } {
        let stream = vertex % 4;
        let base = stream * slot::STREAM;
        let mut seed = Random(u64::from(r.0 as u32 ^ stream) | 1);
        for n in 0..48 {
            let sys = system(n);
            if n >= 32 && sys.is_none() || n != slot::POSITION && seed.below(3) == 0 {
                continue;
            }
            for c in (0..4).filter(|_| n == slot::POSITION || seed.below(4) != 0) {
                let v = b.f32(mark(base + n, c));
                b.output(base + n, c, sys, v);
            }
        }
        if stage == Stage::Geometry {
            b.op(0, Op::Emit(stream as u8));
        }
    }
    b.finish().unwrap()
}

/// A pixel shader that reads some, and its sums; what it reads, by the values'
/// order in it.
fn taker(r: &mut Random) -> (Shader, Vec<Option<(u32, u32)>>) {
    let mut b = Builder::new(Stage::Pixel);
    let mut read = Vec::new();
    for n in (0..32).chain([slot::CLIP, slot::CULL, slot::LAYER, slot::BARYCENTRIC]) {
        if r.below(2) == 0 {
            continue;
        }
        let sys = if n == slot::BARYCENTRIC { Some(Sys::Barycentric) } else { system(n) };
        for c in 0..3 {
            if r.below(3) == 0 {
                continue;
            }
            let kind = if n % 3 == 0 { Interpolate::Flat } else { Interpolate::Smooth };
            if r.below(5) == 0 && n < 32 {
                b.declare(n, 1 << c, kind, sys);
                b.op(1, Op::InputAt { slot: n, component: c, at: At::Centroid });
            } else {
                b.input_of(n, c, kind, sys);
            }
            read.push(Some((n, c)));
        }
        if n == 7 {
            b.op(1, Op::System(SysValue::PrimitiveId));
            read.push(None);
        }
    }
    (b.finish().unwrap(), read)
}

/// What stands in each slot's components.
type Outputs = BTreeMap<(u32, u32), f32>;

/// The outputs at each Emit with its stream, or at the end.
fn vertices(s: &Shader) -> Vec<(u32, Outputs)> {
    opos_shader::check(s).unwrap();
    let (mut all, mut now, mut values) = (Vec::new(), BTreeMap::new(), BTreeMap::new());
    for i in &s.blocks[0] {
        match &i.op {
            Op::Const(_, bits) => _ = values.insert(i.first.0, f32::from_bits(*bits as u32)),
            Op::Output { slot, component, value } => _ = now.insert((*slot, *component), values[&value.0]),
            Op::Emit(stream) => all.push((u32::from(*stream), core::mem::take(&mut now))),
            _ => {}
        }
    }
    if s.stage != Stage::Geometry {
        all.push((0, now));
    }
    all
}

/// What the pixel shader reads, in the order it does.
fn reads(s: &Shader) -> Vec<(u32, u32)> {
    s.blocks[0].iter().filter_map(|i| if let Op::Input { slot, component } | Op::InputAt { slot, component, .. } = i.op { Some((slot, component)) } else { None }).collect()
}

#[test]
fn a_pixel_reads_what_the_register_held() {
    for seed in 1..=3000 {
        let mut r = Random(seed * 0x9E37_79B9);
        let stage = *r.one(&[Stage::Vertex, Stage::Geometry]);
        let (from, (to, wanted)) = (giver(&mut r, stage), taker(&mut r));
        // The number of the primitive in a register the pixel shader does not read.
        let free = (0..32).find(|n| !wanted.contains(&Some((*n, 0))) && from.outputs.get(*n as usize).is_some_and(|o| o.mask >> 2 & 1 != 0));
        let primitive = free.filter(|_| stage == Stage::Geometry).map(|n| n * 4 + 2);
        let stream = if stage == Stage::Geometry { r.below(4) as u8 } else { 0 };
        let mut entries = Vec::new();
        for _ in 0..r.below(6) {
            let of = if stage == Stage::Geometry { r.below(4) } else { 0 };
            let first = r.below(4) as u8;
            let from = (r.below(5) != 0).then_some(of * slot::STREAM + r.below(36));
            entries.push(OutEntry { stream: of as u8, from, first, count: 1 + r.below(4 - u32::from(first)) as u8, buffer: 0 });
        }
        let mut out = StreamOut { entries: entries.clone(), strides: [64, 0, 0, 0], drawn: Some(stream) };
        let records = r.below(2) == 0;
        let (new, pixel, stream) = if records {
            let (new, pixel) = link_out(&from, Some(&to), primitive, Some(&mut out));
            (new, pixel.unwrap(), u32::from(stream))
        } else {
            let (new, pixel) = link(&from, &to, primitive);
            (new, pixel, 0)
        };
        opos_shader::check(&pixel).unwrap();
        let base = stream * slot::STREAM;
        let (old, now) = (vertices(&from), vertices(&new));
        assert_eq!(old.len(), now.len());
        let taken = reads(&pixel);
        let expected: Vec<_> = wanted.iter().filter(|w| w.is_some() || primitive.is_some()).collect();
        assert_eq!(taken.len(), expected.len());
        // No more slots than it reads, and each input's kind as it was.
        assert!(pixel.inputs.iter().all(|io| io.mask != 0) && pixel.inputs.len() <= 37);
        for ((of, old), (_, now)) in old.iter().zip(&now).filter(|((of, _), _)| *of == stream) {
            for (want, (s, c)) in expected.iter().zip(&taken) {
                let place = want.map_or_else(|| (primitive.unwrap() / 4, 2), |(n, c)| (n, c));
                let io = pixel.inputs[*s as usize];
                if io.system == Some(Sys::Barycentric) {
                    assert!(new.outputs.get((base + s) as usize).is_none_or(|o| o.mask == 0));
                    continue;
                }
                let there = old.get(&(base + place.0, place.1)).copied().unwrap_or(0.0);
                assert_eq!(now.get(&(base + s, *c)), Some(&there), "seed {seed}: {want:?} of {of} at {s}.{c}");
                assert_eq!(io.kind, want.map_or(Interpolate::Flat, |(n, _)| to.inputs[n as usize].kind));
            }
            // The rasterizer is told what it was told.
            let told = |s: &Shader, values: &Outputs| -> Vec<(u32, f32)> {
                values.iter().filter(|((n, c), _)| s.outputs[*n as usize].mask >> c & 1 != 0).filter_map(|((n, _), v)| s.outputs[*n as usize].system.map(|sys| (sys as u32, *v))).filter(|(_, v)| *v != 0.0).collect()
            };
            let (mut a, mut b) = (told(&from, old), told(&new, now));
            a.sort_by(|a, b| a.partial_cmp(b).unwrap());
            b.sort_by(|a, b| a.partial_cmp(b).unwrap());
            assert_eq!(a, b, "seed {seed}");
        }
        if !records {
            assert!(new.outputs.len() <= 45);
            continue;
        }
        // What is recorded is what was, in every stream.
        for (old_entry, entry) in entries.iter().zip(&out.entries) {
            assert_eq!((entry.first, entry.count, entry.stream, entry.from.is_some()), (old_entry.first, old_entry.count, old_entry.stream, old_entry.from.is_some()));
            let (Some(a), Some(b)) = (old_entry.from, entry.from) else { continue };
            for ((_, old), (_, now)) in old.iter().zip(&now).filter(|((of, _), _)| *of == u32::from(entry.stream)) {
                for c in u32::from(entry.first)..u32::from(entry.first + entry.count) {
                    assert_eq!(now.get(&(b, c)).copied(), Some(old.get(&(a, c)).copied().unwrap_or(0.0)), "seed {seed}: {old_entry:?}");
                }
            }
        }
    }
}

/// One pixel shader for all vertex shaders: its pipeline finds its code again.
#[test]
fn a_pixel_shader_is_the_same_for_all() {
    let mut r = Random(9);
    let (to, _) = taker(&mut r);
    let first = link(&giver(&mut r, Stage::Vertex), &to, None).1;
    for _ in 0..20 {
        let from = giver(&mut r, Stage::Vertex);
        let (new, pixel) = link(&from, &to, None);
        assert_eq!(pixel, first);
        // Nothing is left to do for one that was linked.
        let again = link(&new, &pixel, None).1;
        assert_eq!(again, pixel);
    }
}

#[test]
fn stages_before_keep_their_slots() {
    let mut r = Random(4);
    let from = giver(&mut r, Stage::Vertex);
    // A geometry shader reads slots 0, 40 (which no vertex gives) and the position.
    let mut b = Builder::new(Stage::Geometry);
    b.shape(Shape::Geometry { input: Primitive::Point, output: Topology::Points, most: 1, instances: 1 });
    let point = b.i32(0);
    for (n, sys) in [(0, None), (31, None), (slot::POSITION, Some(Sys::Position))] {
        b.declare(n, 15, Interpolate::Flat, sys);
        b.op(1, Op::InputOf { vertex: point, slot: n, component: 3 });
    }
    let to = b.finish().unwrap();
    let (new, same) = link(&from, &to, None);
    assert_eq!(same, to);
    let (old, now) = (&vertices(&from)[0].1, &vertices(&new)[0].1);
    let slots: Vec<u32> = new.outputs.iter().enumerate().filter(|(_, o)| o.mask != 0).map(|(n, _)| n as u32).collect();
    assert_eq!(slots, [0, 31, slot::POSITION]);
    for n in slots {
        for c in 0..4 {
            assert_eq!(now[&(n, c)], old.get(&(n, c)).copied().unwrap_or(0.0));
        }
    }
    // The patch's constants: what the domain shader reads and the hull shader
    // never wrote is there, and nothing that the tessellator needs is lost.
    let mut b = Builder::new(Stage::Hull);
    b.shape(Shape::Patch { input: 3, output: 3, points: Vec::new() });
    let v = b.f32(2.0);
    b.output(slot::EDGES, 0, Some(Sys::EdgeFactor), v);
    let patch = b.finish().unwrap();
    let mut b = Builder::new(Stage::Domain);
    b.shape(Shape::Domain { domain: Domain::Triangle, count: 3, points: Vec::new() });
    b.input(5, 1, Interpolate::Flat);
    let domain = b.finish().unwrap();
    let new = link(&patch, &domain, None).0;
    let now = &vertices(&new)[0].1;
    assert_eq!((now[&(slot::EDGES, 0)], now[&(5, 1)], now.len()), (2.0, 0.0, 2));
    assert_eq!(new.outputs[slot::EDGES as usize].system, Some(Sys::EdgeFactor));
    // Without a pixel shader only the rasterizer is left.
    let (alone, none) = link_out(&from, None, None, None);
    assert!(none.is_none() && alone.outputs.iter().all(|o| o.system.is_some()));
}

/// Asked again, a pair is the same Arcs, and pixel shaders that read the same
/// share the stage before.
#[test]
fn pairs_are_found_again() {
    let gpu = Gpu::over(device()).unwrap();
    let mut r = Random(77);
    let from = Arc::new(giver(&mut r, Stage::Vertex));
    let reads = |r: &mut Random| {
        let mut b = Builder::new(Stage::Pixel);
        let v = b.input(3, 1, Interpolate::Smooth);
        let v = (0..r.below(9)).fold(v, |v, _| b.bin(opos_gputypes::shader::Bin::Mul, v, v));
        b.output(0, 0, None, v);
        Arc::new(b.finish().unwrap())
    };
    let (a, b) = (reads(&mut Random(1)), reads(&mut Random(5)));
    let s = &gpu.shaders;
    let ((from_a, to_a), (from_b, to_b)) = (s.link(&from, &a, None), s.link(&from, &b, None));
    assert!(Arc::ptr_eq(&from_a, &from_b) && !Arc::ptr_eq(&to_a, &to_b));
    let again = s.link(&from, &a, None);
    assert!(Arc::ptr_eq(&again.0, &from_a) && Arc::ptr_eq(&again.1, &to_a));
    // What is recorded is part of it.
    let entry = OutEntry { stream: 0, from: Some(slot::POSITION), first: 0, count: 4, buffer: 0 };
    let out = StreamOut { entries: std::vec![entry], strides: [16, 0, 0, 0], drawn: Some(0) };
    let recorded = s.link_out(&from, Some(&a), None, Some(&out));
    assert!(!Arc::ptr_eq(&recorded.from, &from_a) && Arc::ptr_eq(&recorded.to.unwrap(), &to_a));
    let place = recorded.out.unwrap().entries[0].from.unwrap() as usize;
    assert_eq!(recorded.from.outputs[place].system, Some(Sys::Position));
    // The layer takes them.
    let hold = s.link(&from, &from, None);
    assert!(Arc::ptr_eq(&hold.1, &from));
}

/// Direct3D 9's pair makes a pipeline.
#[test]
fn nine_is_joined_by_meaning() {
    let gpu = Gpu::over(device()).unwrap();
    let key = Key { bindings: Arc::new([]), zero: None, data: None, state: Arc::new([]) };
    let bound = |word| {
        let at = |class, first, count, to| Binding { class, space: 0, first, count, to };
        let constants = |first, word| at(Class::Constants, first, 1, Where::Address { word, bytes: 65536 });
        Key { bindings: Arc::new([constants(0, word), constants(1, word + 2), at(Class::View, 0, 16, Where::Table { word: 8, first: 0 }), at(Class::Sampler, 0, 16, Where::Table { word: 9, first: 0 })]), ..key.clone() }
    };
    let s = &gpu.shaders;
    let vertex = s.fixed_vertex(&Default::default(), &bound(0)).wait().unwrap();
    let pixel = s.fixed_pixel(&Default::default(), &bound(4)).wait().unwrap();
    let joined = s.link_nine(&vertex, &pixel).unwrap();
    assert!(Arc::ptr_eq(&joined, &s.link_nine(&vertex, &pixel).unwrap()));
    assert!(s.link_nine(&pixel, &vertex).is_none());
    opos_shader::check(&joined).unwrap();
    for (slot, io) in pixel.shader.inputs.iter().enumerate().filter(|(_, io)| io.system.is_none()) {
        assert_eq!(io.mask & !joined.outputs[slot].mask, 0);
    }
}
