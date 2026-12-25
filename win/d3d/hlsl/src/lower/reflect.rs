//! What the caller of a shader wants to know: which registers it uses, what
//! its signatures and constant buffers are; as fxc's reflection has it.

use super::registers::{Given, Short, object, one_by_one, ranges};
use super::resource::is_typed;
use super::stage::Signatures;
use super::{Slot, signature::Signature};
use crate::check::{Entry, bind};
use crate::names::{Name, Names};
use crate::tree::{Program, Role, V};
use crate::types::{Kind as Object, Norm, Scalar, Shape, Ty, Type};
use crate::{Bound, ConstantBuffer, Variable, VariableKind};
use alloc::collections::BTreeSet;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use opos_gputypes::Dimension;
use opos_gputypes::front::{Class, Facts, Kind, Number, Resource, Semantic, needs, slot};
use opos_shader::{Interpolate, Op, Place, Stage, SysValue, Type as Form, uses};

/// Samplers first, constant buffers last.
fn order(c: Class) -> u8 {
    match c {
        Class::Sampler => 0,
        Class::View => 1,
        Class::Access => 2,
        Class::Constants => 3,
    }
}

/// Every range of registers there is: whose, first element, count, space, register.
fn all(p: &Program, entry: &Entry, given: &Given) -> Vec<(Slot, u32, u32, u32, u32)> {
    let mut all: Vec<_> = given.iter().flat_map(|(&s, (used, first))| ranges(p, entry, s, used).into_iter().map(move |(n, count)| (s, n, count, s.space(p), first + n))).collect();
    all.sort_by_key(|&(s, _, _, space, register)| (order(s.class(p)), space, register));
    all
}

fn number(p: &Program, o: crate::types::Object) -> Number {
    if !is_typed(o.kind) && !o.kind.is_old_sampler() {
        return Number::Unknown;
    }
    match (o.norm, p.types.numeric(o.of).map(|n| n.0)) {
        (Norm::Snorm, _) => Number::Snorm,
        (Norm::Unorm, _) => Number::Unorm,
        (_, Some(Scalar::Double)) => Number::Double,
        (_, Some(s)) if s.is_float() => Number::Float,
        (_, Some(s)) if s.is_unsigned() || s == Scalar::Bool => Number::Uint,
        (_, Some(_)) => Number::Sint,
        _ => Number::Float,
    }
}

fn kind(p: &Program, o: crate::types::Object) -> Kind {
    use Object::*;
    let dimension = match o.kind {
        Texture1D | Texture1DArray | RWTexture1D | RWTexture1DArray => Dimension::D1,
        Texture3D | RWTexture3D => Dimension::D3,
        TextureCube | TextureCubeArray => Dimension::Cube,
        _ => Dimension::D2,
    };
    match o.kind {
        Buffer | RWBuffer => Kind::Buffer,
        ByteAddressBuffer | RWByteAddressBuffer => Kind::Raw,
        k if k.is_structured() => Kind::Structured { stride: bind::tight(&p.types, o.of).0 },
        k if k.is_sampler() => Kind::Sampler { compare: k == SamplerComparisonState },
        k => Kind::Texture { dimension, array: k.is_array(), samples: k.is_multisampled() },
    }
}

/// The components of each slot that the shaders read and write.
#[derive(Default)]
struct Touched {
    inputs: BTreeSet<(u32, u32)>,
    points: BTreeSet<(u32, u32)>,
    outputs: BTreeSet<(u32, u32)>,
    systems: Vec<SysValue>,
}

fn touched(s: &Short) -> Touched {
    let mut t = Touched::default();
    for i in s.shader.blocks.iter().flatten() {
        match i.op {
            Op::Input { slot, component } | Op::InputOf { slot, component, .. } | Op::InputAt { slot, component, .. } => _ = t.inputs.insert((slot, component)),
            Op::PointOf { slot, component, .. } => _ = t.points.insert((slot, component)),
            Op::Output { slot, component, .. } => _ = t.outputs.insert((slot, component)),
            Op::System(v) => t.systems.push(v),
            _ => {}
        }
    }
    t
}

fn semantics(s: &Signature, touched: &[&BTreeSet<(u32, u32)>], systems: &[SysValue], stream: u32) -> Vec<Semantic> {
    let mut all = s.elements.clone();
    for (e, own) in all.iter_mut().zip(&s.systems) {
        if e.slot != u32::MAX {
            e.slot += stream * slot::STREAM;
        }
        let first = e.mask.trailing_zeros();
        for c in (0..4).filter(|c| e.mask >> c & 1 != 0) {
            let nth = c - first;
            let at = e.slot.saturating_mul(4).saturating_add(u32::from(e.at) + nth); // clip distances run on into the next slot
            let used = match own {
                Some(values) => systems.contains(&values[nth as usize]),
                None => touched.iter().any(|t| t.contains(&(at / 4, at % 4))),
            };
            e.used |= u8::from(used) << c;
        }
    }
    all
}

pub fn facts(p: &Program, entry: &Entry, shorts: &[Short], signatures: &[Signatures], given: &Given) -> Facts {
    let mut counted: BTreeSet<u32> = BTreeSet::new();
    let mut wants = 0;
    let first: Vec<Touched> = shorts.iter().map(touched).collect();
    for s in shorts {
        if s.shader.values.contains(&Form::F64) {
            wants |= needs::DOUBLES;
        }
        for i in s.shader.blocks.iter().flatten() {
            if let Op::Counter { view, .. } = &i.op {
                if let Some(Slot::Resource(n)) = s.stated.get(&view.index.0).map(|x| x.slot) {
                    counted.insert(n);
                }
            }
        }
    }
    let mut resources = Vec::new();
    for (slot, element, count, space, register) in all(p, entry, given) {
        let class = slot.class(p);
        let (kind, number, counter) = match (slot, object(p, slot, element)) {
            (Slot::Buffer(n), _) if class == Class::Constants => (Kind::Constants { bytes: p.buffers[n as usize].bytes }, Number::Unknown, false),
            (Slot::Resource(n), Some(o)) => {
                if o.ordered {
                    wants |= needs::ORDERED;
                }
                (kind(p, o), number(p, o), counted.contains(&n))
            }
            (_, Some(o)) => (kind(p, o), number(p, o), false),
            _ => (Kind::Buffer, Number::Float, false),
        };
        resources.push(Resource { class, space, first: register, count, kind, number, counter });
    }
    // A hull shader's two parts see the same control points.
    let main = &signatures[0];
    let from = signatures.iter().find(|s| !s.inputs.elements.is_empty()).unwrap_or(main);
    let systems: Vec<SysValue> = first.iter().flat_map(|t| t.systems.iter().copied()).collect();
    let taken: Vec<&BTreeSet<(u32, u32)>> = first.iter().map(|t| if entry.stage == Stage::Domain { &t.points } else { &t.inputs }).collect();
    let inputs = semantics(&from.inputs, &taken, &systems, 0);
    let outputs: Vec<Semantic> = main.outputs.iter().zip(0..).flat_map(|(s, n)| semantics(s, &[&first[0].outputs], &[], n)).collect();
    let patch = match signatures {
        [_, second] => semantics(&second.patch, &[&first[1].outputs], &[], 0),
        _ => semantics(&main.patch, &[&first[0].inputs], &systems, 0),
    };
    let named = |list: &[Semantic], name: &str| list.iter().any(|e| e.name.eq_ignore_ascii_case(name));
    match entry.stage {
        Stage::Pixel => {
            let sampled = main.inputs.slots.iter().any(|s| matches!(s.2, Interpolate::Sample | Interpolate::LinearSample) && first[0].inputs.contains(&(s.0, s.1)));
            for (on, need) in [
                (entry.early, needs::EARLY),
                (sampled || systems.contains(&SysValue::SampleIndex), needs::SAMPLE_RATE),
                (named(&outputs, "SV_DepthGreaterEqual"), needs::DEPTH_MORE),
                (named(&outputs, "SV_DepthLessEqual"), needs::DEPTH_LESS),
                (named(&outputs, "SV_StencilRef"), needs::STENCIL),
            ] {
                wants |= if on { need } else { 0 };
            }
        }
        Stage::Vertex | Stage::Domain if named(&outputs, "SV_RenderTargetArrayIndex") || named(&outputs, "SV_ViewportArrayIndex") => wants |= needs::LAYER,
        _ => {}
    }
    Facts { stage: entry.stage, model: [entry.model.0, entry.model.1], group: if entry.stage == Stage::Compute { entry.group } else { [1; 3] }, resources, inputs, outputs, patch, needs: wants }
}

/// `t`, `t[1]`, `t[1][2]`, `s[1].t`.
fn element_name(p: &Program, names: &Names, slot: Slot, n: u32) -> String {
    let mut name = slot_name(p, names, slot);
    let Slot::Resource(r) = slot else { return name };
    let r = &p.resources[r as usize];
    let (mut t, mut n) = (p.var(r.var).ty, r.parts.get(n as usize).map_or(n, |part| part.0));
    loop {
        match p.types.get(t) {
            Type::Array(of, _) => {
                let each = p.types.leaves(of);
                name += &format!("[{}]", n / each);
                (t, n) = (of, n % each);
            }
            Type::Struct(_) => {
                for m in p.types.members(t) {
                    let leaves = p.types.leaves(m.ty);
                    if n < leaves {
                        name = name + "." + names.str(m.name);
                        t = m.ty;
                        break;
                    }
                    n -= leaves;
                }
            }
            _ => return name,
        }
    }
}

/// A parameter of the entry that says `uniform` has a `$` before its name.
fn slot_name(p: &Program, names: &Names, slot: Slot) -> String {
    let uniform = matches!(slot, Slot::Resource(n) | Slot::Texture(n) if p.var(p.resources[n as usize].var).uniform);
    String::from(if uniform { "$" } else { "" }) + slot.name(p, names)
}

/// Bytes of each constant buffer that are read.
fn bytes_read(p: &Program, shorts: &[Short]) -> BTreeSet<(Slot, u32)> {
    let mut all = BTreeSet::new();
    for s in shorts {
        let mut used = alloc::vec![false; s.shader.values.len()];
        for i in s.shader.blocks.iter().flatten() {
            uses(&i.op, &mut |v| used[v.0 as usize] = true);
        }
        for i in s.shader.blocks.iter().flatten() {
            let (Op::Load { from: Place::View(b), .. } | Op::Fetch { view: b, .. }) = &i.op else { continue };
            let (Some(x), Some(&first)) = (s.stated.get(&b.index.0), s.reads.get(&i.first.0)) else { continue };
            for k in (0..u32::from(i.count)).filter(|k| used[(i.first.0 + k) as usize]) {
                all.insert((x.slot, first + 4 * k));
            }
        }
    }
    // Of what lies in one row of a tbuffer fxc sees only the first.
    let mut row = None;
    all.retain(|&(slot, at)| !slot.is_table_buffer(p) || row.replace((slot, at / 16)) != Some((slot, at / 16)));
    all
}

/// What fxc calls a type.
fn type_kind(p: &Program, names: &Names, entry: &Entry, t: Ty, called: Option<Name>, tight: bool) -> VariableKind {
    let (mut t, mut elements) = (t, 0u32);
    while let Type::Array(of, n) = p.types.get(t) {
        elements = elements.max(1).saturating_mul(n);
        t = of;
    }
    let named = |name: String| if entry.model.0 < 5 { String::new() } else { called.map_or(name, |n| names.string(n)) };
    match p.types.get(t) {
        Type::Number(s, shape) => {
            let number = match s {
                Scalar::Bool => 1,
                Scalar::Int | Scalar::LitInt => 2,
                Scalar::Uint => 19,
                Scalar::Double => 39,
                Scalar::Min10Float => 53,
                Scalar::Min16Float => 54,
                Scalar::Min12Int => 55,
                Scalar::Min16Int => 56,
                Scalar::Min16Uint => 57,
                _ => 3,
            };
            let (class, rows, columns, name) = match shape {
                Shape::One => (0, 1, 1, String::from(if s == Scalar::Uint { "dword" } else { s.name() })),
                Shape::Vector(n) => (1, 1, n.into(), format!("{}{n}", s.name())),
                Shape::Matrix { rows, columns, row } => (if row { 2 } else { 3 }, rows.into(), columns.into(), format!("{}{rows}x{columns}", s.name())),
            };
            VariableKind { name: named(name), class, number, rows, columns, elements, members: Vec::new() }
        }
        Type::Struct(n) => {
            let places = if tight { bind::tight_members(&p.types, t) } else { bind::members(&p.types, t) };
            let of = &p.types.structs[n as usize];
            let mut members = Vec::new();
            if let Some((base, _)) = of.base {
                members.push(("$super".into(), 0, type_kind(p, names, entry, base, None, tight)));
            }
            for (m, at) in of.members.iter().zip(places).skip(of.base.map_or(0, |b| b.1)) {
                if p.types.object_in(m.ty).is_none() {
                    members.push((names.string(m.name), at, type_kind(p, names, entry, m.ty, m.called, tight)));
                }
            }
            let name = names.str(of.name);
            VariableKind { name: named(if name.is_empty() { "<unnamed>".into() } else { name.into() }), class: 5, number: 0, rows: 1, columns: p.types.leaves(t), elements, members }
        }
        _ => VariableKind { name: String::new(), class: 0, number: 0, rows: 0, columns: 0, elements, members: Vec::new() },
    }
}

/// fxc puts members without a number four bytes before their buffer.
fn nowhere(kind: &mut VariableKind, at: u32) {
    for (_, first, k) in &mut kind.members {
        if k.class == 5 && !has_numbers(k) {
            *first = at.wrapping_neg().wrapping_sub(4);
        } else {
            nowhere(k, at + *first);
        }
    }
}

fn has_numbers(k: &VariableKind) -> bool {
    k.class != 5 || k.members.iter().any(|m| has_numbers(&m.2))
}

fn default(p: &Program, v: V) -> Vec<u8> {
    let var = p.var(v);
    let Some(k) = &var.known else { return Vec::new() };
    let mut bytes = alloc::vec![0; bind::bytes(&p.types, var.ty) as usize];
    let (mut places, mut scalars, mut shapes) = (Vec::new(), Vec::new(), Vec::new());
    super::layout::leaves(&p.types, super::layout::Layout::Constant, var.ty, 0, &mut places);
    p.types.scalars(var.ty, &mut scalars);
    p.types.shapes(var.ty, &mut shapes);
    // A matrix's numbers fxc takes as if they came column by column.
    let mut order = Vec::with_capacity(places.len());
    for s in shapes {
        let first = order.len();
        match s {
            Shape::Matrix { rows, columns, .. } => order.extend((0..s.count()).map(|n| first + n % usize::from(columns) * usize::from(rows) + n / usize::from(columns))),
            _ => order.extend(first..first + s.count()),
        }
    }
    for ((at, s), from) in places.into_iter().zip(scalars).zip(order) {
        let bits = k[from];
        let bits = if s == Scalar::Bool && bits != 0 { u64::from(u32::MAX) } else { bits };
        let to = &mut bytes[at as usize..(at + s.bytes()) as usize];
        to.copy_from_slice(&bits.to_le_bytes()[..to.len()]);
    }
    bytes
}

/// D3D_SHADER_INPUT_TYPE.
fn input_type(p: &Program, slot: Slot, element: u32, counter: bool) -> u32 {
    use Object::*;
    match (object(p, slot, element).map(|o| o.kind), slot.class(p)) {
        (None, Class::Constants) => 0,
        (None, _) => 1, // a tbuffer
        (Some(ByteAddressBuffer), _) => 7,
        (Some(RWByteAddressBuffer), _) => 8,
        (Some(AppendStructuredBuffer), _) => 9,
        (Some(ConsumeStructuredBuffer), _) => 10,
        (Some(k), Class::View) if k.is_structured() => 5,
        (Some(k), _) if k.is_structured() => if counter { 11 } else { 6 },
        (_, Class::View) => 2,
        (_, Class::Access) => 4,
        (_, Class::Sampler) => 3,
        (_, Class::Constants) => 0,
    }
}

/// Names for the resources of `facts`, in their order, and all constant buffers.
pub fn names(p: &Program, names: &Names, entry: &Entry, shorts: &[Short], facts: &Facts, given: &Given) -> (Vec<Bound>, Vec<ConstantBuffer>) {
    let mut bound = Vec::new();
    let old = one_by_one(entry);
    for (slot, element, ..) in all(p, entry, given) {
        let (class, object) = (slot.class(p), object(p, slot, element));
        let whole = matches!(slot, Slot::Buffer(n) if p.buffers[n as usize].whole.is_some());
        let explicit = slot.register(p).is_some() && ((class == Class::Constants || slot.is_table_buffer(p)) && !whole || old);
        let mut flags = u32::from(explicit);
        let mut samples = 0;
        if let Some(o) = object {
            let parts = p.types.numeric(o.of).map_or(4, |n| n.1.count() as u32);
            flags |= match o.kind {
                Object::SamplerComparisonState => 2,
                k if is_typed(k) => (parts - 1) << 2,
                _ => 0,
            };
            samples = match o.kind {
                k if k.is_multisampled() => o.count,
                k if is_typed(k) => u32::MAX,
                k if k.is_structured() => bind::tight(&p.types, o.of).0,
                _ => 0,
            };
        }
        let name = if entry.model == (5, 0) { element_name(p, names, slot, element) } else { slot_name(p, names, slot) };
        bound.push(Bound { name, kind: input_type(p, slot, element, facts.resources[bound.len()].counter), flags, samples });
    }
    debug_assert_eq!(bound.len(), facts.resources.len());

    let read = bytes_read(p, shorts);
    let mut order: Vec<u32> = (0..p.buffers.len() as u32).filter(|&n| given.contains_key(&Slot::Buffer(n))).collect();
    order.sort_by_key(|&n| if names.str(p.buffers[n as usize].name) == "$Params" { 1 } else { n * 2 });
    let mut constants = Vec::new();
    for n in order {
        let (b, slot) = (&p.buffers[n as usize], Slot::Buffer(n));
        let is_read = |from: u32, bytes: u32| read.range((slot, from)..(slot, from + bytes.max(1))).next().is_some();
        let variables = match b.whole {
            Some(t) => [Variable { name: names.string(b.name), offset: 0, bytes: bind::bytes(&p.types, t), kind: VariableKind { elements: u32::from(b.count > 1), ..type_kind(p, names, entry, t, None, false) }, default: Vec::new(), used: is_read(0, b.bytes) }].into(),
            None => {
                let mut all = Vec::new();
                for &v in &b.members {
                    let (var, bytes) = (p.var(v), bind::bytes(&p.types, p.var(v).ty));
                    let Role::Constant { offset, .. } = var.role else { continue };
                    if bytes == 0 {
                        continue;
                    }
                    let mut kind = type_kind(p, names, entry, var.ty, var.called, false);
                    if p.types.has_objects(var.ty) {
                        nowhere(&mut kind, offset);
                    }
                    all.push(Variable { name: names.string(var.name), offset, bytes, kind, default: default(p, v), used: is_read(offset, bytes) });
                }
                all
            }
        };
        let (_, register) = given[&slot];
        constants.push(ConstantBuffer { name: names.string(b.name), kind: b.texture.into(), register, space: slot.space(p), bytes: b.bytes, variables });
    }
    for (n, r) in p.resources.iter().enumerate() {
        let slot = Slot::Resource(n as u32);
        let Some((used, register)) = given.get(&slot) else { continue };
        for (element, _) in ranges(p, entry, slot, used) {
            let Some(o) = object(p, slot, element).filter(|o| o.kind.is_structured()) else { continue };
            let stride = bind::tight(&p.types, o.of).0;
            let called = p.var(r.var).called.filter(|_| r.parts.is_empty());
            let element_of = Variable { name: "$Element".into(), offset: 0, bytes: stride, kind: type_kind(p, names, entry, o.of, called, true), default: Vec::new(), used: true };
            constants.push(ConstantBuffer { name: element_name(p, names, slot, element), kind: 3, register: register + element, space: slot.space(p), bytes: stride, variables: [element_of].into() });
        }
    }
    (bound, constants)
}
