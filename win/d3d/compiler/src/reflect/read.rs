//! What a container says of its shader, read without trust: every place is
//! checked before it is followed, types may not hold themselves, and lists that
//! many share are counted each time.

use alloc::collections::BTreeMap;
use alloc::vec;
use alloc::vec::Vec;
use core::ffi::CStr;
use core::ops::Range;
use opos_dxcontainer::{Container, Element, MinPrecision, Signature, names};

/// Direct3D 9's bytecode, beside that of the profiles `4_0_level_9_*`.
pub(crate) const AON9: opos_dxcontainer::Name = *b"Aon9";

/// Bounds of what a container may make of itself.
mod limit {
    /// Structures inside structures.
    pub const NESTING: usize = 64;
    /// Variables, and members of types.
    pub const ENTRIES: usize = 1 << 18;
}

/// A text of the container: where it begins. There is a 0 behind it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Name(usize);

#[derive(Clone, Debug)]
pub struct Buffer {
    pub name: Option<Name>,
    /// D3D_CBUFFER_TYPE.
    pub kind: u32,
    pub size: u32,
    pub flags: u32,
    /// Of [`Reflection::variables`].
    pub variables: Range<usize>,
}

#[derive(Clone, Debug)]
pub struct Variable {
    pub name: Option<Name>,
    pub buffer: usize,
    pub offset: u32,
    pub size: u32,
    /// D3D_SHADER_VARIABLE_FLAGS.
    pub flags: u32,
    /// Of [`Reflection::kinds`].
    pub kind: usize,
    /// Where in the container its first value stands.
    pub default: Option<usize>,
    /// The first texture and how many, the first sampler and how many.
    pub resources: [u32; 4],
}

#[derive(Clone, Debug)]
pub struct Kind {
    /// D3D_SHADER_VARIABLE_CLASS and _TYPE.
    pub class: u32,
    pub number: u32,
    pub rows: u32,
    pub columns: u32,
    pub elements: u32,
    /// Only models 5.x say one.
    pub name: Option<Name>,
    /// Of [`Reflection::members`].
    pub members: Range<usize>,
    /// Of classes and interfaces, all of [`Reflection::kinds`].
    pub sub: Option<usize>,
    pub base: Option<usize>,
    pub interfaces: Vec<usize>,
}

#[derive(Clone, Debug)]
pub struct Member {
    pub name: Option<Name>,
    pub kind: usize,
    pub offset: u32,
}

/// What is bound; the fields of D3D12_SHADER_INPUT_BIND_DESC.
#[derive(Clone, Debug)]
pub struct Binding {
    pub name: Option<Name>,
    pub kind: u32,
    pub returns: u32,
    pub dimension: u32,
    pub samples: u32,
    pub at: u32,
    pub count: u32,
    pub flags: u32,
    pub space: u32,
    pub id: u32,
}

/// One register of a signature; the fields of D3D11_SIGNATURE_PARAMETER_DESC.
#[derive(Clone, Debug)]
pub struct Parameter {
    pub name: Name,
    pub index: u32,
    pub register: u32,
    /// D3D_NAME.
    pub system: u32,
    pub component: u32,
    pub mask: u8,
    pub used: u8,
    pub stream: u32,
    pub precision: u32,
}

/// `STAT`'s words by their place; 4.x has the first 29.
pub mod stat {
    pub const WORDS: usize = 37;
    pub const OLD: usize = 29;

    pub const INSTRUCTIONS: usize = 0;
    pub const TEMPS: usize = 1;
    pub const DEFS: usize = 2;
    pub const DCLS: usize = 3;
    pub const FLOATS: usize = 4;
    pub const INTS: usize = 5;
    pub const UINTS: usize = 6;
    pub const STATIC_FLOW: usize = 7;
    pub const DYNAMIC_FLOW: usize = 8;
    pub const MACROS: usize = 9;
    pub const TEMP_ARRAYS: usize = 10;
    pub const ARRAYS: usize = 11;
    pub const CUTS: usize = 12;
    pub const EMITS: usize = 13;
    pub const SAMPLES: usize = 14;
    pub const LOADS: usize = 15;
    pub const COMPARES: usize = 16;
    pub const BIASES: usize = 17;
    pub const GRADIENTS: usize = 18;
    pub const MOVS: usize = 19;
    pub const MOVCS: usize = 20;
    pub const CONVERSIONS: usize = 21;
    pub const BITWISE: usize = 22;
    pub const INPUT_PRIMITIVE: usize = 23;
    pub const TOPOLOGY: usize = 24;
    pub const MOST_VERTICES: usize = 25;
    pub const EACH_SAMPLE: usize = 28;
    pub const INSTANCES: usize = 29;
    pub const CONTROL_POINTS: usize = 30;
    pub const HULL_OUTPUT: usize = 31;
    pub const PARTITIONING: usize = 32;
    pub const DOMAIN: usize = 33;
    pub const BARRIERS: usize = 34;
    pub const INTERLOCKED: usize = 35;
    pub const STORES: usize = 36;
}

/// Everything reflection says.
#[derive(Clone, Debug, Default)]
pub struct Reflection {
    bytes: Vec<u8>,
    /// The program's type, major and minor version, as the bytecode has them.
    pub version: u32,
    /// It says what it uses: there is an `RDEF`.
    pub defined: bool,
    pub flags: u32,
    pub creator: Option<Name>,
    /// Of [`stat`], all of them.
    pub counts: Vec<u32>,
    pub buffers: Vec<Buffer>,
    pub variables: Vec<Variable>,
    pub kinds: Vec<Kind>,
    pub members: Vec<Member>,
    pub bindings: Vec<Binding>,
    pub inputs: Vec<Parameter>,
    pub outputs: Vec<Parameter>,
    pub patch: Vec<Parameter>,
    /// D3D_SHADER_REQUIRES_*.
    pub needs: u64,
    /// D3D_FEATURE_LEVEL.
    pub level: u32,
    pub threads: [u32; 3],
    pub interface_slots: u32,
}

impl Reflection {
    /// None if it is not a shader, or says nonsense of itself.
    pub fn read(c: &Container) -> Option<Reflection> {
        let code = Head::read(c.tokens()?)?;
        let mut all = Reflection { bytes: c.bytes().to_vec(), version: code.version, threads: code.threads, counts: vec![0; stat::WORDS], ..Reflection::default() };
        if let Some(part) = c.part(names::RDEF) {
            all.defined = true;
            Definitions { bytes: c.bytes(), part, into: &mut all, sizes: Sizes::OLD, known: BTreeMap::new() }.read()?;
        }
        if let Some(part) = c.part(names::STAT) {
            if part.len() != 4 * stat::OLD && part.len() != 4 * stat::WORDS {
                return None;
            }
            all.counts.iter_mut().zip(part.as_chunks::<4>().0).for_each(|(to, w)| *to = u32::from_le_bytes(*w));
        }
        let has = |names: &[opos_dxcontainer::Name]| names.iter().any(|&n| c.part(n).is_some());
        if !has(&[names::ISGN, names::ISG1]) || !has(&[names::OSGN, names::OSG5, names::OSG1]) {
            return None;
        }
        let pixel = code.version >> 16 == 0;
        let list = |s: Signature, targets| s.iter().map(|e| parameter(c.bytes(), &e, targets)).collect();
        all.inputs = list(c.inputs().ok()?, false);
        all.outputs = list(c.outputs().ok()?, pixel);
        all.patch = list(c.patch().ok()?, false);
        all.needs = c.features() & feature::SAID | code.needs;
        all.level = match (c.part(AON9), code.version & 0xff) {
            (Some(old), _) => old_level(old)?,
            _ if all.needs & feature::UAVS_64 != 0 => 0xb100,
            (_, 0x40) => 0xa000,
            (_, 0x41) => 0xa100,
            _ => 0xb000,
        };
        Some(all)
    }

    /// A name with the 0 behind it.
    pub fn text(&self, name: Name) -> &CStr {
        CStr::from_bytes_until_nul(&self.bytes[name.0..]).unwrap_or_default()
    }

    /// The container.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

/// The bits of `SFI0` that reflection repeats, and what the code adds.
mod feature {
    pub const UAVS_64: u64 = 8;
    pub const SAID: u64 = 0x3ffd;
    /// What the bits of dcl_globalFlags say of it: doubles, early depth, least
    /// precision, and 11.1's doubles and shader extensions.
    pub const FLAGS: [(u32, u32); 5] = [(12, 0), (13, 1), (16, 4), (17, 5), (18, 6)];
}

/// The feature level that Direct3D 9's bytecode is for: 2.x is 9_3's.
fn old_level(part: &[u8]) -> Option<u32> {
    let w = |n: usize| part.get(4 * n..4 * n + 4)?.try_into().ok().map(u32::from_le_bytes);
    let (size, bytes, at) = (w(0)? as usize, w(2)? as usize, w(3)? as usize);
    let version = part.get(at..at.checked_add(bytes)?)?.first_chunk().map(|v| u32::from_le_bytes(*v))?;
    (size == part.len()).then_some(if version & 0xff == 0 { 0x9100 } else { 0x9300 })
}

fn parameter(bytes: &[u8], e: &Element, targets: bool) -> Parameter {
    /// D3D_NAME_TARGET and the ones behind it; their parts say 0.
    const TARGETS: [&str; 7] = ["SV_Target", "SV_Depth", "SV_Coverage", "SV_DepthGreaterEqual", "SV_DepthLessEqual", "SV_StencilRef", "SV_InnerCoverage"];
    let target = TARGETS.iter().position(|t| targets && e.name.eq_ignore_ascii_case(t));
    Parameter {
        name: Name(e.name.as_ptr().addr() - bytes.as_ptr().addr()), // a name lies in the container
        index: e.index,
        register: e.register,
        system: target.map_or(e.system, |n| 64 + n as u32),
        component: e.component as u32,
        mask: e.mask,
        used: e.used,
        stream: e.stream,
        precision: match e.precision {
            MinPrecision::Full => 0,
            MinPrecision::Float16 => 1,
            MinPrecision::Float10 => 2,
            MinPrecision::Sint16 => 4,
            MinPrecision::Uint16 => 5,
            MinPrecision::Any16 => 0xf0,
            MinPrecision::Any10 => 0xf1,
        },
    }
}

/// What the bytecode's first words say.
#[derive(Default)]
struct Head {
    version: u32,
    /// Bits of `SFI0`.
    needs: u64,
    threads: [u32; 3],
}

impl Head {
    fn read(code: &[u8]) -> Option<Head> {
        // D3D10_SB_OPCODE_CUSTOMDATA, whose length is a word of its own,
        // D3D10_SB_OPCODE_DCL_GLOBAL_FLAGS, D3D11_SB_OPCODE_DCL_THREAD_GROUP.
        const CUSTOM: u32 = 0x35;
        const FLAGS: u32 = 0x6a;
        const THREADS: u32 = 0x9b;
        let words = code.as_chunks::<4>().0;
        let word = |at: usize| words.get(at).map(|w| u32::from_le_bytes(*w));
        let mut head = Head { version: word(0)?, ..Head::default() };
        let end = words.len().min(word(1)? as usize);
        let mut at = 2;
        while at < end {
            let first = word(at)?;
            let length = if first & 0x7ff == CUSTOM { word(at + 1)? as usize } else { (first >> 24 & 0x7f) as usize };
            match first & 0x7ff {
                FLAGS => head.needs = feature::FLAGS.iter().map(|(flag, need)| u64::from(first >> flag & 1) << need).sum(),
                THREADS => head.threads = [word(at + 1)?, word(at + 2)?, word(at + 3)?],
                _ => {}
            }
            at += length.max(1);
        }
        Some(head)
    }
}

/// Marks of a longer header, of 5.0 and of 5.1.
const RD11: u32 = u32::from_le_bytes(*b"RD11");
const RD11_1: u32 = u32::from_le_bytes(*b"\x13\x13D%");

/// How long the records of `RDEF` are, in words.
#[derive(Clone, Copy)]
struct Sizes {
    binding: usize,
    variable: usize,
    kind: usize,
}

impl Sizes {
    const OLD: Sizes = Sizes { binding: 8, variable: 6, kind: 4 };
}

/// Reads `RDEF`.
struct Definitions<'a> {
    /// The container, and the part of it.
    bytes: &'a [u8],
    part: &'a [u8],
    into: &'a mut Reflection,
    sizes: Sizes,
    /// Types by their places; none while its members are read.
    known: BTreeMap<u32, Option<usize>>,
}

impl Definitions<'_> {
    fn words<const N: usize>(&self, at: usize) -> Option<[u32; N]> {
        let bytes = self.part.get(at..at.checked_add(4 * N)?)?.as_chunks::<4>().0;
        Some(core::array::from_fn(|i| u32::from_le_bytes(bytes[i])))
    }

    /// The place of entry `n` in a list.
    fn entry(&self, list: u32, n: usize, words: usize) -> Option<usize> {
        n.checked_mul(4 * words)?.checked_add(list as usize)
    }

    /// 0 is no name.
    fn name(&self, at: u32) -> Option<Option<Name>> {
        if at == 0 {
            return Some(None);
        }
        let text = CStr::from_bytes_until_nul(self.part.get(at as usize..)?).ok()?;
        Some(Some(Name(text.as_ptr().addr() - self.bytes.as_ptr().addr())))
    }

    fn read(&mut self) -> Option<()> {
        let [buffers, buffers_at, bindings, bindings_at, _version, flags, creator] = self.words(0)?;
        self.into.flags = flags;
        self.into.creator = self.name(creator)?;
        // The header's size and those of the records; the last word counts the
        // slots of interfaces.
        if let Some([RD11 | RD11_1, header, buffer, binding, variable, kind, member, slots]) = self.words(28) {
            if (header, buffer, variable, kind, member) != (60, 24, 40, 36, 12) || !matches!(binding, 32 | 40) {
                return None;
            }
            self.sizes = Sizes { binding: binding as usize / 4, variable: 10, kind: 9 };
            self.into.interface_slots = slots;
        }
        for n in 0..buffers as usize {
            let [name, count, list, size, flags, kind] = self.words(self.entry(buffers_at, n, 6)?)?;
            let from = self.into.variables.len();
            for v in 0..count as usize {
                let v = self.variable(self.entry(list, v, self.sizes.variable)?, n)?;
                self.into.variables.push(v);
                if self.into.variables.len() > limit::ENTRIES {
                    return None;
                }
            }
            let name = self.name(name)?;
            self.into.buffers.push(Buffer { name, kind, size, flags, variables: from..self.into.variables.len() });
        }
        for n in 0..bindings as usize {
            let at = self.entry(bindings_at, n, self.sizes.binding)?;
            let [name, kind, returns, dimension, samples, place, count, flags] = self.words(at)?;
            // Before 5.1 there were no spaces, and the place is the number.
            let [space, id] = if self.sizes.binding == 10 { self.words(at + 32)? } else { [0, place] };
            let name = self.name(name)?;
            self.into.bindings.push(Binding { name, kind, returns, dimension, samples, at: place, count, flags, space, id });
        }
        Some(())
    }

    fn variable(&mut self, at: usize, buffer: usize) -> Option<Variable> {
        let [name, offset, size, flags, kind, default] = self.words(at)?;
        let resources = if self.sizes.variable == 10 { self.words(at + 24)? } else { [u32::MAX, 0, u32::MAX, 0] };
        let default = match default as usize {
            0 => None,
            at => {
                let value = self.part.get(at..at.checked_add(size as usize)?)?;
                Some(value.as_ptr().addr() - self.bytes.as_ptr().addr())
            }
        };
        Some(Variable { name: self.name(name)?, buffer, offset, size, flags, kind: self.kind(kind, 0)?, default, resources })
    }

    fn kind(&mut self, at: u32, depth: usize) -> Option<usize> {
        if let Some(&known) = self.known.get(&at) {
            return known; // none: it would hold itself
        }
        if depth > limit::NESTING {
            return None;
        }
        self.known.insert(at, None);
        let [first, second, third, list] = self.words(at as usize)?;
        let mut kind = Kind { class: first & 0xffff, number: first >> 16, rows: second & 0xffff, columns: second >> 16, elements: third & 0xffff, name: None, members: 0..0, sub: None, base: None, interfaces: Vec::new() };
        let mut members = Vec::new();
        for n in 0..(third >> 16) as usize {
            let [name, of, offset] = self.words(self.entry(list, n, 3)?)?;
            members.push(Member { name: self.name(name)?, kind: self.kind(of, depth + 1)?, offset });
        }
        if self.sizes.kind == 9 {
            let [sub, base, interfaces, list, name] = self.words(at as usize + 16)?;
            let mut other = |at| if at == 0 { Some(None) } else { self.kind(at, depth + 1).map(Some) };
            (kind.sub, kind.base) = (other(sub)?, other(base)?);
            for n in 0..interfaces as usize {
                let [of] = self.words(self.entry(list, n, 1)?)?;
                kind.interfaces.push(self.kind(of, depth + 1)?);
                self.room(kind.interfaces.len())?;
            }
            kind.name = self.name(name)?;
        }
        self.room(members.len())?;
        let from = self.into.members.len();
        self.into.members.extend(members);
        kind.members = from..self.into.members.len();
        self.into.kinds.push(kind);
        self.known.insert(at, Some(self.into.kinds.len() - 1));
        Some(self.into.kinds.len() - 1)
    }

    fn room(&self, more: usize) -> Option<()> {
        (self.into.members.len() + more <= limit::ENTRIES).then_some(())
    }
}
