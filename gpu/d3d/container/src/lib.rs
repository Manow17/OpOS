//! `opos-dxcontainer`: the container that holds a shader of Direct3D 10, 11
//! or 12.
//!
//! * [`Container`]: its parts by name, read without copying; `write.rs`:
//!   [`write()`], which puts parts together (tests, the fuzzer, blobs).
//! * `sum.rs`: [`checksum`], the sum in its header.
//! * `signature.rs`: [`Signature`], what a stage takes in and gives out.
//!
//! Every byte may be a stranger's: each offset and size is checked before it
//! is followed, and nothing here panics or allocates while reading.

#![no_std]

extern crate alloc;

mod signature;
mod sum;
mod write;

pub use signature::{Component, NO_REGISTER, Element, Elements, Form, MinPrecision, Signature, SystemName};
pub use sum::checksum;
pub use write::{seal, write, write_signature};

/// A part's name: four characters.
pub type Name = [u8; 4];

/// The names of parts this system reads.
pub mod names {
    use super::Name;

    /// Bytecode of models 4 and 5; `SHEX` where it uses what model 5 brought.
    pub const SHDR: Name = *b"SHDR";
    pub const SHEX: Name = *b"SHEX";
    /// Bytecode of models 6, and the same with its debug data.
    pub const DXIL: Name = *b"DXIL";
    pub const ILDB: Name = *b"ILDB";
    /// Signatures: in, out, of a patch; with streams; with minimum precision.
    pub const ISGN: Name = *b"ISGN";
    pub const OSGN: Name = *b"OSGN";
    pub const PCSG: Name = *b"PCSG";
    pub const OSG5: Name = *b"OSG5";
    pub const ISG1: Name = *b"ISG1";
    pub const OSG1: Name = *b"OSG1";
    pub const PSG1: Name = *b"PSG1";
    /// What the shader needs of the device, as a 64-bit set.
    pub const SFI0: Name = *b"SFI0";
    /// Reflection, statistics, debug data.
    pub const RDEF: Name = *b"RDEF";
    pub const STAT: Name = *b"STAT";
    pub const SDBG: Name = *b"SDBG";
    /// A root signature; what a pipeline checks; the hash; the runtime's data.
    pub const RTS0: Name = *b"RTS0";
    pub const PSV0: Name = *b"PSV0";
    pub const HASH: Name = *b"HASH";
    pub const RDAT: Name = *b"RDAT";
}

/// Why a container or a part of it is not one.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    /// It does not start with `DXBC`.
    NotAContainer,
    /// The header's version is not 1.0.
    Version,
    /// It ends before what it announces.
    Short,
    /// A signature is broken; what about it.
    Signature(&'static str),
}

/// The magic, the sum, the version, the size, the count of parts.
pub const HEADER: usize = 32;

pub(crate) fn word(bytes: &[u8], at: usize) -> Option<u32> {
    let four = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes([four[0], four[1], four[2], four[3]]))
}

/// A container whose table of parts is sound. Its sum is a question of its own:
/// [`Container::sum_holds`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Container<'a> {
    bytes: &'a [u8], // as long as the header says
    count: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Part<'a> {
    pub name: Name,
    pub data: &'a [u8],
}

impl<'a> Container<'a> {
    /// Reads the header and checks that every part lies inside. Bytes after the
    /// announced size are left alone.
    pub fn read(bytes: &'a [u8]) -> Result<Container<'a>, Error> {
        if !bytes.starts_with(b"DXBC") {
            return Err(Error::NotAContainer);
        }
        let field = |at| word(bytes, at).ok_or(Error::Short);
        let (version, size, count) = (field(20)?, field(24)? as usize, field(28)? as usize);
        if version != 1 {
            return Err(Error::Version);
        }
        let bytes = bytes.get(..size).filter(|b| b.len() >= HEADER).ok_or(Error::Short)?;
        if count > (size - HEADER) / 4 {
            return Err(Error::Short);
        }
        let c = Container { bytes, count };
        if (0..count).all(|i| c.at(i).is_some()) { Ok(c) } else { Err(Error::Short) }
    }

    fn at(&self, i: usize) -> Option<Part<'a>> {
        let from = word(self.bytes, HEADER + 4 * i)? as usize;
        let size = word(self.bytes, from.checked_add(4)?)? as usize;
        let start = from + 8;
        Some(Part { name: word(self.bytes, from)?.to_le_bytes(), data: self.bytes.get(start..start.checked_add(size)?)? })
    }

    /// Exactly the container, without what may follow it.
    pub fn bytes(&self) -> &'a [u8] {
        self.bytes
    }

    pub fn parts(&self) -> impl ExactSizeIterator<Item = Part<'a>> + use<'a> {
        let c = *self;
        (0..c.count).map(move |i| c.at(i).unwrap_or(Part { name: [0; 4], data: &[] })) // `read` saw them all
    }

    /// The first part of this name.
    pub fn part(&self, name: Name) -> Option<&'a [u8]> {
        self.parts().find(|p| p.name == name).map(|p| p.data)
    }

    /// The bytecode of models 4 and 5.
    pub fn tokens(&self) -> Option<&'a [u8]> {
        self.part(names::SHEX).or_else(|| self.part(names::SHDR))
    }

    /// What the shader needs of the device (`SFI0`), 0 without that part.
    pub fn features(&self) -> u64 {
        let half = |d: &[u8], at| word(d, at).map_or(0, u64::from);
        self.part(names::SFI0).map_or(0, |d| half(d, 0) | half(d, 4) << 32)
    }

    /// The sum the header carries.
    pub fn sum(&self) -> [u8; 16] {
        core::array::from_fn(|i| self.bytes[4 + i]) // `read` saw the header
    }

    /// Whether the header's sum is that of the bytes. Direct3D 11 refuses a
    /// shader where it is not; what no validator signed carries zeros.
    pub fn sum_holds(&self) -> bool {
        self.sum() == checksum(&self.bytes[20..])
    }

    /// What the stage takes in; empty without such a part.
    pub fn inputs(&self) -> Result<Signature<'a>, Error> {
        self.signature(&[(names::ISG1, Form::Precise), (names::ISGN, Form::Plain)])
    }

    /// What it gives out.
    pub fn outputs(&self) -> Result<Signature<'a>, Error> {
        self.signature(&[(names::OSG1, Form::Precise), (names::OSG5, Form::Streams), (names::OSGN, Form::Plain)])
    }

    /// What a hull shader's patch function gives and a domain shader takes.
    pub fn patch(&self) -> Result<Signature<'a>, Error> {
        self.signature(&[(names::PSG1, Form::Precise), (names::PCSG, Form::Plain)])
    }

    fn signature(&self, choices: &[(Name, Form)]) -> Result<Signature<'a>, Error> {
        let found = choices.iter().find_map(|&(name, form)| Some((self.part(name)?, form)));
        found.map_or(Ok(Signature::default()), |(data, form)| Signature::read(data, form))
    }
}
