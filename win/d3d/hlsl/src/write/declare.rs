//! What a shader declares before its instructions, in the order of Microsoft's
//! compiler.

use super::emit::{Emit, is_one};
use super::ins::{Arg, Base, Ins, To};
use super::place::Places;
use super::reflect::input;
use super::signature::has_precision;
use super::select::{dimension, returns, shared_stride};
use crate::Unit;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::vec;
use alloc::vec::Vec;
use opos_dxbc::{Code, Declare, Dimension, File, Given, Index, Inst, Interpolation, Name, Opcode, Operand, Range, Select, Token, flags, storage};
use opos_gputypes::Topology;
use opos_gputypes::front::{Class, Kind, Resource, Semantic, needs};
use opos_shader::{Domain, Interpolate, Partition, Primitive, Shader, Shape, Stage, TessOutput};

/// Instructions that ran through all, and where their temporaries are. A hull
/// shader has two of these.
pub struct Phase<'a> {
    pub shader: &'a Shader,
    pub code: Vec<Ins>,
    pub places: Places,
}

/// Registers that instructions name.
#[derive(Default)]
struct Named {
    /// Components read of registers that others fill.
    read: BTreeMap<(File, u32), u8>,
    written: BTreeSet<File>,
    /// Constant buffers whose rows are taken by index.
    open: BTreeSet<u32>,
}

impl Named {
    fn of(code: &[Ins]) -> Named {
        let mut n = Named::default();
        for i in code {
            for a in &i.from {
                match a {
                    Arg::Each(all) | Arg::Four(all) => all.iter().for_each(|s| n.source(&s.base)),
                    Arg::One(s) => n.source(&s.base),
                    Arg::Whole(_) | Arg::Channel(..) => {}
                }
            }
            for t in &i.to {
                if let To::Reg(r, _) = t {
                    n.written.insert(r.file);
                }
            }
        }
        n
    }

    fn source(&mut self, b: &Base) {
        let Base::Reg(r, c) = b else { return };
        let last = r.index().last();
        if r.file == File::ConstantBuffer && last.is_some_and(|a| a.plus.is_some()) {
            self.open.insert(r.index()[0].base);
        }
        *self.read.entry((r.file, last.map_or(0, |a| a.base))).or_default() |= 1 << c;
    }

    fn mask(&self, f: File) -> Option<u8> {
        self.read.get(&(f, 0)).copied()
    }

    fn any(&self, f: File) -> bool {
        self.read.keys().any(|k| k.0 == f)
    }
}

/// The register's meaning for the hardware; what it only makes itself is `Made`.
fn given(s: &Semantic) -> Given {
    use Name::*;
    let name = match s.system {
        11 => [QuadU0Edge, QuadV0Edge, QuadU1Edge, QuadV1Edge][s.index as usize & 3],
        12 => [QuadUInside, QuadVInside][s.index as usize & 1],
        13 => [TriUEdge, TriVEdge, TriWEdge, TriWEdge][s.index as usize & 3],
        14 => TriInside,
        15 => LineDetail,
        16 => LineDensity,
        n @ 1..=10 => Name::ALL[n as usize],
        _ => return Given::Plain,
    };
    if matches!(name, VertexId | PrimitiveId | InstanceId | IsFrontFace | SampleIndex) { Given::Made(name) } else { Given::Read(name) }
}

fn interpolation(i: Interpolate) -> Interpolation {
    match i {
        Interpolate::Flat => Interpolation::Constant,
        Interpolate::Smooth => Interpolation::Linear,
        Interpolate::Linear => Interpolation::LinearNoPerspective,
        Interpolate::Centroid => Interpolation::LinearCentroid,
        Interpolate::LinearCentroid => Interpolation::LinearNoPerspectiveCentroid,
        Interpolate::Sample => Interpolation::LinearSample,
        Interpolate::LinearSample => Interpolation::LinearNoPerspectiveSample,
    }
}

/// How many vertices a geometry shader sees of a primitive.
fn vertices(p: Primitive) -> u32 {
    match p {
        Primitive::Point => 1,
        Primitive::Line => 2,
        Primitive::Triangle => 3,
        Primitive::LineAdjacent => 4,
        Primitive::TriangleAdjacent => 6,
        Primitive::Patch(n) => n.into(),
    }
}

fn domain(d: Domain) -> u32 {
    match d {
        Domain::Line => 1,
        Domain::Triangle => 2,
        Domain::Quad => 3,
    }
}

struct Writing<'a> {
    unit: &'a Unit,
    out: Vec<Token>,
}

impl Writing<'_> {
    fn declare(&mut self, d: Declare) {
        self.out.push(Token::Declare(d));
    }

    fn op(&mut self, op: Opcode) {
        self.out.push(Token::Do(Inst::new(op, Vec::new())));
    }

    fn new(&self) -> bool {
        self.unit.facts.model == [5, 1]
    }

    fn range(&self, id: usize, r: &Resource) -> Range {
        if self.new() {
            Range { id: id as u32, low: r.first, high: if r.count == u32::MAX { u32::MAX } else { r.first + (r.count.max(1) - 1) }, space: r.space }
        } else {
            Range::one(r.first)
        }
    }

    /// Constant buffers, samplers, views, in this order.
    fn resources(&mut self, open: &BTreeSet<u32>) {
        let unit = self.unit;
        for class in [Class::Constants, Class::Sampler, Class::View, Class::Access] {
            let all = unit.facts.resources.iter().zip(&unit.names).filter(|r| r.0.class == class);
            for (id, (r, named)) in all.enumerate() {
                let count = if self.new() { 1 } else { r.count.clamp(1, 128) };
                for n in 0..count {
                    let mut range = self.range(id, r);
                    if !self.new() {
                        range = Range::one(r.first + n);
                    }
                    let mut flags = 0;
                    if class == Class::Access {
                        flags |= if unit.facts.needs & needs::ORDERED != 0 { storage::ORDERED } else { 0 };
                        // The counter of one that is appended to goes without saying.
                        flags |= if r.counter && !matches!(named.kind, input::APPEND | input::CONSUME) { storage::COUNTER } else { 0 };
                    }
                    let (kind, returns) = (dimension(&r.kind), returns(unit, r));
                    self.declare(match (class, r.kind) {
                        (_, Kind::Constants { bytes }) => Declare::ConstantBuffer { range, size: bytes.div_ceil(16), dynamic: open.contains(&range.id) },
                        (_, Kind::Sampler { compare }) => Declare::Sampler { range, mode: compare.into() },
                        (Class::Access, Kind::Raw) => Declare::StorageRaw { range, flags },
                        (Class::Access, Kind::Structured { stride }) => Declare::StorageStructured { range, stride, flags },
                        (Class::Access, _) => Declare::Storage { range, dimension: kind, returns, flags },
                        (_, Kind::Raw) => Declare::ResourceRaw(range),
                        (_, Kind::Structured { stride }) => Declare::ResourceStructured { range, stride },
                        _ => {
                            let many = matches!(kind, Dimension::Texture2DMs | Dimension::Texture2DMsArray);
                            // The names' "no number" is all ones.
                            let samples = if many && named.samples <= 32 { named.samples as u8 } else { 0 };
                            Declare::Resource { range, dimension: kind, samples, returns }
                        }
                    });
                }
            }
        }
    }

    /// Registers of `file` that a signature lists and somebody reads; `points`:
    /// how many of each there are.
    fn inputs(&mut self, n: &Named, file: File, all: &[Semantic], points: Option<u32>, shader: &Shader) {
        let pixel = shader.stage == Stage::Pixel;
        let hull = shader.stage == Stage::Hull || shader.stage == Stage::Domain && file == File::InputControlPoint;
        for s in all.iter().filter(|s| s.register != u32::MAX) {
            let mask = s.mask & n.read.get(&(file, s.register)).copied().unwrap_or(0);
            if mask == 0 {
                continue;
            }
            let index = points.into_iter().chain([s.register]).map(Index::at).collect();
            let how = pixel.then(|| match (s.slot, s.system) {
                (u32::MAX, 1) => Interpolation::LinearNoPerspective,
                (u32::MAX, _) => Interpolation::Constant,
                (slot, _) => interpolation(shader.inputs.get(slot as usize).map_or(Interpolate::Flat, |i| i.kind)),
            });
            self.declare(Declare::Input { register: Operand::new(file, Select::Mask(mask), index), interpolation: how, given: if hull { Given::Plain } else { given(s) } });
        }
    }

    /// What comes from the hardware and is in no signature.
    fn special(&mut self, n: &Named) {
        for file in [File::OutputControlPointId, File::PrimitiveId, File::GsInstanceId, File::InputCoverage, File::InnerCoverage, File::DomainPoint, File::ThreadIndexInGroup, File::ThreadGroupId, File::ThreadIdInGroup, File::ThreadId] {
            let Some(mask) = n.mask(file) else { continue };
            let select = match file {
                File::InputCoverage | File::InnerCoverage => Select::One,
                File::DomainPoint | File::ThreadGroupId | File::ThreadIdInGroup | File::ThreadId => Select::Mask(mask),
                _ => Select::None,
            };
            self.declare(Declare::Input { register: Operand::new(file, select, Vec::new()), interpolation: None, given: Given::Plain });
        }
    }

    fn outputs(&mut self, all: &[Semantic], shader: &Shader, stream: u32, patch: bool) {
        let pixel = shader.stage == Stage::Pixel;
        let plain = pixel || shader.stage == Stage::Hull && !patch;
        for s in all.iter().filter(|s| u32::from(s.stream) == stream) {
            if s.register != u32::MAX {
                let register = Operand::new(File::Output, Select::Mask(s.mask), vec![Index::at(s.register)]);
                self.declare(Declare::Output { register, given: if plain { Given::Plain } else { given(s) } });
            }
        }
    }

    /// Registers of a pixel shader's outputs that have no number.
    fn alone(&mut self, n: &Named) {
        for &file in n.written.iter().filter(|f| is_one(**f)) {
            let select = if file == File::OutputCoverage { Select::None } else { Select::One };
            self.declare(Declare::Output { register: Operand::new(file, select, Vec::new()), given: Given::Plain });
        }
    }

    fn temps(&mut self, p: &Phase) {
        if p.places.count > 0 {
            self.declare(Declare::Temps(p.places.count));
        }
        if p.shader.scratch > 0 {
            self.declare(Declare::IndexableTemp { register: 0, size: p.shader.scratch.div_ceil(16), components: 4 });
        }
    }

    fn body(&mut self, p: &Phase) {
        let emit = Emit { places: &p.places };
        self.out.extend(p.code.iter().map(|i| Token::Do(emit.inst(i))));
        if p.code.last().is_none_or(|i| i.op != Opcode::Ret) {
            self.op(Opcode::Ret);
        }
    }

    fn geometry(&mut self, p: &Phase) {
        let Shape::Geometry { input, output, most, instances } = p.shader.shape else { return };
        let outputs = &self.unit.facts.outputs;
        let new = self.unit.facts.model[0] >= 5;
        if instances > 1 {
            self.declare(Declare::GsInstances(instances));
        }
        self.declare(Declare::GsInput(match input {
            Primitive::Point => 1,
            Primitive::Line => 2,
            Primitive::Triangle => 3,
            Primitive::LineAdjacent => 6,
            Primitive::TriangleAdjacent => 7,
            Primitive::Patch(n) => u32::from(n) + 7,
        }));
        let topology = match output {
            Topology::Points => 1,
            Topology::LineStrip | Topology::Lines => 3,
            _ => 5,
        };
        let streams = outputs.iter().map(|s| u32::from(s.stream)).max().unwrap_or(0);
        for stream in 0..=streams {
            if new {
                self.declare(Declare::Stream(Operand::new(File::Stream, Select::None, vec![Index::at(stream)])));
            }
            if new || stream == 0 {
                self.declare(Declare::GsOutput(topology));
            }
            self.outputs(outputs, p.shader, stream, false);
        }
        self.declare(Declare::MostVertices(most));
    }

    fn tessellation(&mut self, p: &Phase) {
        match p.shader.shape {
            Shape::Hull { input, output, tess } => {
                self.op(Opcode::HsDecls);
                self.declare(Declare::InputPoints(input.into()));
                self.declare(Declare::OutputPoints(output.into()));
                self.declare(Declare::Domain(domain(tess.domain)));
                self.declare(Declare::Partitioning(match tess.partition {
                    Partition::Whole => 1,
                    Partition::Pow2 => 2,
                    Partition::Odd => 3,
                    Partition::Even => 4,
                }));
                self.declare(Declare::TessellatorOutput(match tess.output {
                    TessOutput::Point => 1,
                    TessOutput::Line => 2,
                    TessOutput::Clockwise => 3,
                    TessOutput::CounterClockwise => 4,
                }));
                if tess.most != 64.0 {
                    self.declare(Declare::GreatestFactor(tess.most.to_bits()));
                }
            }
            Shape::Domain { domain: d, count, .. } => {
                self.declare(Declare::InputPoints(if self.unit.facts.inputs.is_empty() { 0 } else { count.into() }));
                self.declare(Declare::Domain(domain(d)));
            }
            _ => {}
        }
    }

    fn phase(&mut self, p: &Phase, patch: bool) {
        let facts = &self.unit.facts;
        let n = Named::of(&p.code);
        self.special(&n);
        match &p.shader.shape {
            Shape::Hull { input, .. } => self.inputs(&n, File::Input, &facts.inputs, Some((*input).into()), p.shader),
            Shape::Patch { input, output, .. } => {
                self.inputs(&n, File::InputControlPoint, &facts.inputs, Some((*input).into()), p.shader);
                self.inputs(&n, File::OutputControlPoint, &facts.outputs, Some((*output).into()), p.shader);
            }
            Shape::Domain { count, .. } => {
                self.inputs(&n, File::PatchConstant, &facts.patch, None, p.shader);
                self.inputs(&n, File::InputControlPoint, &facts.inputs, Some((*count).into()), p.shader);
            }
            Shape::Geometry { input, .. } => self.inputs(&n, File::Input, &facts.inputs, Some(vertices(*input)), p.shader),
            Shape::None => self.inputs(&n, File::Input, &facts.inputs, None, p.shader),
        }
        if p.shader.stage == Stage::Geometry {
            self.temps(p);
            self.geometry(p);
        } else {
            self.outputs(if patch { &facts.patch } else { &facts.outputs }, p.shader, 0, patch);
            self.alone(&n);
            self.temps(p);
        }
        if p.shader.stage == Stage::Compute {
            if p.shader.shared > 0 {
                self.declare(match shared_stride(p.shader, (facts.model[0], facts.model[1])) {
                    None => Declare::SharedRaw { register: 0, bytes: p.shader.shared },
                    Some(stride) => Declare::SharedStructured { register: 0, stride, count: p.shader.shared.div_ceil(stride) },
                });
            }
            self.declare(Declare::Group(p.shader.group));
        }
        self.body(p);
    }
}

/// Bits of `dcl_globalFlags`.
fn global(unit: &Unit, phases: &[Phase]) -> u32 {
    let ops = || phases.iter().flat_map(|p| &p.code);
    let facts = &unit.facts;
    let doubles = ops().any(Ins::reads_doubles) || ops().any(Ins::is_double);
    let more = ops().any(|i| (Opcode::DDiv as u16..=Opcode::UtoD as u16).contains(&(i.op as u16)) && i.op != Opcode::Msad);
    let all = [(doubles, flags::DOUBLES), (facts.needs & needs::EARLY != 0, flags::EARLY_DEPTH), (has_precision(unit), flags::MINIMUM_PRECISION), (more, flags::MORE_DOUBLES)];
    all.iter().filter(|f| f.0).fold(0, |bits, f| bits | f.1)
}

/// The whole shader: declarations and instructions.
pub fn code(unit: &Unit, phases: &[Phase]) -> Code {
    let facts = &unit.facts;
    let mut w = Writing { unit, out: Vec::new() };
    let named: Vec<Named> = phases.iter().map(|p| Named::of(&p.code)).collect();
    w.tessellation(&phases[0]);
    w.declare(Declare::Flags(global(unit, phases)));
    if named.iter().any(|n| n.any(File::ImmediateConstantBuffer)) {
        let mut words = unit.data.clone();
        words.resize(words.len().next_multiple_of(4), 0);
        w.out.push(Token::Constants(words));
    }
    w.resources(&named.iter().flat_map(|n| n.open.iter().copied()).collect());
    for (n, p) in phases.iter().enumerate() {
        if facts.stage == Stage::Hull {
            w.op(if n == 0 { Opcode::HsControlPointPhase } else { Opcode::HsForkPhase });
        }
        w.phase(p, n > 0);
    }
    Code { stage: facts.stage, major: facts.model[0], minor: facts.model[1], tokens: w.out }
}
