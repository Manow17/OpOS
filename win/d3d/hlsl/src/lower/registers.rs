//! Numbers for the registers of what is left of a shader, as fxc gives them:
//! those that the source names first, then the lowest that are free.

use super::live::{Moved, shorten};
use super::reflect;
use super::{Slot, Stated, Written};
use crate::Unit;
use crate::check::Entry;
use crate::check::bind::{bytes, tight};
use crate::names::Names;
use crate::report::{Got, Report, Span};
use crate::tree::{Buffer, Program, Role, V};
use crate::types::{Kind, NO_END, Ty, Type, Types};
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::vec::Vec;
use opos_gputypes::front::{Binding, Class, Facts, Where};
use opos_shader::{Bound, Op, Place, Shader, Shape, Stage, Value};

/// Registers of a constant buffer.
const ROWS: u32 = 4096;

/// What of a slot the shaders use.
#[derive(Clone, Default, Debug)]
pub struct Use {
    pub elements: BTreeSet<u32>,
    /// Which one is decided while the shader runs.
    pub open: bool,
}

/// Every slot that is used, and its first register.
pub type Given = BTreeMap<Slot, (Use, u32)>;

fn table(class: Class, space: usize) -> u32 {
    class as u32 + 4 * space as u32
}

/// The spaces the source names, and 0.
pub fn spaces(p: &Program) -> Vec<u32> {
    let resources = p.resources.iter().flat_map(|r| [r.register, r.texture]);
    let all: BTreeSet<u32> = resources.chain(p.buffers.iter().map(|b| b.register)).flatten().map(|r| r.1).chain([0]).collect();
    all.into_iter().collect()
}

fn used_spaces(facts: &Facts) -> Vec<u32> {
    let all: BTreeSet<u32> = facts.resources.iter().map(|r| r.space).collect();
    all.into_iter().collect()
}

/// See `Unit::bindings`.
pub fn bindings(facts: &Facts) -> Vec<Binding> {
    let spaces = used_spaces(facts);
    let mut all = Vec::new();
    for (n, &space) in spaces.iter().enumerate() {
        for class in [Class::Constants, Class::View, Class::Access, Class::Sampler] {
            if facts.resources.iter().any(|r| (r.class, r.space) == (class, space)) {
                all.push(Binding { class, space, first: 0, count: u32::MAX, to: Where::Table { word: table(class, n), first: 0 } });
            }
        }
    }
    all
}

/// Every register that an operation names.
fn bounds(op: &mut Op, f: &mut dyn FnMut(&mut Bound)) {
    match op {
        Op::Load { from: Place::View(b), .. } | Op::Store { to: Place::View(b), .. } | Op::Atomic { on: Place::View(b), .. } => f(b),
        Op::Sample { view, sampler, .. } | Op::Gather { view, sampler, .. } | Op::LodOf { view, sampler, .. } => {
            f(view);
            f(sampler);
        }
        Op::Fetch { view, .. } | Op::Write { view, .. } | Op::AtomicTexel { view, .. } | Op::Counter { view, .. } | Op::Size { view, .. } | Op::Samples { view: Some(view) } => f(view),
        _ => {}
    }
}

impl Slot {
    pub fn register(self, p: &Program) -> Option<(u32, u32)> {
        match self {
            Slot::Buffer(n) => p.buffers[n as usize].register,
            Slot::Resource(n) => p.resources[n as usize].register,
            Slot::Texture(n) => p.resources[n as usize].texture,
        }
    }

    pub fn space(self, p: &Program) -> u32 {
        self.register(p).map_or(0, |r| r.1)
    }

    /// How many registers it has.
    pub fn count(self, p: &Program) -> u32 {
        match self {
            Slot::Buffer(n) => p.buffers[n as usize].count,
            Slot::Resource(n) | Slot::Texture(n) => match &p.resources[n as usize].parts[..] {
                [] => count(&p.types, p.var(p.resources[n as usize].var).ty),
                parts => parts.len() as u32,
            },
        }
    }

    pub fn at(self, p: &Program) -> Span {
        match self {
            Slot::Buffer(n) => p.buffers[n as usize].at,
            Slot::Resource(n) | Slot::Texture(n) => p.var(p.resources[n as usize].var).at,
        }
    }

    pub fn name<'a>(self, p: &Program, names: &'a Names) -> &'a str {
        match self {
            Slot::Buffer(n) => names.str(p.buffers[n as usize].name),
            Slot::Resource(n) | Slot::Texture(n) => names.str(p.var(p.resources[n as usize].var).name),
        }
    }

    pub fn is_table_buffer(self, p: &Program) -> bool {
        match self {
            Slot::Buffer(n) => p.buffers[n as usize].texture,
            _ => false,
        }
    }
}

fn count(types: &Types, t: Ty) -> u32 {
    match types.get(t) {
        Type::Array(_, NO_END) => NO_END,
        Type::Array(of, n) => count(types, of).saturating_mul(n),
        _ => 1,
    }
}

/// Every slot there is.
fn declared(p: &Program) -> Vec<Slot> {
    let old = |&n: &u32| (0..p.resources[n as usize].parts.len().max(1)).any(|k| p.object(n, k as u32).is_some_and(|o| o.kind.is_old_sampler()));
    let all = 0..p.resources.len() as u32;
    let buffers = (0..p.buffers.len() as u32).map(Slot::Buffer);
    buffers.chain(all.clone().map(Slot::Resource)).chain(all.filter(old).map(Slot::Texture)).collect()
}

struct Giving<'a> {
    p: &'a Program,
    names: &'a Names,
    report: &'a mut Report,
    entry: &'a Entry,
    /// The first register behind a pixel shader's targets.
    targets: u32,
}

impl Giving<'_> {
    /// Registers of one class in one space.
    fn give(&mut self, class: Class, space: u32, used: &BTreeMap<Slot, Use>, to: &mut Given) -> Got<()> {
        let p = self.p;
        let (new, letter) = (self.entry.model >= (5, 1), ['b', 't', 'u', 's'][class as usize]);
        let here = |s: &Slot| s.class(p) == class && s.space(p) == space;
        let mut taken: Vec<(u32, u32, bool)> = Vec::new(); // first, count, used
        for s in declared(p).into_iter().filter(here) {
            let (Some((first, _)), is_used) = (s.register(p), used.contains_key(&s)) else { continue };
            if new && !is_used {
                continue;
            }
            let count = s.count(p);
            let last = first.saturating_add(count);
            if let Some(both) = taken.iter().find(|t| is_used && t.2 && first < t.0.saturating_add(t.1) && t.0 < last) {
                let n = first.max(both.0);
                return Err(match class {
                    Class::Constants => self.report.plain(4578, format_args!("cbuffer bank {n} used more than once")),
                    _ => self.report.error(s.at(p), 4500, format_args!("overlapping register semantics not yet implemented '{letter}{n}'")),
                });
            }
            taken.push((first, count, is_used));
            if is_used {
                to.insert(s, (used[&s].clone(), first));
            }
        }
        let mut free: Vec<Slot> = used.keys().copied().filter(|s| here(s) && s.register(p).is_none()).collect();
        // `$Globals`, `$Params`, buffers; resources: as declared.
        free.sort_by_key(|&s| {
            let number = match s {
                Slot::Buffer(n) => match self.names.str(p.buffers[n as usize].name) {
                    "$Params" => 1,
                    _ => n * 2,
                },
                Slot::Resource(n) | Slot::Texture(n) => n,
            };
            let first = if used[&s].open { 0 } else { used[&s].elements.first().copied().unwrap_or(0) };
            match class {
                Class::View if new => (u32::from(s.is_table_buffer(p)), first, number),
                Class::View => (u32::from(!s.is_table_buffer(p)), 0, number),
                Class::Sampler if !new => (u32::MAX - s.count(p), 0, number),
                Class::Constants => (0, 0, number),
                _ => (0, if new { first } else { 0 }, number),
            }
        });
        let least = if class == Class::Access && !new { self.targets } else { 0 };
        for s in free {
            if let (Slot::Resource(n), Class::Sampler) = (s, class) {
                if let Some(other) = p.resources[n as usize].other {
                    let word = self.names.str(other);
                    return Err(self.report.error(s.at(p), 4509, format_args!("invalid register semantic '{word}', or variable must be bound to multiple register banks (s register binding required)")));
                }
            }
            let count = match used[&s].elements.last() {
                // Of samplers those behind the last that is used take no room.
                Some(last) if class == Class::Sampler && !new && !used[&s].open => last + 1,
                _ => s.count(p),
            };
            let mut first = least;
            while let Some(t) = taken.iter().find(|t| first < t.0.saturating_add(t.1) && t.0 < first.saturating_add(count)) {
                first = t.0.saturating_add(t.1);
                if first == u32::MAX {
                    let name = s.name(p, self.names);
                    return Err(self.report.error(s.at(p), 4509, format_args!("no register is free for '{name}'")));
                }
            }
            taken.push((first, count, true));
            to.insert(s, (used[&s].clone(), first));
        }
        self.limits(class, to)
    }

    /// What cannot be, but is no fault as long as nobody uses it.
    fn sound(&mut self, slot: Slot, element: u32) -> Got<()> {
        let (p, profile, model) = (self.p, &self.entry.profile, self.entry.model);
        let at = slot.at(p);
        if let Slot::Buffer(n) = slot {
            return self.sound_buffer(&p.buffers[n as usize]);
        }
        let Some(o) = object(p, slot, element) else { return Ok(()) };
        let old = |k: Kind| if k == Kind::TextureCubeArray { Some("TextureCubeArray") } else if k.is_multisampled() && o.count == 0 { Some("Unsized MSAA") } else { None };
        if o.kind.is_multisampled() && o.count > 32 {
            return Err(self.report.error(at, 4539, format_args!("texture2DMS cannot be more than 32 samples")));
        }
        if let Some(what) = old(o.kind).filter(|_| model == (4, 0)) {
            return Err(self.report.error(at, 4539, format_args!("{what} textures aren't supported on this target")));
        }
        let size = tight(&p.types, o.of).0;
        if o.kind.is_structured() && size > 2048 {
            return Err(self.report.error(at, 4599, format_args!("structured buffer elements cannot be larger than 2048 bytes in {profile} (actual size {size} bytes)")));
        }
        if o.kind.is_access() && self.no_access() && slot.register(p).is_none() {
            return Err(self.report.error(at, 4585, format_args!("maximum {profile} UAV register index (0) exceeded - note that the target doesn't support UAVs")));
        }
        Ok(())
    }

    /// Before shader model 5 only compute shaders write to anything, to one thing.
    fn no_access(&self) -> bool {
        self.entry.model.0 < 5 && self.entry.stage != Stage::Compute
    }

    fn sound_buffer(&mut self, b: &Buffer) -> Got<()> {
        let p = self.p;
        let place = |v: V| match p.var(v).role {
            Role::Constant { offset, .. } => (offset, offset.saturating_add(bytes(&p.types, p.var(v).ty))),
            _ => (0, 0),
        };
        let mut wrong = Ok(());
        let mut all = b.members.clone();
        all.sort_by_key(|&v| place(v).0);
        for pair in all.windows(2).filter(|w| place(w[1]).0 < place(w[0]).1) {
            let v = if place(pair[0]).0 == place(pair[1]).0 { pair[0].min(pair[1]) } else { pair[1] };
            wrong = Err(self.report.error(p.var(v).at, 4019, format_args!("multiple variables found with the same user-specified location")));
        }
        wrong?;
        let (rows, name) = (b.bytes / 16, self.names.str(b.name));
        if rows <= ROWS || b.texture {
            return Ok(());
        }
        let first = b.members.first().filter(|&&v| place(v).1 > ROWS * 16 && name != "$Globals").map(|&v| p.var(v).at);
        Err(match first.or(b.whole.map(|_| b.at)) {
            Some(at) => self.report.error(at, 4601, format_args!("the size of constant buffer {name} is {rows} 16-byte entries, which exceeds maximum allowed size of {ROWS} entries")),
            None => self.report.plain(8000, format_args!("a constant buffer has {ROWS} registers at most")),
        })
    }

    /// No register beyond those a model has.
    fn limits(&mut self, class: Class, given: &Given) -> Got<()> {
        let p = self.p;
        if self.entry.model >= (5, 1) {
            return Ok(());
        }
        let most = match class {
            Class::Constants => 14,
            Class::View => 128,
            Class::Access if self.no_access() => 0,
            Class::Access if self.entry.model < (5, 0) => 1,
            Class::Access => 64,
            Class::Sampler => 16,
        };
        for (s, (used, first)) in given.iter().filter(|g| g.0.class(p) == class) {
            let last = first.saturating_add(if used.open { s.count(p) - 1 } else { used.elements.last().copied().unwrap_or(0) });
            if last < most {
                continue;
            }
            let profile = &self.entry.profile;
            return Err(match class {
                Class::Constants => self.report.plain(4567, format_args!("maximum cbuffer exceeded. target has {most} slots, manual bind to slot {last} failed")),
                _ => {
                    let what = ["", "texture", "UAV", "sampler"][class as usize];
                    self.report.error(s.at(p), 4509, format_args!("maximum {what} register index exceeded, target has {most} slots, manual bind to slot {last} failed ({profile})"))
                }
            });
        }
        Ok(())
    }
}

/// What a shader has left, and what its numbers are about.
pub struct Short {
    pub shader: Shader,
    pub stated: BTreeMap<u32, Stated>,
    /// Bytes of constant buffers, by the first value read there.
    pub reads: BTreeMap<u32, u32>,
}

fn move_keys<T: Copy>(all: &BTreeMap<u32, T>, moved: &Moved) -> BTreeMap<u32, T> {
    all.iter().filter_map(|(k, &v)| Some((*moved.get(k)?, v))).collect()
}

pub fn finish(p: &Program, names: &Names, report: &mut Report, entry: &Entry, parts: Vec<Written>, data: Vec<u32>) -> Got<Unit> {
    let mut signatures = Vec::new();
    let mut shorts = Vec::new();
    for w in parts {
        let (shader, moved) = shorten(&w.shader);
        if let Some((v, at)) = w.unset.wanted(&|n| moved.contains_key(&n)) {
            return Err(report.error(at, 4000, format_args!("variable '{}' used without having been completely initialized", names.str(p.var(v).name))));
        }
        shorts.push(Short { shader, stated: move_keys(&w.stated, &moved), reads: move_keys(&w.reads, &moved) });
        signatures.push(w.links);
    }
    let mut used: BTreeMap<Slot, Use> = BTreeMap::new();
    for s in &mut shorts {
        let stated = &s.stated;
        for i in s.shader.blocks.iter_mut().flatten() {
            bounds(&mut i.op, &mut |b| {
                if let Some(x) = stated.get(&b.index.0) {
                    let u = used.entry(x.slot).or_default();
                    u.elements.insert(x.element);
                    u.open |= x.open;
                }
            });
        }
    }
    let targets = if entry.stage == Stage::Pixel { signatures[0].outputs.iter().flat_map(|s| &s.elements).filter(|e| e.register != u32::MAX).map(|e| e.register + 1).max().unwrap_or(0) } else { 0 };
    let mut given = Given::new();
    let named = spaces(p);
    let mut g = Giving { p, names, report, entry, targets };
    for &slot in used.keys() {
        for element in used[&slot].elements.clone() {
            g.sound(slot, element)?;
        }
    }
    for class in [Class::Constants, Class::View, Class::Access, Class::Sampler] {
        for &space in &named {
            g.give(class, space, &used, &mut given)?;
        }
    }
    let facts = reflect::facts(p, entry, &shorts, &signatures, &given);
    let spaces = used_spaces(&facts);
    if spaces.len() * 4 > crate::DATA as usize {
        return Err(report.plain(3000, format_args!("too many register spaces are used")));
    }
    for s in &mut shorts {
        let mut numbers: Vec<(Value, u32)> = Vec::new();
        for (&v, x) in s.stated.iter().filter(|x| !x.1.open) {
            if let Some((_, first)) = given.get(&x.slot) {
                numbers.push((Value(v), first + x.element));
            }
        }
        for i in s.shader.blocks.iter_mut().flatten() {
            bounds(&mut i.op, &mut |b| {
                let (class, space) = (b.table % 4, named[b.table as usize / 4]);
                b.table = class + 4 * spaces.binary_search(&space).unwrap_or(0) as u32;
            });
            if let (Op::Const(_, bits), Ok(k)) = (&mut i.op, numbers.binary_search_by_key(&i.first.0, |n| n.0.0)) {
                *bits = numbers[k].1.into();
            }
        }
    }
    let (names_of, constants) = reflect::names(p, names, entry, &shorts, &facts, &given);
    let mut shorts = shorts.into_iter().map(|s| s.shader);
    let shader = shorts.next().unwrap_or_else(|| super::Code::new(entry.stage).shader);
    let mut patch = shorts.next();
    if let Some(Shape::Patch { points, .. }) = patch.as_mut().map(|s| &mut s.shape) {
        if points.is_empty() {
            points.clone_from(&shader.outputs);
        }
    }
    let table = |s: &Shader| s.blocks.iter().flatten().any(|i| matches!(i.op, Op::Load { from: Place::Root(crate::DATA), .. }));
    let data = if table(&shader) || patch.as_ref().is_some_and(table) { data } else { Vec::new() };
    let mut unit = Unit { shader, patch, data, facts, names: names_of, constants };
    unit.shader.per_sample = unit.facts.needs & opos_gputypes::front::needs::SAMPLE_RATE != 0;
    for s in [Some(&unit.shader), unit.patch.as_ref()].into_iter().flatten() {
        if let Err(e) = opos_shader::check(s) {
            return Err(report.plain(8000, format_args!("internal error: the shader is not valid: {e:?}")));
        }
    }
    Ok(unit)
}

/// Whether its elements are listed one by one: before shader model 5.1.
pub fn one_by_one(entry: &Entry) -> bool {
    entry.model < (5, 1)
}

/// The registers a used slot shows to the outside: first element, count.
pub fn ranges(p: &Program, entry: &Entry, slot: Slot, used: &Use) -> Vec<(u32, u32)> {
    let count = slot.count(p);
    if matches!(slot, Slot::Resource(n) | Slot::Texture(n) if !p.resources[n as usize].parts.is_empty()) {
        // Each may be of another kind.
        return used.elements.iter().map(|&n| (n, 1)).collect();
    }
    if !one_by_one(entry) {
        return [(0, count)].into();
    }
    if entry.model.0 < 5 {
        // One range up to the last that is used.
        return [(0, if used.open { count } else { used.elements.last().map_or(0, |n| n + 1) })].into();
    }
    if used.open { (0..count).map(|n| (n, 1)).collect() } else { used.elements.iter().map(|&n| (n, 1)).collect() }
}

/// What kind of object a slot is; none: a buffer of constants.
pub fn object(p: &Program, slot: Slot, element: u32) -> Option<crate::types::Object> {
    match slot {
        Slot::Buffer(_) => None,
        Slot::Resource(n) => p.object(n, element),
        Slot::Texture(n) => {
            let o = p.object(n, element)?;
            let kind = match o.kind {
                Kind::Sampler1D => Kind::Texture1D,
                Kind::Sampler3D => Kind::Texture3D,
                Kind::SamplerCube => Kind::TextureCube,
                _ => Kind::Texture2D,
            };
            Some(crate::types::Object { kind, ..o })
        }
    }
}
