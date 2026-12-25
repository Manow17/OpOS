//! Runs vertex, geometry, hull and domain shaders over the judge's vertices and
//! patches, and lists what they give as the judge streamed it out.

use super::record::Chunks;
use super::run::{Shared, Turn, word};
use opos_gputypes::Topology;
use opos_gputypes::front::{Facts, Front, Semantic, slot};
use opos_gputypes::shader::{Primitive, Shape, SysValue};
use opos_shader::check::SLOTS;
use opos_shader::run::{LANES, Lanes};
use std::sync::Arc;

/// A register's words, by slot and component.
type Record = Vec<u32>;

/// Records for one lane, of which the shader declares `slots` slots.
fn hand(to: &mut Vec<Lanes>, lane: usize, slots: usize, records: &[Record]) {
    to.resize((records.len() * slots * 4).max(to.len()), [0; LANES]);
    for (k, r) in records.iter().enumerate() {
        for (n, &w) in r[..slots.min(SLOTS) * 4].iter().enumerate() {
            to[k * slots * 4 + n][lane] = w;
        }
    }
}

/// The words a signature has of a record, in its order.
fn words<'a>(signature: impl IntoIterator<Item = &'a Semantic>, at: impl Fn(usize) -> u32) -> Vec<u32> {
    let mut all = Vec::new();
    for s in signature {
        all.extend((0..s.mask.count_ones() as usize).map(|k| at(s.slot as usize * 4 + usize::from(s.at) + k)));
    }
    all
}

/// Records with the words of `signature` one after the other, put into slots.
fn records(signature: &[Semantic], bytes: &[u8]) -> Vec<Record> {
    let size = signature.iter().map(|s| s.mask.count_ones() as usize).sum::<usize>();
    let count = if size == 0 { 0 } else { bytes.len() / 4 / size };
    let one = |n: usize| {
        let (mut out, mut next) = (vec![0; SLOTS * 4], n * size);
        for s in signature {
            for k in 0..s.mask.count_ones() as usize {
                if s.slot != u32::MAX {
                    out[s.slot as usize * 4 + usize::from(s.at) + k] = word(bytes, next);
                }
                next += 1;
            }
        }
        out
    };
    (0..count).map(one).collect()
}

/// The components of `value` that `s` takes, put into slots.
fn put(out: &mut Record, s: &Semantic, value: [u32; 4]) {
    for (k, c) in (0..4).filter(|c| s.mask >> c & 1 != 0).enumerate() {
        out[s.slot as usize * 4 + usize::from(s.at) + k] = value[c];
    }
}

/// Two instances of the 32 vertices.
pub fn vertex(front: Front, facts: &Facts, world: &Chunks, at: Shared, out: &mut Chunks) {
    let shader = Arc::new(front.shader);
    let mut made = Vec::new();
    for first in (0..64).step_by(LANES) {
        let mut t = Turn::of(LANES);
        for lane in 0..LANES {
            let (vertex, instance) = ((first + lane) % 32, (first + lane) / 32);
            t.system(SysValue::VertexId, lane, vertex as u32);
            t.system(SysValue::InstanceId, lane, instance as u32);
            let mut taken = vec![0; SLOTS * 4];
            for s in facts.inputs.iter().filter(|s| s.slot != u32::MAX) {
                let from = &world[&('i', if s.name == "P" { 32 } else { 33 })];
                put(&mut taken, s, core::array::from_fn(|c| word(from, 4 * vertex + c)));
            }
            hand(&mut t.inputs, lane, SLOTS, &[taken]);
        }
        t.run(&shader, at);
        for lane in 0..LANES {
            let given = t.given(lane);
            made.extend(words(&facts.outputs, |w| given[w]));
        }
    }
    out.insert(('s', 0), bytes(&made));
}

/// What the judge's vertex shader makes of the 32 vertices.
fn vertices(facts: &Facts, world: &Chunks) -> Vec<Record> {
    let one = |n: usize| {
        let mut out = vec![0; SLOTS * 4];
        for s in facts.inputs.iter().filter(|s| s.slot != u32::MAX) {
            let p: [f32; 4] = core::array::from_fn(|c| f32::from_bits(word(&world[&('i', 32)], 4 * n + c)));
            let value: [u32; 4] = match &s.name.to_uppercase()[..] {
                "SV_POSITION" => p.map(f32::to_bits),
                "A" => p.map(|v| (v * 0.5 + 1.0).to_bits()),
                "N" => core::array::from_fn(|c| word(&world[&('i', 33)], 4 * n + c)),
                name => panic!("{name} is not in struct V"),
            };
            put(&mut out, s, value);
        }
        out
    };
    (0..32).map(one).collect()
}

fn bytes(all: &[u32]) -> Vec<u8> {
    all.iter().flat_map(|w| w.to_le_bytes()).collect()
}

pub fn geometry(front: Front, facts: &Facts, world: &Chunks, at: Shared, out: &mut Chunks) {
    let Shape::Geometry { input, output, most, instances } = front.shader.shape else { panic!("a geometry shader has its shape") };
    let size = match input {
        Primitive::Point => 1,
        Primitive::Line => 2,
        Primitive::Triangle => 3,
        Primitive::LineAdjacent => 4,
        Primitive::TriangleAdjacent => 6,
        Primitive::Patch(n) => n.into(),
    };
    let shader = Arc::new(front.shader);
    let from = vertices(facts, world);
    let mut streams: [Vec<u32>; 4] = Default::default();
    let calls: Vec<(usize, u32)> = (0..32 / size).flat_map(|k| (0..instances).map(move |i| (k, i))).collect();
    for some in calls.chunks(LANES) {
        let mut t = Turn::of(some.len());
        for (lane, &(k, instance)) in some.iter().enumerate() {
            hand(&mut t.vertices, lane, shader.inputs.len(), &from[k * size..][..size]);
            t.system(SysValue::PrimitiveId, lane, k as u32);
            t.system(SysValue::InvocationId, lane, instance);
        }
        t.run(&shader, at);
        for listed in t.emitted.iter().take(some.len()) {
            let mut strips: [Vec<Vec<u32>>; 4] = Default::default();
            let mut made = 0;
            for (stream, vertex) in listed {
                let strip = &mut strips[*stream as usize];
                match vertex {
                    None => end(core::mem::take(strip), output, &mut streams[*stream as usize]),
                    Some(given) if made < most => {
                        made += 1;
                        let own = facts.outputs.iter().filter(|s| u32::from(s.stream) == *stream);
                        strip.push(words(own, |w| given[(stream * slot::STREAM * 4) as usize + w]));
                    }
                    Some(_) => {}
                }
            }
            for (strip, to) in strips.into_iter().zip(&mut streams) {
                end(strip, output, to);
            }
        }
    }
    for (n, s) in streams.iter().enumerate().filter(|(n, _)| facts.outputs.iter().any(|s| usize::from(s.stream) == *n)) {
        out.insert(('s', n as u8), bytes(s));
    }
}

/// A strip as a list.
fn end(strip: Vec<Vec<u32>>, kind: Topology, to: &mut Vec<u32>) {
    let size = match kind {
        Topology::Points => 1,
        Topology::LineStrip => 2,
        _ => 3,
    };
    for k in 0..(strip.len() + 1).saturating_sub(size) {
        let order = if size == 3 && k % 2 == 1 { [0, 2, 1] } else { [0, 1, 2] };
        order[..size].iter().for_each(|o| to.extend(&strip[k + o]));
    }
}

pub fn hull(front: Front, facts: &Facts, theirs: &Chunks, world: &Chunks, at: Shared, out: &mut Chunks) {
    let Shape::Hull { input, output, .. } = front.shader.shape else { panic!("a hull shader has its shape") };
    let (input, output) = (usize::from(input), usize::from(output));
    let (points, patch) = (Arc::new(front.shader), Arc::new(front.patch.expect("a hull shader's second part")));
    let Shape::Patch { points: whole, .. } = &patch.shape else { panic!("a patch's shader has its shape") };
    let from = vertices(facts, world);
    let (mut made, mut constants) = (Vec::new(), Vec::new());
    for k in 0..32 / input {
        let taken = &from[k * input..][..input];
        let mut all: Vec<Record> = Vec::new();
        for first in (0..output).step_by(LANES) {
            let count = (output - first).min(LANES);
            let mut t = Turn::of(count);
            for lane in 0..count {
                hand(&mut t.vertices, lane, points.inputs.len(), taken);
                t.system(SysValue::PrimitiveId, lane, k as u32);
                t.system(SysValue::InvocationId, lane, (first + lane) as u32);
            }
            t.run(&points, at);
            all.extend((0..count).map(|lane| t.given(lane)));
        }
        let mut t = Turn::of(1);
        hand(&mut t.vertices, 0, patch.inputs.len(), taken);
        hand(&mut t.points, 0, whole.len(), &all);
        t.system(SysValue::PrimitiveId, 0, k as u32);
        t.run(&patch, at);
        let given = t.given(0);
        let factor = |s: &&Semantic| s.name.to_uppercase() == "SV_TESSFACTOR";
        let goes = words(facts.patch.iter().filter(factor), |w| given[w]).iter().all(|&f| f32::from_bits(f) > 0.0);
        // Of one that is thrown away the judge has only that.
        assert_eq!(goes, word(&theirs[&('s', 2)], k) != 0, "whether patch {k} is drawn");
        let shown = |v: Vec<u32>| v.into_iter().map(move |w| if goes { w } else { 0 });
        all.iter().for_each(|r| made.extend(shown(words(&facts.outputs, |w| r[w]))));
        constants.extend(shown(words(&facts.patch, |w| given[w])));
    }
    out.insert(('s', 0), bytes(&made));
    out.insert(('s', 1), bytes(&constants));
}

pub fn domain(front: Front, facts: &Facts, theirs: &Chunks, at: Shared, out: &mut Chunks) {
    let shader = Arc::new(front.shader);
    let Shape::Domain { count, points: whole, .. } = &shader.shape else { panic!("a domain shader has its shape") };
    let count = usize::from(*count);
    let (points, constants) = (records(&facts.inputs, &theirs[&('i', 2)]), records(&facts.patch, &theirs[&('i', 3)]));
    let (places, patches) = (&theirs[&('i', 0)], &theirs[&('i', 1)]);
    let mut made = Vec::new();
    let all: Vec<usize> = (0..patches.len() / 4).collect();
    for some in all.chunks(LANES) {
        let mut t = Turn::of(some.len());
        for (lane, &n) in some.iter().enumerate() {
            let patch = word(patches, n);
            hand(&mut t.points, lane, whole.len(), &points[patch as usize * count..][..count]);
            hand(&mut t.inputs, lane, SLOTS, &constants[patch as usize..][..1]);
            t.system(SysValue::PrimitiveId, lane, patch);
            for (c, v) in [SysValue::DomainX, SysValue::DomainY, SysValue::DomainZ].into_iter().enumerate() {
                t.system(v, lane, word(places, 3 * n + c));
            }
        }
        t.run(&shader, at);
        for lane in 0..some.len() {
            let given = t.given(lane);
            made.extend(words(&facts.outputs, |w| given[w]));
        }
    }
    out.insert(('s', 0), bytes(&made));
}
