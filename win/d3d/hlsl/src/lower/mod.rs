//! The tree into the shader form: every call inline, each loop unrolled that
//! has to be, structs and arrays taken apart into numbers.
//!
//! * `code.rs`: writes the form and folds what is known; `place.rs`: where a
//!   value stands; `layout.rs`: where its numbers lie in memory.
//! * `value.rs`: expressions; `intrinsics.rs`, `texture.rs`: the functions of
//!   the language and of its objects; `resource.rs`: which register.
//! * `flow.rs`: statements and calls.
//! * `stage.rs`: what the shader takes and gives; `signature.rs`: in which registers.
//! * `live.rs`: leaves out what nobody asks for; `registers.rs`: numbers for
//!   the resources that are left; `reflect.rs`: what the caller wants to know.
//!
//! An array indexed by a number that is not known moves into the shader's own
//! memory if it is large. That is found out on the way, and then everything
//! starts again (`Lower::again`).

mod code;
mod flow;
mod intrinsics;
mod layout;
mod live;
mod place;
mod reflect;
mod registers;
mod resource;
mod signature;
mod stage;
mod system;
mod texture;
mod unset;
mod value;

pub use registers::bindings;
pub use resource::Handle;

use crate::Unit;
use crate::check::Entry;
use crate::names::Names;
use crate::report::{Got, Report, Span};
use crate::tree::{Program, V};
use crate::types::Ty;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::vec::Vec;
use code::Code;
use opos_shader::check::BLOCKS;
use opos_gputypes::front::Class;
use opos_shader::{Partition, Place as Memory, Shape, Stage, Var};
use place::{Place, Vals};
use signature::{Link, Signature};
use stage::Signatures;

/// Where a variable of the source lives.
enum Home {
    /// In variables of the form, from this one on.
    Vars(u32),
    /// It is never written, and stands elsewhere already.
    Place(Place),
    /// At a byte of the shader's own memory, or of the group's.
    Memory(Memory, u32),
}

/// A register's owner.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Slot {
    /// Of `Program::resources`.
    Resource(u32),
    /// The texture of an old sampler.
    Texture(u32),
    /// Of `Program::buffers`.
    Buffer(u32),
}

impl Slot {
    fn class(self, p: &Program) -> Class {
        match self {
            Slot::Buffer(n) => if p.buffers[n as usize].texture { Class::View } else { Class::Constants },
            Slot::Texture(_) => Class::View,
            Slot::Resource(n) => p.object(n, 0).map_or(Class::View, |o| o.kind.class()),
        }
    }

    fn number(self) -> u32 {
        match self {
            Slot::Resource(n) => n * 3,
            Slot::Texture(n) => n * 3 + 1,
            Slot::Buffer(n) => n * 3 + 2,
        }
    }
}

/// What the index of a bound register stands for.
#[derive(Clone, Copy, Debug)]
struct Stated {
    slot: Slot,
    element: u32,
    /// More is added while the shader runs.
    open: bool,
}

/// Where a jump leads.
struct Target {
    /// Set by those who jump, for those who pass by where the way forks.
    flag: Var,
    /// The loops of the form that are open around it.
    outer: usize,
    /// It is the end of such a loop itself.
    breaks: bool,
}

/// A function that is being written.
struct Frame {
    function: crate::tree::F,
    /// The variables of its result.
    result: u32,
    target: usize,
}

/// What a primitive's vertices or a patch's control points hold.
struct List {
    links: Vec<Link>,
    points: bool,
}

/// What both parts of a hull shader share.
#[derive(Default)]
struct Tables {
    data: Vec<u32>,
    at: BTreeMap<(usize, u32, u32), u32>,
}

pub struct Lower<'a> {
    pub c: Code,
    pub p: &'a Program,
    pub report: &'a mut Report,
    pub stage: Stage,
    names: &'a Names,
    entry: &'a Entry,
    homes: BTreeMap<V, Home>,
    frames: Vec<Frame>,
    targets: Vec<Target>,
    /// Targets that lanes jumped to since the list last looked.
    jumped: Vec<usize>,
    /// The same, of jumps that also left a loop of the form; one list for each loop.
    crossed: Vec<Vec<usize>>,
    /// Where `break` and `continue` lead.
    breaks: Vec<usize>,
    nexts: Vec<usize>,
    /// Loops of the form that are open.
    loops: usize,
    /// What is known for the lanes that go on, if some jumped.
    survivors: Vec<(Var, u64)>,
    handles: Vec<Handle>,
    /// By the number of the index' value.
    stated: BTreeMap<u32, Stated>,
    /// All register spaces that the source names, sorted.
    spaces: Vec<u32>,
    /// Variables in the shader's own memory.
    moved: BTreeSet<V>,
    again: bool,
    memory: BTreeMap<V, u32>,
    tables: Tables,
    depth: u32,
    /// Something needs a number that a loop around it does not know.
    wants_literal: bool,
    /// The place that is looked for is written.
    writing: bool,
    /// Whether a loop inside ends the try to unroll.
    trying: bool,
    /// The loops that are unrolled here: whether it was known each time that they go on.
    unrolled: Vec<bool>,
    /// An index beyond its array ends the innermost of them.
    beyond: bool,
    /// Of the targets jumped to, the one furthest out.
    furthest: usize,
    /// The work that asks for the values that are read.
    reading: Span,
    /// Streams that get vertices, a bit each.
    emits: u8,
    /// Whether a structured buffer's counter goes up or down, by its name.
    counters: BTreeMap<u32, bool>,
    lists: Vec<List>,
    streams: Vec<(Ty, Signature)>,
    returns: BTreeMap<crate::tree::F, bool>,
    signatures: Signatures,
    /// By the first value of what was read of a constant buffer: the byte.
    reads: BTreeMap<u32, u32>,
    /// By a bool's value: the word it was in a structured buffer, any but 0.
    masks: BTreeMap<u32, opos_shader::Value>,
    // What helpers ask of the entry.
    pub model: (u8, u8),
    pub profile: &'a str,
    pub flags: u32,
    pub partition: Partition,
}

/// One shader, not yet bound.
struct Written {
    shader: opos_shader::Shader,
    stated: BTreeMap<u32, Stated>,
    reads: BTreeMap<u32, u32>,
    links: Signatures,
    unset: unset::Unset,
}

/// Times everything may start again.
const ROUNDS: usize = 12;

/// The checked source as a unit.
pub fn lower(p: &Program, names: &Names, report: &mut Report, entry: &Entry) -> Got<Unit> {
    let mut moved = BTreeSet::new();
    let mut round = 0;
    loop {
        round += 1;
        let mut tables = Tables::default();
        let mut again = false;
        let mut parts = Vec::new();
        for part in [Some(entry.function), entry.patch].into_iter().flatten() {
            let mut l = Lower::new(p, names, report, entry, moved.clone(), core::mem::take(&mut tables));
            l.write_shader(part, Some(part) == entry.patch && part != entry.function)?;
            again |= l.again;
            moved = core::mem::take(&mut l.moved);
            tables = core::mem::take(&mut l.tables);
            if let Some(wrong) = l.c.wrong {
                return Err(l.report.plain(8000, format_args!("internal error: {wrong}")));
            }
            let shader = core::mem::replace(&mut l.c.shader, Code::new(entry.stage).shader);
            parts.push(Written { shader, stated: core::mem::take(&mut l.stated), reads: core::mem::take(&mut l.reads), links: l.take_signatures(), unset: core::mem::take(&mut l.c.unset) });
        }
        if again && round < ROUNDS {
            continue;
        }
        return registers::finish(p, names, report, entry, parts, tables.data);
    }
}

impl<'a> Lower<'a> {
    fn new(p: &'a Program, names: &'a Names, report: &'a mut Report, entry: &'a Entry, moved: BTreeSet<V>, tables: Tables) -> Lower<'a> {
        Lower {
            c: Code::new(entry.stage),
            p,
            report,
            stage: entry.stage,
            names,
            entry,
            homes: BTreeMap::new(),
            frames: Vec::new(),
            targets: Vec::new(),
            jumped: Vec::new(),
            crossed: Vec::new(),
            breaks: Vec::new(),
            nexts: Vec::new(),
            loops: 0,
            survivors: Vec::new(),
            handles: Vec::new(),
            stated: BTreeMap::new(),
            spaces: registers::spaces(p),
            moved,
            again: false,
            memory: BTreeMap::new(),
            tables,
            depth: 0,
            wants_literal: false,
            writing: false,
            trying: false,
            unrolled: Vec::new(),
            beyond: false,
            furthest: usize::MAX,
            reading: Span::default(),
            emits: 0,
            counters: BTreeMap::new(),
            lists: Vec::new(),
            streams: Vec::new(),
            returns: BTreeMap::new(),
            signatures: Signatures::default(),
            reads: BTreeMap::new(),
            masks: BTreeMap::new(),
            model: entry.model,
            profile: &entry.profile,
            flags: entry.flags,
            partition: if let Shape::Hull { tess, .. } = &entry.shape { tess.partition } else { Partition::Whole },
        }
    }

    /// Goes one deeper; `Lower::depth` is brought back by the caller.
    fn deeper(&mut self, at: Span) -> Got<()> {
        self.depth += 1;
        if self.depth > DEEP {
            return Err(self.report.error(at, 3000, format_args!("the shader is too complex: calls, statements and expressions nest too deep")));
        }
        if self.c.work > WORK || self.c.kept > KEPT || self.c.shader.values.len() > KEPT || self.c.shader.blocks.len() > BLOCKS * 3 / 4 {
            return Err(self.report.error(at, 3511, format_args!("the shader is too complex: too many instructions")));
        }
        Ok(())
    }

    fn vals(&mut self, first: u32, count: u32) -> Vals {
        (first..first + count).map(|n| self.c.get(Var(n))).collect()
    }
}

/// How deep the functions here may call each other.
const DEEP: u32 = 256;
/// Instructions written at most, those taken back too.
const WORK: usize = 1 << 22;
/// Those that stand, and the values they make: their size is what a shader takes of memory.
const KEPT: usize = 1 << 18;
