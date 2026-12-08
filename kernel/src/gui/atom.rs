//! Atom tables: strings shared by number. The window manager keeps two,
//! as Windows does: the user atom table (window class names and registered
//! window messages, which therefore share numbers: RegisterWindowMessage of
//! a class's name returns the class's atom) and the global atom table
//! (GlobalAddAtom; window property names).
//!
//! String atoms are numbered from 0xC000; names compare without case and
//! keep the spelling of their first registration. Each add counts a
//! reference and each delete drops one. A name of the form "#123" stands
//! for the integer atom 123 (1 to 0xBFFF), which needs no entry.

use crate::ntstatus::*;
use alloc::vec::Vec;

/// The first string atom.
pub const FIRST: u16 = 0xC000;
/// The longest name an atom may have.
pub const MAX_NAME: usize = 255;

struct Entry {
    name: Vec<u16>,
    refs: u32,
}

pub struct AtomTable {
    entries: Vec<Option<Entry>>,
}

/// One UTF-16 unit in upper case (ASCII and Latin-1; Windows's table has
/// more, which OpOS does not need yet).
pub fn upcase(c: u16) -> u16 {
    match c {
        0x61..=0x7A => c - 0x20,
        0xE0..=0xFE if c != 0xF7 => c - 0x20,
        0xFF => 0x178,
        _ => c,
    }
}

/// Whether two names are equal without regard to case.
pub fn same_name(a: &[u16], b: &[u16]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| upcase(*x) == upcase(*y))
}

/// The integer atom a "#123" name stands for.
pub fn integer_atom(name: &[u16]) -> Option<u16> {
    let digits = name.strip_prefix(&[u16::from(b'#')])?;
    if digits.is_empty() || digits.len() > 5 {
        return None;
    }
    let mut v = 0u32;
    for &d in digits {
        if !(u16::from(b'0')..=u16::from(b'9')).contains(&d) {
            return None;
        }
        v = v * 10 + u32::from(d - u16::from(b'0'));
    }
    (1..u32::from(FIRST)).contains(&v).then_some(v as u16)
}

impl AtomTable {
    pub const fn new() -> Self {
        Self { entries: Vec::new() }
    }

    /// Adds a reference to `name`'s atom, making it if needed.
    pub fn add(&mut self, name: &[u16]) -> Result<u16, NtStatus> {
        if let Some(a) = integer_atom(name) {
            return Ok(a);
        }
        if name.is_empty() || name.len() > MAX_NAME {
            return Err(INVALID_PARAMETER);
        }
        if let Some(a) = self.find(name) {
            if let Some(e) = self.entries[usize::from(a - FIRST)].as_mut() {
                e.refs = e.refs.saturating_add(1);
            }
            return Ok(a);
        }
        let slot = match self.entries.iter().position(Option::is_none) {
            Some(i) => i,
            None => {
                if self.entries.len() >= usize::from(u16::MAX - FIRST) {
                    return Err(NO_MEMORY);
                }
                self.entries.try_reserve(1).map_err(|_| NO_MEMORY)?;
                self.entries.push(None);
                self.entries.len() - 1
            }
        };
        let mut copy = Vec::new();
        copy.try_reserve_exact(name.len()).map_err(|_| NO_MEMORY)?;
        copy.extend_from_slice(name);
        self.entries[slot] = Some(Entry { name: copy, refs: 1 });
        Ok(FIRST + slot as u16)
    }

    /// The atom of `name`, if it exists.
    pub fn find(&self, name: &[u16]) -> Option<u16> {
        if let Some(a) = integer_atom(name) {
            return Some(a);
        }
        self.entries.iter().position(|e| e.as_ref().is_some_and(|e| same_name(&e.name, name))).map(|i| FIRST + i as u16)
    }

    /// Drops a reference; the atom goes with the last one. False if there
    /// is no such atom (integer atoms always exist).
    pub fn delete(&mut self, atom: u16) -> bool {
        if atom < FIRST {
            return atom != 0;
        }
        let Some(slot) = self.entries.get_mut(usize::from(atom - FIRST)) else { return false };
        match slot {
            Some(e) => {
                e.refs -= 1;
                if e.refs == 0 {
                    *slot = None;
                }
                true
            }
            None => false,
        }
    }

    /// The name of a string atom.
    pub fn name(&self, atom: u16) -> Option<&[u16]> {
        let i = usize::from(atom.checked_sub(FIRST)?);
        self.entries.get(i)?.as_ref().map(|e| e.name.as_slice())
    }
}
