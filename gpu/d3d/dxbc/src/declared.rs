//! What the declarations of a shader say, put together.

use crate::Opcode;
use crate::token::*;
use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use opos_gputypes::front::Refused::{self, Broken, Large};
use opos_gputypes::front::{Class, Kind, Number, Resource, limit};

/// A resource, a storage resource, a constant buffer or a sampler.
#[derive(Clone, PartialEq, Debug)]
pub struct Seen {
    pub class: Class,
    pub range: Range,
    pub dimension: Dimension, // of textures and buffers
    pub stride: u32, // of a structured one
    pub fact: Resource,
}

/// Memory of a compute group.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Shared {
    pub at: u32,
    pub stride: u32, // 0: raw
}

/// Registers that are taken by index: `count` from `first` on.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Indexed {
    pub file: File,
    pub first: u32,
    pub count: u32,
}

/// An input register, or some components of it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Taken {
    pub file: File,
    pub register: u32,
    pub mask: u8,
    pub interpolation: Interpolation,
    pub name: Name,
    pub stream: u8, // of a geometry shader's output
    pub patch: bool, // it stands in a fork or join phase
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Declared {
    pub flags: u32,
    pub seen: Vec<Seen>,
    pub shared: BTreeMap<u32, Shared>,
    pub shared_bytes: u32,
    pub arrays: BTreeMap<u32, u32>, // indexable temporaries: their registers
    pub indexed: Vec<Indexed>,
    pub taken: Vec<Taken>,
    pub given: Vec<Taken>,
    pub constants: Vec<u32>,
    pub group: [u32; 3],
    pub gs: [u32; 4], // input, output, most vertices, instances
    pub hull: [u32; 5], // points in and out, domain, partitioning, output
    pub greatest: Option<u32>,
}

/// Registers of all arrays of temporaries together, which is Direct3D's limit.
const ARRAYS: u32 = 4096;

fn number(r: [Return; 4]) -> Number {
    match r[0] {
        Return::Unorm => Number::Unorm,
        Return::Snorm => Number::Snorm,
        Return::Sint => Number::Sint,
        Return::Uint => Number::Uint,
        Return::Float => Number::Float,
        Return::Double => Number::Double,
        _ => Number::Unknown,
    }
}

fn kind(d: Dimension) -> Kind {
    use opos_gputypes::Dimension::{Cube, D1, D2, D3};
    let texture = |dimension| Kind::Texture { dimension, array: d.layered(), samples: matches!(d, Dimension::Texture2DMs | Dimension::Texture2DMsArray) };
    match d {
        Dimension::Texture1D | Dimension::Texture1DArray => texture(D1),
        Dimension::Texture3D => texture(D3),
        Dimension::Cube | Dimension::CubeArray => texture(Cube),
        Dimension::Buffer | Dimension::Raw | Dimension::Structured | Dimension::Unknown => Kind::Buffer,
        _ => texture(D2),
    }
}

/// Which stream `m0` to `m3` is.
pub fn stream_of(o: &Operand) -> Result<u8, Refused> {
    match &o.index[..] {
        [n] if o.file == File::Stream && n.plus.is_none() && n.base < 4 => Ok(n.base as u8),
        _ => Err(Broken("there are four streams")),
    }
}

impl Declared {
    fn see(&mut self, class: Class, range: Range, dimension: Dimension, stride: u32, kind: Kind, number: Number, counter: bool) -> Result<(), Refused> {
        if range.high < range.low {
            return Err(Broken("a range of registers ends before it begins"));
        }
        if self.find(class, range.id).is_some() {
            return Err(Broken("a register is declared twice"));
        }
        if self.seen.len() == limit::RESOURCES {
            return Err(Large("too many resources"));
        }
        let count = if range.high == u32::MAX { u32::MAX } else { range.high - range.low + 1 };
        let fact = Resource { class, space: range.space, first: range.low, count, kind, number, counter };
        self.seen.push(Seen { class, range, dimension, stride, fact });
        Ok(())
    }

    pub fn find(&self, class: Class, id: u32) -> Option<&Seen> {
        self.seen.iter().find(|s| s.class == class && s.range.id == id)
    }

    fn share(&mut self, register: u32, stride: u32, bytes: u32) -> Result<(), Refused> {
        let at = self.shared_bytes;
        self.shared_bytes = at.checked_add(bytes).filter(|&b| b <= opos_shader::check::SHARED && bytes % 4 == 0).ok_or(Large("a group shares too much memory"))?;
        match self.shared.insert(register, Shared { at, stride }) {
            None => Ok(()),
            Some(_) => Err(Broken("a register is declared twice")),
        }
    }

    fn register(o: &Operand, interpolation: Interpolation, given: Given) -> Result<Taken, Refused> {
        // Of two indices the first counts the vertices.
        let register = match &o.index[..] {
            [] => 0,
            [.., last] if last.plus.is_none() => last.base,
            _ => return Err(Broken("a declared register has no number")),
        };
        if register >= 32 {
            return Err(Broken("there are 32 registers of inputs and outputs"));
        }
        let name = match given {
            Given::Plain => Name::Undefined,
            Given::Made(n) | Given::Read(n) => n,
        };
        Ok(Taken { file: o.file, register, mask: o.mask(), interpolation, name, stream: 0, patch: false })
    }

    fn one(&mut self, d: &Declare) -> Result<(), Refused> {
        let structured = |stride: u32| if stride == 0 || stride % 4 != 0 || stride > 2048 { Err(Broken("a structure has an impossible size")) } else { Ok(Kind::Structured { stride }) };
        let counted = |flags: u32| flags & storage::COUNTER != 0;
        match d {
            Declare::Flags(f) => self.flags |= f,
            Declare::Resource { range, dimension, returns, .. } => self.see(Class::View, *range, *dimension, 0, kind(*dimension), number(*returns), false)?,
            Declare::ResourceRaw(range) => self.see(Class::View, *range, Dimension::Raw, 0, Kind::Raw, Number::Unknown, false)?,
            Declare::ResourceStructured { range, stride } => self.see(Class::View, *range, Dimension::Structured, *stride, structured(*stride)?, Number::Unknown, false)?,
            Declare::Storage { range, dimension, returns, .. } => self.see(Class::Access, *range, *dimension, 0, kind(*dimension), number(*returns), false)?,
            Declare::StorageRaw { range, .. } => self.see(Class::Access, *range, Dimension::Raw, 0, Kind::Raw, Number::Unknown, false)?,
            Declare::StorageStructured { range, stride, flags } => self.see(Class::Access, *range, Dimension::Structured, *stride, structured(*stride)?, Number::Unknown, counted(*flags))?,
            Declare::ConstantBuffer { range, size, .. } => {
                let bytes = size.min(&4096) * 16;
                self.see(Class::Constants, *range, Dimension::Unknown, 0, Kind::Constants { bytes }, Number::Unknown, false)?;
            }
            Declare::Sampler { range, mode } => self.see(Class::Sampler, *range, Dimension::Unknown, 0, Kind::Sampler { compare: *mode == 1 }, Number::Unknown, false)?,
            Declare::Input { register, interpolation, given } => self.taken.push(Self::register(register, interpolation.unwrap_or(Interpolation::Constant), *given)?),
            Declare::Output { register, given } => self.given.push(Self::register(register, Interpolation::Constant, *given)?),
            Declare::IndexRange { first, count } => {
                let r = Self::register(first, Interpolation::Constant, Given::Plain)?;
                if *count == 0 || *count > 32 - r.register {
                    return Err(Broken("there are 32 registers of inputs and outputs"));
                }
                self.indexed.push(Indexed { file: r.file, first: r.register, count: *count });
            }
            Declare::IndexableTemp { register, size, .. } => {
                let most = self.arrays.entry(*register).or_insert(0);
                *most = (*most).max(*size);
                if *size > ARRAYS || self.arrays.values().sum::<u32>() > ARRAYS {
                    return Err(Large("arrays of too many registers"));
                }
            }
            Declare::GsInput(n) => self.gs[0] = *n,
            Declare::GsOutput(n) => self.gs[1] = *n,
            Declare::MostVertices(n) => self.gs[2] = *n,
            Declare::GsInstances(n) => self.gs[3] = *n,
            Declare::InputPoints(n) => self.hull[0] = *n,
            Declare::OutputPoints(n) => self.hull[1] = *n,
            Declare::Domain(n) => self.hull[2] = *n,
            Declare::Partitioning(n) => self.hull[3] = *n,
            Declare::TessellatorOutput(n) => self.hull[4] = *n,
            Declare::GreatestFactor(n) => self.greatest = Some(*n),
            Declare::Group(n) => self.group = *n,
            Declare::SharedRaw { register, bytes } => self.share(*register, 0, *bytes)?,
            Declare::SharedStructured { register, stride, count } => {
                structured(*stride)?;
                self.share(*register, *stride, stride.checked_mul(*count).ok_or(Large("a group shares too much memory"))?)?;
            }
            // Classes are refused where they are called.
            Declare::Stream(_) | Declare::Temps(_) | Declare::ForkInstances(_) | Declare::JoinInstances(_) | Declare::FunctionBody(_) | Declare::FunctionTable { .. } | Declare::Interface { .. } => {}
        }
        Ok(())
    }

    pub fn read(code: &Code) -> Result<Declared, Refused> {
        let mut all = Declared { gs: [0, 0, 0, 1], ..Declared::default() };
        let (mut stream, mut patch) = (0, false);
        for t in &code.tokens {
            let before = (all.taken.len(), all.given.len());
            match t {
                Token::Do(i) => patch |= matches!(i.op, Opcode::HsForkPhase | Opcode::HsJoinPhase),
                Token::Declare(Declare::Stream(o)) => stream = stream_of(o)?,
                Token::Declare(d) => all.one(d)?,
                Token::Constants(words) => all.constants.clone_from(words),
                _ => {}
            }
            for t in all.taken[before.0..].iter_mut().chain(&mut all.given[before.1..]) {
                (t.stream, t.patch) = (stream, patch);
            }
        }
        Ok(all)
    }
}
