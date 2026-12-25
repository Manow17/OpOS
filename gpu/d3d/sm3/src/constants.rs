//! The table of constants (CTAB) that compilers leave in a comment: which
//! name of the source lies in which registers. Nothing depends on it; one
//! that is broken counts as a comment.

use alloc::string::String;
use alloc::vec::Vec;

const CTAB: u32 = u32::from_le_bytes(*b"CTAB");
/// Structures in structures at most, and members of all together.
const DEPTH: usize = 8;
const MEMBERS: usize = 4096;
const NAME: usize = 256;

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Table {
    pub creator: String,
    pub target: String,
    pub constants: Vec<Constant>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Constant {
    pub name: String,
    pub set: Set,
    pub first: u16,
    pub count: u16,
    pub kind: Kind,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Set {
    Bool,
    Int,
    Float,
    Sampler,
}

/// A type of the source: D3DXPARAMETER_CLASS and _TYPE as they stand there.
#[derive(Clone, PartialEq, Debug)]
pub struct Kind {
    pub class: u16,
    pub of: u16,
    pub rows: u16,
    pub columns: u16,
    pub elements: u16,
    pub members: Vec<(String, Kind)>,
}

struct Bytes<'a> {
    words: &'a [u32],
    members: usize,
}

impl Bytes<'_> {
    fn u8(&self, at: usize) -> Option<u8> {
        Some(self.words.get(at / 4)?.to_le_bytes()[at % 4])
    }

    fn u16(&self, at: usize) -> Option<u16> {
        Some(u16::from_le_bytes([self.u8(at)?, self.u8(at.checked_add(1)?)?]))
    }

    fn u32(&self, at: usize) -> Option<usize> {
        Some(self.u16(at)? as usize | (self.u16(at.checked_add(2)?)? as usize) << 16)
    }

    fn name(&self, at: usize) -> Option<String> {
        let bytes: Vec<u8> = (at..at.checked_add(NAME)?).map_while(|i| self.u8(i).filter(|&b| b != 0)).collect();
        Some(String::from_utf8_lossy(&bytes).into_owned())
    }

    fn kind(&mut self, at: usize, depth: usize) -> Option<Kind> {
        let field = |i: usize| self.u16(at.checked_add(2 * i)?);
        let mut kind = Kind { class: field(0)?, of: field(1)?, rows: field(2)?, columns: field(3)?, elements: field(4)?, members: Vec::new() };
        let count = field(5)? as usize;
        let list = self.u32(at.checked_add(12)?)?;
        self.members += count;
        if depth == DEPTH || self.members > MEMBERS {
            return None;
        }
        for i in 0..count {
            let member = list.checked_add(8 * i)?;
            kind.members.push((self.name(self.u32(member)?)?, self.kind(self.u32(member + 4)?, depth + 1)?));
        }
        Some(kind)
    }
}

/// The table in the words of a comment, if it is one.
pub fn read(comment: &[u32]) -> Option<Table> {
    let (&first, words) = comment.split_first()?;
    if first != CTAB {
        return None;
    }
    let mut b = Bytes { words, members: 0 };
    let (count, list) = (b.u32(12)?, b.u32(16)?);
    if count > MEMBERS {
        return None;
    }
    let mut table = Table { creator: b.name(b.u32(4)?)?, target: b.name(b.u32(24)?)?, constants: Vec::new() };
    for i in 0..count {
        let at = list.checked_add(20 * i)?;
        let set = match b.u16(at.checked_add(4)?)? {
            0 => Set::Bool,
            1 => Set::Int,
            2 => Set::Float,
            3 => Set::Sampler,
            _ => return None,
        };
        let kind = b.kind(b.u32(at + 12)?, 0)?;
        table.constants.push(Constant { name: b.name(b.u32(at)?)?, set, first: b.u16(at + 6)?, count: b.u16(at + 8)?, kind });
    }
    Some(table)
}
