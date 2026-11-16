//! Resource directories: the tree behind an image's resource data
//! directory (FindResource, EnumResourceTypes, LoadString and friends).
//!
//! The tree has three levels of IMAGE_RESOURCE_DIRECTORY tables: type,
//! name, language. Each table lists its named entries first, sorted by
//! name (resource compilers store names in upper case), then its numbered
//! entries, sorted by number. An entry leads either to the next table or,
//! at the language level, to an IMAGE_RESOURCE_DATA_ENTRY (the RVA, size
//! and code page of the data). Every offset inside the tree counts from
//! its start.
//!
//! [`Tree`] reads a tree from the bytes of the resource data directory,
//! wherever they are (a mapped image, or a file read as data); every
//! offset is checked against them.

use super::{PeError, Result};
use alloc::vec::Vec;
use core::cmp::Ordering;

/// A type, name or language to look for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Id<'a> {
    Num(u16),
    /// A name in UTF-16, compared exactly (unit by unit, as ntdll does;
    /// kernel32 upper-cases names before it looks them up).
    Name(&'a [u16]),
}

/// The key of a table entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Num(u16),
    /// Offset of the name: a count of UTF-16 units, then the units.
    Name(u32),
}

/// One entry of a table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    pub key: Key,
    /// Offset of what the entry leads to.
    pub target: u32,
    /// The target is a table (else a data entry).
    pub is_table: bool,
}

/// IMAGE_RESOURCE_DATA_ENTRY.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Data {
    pub rva: u32,
    pub size: u32,
    pub code_page: u32,
}

/// Size of IMAGE_RESOURCE_DATA_ENTRY.
pub const DATA_ENTRY_SIZE: u32 = 16;

/// The level at which a lookup found nothing (STATUS_RESOURCE_TYPE_,
/// _NAME_ and _LANG_NOT_FOUND).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Miss {
    Type,
    Name,
    Language,
}

pub const LANG_NEUTRAL: u16 = 0;

fn primary(lang: u16) -> u16 {
    lang & 0x3FF
}

/// A resource tree in `data` (the root table at offset 0).
#[derive(Clone, Copy)]
pub struct Tree<'a> {
    data: &'a [u8],
}

impl<'a> Tree<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Tree { data }
    }

    pub fn len(&self) -> usize {
        self.data.len()
    }

    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    fn u16_at(&self, at: u32) -> Result<u16> {
        super::u16_at(self.data, at as usize)
    }

    fn u32_at(&self, at: u32) -> Result<u32> {
        super::u32_at(self.data, at as usize)
    }

    /// The numbers of named and numbered entries of the table at `table`.
    fn counts(&self, table: u32) -> Result<(u32, u32)> {
        let named = u32::from(self.u16_at(table.checked_add(12).ok_or(PeError::OutOfBounds)?)?);
        let numbered = u32::from(self.u16_at(table + 14)?);
        Ok((named, numbered))
    }

    /// How many entries the table at `table` has.
    pub fn count(&self, table: u32) -> Result<u32> {
        let (a, b) = self.counts(table)?;
        Ok(a + b)
    }

    /// Entry `i` of the table at `table` (named entries first).
    pub fn entry(&self, table: u32, i: u32) -> Result<Entry> {
        let (named, numbered) = self.counts(table)?;
        if i >= named + numbered {
            return Err(PeError::OutOfBounds);
        }
        let at = table.checked_add(16 + 8 * i).ok_or(PeError::OutOfBounds)?;
        let name = self.u32_at(at)?;
        let target = self.u32_at(at + 4)?;
        let key = if name & 0x8000_0000 != 0 { Key::Name(name & 0x7FFF_FFFF) } else { Key::Num(name as u16) };
        Ok(Entry { key, target: target & 0x7FFF_FFFF, is_table: target & 0x8000_0000 != 0 })
    }

    /// The entries of the table at `table`, in order.
    pub fn entries(&self, table: u32) -> Result<Vec<Entry>> {
        (0..self.count(table)?).map(|i| self.entry(table, i)).collect()
    }

    /// The name at `at` (its units, without the count).
    pub fn name(&self, at: u32) -> Result<Vec<u16>> {
        let n = u32::from(self.u16_at(at)?);
        (0..n).map(|i| self.u16_at(at + 2 + 2 * i)).collect()
    }

    /// The name at `at` compared with `name`, unit by unit, the shorter
    /// first when one is the start of the other.
    fn compare_name(&self, at: u32, name: &[u16]) -> Result<Ordering> {
        let n = usize::from(self.u16_at(at)?);
        for i in 0..n.min(name.len()) {
            let c = self.u16_at(at + 2 + 2 * i as u32)?;
            if c != name[i] {
                return Ok(c.cmp(&name[i]));
            }
        }
        Ok(n.cmp(&name.len()))
    }

    /// The entry of the table at `table` for `id` (a binary search among
    /// the named or the numbered entries).
    pub fn find(&self, table: u32, id: Id) -> Result<Option<Entry>> {
        let (named, numbered) = self.counts(table)?;
        let (mut lo, mut hi) = match id {
            Id::Name(_) => (0, named),
            Id::Num(_) => (named, named + numbered),
        };
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let e = self.entry(table, mid)?;
            let ord = match (e.key, id) {
                (Key::Name(at), Id::Name(n)) => self.compare_name(at, n)?,
                (Key::Num(k), Id::Num(n)) => k.cmp(&n),
                // A table mixing the kinds out of order: not found.
                _ => return Ok(None),
            };
            match ord {
                Ordering::Equal => return Ok(Some(e)),
                Ordering::Less => lo = mid + 1,
                Ordering::Greater => hi = mid,
            }
        }
        Ok(None)
    }

    /// The language entry of the language table at `table` for `lang`, as
    /// Windows chooses it. A specific language: that language, then the
    /// same language with SUBLANG_NEUTRAL, then LANG_NEUTRAL; nothing
    /// else. A neutral one (primary language LANG_NEUTRAL: FindResource's
    /// own choice): that exact value, then the user's UI languages
    /// `preferred` in order, then the first language there is.
    pub fn find_language(&self, table: u32, lang: u16, preferred: &[u16]) -> Result<Option<Entry>> {
        if let Some(e) = self.find(table, Id::Num(lang))? {
            return Ok(Some(e));
        }
        if primary(lang) != LANG_NEUTRAL {
            for l in [primary(lang), LANG_NEUTRAL] {
                if let Some(e) = self.find(table, Id::Num(l))? {
                    return Ok(Some(e));
                }
            }
            return Ok(None);
        }
        for &l in preferred {
            if let Some(e) = self.find(table, Id::Num(l))? {
                return Ok(Some(e));
            }
        }
        if self.count(table)? == 0 {
            return Ok(None);
        }
        self.entry(table, 0).map(Some)
    }

    /// The table one level down from `table` for `id`. A table whose entry
    /// leads to data is malformed.
    fn subtable(&self, table: u32, id: Id) -> Result<Option<u32>> {
        match self.find(table, id)? {
            None => Ok(None),
            Some(e) if e.is_table => Ok(Some(e.target)),
            Some(_) => Err(PeError::BadFormat("resource data where a table belongs")),
        }
    }

    /// The table reached by `path` from the root (an empty path is the
    /// root; type; type and name), as LdrFindResourceDirectory_U.
    pub fn find_table(&self, path: &[Id]) -> Result<core::result::Result<u32, Miss>> {
        let mut table = 0;
        for (level, &id) in path.iter().enumerate() {
            match self.subtable(table, id)? {
                Some(t) => table = t,
                None => return Ok(Err(miss(level))),
            }
        }
        Ok(Ok(table))
    }

    /// The offset of the data entry for `ty`, `name` and `lang` (see
    /// [`Tree::find_language`]), as LdrFindResource_U.
    pub fn find_data(&self, ty: Id, name: Id, lang: u16, preferred: &[u16]) -> Result<core::result::Result<u32, Miss>> {
        let table = match self.find_table(&[ty, name])? {
            Ok(t) => t,
            Err(m) => return Ok(Err(m)),
        };
        match self.find_language(table, lang, preferred)? {
            None => Ok(Err(Miss::Language)),
            Some(e) if e.is_table => Err(PeError::BadFormat("a table where resource data belongs")),
            Some(e) => {
                self.data(e.target)?;
                Ok(Ok(e.target))
            }
        }
    }

    /// The data entry at `at`.
    pub fn data(&self, at: u32) -> Result<Data> {
        Ok(Data { rva: self.u32_at(at)?, size: self.u32_at(at.checked_add(4).ok_or(PeError::OutOfBounds)?)?, code_page: self.u32_at(at + 8)? })
    }
}

fn miss(level: usize) -> Miss {
    match level {
        0 => Miss::Type,
        1 => Miss::Name,
        _ => Miss::Language,
    }
}

/// String `index` (0 to 15) of a string table block (RT_STRING resource
/// `index / 16 + 1`): its offset in the block (of the first unit) and its
/// length in UTF-16 units. Each string is a count, then that many units,
/// with no terminator. None if the block ends first.
pub fn block_string(block: &[u8], index: usize) -> Option<(usize, usize)> {
    let mut at = 0usize;
    for i in 0..=index {
        let n = usize::from(u16::from_le_bytes(block.get(at..at + 2)?.try_into().ok()?));
        let text = at + 2;
        if text.checked_add(2 * n)? > block.len() {
            return None;
        }
        if i == index {
            return Some((text, n));
        }
        at = text + 2 * n;
    }
    None
}

#[cfg(test)]
mod tests;
