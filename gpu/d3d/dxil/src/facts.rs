//! What a module's metadata says of its shader: the entry point, the
//! signatures, the resources, what else the stage needs to know.

use crate::module::{Constant, Function, Inst, Kind, Meta, MetaId, Module, Step};
use crate::op;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use opos_gputypes::front::{self, Class, Facts, Number, Refused, Resource, Semantic, limit, needs, slot};
use opos_gputypes::shader::{Domain, Partition, Primitive, Shape, Stage, Sys, Tess, TessOutput};
use opos_gputypes::{Dimension, Topology};

type Result<T> = core::result::Result<T, Refused>;
const BAD: Refused = Refused::Broken("the shader's metadata is wrong");

/// `SemanticKind`, as the specification's table numbers it.
pub mod semantic {
    pub const VERTEX_ID: u8 = 1;
    pub const INSTANCE_ID: u8 = 2;
    pub const POSITION: u8 = 3;
    pub const LAYER: u8 = 4;
    pub const VIEWPORT: u8 = 5;
    pub const CLIP: u8 = 6;
    pub const CULL: u8 = 7;
    pub const PRIMITIVE_ID: u8 = 10;
    pub const SAMPLE_INDEX: u8 = 12;
    pub const FRONT_FACE: u8 = 13;
    pub const COVERAGE: u8 = 14;
    pub const INNER_COVERAGE: u8 = 15;
    pub const TARGET: u8 = 16;
    pub const DEPTH: u8 = 17;
    pub const DEPTH_LESS: u8 = 18;
    pub const DEPTH_MORE: u8 = 19;
    pub const STENCIL: u8 = 20;
    pub const EDGES: u8 = 25;
    pub const INSIDE: u8 = 26;
    pub const BARYCENTRIC: u8 = 28;
    pub const SHADING_RATE: u8 = 29;
    pub const CULL_PRIMITIVE: u8 = 30;
}

/// The kinds of resource, as records and handles number them.
pub mod resource {
    pub const TEXTURE_1D: u8 = 1;
    pub const TEXTURE_2D: u8 = 2;
    pub const TEXTURE_2D_MS: u8 = 3;
    pub const TEXTURE_3D: u8 = 4;
    pub const CUBE: u8 = 5;
    pub const TEXTURE_1D_ARRAY: u8 = 6;
    pub const TEXTURE_2D_ARRAY: u8 = 7;
    pub const TEXTURE_2D_MS_ARRAY: u8 = 8;
    pub const CUBE_ARRAY: u8 = 9;
    pub const TYPED: u8 = 10;
    pub const RAW: u8 = 11;
    pub const STRUCTURED: u8 = 12;
    pub const CONSTANTS: u8 = 13;
    pub const SAMPLER: u8 = 14;
    pub const TEXTURE_BUFFER: u8 = 15;
}

/// The four lists of resources, in the order of the metadata.
pub const CLASSES: [Class; 4] = [Class::View, Class::Access, Class::Constants, Class::Sampler];

/// One element of a signature.
#[derive(Clone, PartialEq, Debug)]
pub struct Element {
    pub id: u32,
    pub name: String,
    pub component: u8, // `ComponentType`
    pub kind: u8,
    pub indices: Vec<u32>, // of each row
    pub interpolation: u8,
    pub rows: u32,
    pub columns: u32,
    pub row: Option<u32>, // no register: a system value of its own
    pub column: u32,
    pub stream: u8,
    /// Where it begins among the clip or cull distances.
    pub first: u32,
    pub used: Vec<u8>, // of each row, its columns
}

impl Element {
    /// The slot and component of the form; none: a system value.
    pub fn place(&self, row: u32, column: u32) -> Option<(u32, u32)> {
        use semantic::*;
        let stream = slot::STREAM * u32::from(self.stream);
        let distance = self.first + row * self.columns + column;
        let (slot, component) = match self.kind {
            POSITION => (slot::POSITION, column),
            LAYER => (slot::LAYER, 0),
            VIEWPORT => (slot::VIEWPORT, 0),
            CLIP => (slot::CLIP + distance / 4, distance % 4),
            CULL => (slot::CULL + distance / 4, distance % 4),
            EDGES => (slot::EDGES, row),
            INSIDE => (slot::INSIDE, row),
            BARYCENTRIC if matches!(self.interpolation, 4 | 5 | 7) => (slot::BARYCENTRIC_LINEAR, column),
            BARYCENTRIC => (slot::BARYCENTRIC, column),
            DEPTH | DEPTH_LESS | DEPTH_MORE => (8, 0),
            COVERAGE => (9, 0),
            STENCIL => (10, 0),
            _ => (self.row? + row, self.column + column),
        };
        Some((stream + slot, component))
    }

    pub fn system(&self) -> Option<Sys> {
        use semantic::*;
        Some(match self.kind {
            POSITION => Sys::Position,
            LAYER => Sys::Layer,
            VIEWPORT => Sys::ViewportIndex,
            CLIP => Sys::ClipDistance,
            CULL => Sys::CullDistance,
            EDGES => Sys::EdgeFactor,
            INSIDE => Sys::InsideFactor,
            BARYCENTRIC => Sys::Barycentric,
            _ => return None,
        })
    }

    /// D3D_NAME's number.
    fn name_number(&self, domain: Option<Domain>) -> u32 {
        use semantic::*;
        let factor = |quad, triangle, line| match domain {
            Some(Domain::Quad) | None => quad,
            Some(Domain::Triangle) => triangle,
            Some(Domain::Line) => line,
        };
        match self.kind {
            POSITION => 1,
            CLIP => 2,
            CULL => 3,
            LAYER => 4,
            VIEWPORT => 5,
            VERTEX_ID => 6,
            PRIMITIVE_ID => 7,
            INSTANCE_ID => 8,
            FRONT_FACE => 9,
            SAMPLE_INDEX => 10,
            EDGES => factor(11, 13, 15),
            INSIDE => factor(12, 14, 12),
            BARYCENTRIC => 23,
            SHADING_RATE => 24,
            CULL_PRIMITIVE => 25,
            TARGET => 64,
            DEPTH => 65,
            COVERAGE => 66,
            DEPTH_MORE => 67,
            DEPTH_LESS => 68,
            STENCIL => 69,
            INNER_COVERAGE => 70,
            _ => 0,
        }
    }

    fn number(&self) -> Number {
        match number(self.component) {
            Number::Unorm | Number::Snorm => Number::Float,
            n => n,
        }
    }

    /// D3D_MIN_PRECISION's number.
    fn precision(&self) -> u8 {
        match self.component {
            2 => 4,
            3 => 5,
            8 => 1,
            _ => 0,
        }
    }

    /// Whether the stage reads it as a system value and not from a slot.
    fn hidden(&self, stage: Stage, input: bool) -> bool {
        use semantic::*;
        input
            && match stage {
                Stage::Vertex => matches!(self.kind, VERTEX_ID | INSTANCE_ID),
                Stage::Pixel => matches!(self.kind, POSITION | PRIMITIVE_ID | SAMPLE_INDEX | FRONT_FACE | COVERAGE | INNER_COVERAGE),
                _ => self.kind == PRIMITIVE_ID && self.row.is_none(),
            }
    }

    fn semantics(&self, stage: Stage, input: bool, domain: Option<Domain>, out: &mut Vec<Semantic>) {
        for row in 0..self.rows {
            let place = if self.hidden(stage, input) { None } else { self.place(row, 0) };
            let shift = if self.row.is_some() { self.column } else { 0 };
            out.push(Semantic {
                name: self.name.clone(),
                index: self.indices[row as usize],
                register: self.row.map_or(u32::MAX, |r| r + row),
                mask: ((1 << self.columns) - 1) << shift,
                used: self.used[row as usize] << shift,
                number: self.number(),
                system: self.name_number(domain),
                stream: self.stream,
                precision: self.precision(),
                slot: place.map_or(u32::MAX, |p| p.0),
                at: place.map_or(0, |p| p.1 as u8),
            });
        }
    }
}

fn number(component: u8) -> Number {
    match component {
        1 | 3 | 5 | 7 => Number::Uint,
        2 | 4 | 6 => Number::Sint,
        8 | 9 => Number::Float,
        10 => Number::Double,
        11 | 13 | 15 => Number::Snorm,
        12 | 14 | 16 => Number::Unorm,
        _ => Number::Unknown,
    }
}

/// A range of registers.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Range {
    pub space: u32,
    pub first: u32,
    pub count: u32,
    pub kind: u8,
    /// A structured buffer's stride, a constant buffer's bytes, a sampler's
    /// kind, of others the type of their components.
    pub about: u32,
}

/// What the translation needs beyond `Facts`.
pub struct Entry {
    pub facts: Facts,
    pub main: u32,          // a function
    pub patch: Option<u32>, // of a hull shader
    pub shape: Shape,
    pub patch_shape: Shape,
    pub inputs: Vec<Element>,
    pub outputs: Vec<Element>,
    pub constants: Vec<Element>, // of a patch
    pub ranges: [Vec<Range>; 4], // by CLASSES
    /// 16-bit values are 16 bits, not "at least 16".
    pub native: bool,
}

/// The metadata of a module, with every step checked.
struct Notes<'a>(&'a Module);

impl<'a> Notes<'a> {
    fn node(&self, at: Option<MetaId>) -> Result<&'a [Option<MetaId>]> {
        match at.map(|i| &self.0.meta[i as usize]) {
            None => Ok(&[]),
            Some(Meta::Node(parts)) => Ok(parts),
            _ => Err(BAD),
        }
    }

    fn number(&self, list: &[Option<MetaId>], i: usize) -> Result<u64> {
        match list.get(i).copied().flatten().map(|i| &self.0.meta[i as usize]) {
            Some(&Meta::Value(v)) => self.0.number(v, None).ok_or(BAD),
            _ => Err(BAD),
        }
    }

    fn small(&self, list: &[Option<MetaId>], i: usize) -> Result<u32> {
        self.number(list, i)?.try_into().map_err(|_| BAD)
    }

    fn function(&self, list: &[Option<MetaId>], i: usize) -> Result<u32> {
        match list.get(i).copied().flatten().map(|i| &self.0.meta[i as usize]) {
            Some(&Meta::Value(v)) => match self.0.values[v as usize].kind {
                Kind::Function(f) if self.0.functions[f as usize].body.is_some() => Ok(f),
                _ => Err(BAD),
            },
            _ => Err(BAD),
        }
    }

    /// Pairs of a tag and what belongs to it.
    fn tags(&self, at: Option<MetaId>) -> Result<Vec<(u32, &'a [Option<MetaId>])>> {
        self.node(at)?.chunks_exact(2).map(|p| Ok((self.small(p, 0)?, &p[1..]))).collect()
    }

    fn signature(&self, at: Option<MetaId>) -> Result<Vec<Element>> {
        let list = self.node(at)?;
        // 32 registers of four components, in four streams.
        if list.len() > 512 {
            return Err(BAD);
        }
        let mut elements = list.iter().map(|&e| self.element(self.node(e)?)).collect::<Result<Vec<_>>>()?;
        for kind in [semantic::CLIP, semantic::CULL] {
            // The n-th distance, in the order of their semantic indices.
            let mut order: Vec<usize> = (0..elements.len()).filter(|&i| elements[i].kind == kind).collect();
            order.sort_by_key(|&i| (elements[i].stream, elements[i].indices[0]));
            let mut next = (0, 0);
            for i in order {
                let e = &mut elements[i];
                if e.stream != next.0 {
                    next = (e.stream, 0);
                }
                e.first = next.1;
                next.1 += e.rows * e.columns;
                if next.1 > 8 {
                    return Err(BAD);
                }
            }
        }
        elements.sort_by_key(|e| e.id);
        if elements.windows(2).any(|w| w[0].id == w[1].id) { Err(BAD) } else { Ok(elements) }
    }

    fn element(&self, e: &[Option<MetaId>]) -> Result<Element> {
        let name = match e.get(1).copied().flatten().map(|i| &self.0.meta[i as usize]) {
            Some(Meta::Text(t)) => t.clone(),
            _ => return Err(BAD),
        };
        let byte = |i| -> Result<u8> { Ok(self.number(e, i)? as u8) };
        let indices = self.node(e.get(4).copied().flatten())?;
        let indices = (0..indices.len()).map(|i| self.small(indices, i)).collect::<Result<Vec<_>>>()?;
        let (rows, columns) = (self.small(e, 6)?, u32::from(byte(7)?));
        let (row, column) = (self.small(e, 8)?, byte(9)?);
        let row = Some(row).filter(|&r| r != u32::MAX);
        let column = if row.is_some() { u32::from(column) } else { 0 };
        let stream = self.tags(e.get(10).copied().flatten())?.iter().find(|t| t.0 == 0).map_or(Ok(0), |t| self.small(t.1, 0))?;
        let kind = byte(3)?;
        let most = match kind {
            semantic::EDGES => 4,
            semantic::INSIDE => 2,
            _ => 32,
        };
        let one = matches!(kind, semantic::EDGES | semantic::INSIDE | semantic::LAYER | semantic::VIEWPORT);
        let fits = (1..=most).contains(&rows) && (1..=4).contains(&columns) && column + columns <= 4 && row.unwrap_or(0).saturating_add(rows) <= 32;
        if !fits || indices.len() != rows as usize || stream > 3 || one && columns != 1 {
            return Err(BAD);
        }
        let used = vec![0; rows as usize];
        Ok(Element { id: self.small(e, 0)?, name, component: byte(2)?, kind, indices, interpolation: byte(5)?, rows, columns, row, column, stream: stream as u8, first: 0, used })
    }

    fn resources(&self, at: Option<MetaId>, all: &mut Vec<Resource>) -> Result<[Vec<Range>; 4]> {
        let mut ranges = [const { Vec::new() }; 4];
        let lists = self.node(at)?;
        for (c, &list) in lists.iter().enumerate().take(4) {
            for (i, &r) in self.node(list)?.iter().enumerate() {
                if all.len() == limit::RESOURCES {
                    return Err(Refused::Large("too many resources"));
                }
                let r = self.node(r)?;
                if self.small(r, 0)? as usize != i {
                    return Err(BAD);
                }
                let class = CLASSES[c];
                let tags = self.tags(r.get([8, 10, 7, 7][c]).copied().flatten())?;
                let tag = |t: u32| tags.iter().find(|x| x.0 == t).map_or(Ok(0), |x| self.small(x.1, 0));
                let element = if class == Class::Constants { 0 } else { tag(0)? as u8 };
                let (kind, about) = match class {
                    Class::View | Class::Access => {
                        let kind = self.small(r, 6)? as u8;
                        (kind, if kind == resource::STRUCTURED { tag(1)? } else { element.into() })
                    }
                    Class::Constants => (resource::CONSTANTS, self.small(r, 6)?),
                    Class::Sampler => (resource::SAMPLER, self.small(r, 6)?),
                };
                let range = Range { space: self.small(r, 3)?, first: self.small(r, 4)?, count: self.small(r, 5)?, kind, about };
                ranges[c].push(range);
                let counter = class == Class::Access && self.number(r, 8)? != 0;
                all.push(Resource { class, space: range.space, first: range.first, count: range.count, kind: kind_of(kind, about)?, number: number(element), counter });
            }
        }
        Ok(ranges)
    }
}

/// `about`: a structured buffer's stride, a constant buffer's bytes, a
/// sampler's kind.
fn kind_of(kind: u8, about: u32) -> Result<front::Kind> {
    use resource::*;
    let texture = |dimension, array, samples| front::Kind::Texture { dimension, array, samples };
    Ok(match kind {
        TEXTURE_1D => texture(Dimension::D1, false, false),
        TEXTURE_2D => texture(Dimension::D2, false, false),
        TEXTURE_2D_MS => texture(Dimension::D2, false, true),
        TEXTURE_3D => texture(Dimension::D3, false, false),
        CUBE => texture(Dimension::Cube, false, false),
        TEXTURE_1D_ARRAY => texture(Dimension::D1, true, false),
        TEXTURE_2D_ARRAY => texture(Dimension::D2, true, false),
        TEXTURE_2D_MS_ARRAY => texture(Dimension::D2, true, true),
        CUBE_ARRAY => texture(Dimension::Cube, true, false),
        TYPED | TEXTURE_BUFFER => front::Kind::Buffer,
        RAW => front::Kind::Raw,
        STRUCTURED => front::Kind::Structured { stride: about },
        CONSTANTS => front::Kind::Constants { bytes: about },
        SAMPLER => front::Kind::Sampler { compare: about == 1 },
        16 => return Err(Refused::Unsupported("ray tracing")),
        17 | 18 => return Err(Refused::Unsupported("sampler feedback")),
        _ => return Err(BAD),
    })
}

/// What the shader's flags and attributes ask for.
fn wants(flags: u64, functions: &[Function], m: &Module) -> u32 {
    let mut all = 0;
    for (bits, need) in [
        (1 << 2 | 1 << 6, needs::DOUBLES),
        (1 << 3, needs::EARLY),
        (1 << 12, needs::TILED),
        (1 << 18, needs::ORDERED),
        (1 << 19, needs::WAVES),
        (1 << 20, needs::INT64),
        (1 << 22, needs::BARYCENTRICS),
        (1 << 27 | 1 << 28 | 1 << 32, needs::INT64_ATOMICS),
        (1 << 30 | 1 << 31, needs::HEAP),
    ] {
        if flags & bits != 0 {
            all |= need;
        }
    }
    let keeps = |f: &Function| {
        let list = (f.attributes as usize).checked_sub(1).and_then(|a| m.attributes.get(a));
        list.is_some_and(|l| l.iter().any(|(key, value)| key == "fp32-denorm-mode" && value == "preserve"))
    };
    if functions.iter().any(|f| f.body.is_some() && keeps(f)) {
        all |= needs::DENORMALS;
    }
    all
}

/// `kind` and `model` are those of the program's header.
pub fn read(m: &Module, kind: u32, model: [u8; 2]) -> Result<Entry> {
    let stage = match kind {
        0 => Stage::Pixel,
        1 => Stage::Vertex,
        2 => Stage::Geometry,
        3 => Stage::Hull,
        4 => Stage::Domain,
        5 => Stage::Compute,
        6..=12 => return Err(Refused::Unsupported("a library of shaders")),
        13 => return Err(Refused::Unsupported("a mesh shader")),
        14 => return Err(Refused::Unsupported("an amplification shader")),
        15 => return Err(Refused::Unsupported("a work graph")),
        _ => return Err(Refused::Broken("no such kind of shader")),
    };
    let notes = Notes(m);
    let &[entry] = m.list("dx.entryPoints") else { return Err(BAD) };
    let entry = notes.node(Some(entry))?;
    let part = |i: usize| entry.get(i).copied().flatten();
    let main = notes.function(entry, 0)?;
    let signatures = notes.node(part(2))?;
    let signature = |i: usize| notes.signature(signatures.get(i).copied().flatten());
    let (mut inputs, mut outputs, mut constants) = (signature(0)?, signature(1)?, signature(2)?);
    let mut resources = Vec::new();
    let ranges = notes.resources(part(3), &mut resources)?;

    let (mut flags, mut group, mut patch) = (0, [1; 3], None);
    let (mut shape, mut patch_shape, mut domain) = (Shape::None, Shape::None, None);
    for (tag, value) in notes.tags(part(4))? {
        let list = |i| notes.node(value[i]);
        match (tag, stage) {
            (0, _) => flags = notes.number(value, 0)?,
            (1, Stage::Geometry) => {
                let l = list(0)?;
                let input = match notes.small(l, 0)? {
                    1 => Primitive::Point,
                    2 => Primitive::Line,
                    3 => Primitive::Triangle,
                    6 => Primitive::LineAdjacent,
                    7 => Primitive::TriangleAdjacent,
                    n @ 8..40 => Primitive::Patch(n as u8 - 7),
                    _ => return Err(BAD),
                };
                let output = match notes.small(l, 3)? {
                    1 => Topology::Points,
                    3 => Topology::LineStrip,
                    5 => Topology::TriangleStrip,
                    _ => return Err(BAD),
                };
                shape = Shape::Geometry { input, output, most: notes.small(l, 1)?, instances: notes.small(l, 4)? };
            }
            (2, Stage::Domain) => {
                let l = list(0)?;
                let d = domain_of(notes.small(l, 0)?)?;
                domain = Some(d);
                shape = Shape::Domain { domain: d, count: notes.number(l, 1)? as u8, points: Vec::new() };
            }
            (3, Stage::Hull) => {
                let l = list(0)?;
                patch = Some(notes.function(l, 0)?);
                let (input, output) = (notes.number(l, 1)? as u8, notes.number(l, 2)? as u8);
                let d = domain_of(notes.small(l, 3)?)?;
                domain = Some(d);
                let partition = match notes.small(l, 4)? {
                    1 => Partition::Whole,
                    2 => Partition::Pow2,
                    3 => Partition::Odd,
                    4 => Partition::Even,
                    _ => return Err(BAD),
                };
                let out = match notes.small(l, 5)? {
                    1 => TessOutput::Point,
                    2 => TessOutput::Line,
                    3 => TessOutput::Clockwise,
                    4 => TessOutput::CounterClockwise,
                    _ => return Err(BAD),
                };
                let most = match l.get(6).copied().flatten().map(|i| &m.meta[i as usize]) {
                    Some(&Meta::Value(v)) => match m.values[v as usize].kind {
                        Kind::Constant(Constant::Float(bits)) => f32::from_bits(bits as u32),
                        Kind::Constant(Constant::Null) => 0.0,
                        _ => return Err(BAD),
                    },
                    _ => return Err(BAD),
                };
                // None said: the greatest there is.
                let most = if most == 0.0 { 64.0 } else { most };
                shape = Shape::Hull { input, output, tess: Tess { domain: d, partition, output: out, most } };
                patch_shape = Shape::Patch { input, output, points: Vec::new() };
            }
            (4, Stage::Compute) => {
                let l = list(0)?;
                group = [notes.small(l, 0)?, notes.small(l, 1)?, notes.small(l, 2)?];
            }
            _ => {}
        }
    }
    if matches!(stage, Stage::Geometry | Stage::Hull | Stage::Domain) && shape == Shape::None {
        return Err(BAD);
    }

    let mut needs = wants(flags, &m.functions, m);
    let body = |f: u32| m.functions[f as usize].body.iter().flat_map(|b| b.blocks.iter().flatten().map(move |s| (b, s)));
    let everything = (0..m.functions.len() as u32).flat_map(body);
    for (b, Step { inst, .. }) in everything {
        let Inst::Call { args, .. } = inst else { continue };
        let Some(number) = args.first().and_then(|&a| m.number(a, Some(b))) else { continue };
        let elements = match number as u32 {
            op::LOAD_INPUT | op::EVAL_SNAPPED | op::EVAL_SAMPLE | op::EVAL_CENTROID | op::AT_VERTEX => &mut inputs,
            op::STORE_OUTPUT => &mut outputs,
            op::STORE_PATCH | op::LOAD_PATCH => &mut constants,
            op::SAMPLE_INDEX => {
                needs |= needs::SAMPLE_RATE;
                continue;
            }
            _ => continue,
        };
        let arg = |i: usize| args.get(i).and_then(|&a| m.number(a, Some(b)));
        let Some(e) = arg(1).and_then(|id| elements.iter_mut().find(|e| u64::from(e.id) == id)) else { continue };
        let bit = arg(3).filter(|&c| c < 4).map_or(15, |c| 1 << c) & ((1 << e.columns) - 1);
        match arg(2).and_then(|r| e.used.get_mut(r as usize)) {
            Some(row) => *row |= bit,
            None => e.used.iter_mut().for_each(|row| *row |= bit),
        }
    }
    let before_raster = matches!(stage, Stage::Vertex | Stage::Domain);
    for e in &outputs {
        needs |= match e.kind {
            semantic::LAYER | semantic::VIEWPORT if before_raster => needs::LAYER,
            semantic::DEPTH_MORE => needs::DEPTH_MORE,
            semantic::DEPTH_LESS => needs::DEPTH_LESS,
            semantic::STENCIL => needs::STENCIL,
            _ => 0,
        };
    }
    if stage == Stage::Pixel && inputs.iter().any(|e| matches!(e.interpolation, 6 | 7)) {
        needs |= needs::SAMPLE_RATE;
    }
    let list = |elements: &[Element], input: bool, domain| {
        let mut out = Vec::new();
        elements.iter().for_each(|e| e.semantics(stage, input, domain, &mut out));
        out
    };
    let facts = Facts {
        stage,
        model,
        group: if stage == Stage::Compute { group } else { [1; 3] },
        resources,
        inputs: list(&inputs, true, None),
        outputs: list(&outputs, false, None),
        patch: list(&constants, stage == Stage::Domain, domain),
        needs,
    };
    Ok(Entry { facts, main, patch, shape, patch_shape, inputs, outputs, constants, ranges, native: flags >> 23 & 1 == 1 })
}

fn domain_of(n: u32) -> Result<Domain> {
    Ok(match n {
        1 => Domain::Line,
        2 => Domain::Triangle,
        3 => Domain::Quad,
        _ => return Err(BAD),
    })
}
