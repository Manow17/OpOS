//! Runs vertex, geometry, hull and domain shaders. The interpreter knows no
//! other vertices than a lane's own yet, and no more than 32 slots, so the
//! shader is rewritten first: all that it takes and gives lies in its scratch
//! memory, and what it emits is listed there.

use super::record::Chunks;
use super::run::{Shared, Turn, word};
use opos_gputypes::Topology;
use opos_gputypes::front::{Facts, Front, Semantic, slot};
use opos_gputypes::shader::{Bin, Inst, Op, Place, Primitive, Shader, Shape, Stage, SysValue, Type, Value};
use opos_shader::run::LANES;
use std::sync::Arc;

/// A register's words, by slot and component.
type Record = Vec<u32>;

/// Slots of a vertex that is taken in, and of one that is given.
const IN: u32 = 48;
const OUT: u32 = 4 * slot::STREAM;
const POINTS: u32 = 32;
/// Vertices and cuts a shader's call may give.
const LISTED: u32 = 256;

/// Where these lie behind the shader's own scratch, in bytes.
const TAKEN: u32 = 0;
const MADE: u32 = TAKEN + POINTS * IN * 16;
const NOW: u32 = MADE + POINTS * IN * 16;
const COUNT: u32 = NOW + OUT * 16;
const SYSTEM: u32 = COUNT + 16;
const LIST: u32 = SYSTEM + 16;
/// What it is, then the outputs.
const ENTRY: u32 = 16 + slot::STREAM * 16;
const ALL: u32 = LIST + LISTED * ENTRY;
const CUT: u32 = 16;

/// The words of `SYSTEM`.
fn own_system(v: SysValue) -> Option<u32> {
    [SysValue::InvocationId, SysValue::DomainX, SysValue::DomainY, SysValue::DomainZ].iter().position(|&s| s == v).map(|n| n as u32)
}

struct Rewriter {
    shader: Shader,
    own: u32,
    now: Vec<Inst>,
}

impl Rewriter {
    fn give(&mut self, t: Type, op: Op) -> Value {
        let first = Value(self.shader.values.len() as u32);
        self.shader.values.push(t);
        self.now.push(Inst { first, count: 1, op });
        first
    }

    fn number(&mut self, n: u32) -> Value {
        self.give(Type::I32, Op::Const(Type::I32, n.into()))
    }

    /// `v * by + plus`, behind the shader's own scratch.
    fn at(&mut self, v: Value, by: u32, plus: u32) -> Value {
        let (by, plus) = (self.number(by), self.number(self.own + plus));
        let v = self.give(Type::I32, Op::Binary(Bin::Mul, v, by));
        self.give(Type::I32, Op::Binary(Bin::Add, v, plus))
    }

    fn load(&mut self, at: Value) -> Value {
        self.give(Type::I32, Op::Load { from: Place::Scratch, at })
    }

    fn store(&mut self, at: Value, v: Value) {
        self.now.push(Inst { first: Value(0), count: 0, op: Op::Store { to: Place::Scratch, at, values: [v; 4], count: 1 } });
    }

    fn list(&mut self, what: u32, stream: Option<u8>) {
        let (count, one) = (self.number(self.own + COUNT), self.number(1));
        let n = self.load(count);
        let (head, what) = (self.at(n, ENTRY, LIST), self.number(what));
        self.store(head, what);
        let first = u32::from(stream.unwrap_or(0)) * slot::STREAM;
        for s in 0..stream.map_or(0, |_| slot::STREAM) {
            if self.shader.outputs.get((first + s) as usize).is_none_or(|o| o.mask == 0) {
                continue;
            }
            for c in 0..4 {
                let from = self.number(self.own + NOW + 16 * (first + s) + 4 * c);
                let v = self.load(from);
                let to = self.at(n, ENTRY, LIST + 16 + 16 * s + 4 * c);
                self.store(to, v);
            }
        }
        let next = self.give(Type::I32, Op::Binary(Bin::Add, n, one));
        self.store(count, next);
    }

    fn inst(&mut self, i: Inst) {
        let place = |slot: u32, component: u32| 16 * slot + 4 * component;
        match i.op {
            Op::InputOf { vertex: v, slot, component } => {
                let at = self.at(v, IN * 16, TAKEN + place(slot, component));
                self.now.push(Inst { op: Op::Load { from: Place::Scratch, at }, ..i });
            }
            Op::PointOf { point: v, slot, component } => {
                let at = self.at(v, IN * 16, MADE + place(slot, component));
                self.now.push(Inst { op: Op::Load { from: Place::Scratch, at }, ..i });
            }
            // A vertex shader's vertex, the constants of a domain shader's patch.
            Op::Input { slot, component } => {
                let at = self.number(self.own + TAKEN + place(slot, component));
                self.now.push(Inst { op: Op::Load { from: Place::Scratch, at }, ..i });
            }
            Op::System(v) if own_system(v).is_some() => {
                let at = self.number(self.own + SYSTEM + 4 * own_system(v).unwrap_or(0));
                self.now.push(Inst { op: Op::Load { from: Place::Scratch, at }, ..i });
            }
            Op::Output { slot, component, value } => {
                let at = self.number(self.own + NOW + place(slot, component));
                self.store(at, value);
            }
            Op::Emit(stream) => self.list(stream.into(), Some(stream)),
            Op::Cut(stream) => self.list(CUT + u32::from(stream), None),
            _ => self.now.push(i),
        }
    }
}

struct Plain {
    shader: Arc<Shader>,
    own: usize,
}

fn rewrite(shader: Shader) -> Plain {
    let own = shader.scratch.next_multiple_of(16);
    let mut r = Rewriter { shader, own, now: Vec::new() };
    for b in 0..r.shader.blocks.len() {
        for i in core::mem::take(&mut r.shader.blocks[b]) {
            r.inst(i);
        }
        r.shader.blocks[b] = core::mem::take(&mut r.now);
    }
    // Nothing that it still has needs its shape.
    let shader = Shader { stage: Stage::Vertex, shape: Shape::None, inputs: vec![], outputs: vec![], scratch: own + ALL, ..r.shader };
    Plain { shader: Arc::new(shader), own: own as usize }
}

/// Where `n` is in the scratch memory of a lane, in words.
fn scratch(p: &Plain, lane: usize, n: u32) -> usize {
    (lane * p.shader.scratch as usize + p.own + n as usize) / 4
}

impl Plain {
    fn turn(&self, live: usize) -> Turn {
        let mut t = Turn::new((1 << live) - 1);
        t.scratch = vec![0; self.shader.scratch as usize / 4 * LANES];
        t
    }

    fn system(&self, t: &mut Turn, lane: usize, v: SysValue, x: u32) {
        t.scratch[scratch(self, lane, SYSTEM) + own_system(v).expect("one of these") as usize] = x;
    }

    /// All slots a lane has given.
    fn given(&self, t: &Turn, lane: usize) -> Record {
        t.scratch[scratch(self, lane, NOW)..][..IN as usize * 4].to_vec()
    }

    fn points(&self, t: &mut Turn, lane: usize, area: u32, all: &[Record]) {
        for (k, r) in all.iter().enumerate() {
            let at = scratch(self, lane, area + k as u32 * IN * 16);
            t.scratch[at..][..r.len()].copy_from_slice(r);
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
        let (mut out, mut next) = (vec![0; IN as usize * 4], n * size);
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
    let p = rewrite(front.shader);
    let mut made = Vec::new();
    for first in (0..64).step_by(LANES) {
        let mut t = p.turn(LANES);
        for lane in 0..LANES {
            let (vertex, instance) = ((first + lane) % 32, (first + lane) / 32);
            t.system(SysValue::VertexId, lane, vertex as u32);
            t.system(SysValue::InstanceId, lane, instance as u32);
            let mut taken = vec![0; IN as usize * 4];
            for s in facts.inputs.iter().filter(|s| s.slot != u32::MAX) {
                let from = &world[&('i', if s.name == "P" { 32 } else { 33 })];
                put(&mut taken, s, core::array::from_fn(|c| word(from, 4 * vertex + c)));
            }
            p.points(&mut t, lane, TAKEN, &[taken]);
        }
        t.run(&p.shader, at);
        for lane in 0..LANES {
            let given = p.given(&t, lane);
            made.extend(words(&facts.outputs, |w| given[w]));
        }
    }
    out.insert(('s', 0), bytes(&made));
}

/// What the judge's vertex shader makes of the 32 vertices.
fn vertices(facts: &Facts, world: &Chunks) -> Vec<Record> {
    let one = |n: usize| {
        let mut out = vec![0; IN as usize * 4];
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
    let p = rewrite(front.shader);
    let from = vertices(facts, world);
    let mut streams: [Vec<u32>; 4] = Default::default();
    let calls: Vec<(usize, u32)> = (0..32 / size).flat_map(|k| (0..instances).map(move |i| (k, i))).collect();
    for some in calls.chunks(LANES) {
        let mut t = p.turn(some.len());
        for (lane, &(k, instance)) in some.iter().enumerate() {
            p.points(&mut t, lane, TAKEN, &from[k * size..][..size]);
            t.system(SysValue::PrimitiveId, lane, k as u32);
            p.system(&mut t, lane, SysValue::InvocationId, instance);
        }
        t.run(&p.shader, at);
        for lane in 0..some.len() {
            let listed = t.scratch[scratch(&p, lane, COUNT)];
            assert!(listed <= LISTED);
            let mut strips: [Vec<Vec<u32>>; 4] = Default::default();
            let mut made = 0;
            for n in 0..listed {
                let at = scratch(&p, lane, LIST + n * ENTRY);
                let what = t.scratch[at];
                if what >= CUT {
                    let stream = (what - CUT) as usize;
                    end(core::mem::take(&mut strips[stream]), output, &mut streams[stream]);
                } else if made < most {
                    made += 1;
                    let own = facts.outputs.iter().filter(|s| u32::from(s.stream) == what);
                    strips[what as usize].push(words(own, |w| t.scratch[at + 4 + w % (4 * slot::STREAM as usize)]));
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
    let (points, patch) = (rewrite(front.shader), rewrite(front.patch.expect("a hull shader's second part")));
    let from = vertices(facts, world);
    let (mut made, mut constants) = (Vec::new(), Vec::new());
    for k in 0..32 / input {
        let taken = &from[k * input..][..input];
        let mut all: Vec<Record> = Vec::new();
        for first in (0..output).step_by(LANES) {
            let count = (output - first).min(LANES);
            let mut t = points.turn(count);
            for lane in 0..count {
                points.points(&mut t, lane, TAKEN, taken);
                t.system(SysValue::PrimitiveId, lane, k as u32);
                points.system(&mut t, lane, SysValue::InvocationId, (first + lane) as u32);
            }
            t.run(&points.shader, at);
            all.extend((0..count).map(|lane| points.given(&t, lane)));
        }
        let mut t = patch.turn(1);
        patch.points(&mut t, 0, TAKEN, taken);
        patch.points(&mut t, 0, MADE, &all);
        t.system(SysValue::PrimitiveId, 0, k as u32);
        t.run(&patch.shader, at);
        let given = patch.given(&t, 0);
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
    let Shape::Domain { count, .. } = front.shader.shape else { panic!("a domain shader has its shape") };
    let count = usize::from(count);
    let p = rewrite(front.shader);
    let (points, constants) = (records(&facts.inputs, &theirs[&('i', 2)]), records(&facts.patch, &theirs[&('i', 3)]));
    let (places, patches) = (&theirs[&('i', 0)], &theirs[&('i', 1)]);
    let mut made = Vec::new();
    let all: Vec<usize> = (0..patches.len() / 4).collect();
    for some in all.chunks(LANES) {
        let mut t = p.turn(some.len());
        for (lane, &n) in some.iter().enumerate() {
            let patch = word(patches, n);
            p.points(&mut t, lane, MADE, &points[patch as usize * count..][..count]);
            p.points(&mut t, lane, TAKEN, &constants[patch as usize..][..1]);
            t.system(SysValue::PrimitiveId, lane, patch);
            for (c, v) in [SysValue::DomainX, SysValue::DomainY, SysValue::DomainZ].into_iter().enumerate() {
                p.system(&mut t, lane, v, word(places, 3 * n + c));
            }
        }
        t.run(&p.shader, at);
        for lane in 0..some.len() {
            let given = p.given(&t, lane);
            made.extend(words(&facts.outputs, |w| given[w]));
        }
    }
    out.insert(('s', 0), bytes(&made));
}
