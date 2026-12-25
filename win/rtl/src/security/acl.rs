//! Access control lists: a header (revision, size, number of entries) and
//! the entries (ACEs), each with its type, flags and size.

use super::{sid, u16_at, u32_at};
use alloc::vec::Vec;

/// The bytes of an ACL's header.
pub const HEADER: usize = 8;

/// ACE types.
pub const ALLOWED: u8 = 0;
pub const DENIED: u8 = 1;
pub const AUDIT: u8 = 2;
pub const ALLOWED_OBJECT: u8 = 5;
pub const DENIED_OBJECT: u8 = 6;
pub const AUDIT_OBJECT: u8 = 7;
/// Entries that ask the program, or are for a kind of object, or both.
pub const ALLOWED_COMPOUND: u8 = 4;
pub const ALLOWED_CALLBACK: u8 = 9;
pub const DENIED_CALLBACK: u8 = 10;
pub const ALLOWED_CALLBACK_OBJECT: u8 = 11;
pub const DENIED_CALLBACK_OBJECT: u8 = 12;
pub const LABEL: u8 = 0x11;

/// ACE flags.
pub const INHERIT_ONLY: u8 = 0x08;
pub const INHERITED: u8 = 0x10;
/// OBJECT_INHERIT_ACE to INHERIT_ONLY_ACE.
pub const INHERITANCE: u8 = 0x0F;

/// Revisions: 2, and 4 for lists with entries for objects of a directory.
pub const REVISION: u8 = 2;
pub const REVISION_DS: u8 = 4;

/// Why a change to a list fails.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The list is none.
    Invalid,
    /// There is no room for the entry.
    Full,
    /// The entry or its place is wrong.
    Parameter,
}

/// An entry.
#[derive(Clone, Copy)]
pub struct Ace<'a>(pub &'a [u8]);

impl<'a> Ace<'a> {
    pub fn kind(self) -> u8 {
        self.0[0]
    }

    pub fn flags(self) -> u8 {
        self.0[1]
    }

    /// Whether it refuses rights, under whatever condition.
    pub fn denies(self) -> bool {
        matches!(self.kind(), DENIED | DENIED_OBJECT | DENIED_CALLBACK | DENIED_CALLBACK_OBJECT)
    }

    fn is_of_objects(self) -> bool {
        matches!(self.kind(), ALLOWED_OBJECT..=AUDIT_OBJECT | ALLOWED_CALLBACK_OBJECT | DENIED_CALLBACK_OBJECT)
    }

    pub fn mask(self) -> u32 {
        u32_at(self.0, 4)
    }

    /// The object types of an entry for objects: its own, and that of the
    /// objects that inherit it.
    pub fn objects(self) -> (Option<&'a [u8]>, Option<&'a [u8]>) {
        if !self.is_of_objects() || self.0.len() < 12 {
            return (None, None);
        }
        let flags = u32_at(self.0, 8);
        let first = (flags & 1 != 0).then(|| self.0.get(12..28)).flatten();
        let at = if flags & 1 != 0 { 28 } else { 12 };
        (first, (flags & 2 != 0).then(|| self.0.get(at..at + 16)).flatten())
    }

    /// Whom it is for.
    pub fn sid(self) -> Option<&'a [u8]> {
        let at = if self.is_of_objects() {
            let flags = u32_at(self.0.get(..12)?, 8);
            12 + 16 * (flags & 3).count_ones() as usize
        } else {
            8
        };
        sid::view(self.0.get(at..)?)
    }
}

/// An entry with a mask and a SID.
pub fn ace(kind: u8, flags: u8, mask: u32, sid: &[u8]) -> Vec<u8> {
    let mut b = Vec::from([kind, flags]);
    b.extend_from_slice(&(8 + sid.len() as u16).to_le_bytes());
    b.extend_from_slice(&mask.to_le_bytes());
    b.extend_from_slice(sid);
    b
}

/// The entries, as far as they are whole.
pub fn aces(acl: &[u8]) -> impl Iterator<Item = Ace<'_>> {
    let mut rest = &acl[HEADER..];
    (0..u16_at(acl, 4)).map_while(move |_| {
        let size = usize::from(u16_at(rest.get(..4)?, 2));
        if size < HEADER || size > rest.len() {
            return None;
        }
        let (ace, after) = rest.split_at(size);
        rest = after;
        Some(Ace(ace))
    })
}

/// The bytes in use, if all entries are whole.
pub fn used(acl: &[u8]) -> Option<usize> {
    let (count, bytes) = aces(acl).fold((0, HEADER), |(n, b), a| (n + 1, b + a.0.len()));
    (count == u16_at(acl, 4)).then_some(bytes)
}

/// The size a list says it has.
pub fn size(header: &[u8; HEADER]) -> usize {
    u16_at(header, 2).into()
}

/// The list at the start of `bytes`, if it is one: whole entries, and valid
/// SIDs in those of known types.
pub fn view(bytes: &[u8]) -> Option<&[u8]> {
    let header: &[u8; HEADER] = bytes.first_chunk()?;
    let acl = bytes.get(..size(header).max(HEADER))?;
    let right = (REVISION..=REVISION_DS).contains(&acl[0]) && size(header) >= HEADER && used(acl).is_some();
    let known = |a: &Ace| matches!(a.kind(), ALLOWED | DENIED | AUDIT | LABEL);
    let compound = || aces(acl).any(|a| a.kind() == ALLOWED_COMPOUND);
    (right && !compound() && aces(acl).filter(known).all(|a| a.sid().is_some())).then_some(acl)
}

/// An empty list as the first bytes of one of `size` bytes.
pub fn header(size: u16, revision: u8) -> [u8; HEADER] {
    let [low, high] = size.to_le_bytes();
    [revision, 0, low, high, 0, 0, 0, 0]
}

/// A list of just these entries; None if they are more than a list's size can
/// say.
pub fn build<A: AsRef<[u8]>>(entries: &[A]) -> Option<Vec<u8>> {
    let of_objects = entries.iter().any(|a| matches!(a.as_ref()[0], ALLOWED_OBJECT..=AUDIT_OBJECT));
    let size = HEADER + entries.iter().map(|a| a.as_ref().len()).sum::<usize>();
    let mut acl = Vec::from(header(u16::try_from(size).ok()?, if of_objects { REVISION_DS } else { REVISION }));
    acl[4..6].copy_from_slice(&(entries.len() as u16).to_le_bytes());
    entries.iter().for_each(|a| acl.extend_from_slice(a.as_ref()));
    Some(acl)
}

/// Where entry `index` starts; the number of entries stands for the end.
fn place(acl: &[u8], index: usize) -> Result<usize, Error> {
    let end = used(acl).ok_or(Error::Invalid)?;
    let count = usize::from(u16_at(acl, 4));
    match index {
        i if i < count => Ok(HEADER + aces(acl).take(i).map(|a| a.0.len()).sum::<usize>()),
        i if i == count => Ok(end),
        _ => Err(Error::Parameter),
    }
}

/// Puts whole entries before entry `index` (or, beyond them, at the end).
pub fn insert(acl: &mut [u8], index: usize, revision: u8, entries: &[u8]) -> Result<(), Error> {
    let count = u16_at(acl, 4);
    let at = place(acl, index.min(count.into()))?;
    let end = place(acl, count.into())?;
    // The entries must be whole, for which they are looked at as a list.
    let (mut added, mut rest) = (0, entries);
    while !rest.is_empty() {
        let size = usize::from(u16_at(rest.get(..4).ok_or(Error::Parameter)?, 2));
        let next = if size < 4 { None } else { rest.get(size..) };
        rest = next.ok_or(Error::Parameter)?;
        added += 1;
    }
    if end + entries.len() > acl.len() {
        return Err(Error::Full);
    }
    acl.copy_within(at..end, at + entries.len());
    acl[at..at + entries.len()].copy_from_slice(entries);
    acl[4..6].copy_from_slice(&(count + added).to_le_bytes());
    acl[0] = acl[0].max(revision);
    Ok(())
}

/// Takes entry `index` out.
pub fn remove(acl: &mut [u8], index: usize) -> Result<(), Error> {
    let count = u16_at(acl, 4);
    if index >= count.into() {
        return Err(Error::Parameter);
    }
    let (at, after, end) = (place(acl, index)?, place(acl, index + 1)?, place(acl, count.into())?);
    acl.copy_within(after..end, at);
    acl[at + end - after..end].fill(0);
    acl[4..6].copy_from_slice(&(count - 1).to_le_bytes());
    Ok(())
}

/// Where entry `index` starts, for `GetAce`.
pub fn offset(acl: &[u8], index: usize) -> Result<usize, Error> {
    if index < u16_at(acl, 4).into() { place(acl, index) } else { Err(Error::Parameter) }
}
