//! What a shader takes and gives: every number of its parameters gets a place
//! in a register, as fxc packs them (measured), and in the shader form, as the
//! translators of Direct3D's bytecodes have it (`opos_gputypes::front::slot`).

use super::system::{SYSTEM, Told, allowed, domain_of, factor, fits, has_factors, made, old_name, read, whose};
use crate::check::Entry;
use crate::names::Names;
use crate::report::{Got, Report, Span};
use crate::tree::{F, Program, V};
use crate::types::{Interpolation, Scalar, SemanticName, Shape, Ty, Type};
use alloc::collections::BTreeMap;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use opos_gputypes::front::{Number, Semantic, slot};
use opos_gputypes::shader::{Interpolate, Stage, Sys, SysValue};

/// `Semantic::register` of what has none.
const NO_REGISTER: u32 = u32::MAX;
/// With more registers than this, far beyond the limit, nobody looks for gaps in them.
const MANY: usize = 1024;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side { In, Out, Patch }

/// Where one number of a parameter is in the form.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Link {
    Nowhere,
    System(SysValue),
    Slot { slot: u32, component: u32 },
    /// Of all threads that run: `SV_DispatchThreadID`.
    Thread(u8),
    /// `SV_GroupIndex`.
    ThreadOfGroup,
}

/// One signature, and where each leaf of the parameters it is made from lies.
#[derive(Clone, Debug, Default)]
pub struct Signature {
    pub elements: Vec<Semantic>,
    pub links: Vec<Link>,
    /// Slot, component, how it is interpolated, what the rasterizer reads it as.
    pub slots: Vec<(u32, u32, Interpolate, Option<Sys>)>,
    /// Which system value each element's components are, if they are none of a slot's.
    pub systems: Vec<Option<[SysValue; 4]>>,
}

/// A variable of numbers, somewhere in the parameters: `rows` registers of `columns`.
pub struct Leaf {
    /// The leaf of row 0, column 0, and how far it is to the next row and column.
    first: u32,
    down: u32,
    right: u32,
    pub rows: u32,
    pub columns: u32,
    pub scalar: Scalar,
    pub name: String,
    pub index: u32,
    /// The semantic it has as written: what comes from the same one can be one element.
    pub from: Span,
    how: Interpolation,
    /// The parameter it is from, or the result.
    pub at: Span,
    pub told: Told,
    fresh: bool,
}

/// What may lie together in a register.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind { Own, Position, Distance, Target, Made }

/// Something that is a parameter of the shader, or its result.
#[derive(Clone, Copy)]
pub struct Item {
    pub ty: Ty,
    pub semantic: Option<SemanticName>,
    pub how: Interpolation,
    pub at: Span,
    /// None: the result.
    pub var: Option<V>,
}

struct Walk<'a> {
    p: &'a Program,
    names: &'a Names,
    leaves: Vec<Leaf>,
    next: u32,
    /// The semantic from outside, and how many rows it has given.
    outer: Option<(SemanticName, u32)>,
    missing: Option<Span>,
    /// A semantic within one that already has one.
    hidden: bool,
    at: Span,
    told: Told,
}

fn or(a: Interpolation, b: Interpolation) -> Interpolation {
    let any = |h: Interpolation| h.flat || h.linear || h.centroid || h.sample;
    if any(a) { a } else { b }
}

impl Walk<'_> {
    fn walk(&mut self, ty: Ty, own: Option<SemanticName>, how: Interpolation, fresh: bool, at: Span) {
        match self.p.types.get(ty) {
            Type::Number(scalar, shape) => {
                let (rows, columns, down, right) = match shape {
                    Shape::Matrix { rows, columns, row: true } => (rows.into(), columns.into(), columns.into(), 1),
                    Shape::Matrix { rows, columns, row: false } => (columns.into(), rows.into(), 1, columns.into()),
                    s => (1, s.count() as u32, 0, 1),
                };
                let first = self.next;
                self.next += rows * columns;
                let Some((semantic, given)) = self.outer.as_mut().map(|o| (o.0, &mut o.1)) else {
                    match own {
                        Some(s) => {
                            self.outer = Some((s, 0));
                            self.next = first;
                            self.walk(ty, None, how, fresh, at);
                            self.outer = None;
                        }
                        None => {
                            self.missing.get_or_insert(at);
                        }
                    }
                    return;
                };
                let index = semantic.index.wrapping_add(*given);
                *given += rows;
                let name = self.names.string(semantic.name);
                self.leaves.push(Leaf { first, down, right, rows, columns, scalar, name, index, from: semantic.at, how, at: self.at, told: self.told, fresh });
            }
            Type::Array(of, n) => {
                let opened = self.enter(own);
                for _ in 0..n {
                    self.walk(of, None, how, true, at);
                }
                self.leave(opened);
            }
            Type::Struct(_) => {
                let opened = self.enter(own);
                for (k, m) in self.p.types.members(ty).iter().enumerate() {
                    self.hidden |= self.outer.is_some() && m.semantic.is_some();
                    self.walk(m.ty, m.semantic, or(m.how, how), k == 0, m.semantic.map_or(at, |s| s.at));
                }
                self.leave(opened);
            }
            _ => self.next += self.p.types.leaves(ty),
        }
    }

    fn enter(&mut self, own: Option<SemanticName>) -> bool {
        let opened = self.outer.is_none() && own.is_some();
        if let (true, Some(s)) = (opened, own) {
            self.outer = Some((s, 0));
        }
        opened
    }

    fn leave(&mut self, opened: bool) {
        if opened {
            self.outer = None;
        }
    }
}

fn interpolate(h: Interpolation, whole: bool) -> Interpolate {
    match (h.linear, h.centroid, h.sample) {
        _ if h.flat || whole => Interpolate::Flat,
        (false, _, true) => Interpolate::Sample,
        (true, _, true) => Interpolate::LinearSample,
        (false, true, _) => Interpolate::Centroid,
        (true, true, _) => Interpolate::LinearCentroid,
        (true, false, _) => Interpolate::Linear,
        _ => Interpolate::Smooth,
    }
}

fn number(s: Scalar) -> Number {
    match s {
        Scalar::Double => Number::Double,
        s if s.is_float() => Number::Float,
        Scalar::Bool => Number::Uint,
        s if s.is_unsigned() => Number::Uint,
        _ => Number::Sint,
    }
}

fn precision(s: Scalar) -> u8 {
    match s {
        Scalar::Min16Float => 1,
        Scalar::Min10Float => 2,
        Scalar::Min16Int | Scalar::Min12Int => 4,
        Scalar::Min16Uint => 5,
        _ => 0,
    }
}

/// One register while it fills.
#[derive(Clone, Copy)]
struct Row {
    used: u8,
    how: Interpolate,
    has: [bool; 5],
}

/// Where a run of numbers went.
struct Put {
    leaf: usize,
    row: u32,
    register: u32,
    column: u32,
}

/// Registers for leaves, as fxc gives them.
fn pack(leaves: &[Leaf], kinds: &[Kind], side: Side, one_each: bool) -> Vec<Put> {
    let (mut rows, mut put): (Vec<Row>, Vec<Put>) = (Vec::new(), Vec::new());
    for (n, (leaf, &kind)) in leaves.iter().zip(kinds).enumerate() {
        let how = if side == Side::Patch { Interpolate::Flat } else { interpolate(leaf.how, !leaf.scalar.is_float()) };
        let meets = |r: &Row, column: u32| {
            let bits = ((1u32 << leaf.columns) - 1) << column;
            let only = |allowed: &[Kind]| (0..5).all(|k| !r.has[k] || allowed.iter().any(|&a| a as usize == k));
            let friends = match kind {
                _ if side == Side::Patch => true,
                Kind::Own => only(&[Kind::Own]),
                Kind::Distance => only(&[Kind::Distance]),
                Kind::Made => only(&[Kind::Made]),
                Kind::Target => only(&[Kind::Own, Kind::Target, Kind::Made]),
                Kind::Position => false,
            };
            u32::from(r.used) & bits == 0 && r.how == how && friends
        };
        // Inside factors and edge factors keep apart (`Kind::Made` and `Kind::Target` there).
        let apart = |r: &Row| side != Side::Patch || !(kind == Kind::Made && r.has[Kind::Target as usize] || kind == Kind::Target && r.has[Kind::Made as usize]);
        let found = if leaf.fresh || one_each || rows.len() > MANY {
            None
        } else {
            (0..=4 - leaf.columns).find_map(|c| (0..(rows.len() + 1).saturating_sub(leaf.rows as usize)).find(|&s| rows[s..s + leaf.rows as usize].iter().all(|r| meets(r, c) && apart(r))).map(|s| (s, c)))
        };
        let (first, column) = found.unwrap_or_else(|| {
            let first = rows.len();
            rows.extend((0..leaf.rows).map(|_| Row { used: 0, how, has: [false; 5] }));
            (first, 0)
        });
        for (k, r) in rows[first..first + leaf.rows as usize].iter_mut().enumerate() {
            r.used |= (((1u32 << leaf.columns) - 1) << column) as u8;
            r.has[kind as usize] = true;
            put.push(Put { leaf: n, row: k as u32, register: (first + k) as u32, column });
        }
    }
    put
}

/// The place in the form of a component whose system value is `system`
/// (as `opos_dxbc` has it).
fn spot(stage: Stage, side: Side, system: u32, nth: u32, register: u32, component: u32, kind: Interpolate) -> (u32, u32, Interpolate, Option<Sys>) {
    let own = (register, component, kind, None);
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
    let kind = if matches!(system, Sys::ClipDistance | Sys::CullDistance) { kind } else { Interpolate::Flat };
    (slot, component, kind, Some(system))
}

/// The signature of these parameters.
pub fn build(p: &Program, names: &Names, report: &mut Report, entry: &Entry, side: Side, stream: u8, items: &[Item]) -> Got<Signature> {
    let (stage, function) = (entry.stage, names.text(p.function(entry.function).name));
    let mut leaves: Vec<Leaf> = Vec::new();
    let mut next = 0;
    for item in items {
        let within = |f: Option<F>| f.zip(item.var).is_some_and(|(f, v)| p.function(f).params.contains(&v));
        let told = match item.var {
            Some(v) if stage == Stage::Hull && side == Side::In && p.types.object(p.var(v).ty).is_none() => if within(entry.patch) { Told::Patch } else { Told::Point },
            _ => Told::No,
        };
        let mut w = Walk { p, names, leaves: Vec::new(), next, outer: None, missing: None, hidden: false, at: item.at, told };
        w.walk(item.ty, item.semantic, item.how, false, item.at);
        if let Some(at) = w.missing {
            return Err(match item.var {
                None => report.error(p.function(entry.function).at, 3503, format_args!("'{function}': function return value missing semantics")),
                Some(v) => {
                    let (word, name) = (if side == Side::Out { "output" } else { "input" }, names.str(p.var(v).name));
                    report.error(if at == Span::default() { item.at } else { at }, 3502, format_args!("'{function}': {word} parameter '{name}' missing semantics"))
                }
            });
        }
        if w.hidden {
            report.warning(item.at, 3576, format_args!("semantics in type overridden by variable/function or enclosing type"))?;
        }
        next = w.next;
        leaves.extend(w.leaves);
    }
    let mut to = Signature { links: vec![Link::Nowhere; next as usize], ..Signature::default() };
    // Which system value each is; those that have no element leave the list.
    let mut rest: Vec<Leaf> = Vec::new();
    let mut system: Vec<(&'static str, u32)> = Vec::new();
    // Inputs with a semantic that an earlier one has already: both read the same.
    let mut same: Vec<(u32, u32)> = Vec::new();
    // Which of `rest` has a semantic, in capitals, with an index.
    let mut taken: BTreeMap<(String, u32), usize> = BTreeMap::new();
    for mut leaf in leaves {
        let mut known = SYSTEM.iter().find(|s| s.0.eq_ignore_ascii_case(&leaf.name)).copied();
        if known.is_none() && entry.old() {
            known = old_name(stage, side, &leaf.name);
            if let Some((name, _)) = known {
                leaf.name = name.into();
            }
        }
        if leaf.scalar == Scalar::Double {
            return Err(report.error(leaf.at, 3687, format_args!("doubles cannot be used as shader inputs or outputs. If you need to pass a double between shader stages you must pass it as two uints and use asuint and asdouble.")));
        }
        let word = if side == Side::In || stage == Stage::Domain { "input" } else { "output" };
        let sv = leaf.name.get(..3).is_some_and(|s| s.eq_ignore_ascii_case("SV_"));
        let good = match known {
            Some((name, _)) if leaf.told != Told::No => name == "SV_PrimitiveID" || name == "SV_OutputControlPointID" && leaf.told == Told::Point,
            Some((name, _)) => allowed(entry, side, name),
            None => leaf.told == Told::No && !sv && stage != Stage::Compute && !(stage == Stage::Pixel && side == Side::Out),
        };
        if !good {
            let (whose, name, index) = (whose(entry, side, leaf.told), &leaf.name, leaf.index);
            let index = if index == 0 { String::new() } else { index.to_string() };
            return Err(report.error(leaf.from, 4502, format_args!("invalid {whose} semantic '{name}{index}'")));
        }
        let name = known.map_or("", |k| k.0);
        if known.is_some() {
            let called = if stage == Stage::Geometry { "input" } else { word };
            fits(report, entry, side, called, &leaf, name, rest.len())?;
        }
        if name.starts_with("SV_Depth") && system.iter().any(|s| s.0.starts_with("SV_Depth")) {
            let profile = &entry.profile;
            return Err(report.error(leaf.at, 3677, format_args!("'{function}': {profile} only allows one depth output")));
        }
        let capitals = leaf.name.to_ascii_uppercase();
        let shares = taken.range((capitals.clone(), leaf.index)..(capitals.clone(), leaf.index.saturating_add(leaf.rows))).map(|(_, &n)| n).min();
        if let Some(first) = shares.map(|n| &rest[n]) {
            let (this, other) = (&leaf.name, &first.name);
            if side == Side::In {
                let shape = |l: &Leaf| (l.scalar, l.rows, l.columns, l.index, interpolate(l.how, !l.scalar.is_float()));
                if shape(first) != shape(&leaf) {
                    return Err(report.error(leaf.from, 3536, format_args!("Duplicated input semantics can't change type, size, or layout ('{this}').")));
                }
                for row in 0..leaf.rows {
                    same.extend((0..leaf.columns).map(|c| (leaf.first + row * leaf.down + c * leaf.right, first.first + row * first.down + c * first.right)));
                }
                continue;
            }
            let word = if stage == Stage::Geometry { "input" } else { "output" };
            if known.is_some() {
                return Err(report.error(leaf.from, 4574, format_args!("Duplicate system value semantic definition: {word} semantic '{other}' and {word} semantic '{this}'")));
            }
            report.warning(leaf.from, 4711, format_args!("Duplicate non-system value semantic definition: {word} semantic '{other}' and {word} semantic '{this}'"))?;
        }
        if let Some(values) = made(stage, side, name) {
            for c in 0..leaf.columns.min(4) {
                to.links[(leaf.first + c * leaf.right) as usize] = Link::System(values[c as usize]);
            }
            continue;
        }
        if stage == Stage::Compute {
            for c in 0..leaf.columns.min(3) {
                to.links[(leaf.first + c * leaf.right) as usize] = if name == "SV_GroupIndex" { Link::ThreadOfGroup } else { Link::Thread(c as u8) };
            }
            continue;
        }
        for row in 0..leaf.rows {
            taken.entry((capitals.clone(), leaf.index.saturating_add(row))).or_insert(rest.len());
        }
        system.push(known.unwrap_or(("", 0)));
        rest.push(leaf);
    }
    if side == Side::Patch && !has_factors(entry, rest.iter().zip(system.iter().map(|s| s.0))) {
        let (profile, what) = (&entry.profile, if stage == Stage::Hull { "patch constant tessfactor outputs" } else { "tessfactor inputs" });
        return Err(report.plain(3502, format_args!("{profile} {what} missing")));
    }
    let leaves = rest;
    let kinds: Vec<Kind> = system.iter().map(|s| match s.1 {
        12 => Kind::Made,
        11 => Kind::Target,
        _ if side == Side::Patch => Kind::Own,
        1 => Kind::Position,
        2 | 3 => Kind::Distance,
        4 | 5 => Kind::Target,
        7 if (stage, side) == (Stage::Pixel, Side::In) => Kind::Target,
        7 | 9 | 10 => Kind::Made,
        _ => Kind::Own,
    }).collect();
    let mut put = if (stage, side) == (Stage::Pixel, Side::Out) {
        let one = |(n, l): (usize, &Leaf)| -> Vec<Put> {
            let target = system[n].0 == "SV_Target";
            (0..l.rows).map(|row| Put { leaf: n, row, register: if target { l.index + row } else { NO_REGISTER }, column: 0 }).collect()
        };
        leaves.iter().enumerate().flat_map(one).collect()
    } else {
        pack(&leaves, &kinds, side, (stage, side) == (Stage::Vertex, Side::In))
    };
    if (stage, side) == (Stage::Pixel, Side::In) {
        let made_here = |w: &&Put| matches!(system[w.leaf].0, "SV_IsFrontFace" | "SV_SampleIndex");
        let first = put.iter().filter(made_here).map(|w| (w.register, w.column)).min().unwrap_or((NO_REGISTER, 0));
        if let Some(late) = put.iter().find(|w| (w.register, w.column) > first && !made_here(w)) {
            return Err(report.error(leaves[late.leaf].at, 4576, format_args!("Non system-generated input signature parameter () cannot appear after a system generated value.")));
        }
    }
    if (stage, side) == (Stage::Geometry, Side::In) {
        for w in put.iter_mut().filter(|w| system[w.leaf].1 == 7) {
            w.register = NO_REGISTER;
        }
    }
    let limit = if stage == Stage::Vertex && entry.model == (4, 0) { 16 } else { 32 };
    if let Some(most) = put.iter().filter(|w| w.register != NO_REGISTER).map(|w| w.register + 1).max().filter(|&m| m > limit) {
        let profile = &entry.profile;
        let what = match (side, stage) {
            (Side::Patch, _) => "patch constant output",
            (Side::Out, Stage::Hull) => "control point output",
            (Side::In, Stage::Hull) => "control point input",
            (Side::In, _) => "input",
            _ => "output",
        };
        let (number, noun) = if side == Side::In { (4506, "inputs") } else { (4571, "outputs") };
        return Err(report.plain(number, format_args!("{profile} {what} limit ({limit}) exceeded, shader uses {most} {noun}.")));
    }
    put.sort_by(|a, b| (a.register, a.column).cmp(&(b.register, b.column)).then_with(|| if a.register == NO_REGISTER { leaves[a.leaf].name.cmp(&leaves[b.leaf].name) } else { core::cmp::Ordering::Equal }));
    for w in &put {
        let is = |o: &Put| o.register != w.register && leaves[o.leaf].index + o.row == leaves[w.leaf].index + w.row && leaves[o.leaf].name.eq_ignore_ascii_case(&leaves[w.leaf].name);
        if put.iter().any(|o| o.leaf < w.leaf && is(o)) {
            let (l, index) = (&leaves[w.leaf], leaves[w.leaf].index + w.row);
            return Err(report.error(l.from, 4503, format_args!("output {}{index} used more than once", l.name)));
        }
    }
    let domain = domain_of(&entry.shape);
    let mut last: Option<(Span, u32)> = None;
    for w in &put {
        let (l, (name, number_of)) = (&leaves[w.leaf], system[w.leaf]);
        let index = l.index + w.row;
        let system_number = if side == Side::Patch { factor(number_of, domain, index) } else { number_of };
        let kind = interpolate(l.how, !l.scalar.is_float());
        let kind = if stage == Stage::Pixel && side == Side::In { kind } else { Interpolate::Flat };
        let mask = (((1u32 << l.columns) - 1) << w.column) as u8;
        let own = read(stage, side, name);
        // Which of its kind it is: factors by their index, distances by how many come before.
        let nth = if side == Side::Patch {
            index
        } else {
            let before = |o: &&Put| system[o.leaf].1 == number_of && (leaves[o.leaf].index + o.row, o.register, o.column) < (index, w.register, w.column);
            put.iter().filter(before).map(|o| leaves[o.leaf].columns).sum()
        };
        let place = |c: u32| spot(stage, side, system_number, if side == Side::Patch { nth } else { nth + c }, w.register, w.column + c, kind);
        for c in 0..l.columns {
            let link = match own {
                Some(values) => Link::System(values[c as usize]),
                None if w.register == NO_REGISTER => match name {
                    "SV_Coverage" => Link::Slot { slot: 9, component: 0 },
                    "SV_StencilRef" => Link::Slot { slot: 10, component: 0 },
                    _ => Link::Slot { slot: 8, component: 0 },
                },
                None => {
                    let (slot, component, kind, sys) = place(c);
                    to.slots.push((slot, component, kind, sys));
                    Link::Slot { slot, component }
                }
            };
            if let (Link::Slot { slot, component }, NO_REGISTER) = (link, w.register) {
                to.slots.push((slot, component, Interpolate::Flat, None));
            }
            to.links[(l.first + w.row * l.down + c * l.right) as usize] = link;
        }
        // What stands side by side and comes from one semantic is one element.
        let again = to.elements.last().is_some_and(|e| side == Side::Out && e.index == index && e.name.eq_ignore_ascii_case(&l.name));
        if (last == Some((l.from, w.register)) || again && last.is_some_and(|l| l.1 == w.register)) && w.register != NO_REGISTER && own.is_none() {
            if let Some(e) = to.elements.last_mut() {
                e.mask |= mask;
                continue;
            }
        }
        last = Some((l.from, w.register));
        let (slot, at) = match (own, w.register) {
            (Some(_), _) => (u32::MAX, 0),
            (None, NO_REGISTER) => (to.slots.last().map_or(8, |s| s.0), 0),
            _ => (place(0).0, place(0).1 as u8),
        };
        let mask = if w.register == NO_REGISTER { 1 } else { mask };
        to.elements.push(Semantic { name: l.name.clone(), index, register: w.register, mask, used: 0, number: number(l.scalar), system: system_number, stream, precision: precision(l.scalar), slot, at });
        to.systems.push(own);
    }
    for (at, from) in same {
        to.links[at as usize] = to.links[from as usize];
    }
    Ok(to)
}
