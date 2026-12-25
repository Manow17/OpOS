//! Where in the form each register of inputs and outputs lies, and what the
//! signatures say of them.
//!
//! The program's own registers keep their numbers as slots; what the hardware
//! reads or makes has places of its own (`opos_gputypes::front::slot`).

use crate::declared::{Declared, Taken};
use crate::token::{File, Interpolation, Name};
use alloc::string::ToString;
use alloc::vec::Vec;
use opos_dxcontainer::{Component, Container, Element, NO_REGISTER, Signature};
use opos_gputypes::front::Refused::{self, Broken};
use opos_gputypes::front::{Number, Semantic, slot};
use opos_gputypes::shader::{Interpolate, Stage, Sys, SysValue};

/// Where one component lies.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Spot {
    System(SysValue),
    Slot { slot: u32, component: u32, kind: Interpolate, system: Option<Sys> },
}

/// By register and component.
#[derive(Clone, PartialEq, Debug)]
pub struct Table(pub [[Option<Spot>; 4]; 32]);

impl Table {
    pub fn at(&self, register: u32, component: usize) -> Option<Spot> {
        self.0.get(register as usize).and_then(|r| r[component & 3])
    }

    /// Every component that lies in a slot: the slot, its component, kind, system.
    pub fn slots(&self) -> impl Iterator<Item = (u32, u32, Interpolate, Option<Sys>)> {
        self.0.iter().flatten().flatten().filter_map(|s| match *s {
            Spot::Slot { slot, component, kind, system } => Some((slot, component, kind, system)),
            Spot::System(_) => None,
        })
    }
}

impl Default for Table {
    fn default() -> Table {
        Table([[None; 4]; 32])
    }
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Links {
    pub inputs: Table,
    /// By stream; all but a geometry shader have one.
    pub outputs: [Table; 4],
    /// A patch's constants: what a hull shader gives, a domain shader takes.
    pub patch: Table,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    In,
    Out,
    Patch,
}

/// The kind of system value (`D3D_NAME`) and which of them.
fn named(n: Name) -> (u32, u32) {
    let n = n as u32;
    match n {
        0..=10 => (n, 0),
        11..=14 => (11, n - 11),
        15 | 16 => (12, n - 15),
        17..=19 => (13, n - 17),
        20 => (14, 0),
        21 => (15, 1), // a line's detail comes second
        _ => (16, 0),
    }
}

fn kind(i: Interpolation) -> Interpolate {
    match i {
        Interpolation::Constant => Interpolate::Flat,
        Interpolation::Undefined | Interpolation::Linear => Interpolate::Smooth,
        Interpolation::LinearCentroid => Interpolate::Centroid,
        Interpolation::LinearNoPerspective => Interpolate::Linear,
        Interpolation::LinearNoPerspectiveCentroid => Interpolate::LinearCentroid,
        Interpolation::LinearSample => Interpolate::Sample,
        Interpolation::LinearNoPerspectiveSample => Interpolate::LinearSample,
    }
}

/// The place of a component whose system value is `system`; `nth`: which clip
/// or cull distance it is, or which factor.
fn spot(stage: Stage, side: Side, system: u32, nth: u32, register: u32, component: u32, kind: Interpolate) -> Spot {
    let made = match (stage, side, system) {
        (Stage::Pixel, Side::In, 1) => [SysValue::PositionX, SysValue::PositionY, SysValue::PositionZ, SysValue::PositionW].get(component as usize).copied(),
        (Stage::Vertex, Side::In, 6) => Some(SysValue::VertexId),
        (Stage::Vertex, Side::In, 8) => Some(SysValue::InstanceId),
        (Stage::Pixel, Side::In, 7) => Some(SysValue::PrimitiveId),
        (Stage::Pixel, Side::In, 9) => Some(SysValue::FrontFace),
        (Stage::Pixel, Side::In, 10) => Some(SysValue::SampleIndex),
        _ => None,
    };
    if let Some(v) = made {
        return Spot::System(v);
    }
    let own = Spot::Slot { slot: register, component, kind, system: None };
    // What a vertex shader takes and a pixel shader gives has no such meaning.
    if (stage, side) == (Stage::Vertex, Side::In) || stage == Stage::Pixel && side != Side::In {
        return own;
    }
    let (slot, component, system) = match (side, system) {
        (Side::In | Side::Out, 1) => (slot::POSITION, component, Sys::Position),
        (Side::In | Side::Out, 2) if nth < 8 => (slot::CLIP + nth / 4, nth % 4, Sys::ClipDistance),
        (Side::In | Side::Out, 3) if nth < 8 => (slot::CULL + nth / 4, nth % 4, Sys::CullDistance),
        (Side::In | Side::Out, 4) => (slot::LAYER, 0, Sys::Layer),
        (Side::In | Side::Out, 5) => (slot::VIEWPORT, 0, Sys::ViewportIndex),
        (Side::Patch, 11 | 13 | 15 | 16) if nth < 4 => (slot::EDGES, nth, Sys::EdgeFactor),
        (Side::Patch, 12 | 14) if nth < 2 => (slot::INSIDE, nth, Sys::InsideFactor),
        _ => return own,
    };
    let flat = !matches!(system, Sys::ClipDistance | Sys::CullDistance);
    Spot::Slot { slot, component, kind: if flat { Interpolate::Flat } else { kind }, system: Some(system) }
}

fn number(c: Component) -> Number {
    match c {
        Component::Unknown => Number::Unknown,
        Component::U32 | Component::U16 | Component::U64 => Number::Uint,
        Component::I32 | Component::I16 | Component::I64 => Number::Sint,
        Component::F32 | Component::F16 => Number::Float,
        Component::F64 => Number::Double,
    }
}

fn components(mask: u8) -> impl Iterator<Item = u32> {
    (0..4).filter(move |c| mask >> c & 1 != 0)
}

/// How many components of the same system value stand before `e`.
fn before(all: Signature, e: &Element) -> u32 {
    all.iter().filter(|o| (o.system, o.stream) == (e.system, e.stream) && (o.index, o.register) < (e.index, e.register)).map(|o| o.mask.count_ones()).sum()
}

struct Reading<'a> {
    stage: Stage,
    side: Side,
    signature: Signature<'a>,
    declared: Vec<Taken>,
}

impl Reading<'_> {
    fn kind(&self, register: u32, component: u32) -> Interpolate {
        let found = self.declared.iter().find(|t| t.register == register && t.mask >> component & 1 != 0);
        found.map_or(Interpolate::Flat, |t| kind(t.interpolation))
    }

    fn spots(&self, e: &Element) -> impl Iterator<Item = (u32, Spot)> {
        let factor = self.side == Side::Patch && (11..=16).contains(&e.system);
        let first = if factor { e.index } else { before(self.signature, e) };
        components(e.mask).zip(first..).map(|(c, nth)| (c, spot(self.stage, self.side, e.system, nth, e.register, c, self.kind(e.register, c)))).collect::<Vec<_>>().into_iter()
    }

    /// The signature's registers, and those that only a declaration knows.
    fn table(&self, stream: u8) -> Result<Table, Refused> {
        let mut t = Table::default();
        for e in self.signature.iter().filter(|e| e.stream == stream.into() && e.register != NO_REGISTER) {
            let row = t.0.get_mut(e.register as usize).ok_or(Broken("there are 32 registers of inputs and outputs"))?;
            self.spots(&e).for_each(|(c, s)| row[c as usize] = Some(s));
        }
        for d in self.declared.iter().filter(|d| d.stream == stream) {
            let (system, nth) = named(d.name);
            for (c, more) in components(d.mask).zip(0..) {
                let own = spot(self.stage, self.side, system, nth + more, d.register, c, kind(d.interpolation));
                t.0[d.register as usize][c as usize].get_or_insert(own);
            }
        }
        Ok(t)
    }

    fn facts(&self) -> Vec<Semantic> {
        let fact = |e: Element| {
            let at = components(e.mask).next().unwrap_or(0);
            let (slot, at) = if self.stage == Stage::Pixel && self.side == Side::Out {
                (pixel_slot(e.name).unwrap_or(e.register), if e.has_register() { at } else { 0 })
            } else {
                match self.spots(&e).next() {
                    Some((_, Spot::Slot { slot, component, .. })) if e.has_register() => (slot::STREAM * e.stream + slot, component),
                    _ => (u32::MAX, 0),
                }
            };
            let used = if self.side == Side::In || self.stage == Stage::Domain && self.side == Side::Patch { e.used } else { e.mask & !e.used };
            Semantic { name: e.name.to_string(), index: e.index, register: e.register, mask: e.mask, used, number: number(e.component), system: e.system, stream: e.stream as u8, precision: precision(&e), slot, at: at as u8 }
        };
        self.signature.iter().map(fact).collect()
    }
}

fn precision(e: &Element) -> u8 {
    use opos_dxcontainer::MinPrecision::*;
    match e.precision {
        Full => 0,
        Float16 => 1,
        Float10 => 2,
        Sint16 => 4,
        Uint16 => 5,
        Any16 => 0xf0,
        Any10 => 0xf1,
    }
}

/// The slot of a pixel shader's output that has no register.
fn pixel_slot(name: &str) -> Option<u32> {
    let is = |n: &str| name.eq_ignore_ascii_case(n);
    if is("SV_Depth") || is("SV_DepthGreaterEqual") || is("SV_DepthLessEqual") {
        Some(8)
    } else if is("SV_Coverage") {
        Some(9)
    } else if is("SV_StencilRef") {
        Some(10)
    } else {
        None
    }
}

/// The three signatures as facts: in, out, of the patch.
pub type Signatures = [Vec<Semantic>; 3];

pub fn read(stage: Stage, container: &Container, declared: &Declared) -> Result<(Links, Signatures), Refused> {
    let bad = |_| Broken("a signature is broken");
    let of = |side, signature, declared: Vec<Taken>| Reading { stage, side, signature, declared };
    // In a hull shader's phases `v` does not stand; `vicp` is what the points' part calls `v`.
    let taken = |files: &[File]| declared.taken.iter().filter(|t| files.contains(&t.file)).copied().collect();
    let given = |patch: bool| declared.given.iter().filter(|t| t.file == File::Output && t.patch == patch).copied().collect::<Vec<_>>();
    let inputs = of(Side::In, container.inputs().map_err(bad)?, taken(&[File::Input, File::InputControlPoint]));
    let outputs = of(Side::Out, container.outputs().map_err(bad)?, given(false));
    let patch = of(Side::Patch, container.patch().map_err(bad)?, if stage == Stage::Hull { given(true) } else { taken(&[File::PatchConstant]) });
    let links = Links { inputs: inputs.table(0)?, outputs: [outputs.table(0)?, outputs.table(1)?, outputs.table(2)?, outputs.table(3)?], patch: patch.table(0)? };
    Ok((links, [inputs.facts(), outputs.facts(), patch.facts()]))
}
