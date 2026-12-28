//! `RDEF`, what reflection says of resources and constants, laid out as
//! Microsoft's compiler does, as far as that can be seen: there are programs
//! that read it themselves.

use crate::{Unit, Variable, VariableKind};
use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use opos_gputypes::Dimension;
use opos_gputypes::front::{Class, Kind, Number, Resource};
use opos_shader::Stage;

const MADE_BY: &str = "OpOS HLSL Compiler";
/// D3DCOMPILE_ENABLE_STRICTNESS's neighbour, which fxc always sets, and what it says of 5.1.
const FLAGS: [u32; 2] = [0x100, 0x500];
const NOTHING: u32 = u32::MAX;

/// Offsets count from the beginning of the part.
struct Part<'a> {
    bytes: Vec<u8>,
    names: BTreeMap<&'a str, u32>,
    /// Types written so far: of whole variables, of members.
    kinds: [Vec<(&'a VariableKind, u32)>; 2],
    /// The members of a structure.
    lists: Vec<(&'a VariableKind, u32)>,
    defaults: BTreeMap<&'a [u8], u32>,
    new: bool,
}

impl<'a> Part<'a> {
    fn at(&self) -> u32 {
        self.bytes.len() as u32
    }

    fn words(&mut self, words: &[u32]) {
        words.iter().for_each(|w| self.bytes.extend(w.to_le_bytes()));
    }

    /// Room for `n` words, filled in later.
    fn room(&mut self, n: usize) -> usize {
        if n > 0 {
            self.align();
        }
        let at = self.bytes.len();
        self.bytes.resize(at + 4 * n, 0);
        at
    }

    fn fill(&mut self, at: usize, words: &[u32]) {
        for (to, w) in self.bytes[at..].chunks_exact_mut(4).zip(words) {
            to.copy_from_slice(&w.to_le_bytes());
        }
    }

    fn align(&mut self) {
        self.bytes.resize(self.bytes.len().next_multiple_of(4), 0xab);
    }

    fn name(&mut self, name: &'a str) -> u32 {
        if let Some(&at) = self.names.get(name) {
            return at;
        }
        let at = self.at();
        self.bytes.extend(name.as_bytes());
        self.bytes.push(0);
        self.names.insert(name, at);
        at
    }

    fn kind(&mut self, k: &'a VariableKind, member: bool) -> u32 {
        if let Some(&(_, at)) = self.kinds[usize::from(member)].iter().find(|known| known.0 == k) {
            return at;
        }
        let name = if self.new { self.name(&k.name) } else { 0 };
        let list = if k.members.is_empty() { 0 } else { self.members(k) };
        self.align();
        let at = self.at();
        self.words(&[k.class | k.number << 16, k.rows | k.columns << 16, k.elements | (k.members.len() as u32) << 16, list]);
        if self.new {
            self.words(&[0, 0, 0, 0, name]);
        }
        self.kinds[usize::from(member)].push((k, at));
        at
    }

    fn members(&mut self, k: &'a VariableKind) -> u32 {
        if let Some(&(_, at)) = self.lists.iter().find(|known| (&known.0.name, &known.0.members) == (&k.name, &k.members)) {
            return at;
        }
        let mut words = Vec::new();
        for (name, offset, of) in &k.members {
            words.extend([self.name(name), self.kind(of, true), *offset]);
        }
        self.align();
        let at = self.at();
        self.words(&words);
        self.lists.push((k, at));
        at
    }

    fn default(&mut self, bytes: &'a [u8]) -> u32 {
        if let Some(&at) = self.defaults.get(bytes) {
            return at;
        }
        self.align();
        let at = self.at();
        self.bytes.extend(bytes);
        self.defaults.insert(bytes, at);
        at
    }

    fn variables(&mut self, all: &'a [Variable], elements: bool) -> u32 {
        let size = if self.new { 10 } else { 6 };
        let list = self.room(size * all.len());
        for (n, v) in all.iter().enumerate() {
            let name = self.name(&v.name);
            let kind = self.kind(&v.kind, elements);
            let default = if v.default.is_empty() { 0 } else { self.default(&v.default) };
            // No textures and no samplers are in it.
            self.fill(list + 4 * size * n, &[name, v.offset, v.bytes, u32::from(v.used) * 2, kind, default, NOTHING, 0, NOTHING, 0][..size]);
        }
        list as u32
    }
}

/// D3D_RESOURCE_RETURN_TYPE and D3D_SRV_DIMENSION.
fn returns(r: &Resource, table_buffer: bool) -> [u32; 2] {
    let number = match r.number {
        Number::Unknown => 6,
        Number::Unorm => 1,
        Number::Snorm => 2,
        Number::Sint => 3,
        Number::Uint => 4,
        Number::Float => 5,
        Number::Double => 7,
    };
    match r.kind {
        Kind::Constants { .. } | Kind::Sampler { .. } => [0, 0],
        Kind::Buffer if table_buffer => [0, 0],
        Kind::Buffer | Kind::Raw | Kind::Structured { .. } => [number, 1],
        Kind::Texture { dimension, array, samples } => {
            let of = match (dimension, samples) {
                (Dimension::D1, _) => 2,
                (Dimension::D2, false) => 4,
                (Dimension::D2, true) => 6,
                (Dimension::D3, _) => 8,
                _ => 9,
            };
            [number, of + u32::from(array)]
        }
    }
}

/// D3D_SHADER_INPUT_TYPE.
pub mod input {
    pub const TABLE_BUFFER: u32 = 1;
    pub const APPEND: u32 = 9;
    pub const CONSUME: u32 = 10;
}
/// D3D_CT_RESOURCE_BIND_INFO.
const STRUCTURED: u32 = 3;

pub fn reflect(unit: &Unit, asked: u32) -> Vec<u8> {
    let f = &unit.facts;
    let (new, spaces) = (f.model[0] >= 5, f.model == [5, 1]);
    let mut p = Part { bytes: Vec::new(), names: BTreeMap::new(), kinds: [Vec::new(), Vec::new()], lists: Vec::new(), defaults: BTreeMap::new(), new };
    let head = p.room(if new { 15 } else { 7 });
    let size = if spaces { 10 } else { 8 };
    let bindings = p.room(size * f.resources.len());
    let mut nth = [0; 4];
    for (n, (r, named)) in f.resources.iter().zip(&unit.names).enumerate() {
        let name = p.name(&named.name);
        let [number, dimension] = returns(r, named.kind == input::TABLE_BUFFER);
        let id = &mut nth[r.class as usize];
        let count = if r.count == u32::MAX { 0 } else { r.count };
        p.fill(bindings + 4 * size * n, &[name, named.kind, number, dimension, named.samples, r.first, count, named.flags, r.space, *id][..size]);
        *id += 1;
    }
    debug_assert!(Class::Sampler as usize == 3);
    let mut called = Vec::new();
    for b in &unit.constants {
        called.push(p.name(&b.name));
    }
    let buffers = p.room(6 * unit.constants.len());
    for (n, (b, name)) in unit.constants.iter().zip(called).enumerate() {
        let list = p.variables(&b.variables, b.kind == STRUCTURED);
        p.fill(buffers + 24 * n, &[name, b.variables.len() as u32, list, b.bytes, 0, b.kind]);
    }
    let made_by = p.at();
    p.bytes.extend(MADE_BY.as_bytes());
    p.bytes.push(0);
    p.align();
    let stage = match f.stage {
        Stage::Pixel => 0xffff,
        Stage::Vertex => 0xfffe,
        Stage::Geometry => 0x4753,
        Stage::Hull => 0x4853,
        Stage::Domain => 0x4453,
        Stage::Compute => 0x4353,
    };
    let buffers = if unit.constants.is_empty() { 0 } else { buffers as u32 };
    let version = u32::from(f.model[1]) | u32::from(f.model[0]) << 8 | stage << 16;
    p.fill(head, &[unit.constants.len() as u32, buffers, f.resources.len() as u32, bindings as u32, version, FLAGS[usize::from(spaces)] | asked, made_by]);
    if new {
        // Bytes of a header, a buffer, a binding, a variable, a type, a member.
        let mark = if spaces { u32::from_le_bytes([0x13, 0x13, b'D', b'%']) } else { u32::from_le_bytes(*b"RD11") };
        p.fill(head + 28, &[mark, 60, 24, 4 * size as u32, 40, 36, 12, 0]);
    }
    p.bytes
}
