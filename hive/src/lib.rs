//! Registry hives: an editable tree of keys and values in memory, read from
//! and written to files in the Windows "regf" format.
//!
//! A [`Hive`] holds its keys in an arena. A [`KeyId`] names a key and stays
//! valid until that key is deleted; after that every lookup with it fails,
//! even if a key of the same name is created again (so the kernel can
//! report STATUS_KEY_DELETED on open handles). The rules follow the
//! Windows configuration manager:
//!
//! * names compare without regard to case ([`name::compare`]) and keep the
//!   case they were created with; subkeys enumerate in that order, the
//!   saved (non-volatile) ones first, then the volatile ones;
//! * values enumerate in the order they were first set; setting an existing
//!   value replaces its type and data in place;
//! * a key's "largest name / class / value name / value data" figures grow
//!   as subkeys and values are added and go back to zero only when the last
//!   subkey (or value) is removed;
//! * volatile keys are never written to a file, and only volatile keys can
//!   be created below a volatile key.
//!
//! [`Hive::read`] accepts hive files of format versions 1.3 to 1.6 and
//! checks every offset and length it follows, so a damaged or hostile file
//! gives an error, never a panic or an endless loop. [`Hive::write`]
//! produces a version 1.5 file (`lh` subkey lists, `ri` index roots above
//! [`write::LEAF_MAX`] subkeys, big-data values above 16344 bytes) that
//! Windows loads.

#![cfg_attr(not(test), no_std)]

extern crate alloc;

pub mod name;
mod read;
pub mod write;

#[cfg(test)]
mod tests;
#[cfg(all(test, windows))]
mod tests_windows;

use alloc::vec::Vec;

/// Longest key name, in UTF-16 units (Windows takes 256, not the 255 it
/// documents).
pub const MAX_KEY_NAME: usize = 256;
/// Longest value name, in UTF-16 units.
pub const MAX_VALUE_NAME: usize = 16_383;
/// Deepest key below a hive's root (Windows allows 512 levels).
pub const MAX_DEPTH: usize = 512;
/// Most bytes of data one value holds (what a big-data cell can describe).
pub const MAX_DATA: usize = 0xFFFF * write::BIG_SEGMENT;

/// Bytes of memory accounted for each key and value besides their names
/// and data (see [`Hive::bytes`]).
const KEY_COST: usize = 160;
const VALUE_COST: usize = 48;

/// nk flags (CM_KEY_NODE.Flags).
pub(crate) mod flags {
    pub const HIVE_ENTRY: u16 = 0x0004;
    pub const NO_DELETE: u16 = 0x0008;
    pub const SYM_LINK: u16 = 0x0010;
    pub const COMP_NAME: u16 = 0x0020;
    /// Flags kept as read from a file and written back unchanged.
    pub const KEPT: u16 = SYM_LINK | 0x0040 | 0x0080 | 0x0100 | 0x0200 | 0x0400 | 0x0800 | 0x1000 | 0x2000 | 0x4000 | 0x8000;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// The file is not a hive, or is damaged (what is wrong, for logs).
    Corrupt(&'static str),
    NoMemory,
    /// An empty name, a key name with `\`, or a name that is too long.
    InvalidName,
    /// The key or value does not exist (or the key was deleted).
    NotFound,
    /// A subkey of that name exists already.
    Exists,
    /// The key has subkeys and cannot be deleted.
    HasSubkeys,
    /// The root of a hive cannot be deleted.
    CannotDelete,
    /// A key below a volatile key must be volatile too.
    ChildMustBeVolatile,
    /// More than [`MAX_DEPTH`] levels.
    TooDeep,
    /// More data than one value can hold.
    TooLarge,
}

pub type Result<T> = core::result::Result<T, Error>;

/// A key of a hive (see the crate documentation for how long it stays
/// valid).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct KeyId {
    index: u32,
    generation: u32,
}

/// The "largest ..." figures NtQueryKey reports (KEY_FULL_INFORMATION), in
/// bytes of UTF-16 for names.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Maxima {
    pub name: u32,
    pub class: u32,
    pub value_name: u32,
    pub value_data: u32,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Value {
    /// Empty for the key's default value.
    pub name: Vec<u16>,
    /// REG_SZ, REG_DWORD, ... (any 32-bit number).
    pub kind: u32,
    pub data: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct Key {
    name: Vec<u16>,
    /// Empty if the key has no class name.
    class: Vec<u16>,
    parent: Option<KeyId>,
    /// Saved subkeys, sorted by name.
    subkeys: Vec<KeyId>,
    /// Volatile subkeys, sorted by name.
    volatile_subkeys: Vec<KeyId>,
    values: Vec<Value>,
    /// FILETIME of the last change to the key (its values or the set of its
    /// subkeys).
    pub last_write: u64,
    volatile: bool,
    /// Other nk flags kept from a file ([`flags::KEPT`]).
    kept_flags: u16,
    /// Index into the hive's security descriptors.
    security: u32,
    maxima: Maxima,
}

impl Key {
    pub fn name(&self) -> &[u16] {
        &self.name
    }
    pub fn class(&self) -> &[u16] {
        &self.class
    }
    pub fn parent(&self) -> Option<KeyId> {
        self.parent
    }
    pub fn is_volatile(&self) -> bool {
        self.volatile
    }
    /// True for a symbolic link key (as read from a file).
    pub fn is_link(&self) -> bool {
        self.kept_flags & flags::SYM_LINK != 0
    }
    pub fn values(&self) -> &[Value] {
        &self.values
    }
    pub fn value(&self, name: &[u16]) -> Option<&Value> {
        self.values.iter().find(|v| name::same(&v.name, name))
    }
    /// Saved and volatile subkeys.
    pub fn subkey_count(&self) -> usize {
        self.subkeys.len() + self.volatile_subkeys.len()
    }
    /// Subkey `i` in enumeration order: saved ones first, then volatile.
    pub fn subkey_at(&self, i: usize) -> Option<KeyId> {
        match self.subkeys.get(i) {
            Some(&k) => Some(k),
            None => self.volatile_subkeys.get(i - self.subkeys.len()).copied(),
        }
    }
    pub fn maxima(&self) -> Maxima {
        self.maxima
    }
    fn cost(&self) -> usize {
        KEY_COST + 2 * (self.name.len() + self.class.len())
    }
}

fn value_cost(name: &[u16], data: &[u8]) -> usize {
    VALUE_COST + 2 * name.len() + data.len()
}

struct Slot {
    generation: u32,
    key: Option<Key>,
}

/// A registry hive in memory.
pub struct Hive {
    slots: Vec<Slot>,
    free: Vec<u32>,
    root: KeyId,
    /// Self-relative security descriptors, referenced by keys by index.
    securities: Vec<Vec<u8>>,
    /// The base block's sequence number (both copies) for the next write.
    pub sequence: u32,
    /// The name the base block records (at most 32 UTF-16 units are kept).
    pub file_name: Vec<u16>,
    bytes: usize,
    keys: usize,
}

/// A copy of `s` in a vector allocated fallibly.
pub(crate) fn try_copy<T: Copy>(s: &[T]) -> Result<Vec<T>> {
    let mut v = Vec::new();
    v.try_reserve_exact(s.len()).map_err(|_| Error::NoMemory)?;
    v.extend_from_slice(s);
    Ok(v)
}

/// Room for one more element in `v`, allocated fallibly.
pub(crate) fn room<T>(v: &mut Vec<T>) -> Result<()> {
    v.try_reserve(1).map_err(|_| Error::NoMemory)
}

/// The security descriptor OpOS gives the keys it creates: owner
/// Administrators, group SYSTEM, and a DACL granting Everyone full access
/// (inherited by subkeys). There is no access control yet.
pub fn default_security() -> Vec<u8> {
    let mut d = Vec::with_capacity(76);
    // SECURITY_DESCRIPTOR_RELATIVE: revision 1, SE_SELF_RELATIVE |
    // SE_DACL_PRESENT, owner at 20, group at 36, no SACL, DACL at 48.
    d.extend_from_slice(&[1, 0, 0x04, 0x80]);
    for off in [20u32, 36, 0, 48] {
        d.extend_from_slice(&off.to_le_bytes());
    }
    // S-1-5-32-544 (Administrators).
    d.extend_from_slice(&[1, 2, 0, 0, 0, 0, 0, 5]);
    d.extend_from_slice(&32u32.to_le_bytes());
    d.extend_from_slice(&544u32.to_le_bytes());
    // S-1-5-18 (SYSTEM).
    d.extend_from_slice(&[1, 1, 0, 0, 0, 0, 0, 5]);
    d.extend_from_slice(&18u32.to_le_bytes());
    // ACL: revision 2, size 28, one ACE.
    d.extend_from_slice(&[2, 0, 28, 0, 1, 0, 0, 0]);
    // ACCESS_ALLOWED_ACE, CONTAINER_INHERIT_ACE, size 20, KEY_ALL_ACCESS,
    // S-1-1-0 (Everyone).
    d.extend_from_slice(&[0, 0x02, 20, 0]);
    d.extend_from_slice(&0x000F_003Fu32.to_le_bytes());
    d.extend_from_slice(&[1, 1, 0, 0, 0, 0, 0, 1]);
    d.extend_from_slice(&0u32.to_le_bytes());
    d
}

fn check_key_name(name: &[u16]) -> Result<()> {
    if name.is_empty() || name.len() > MAX_KEY_NAME || name.contains(&(b'\\' as u16)) {
        return Err(Error::InvalidName);
    }
    Ok(())
}

impl Hive {
    /// An empty hive: just a root key called `root_name`.
    pub fn new(root_name: &[u16], time: u64) -> Hive {
        let root = Key {
            name: root_name.to_vec(),
            class: Vec::new(),
            parent: None,
            subkeys: Vec::new(),
            volatile_subkeys: Vec::new(),
            values: Vec::new(),
            last_write: time,
            volatile: false,
            kept_flags: 0,
            security: 0,
            maxima: Maxima::default(),
        };
        let bytes = root.cost();
        Hive {
            slots: alloc::vec![Slot { generation: 0, key: Some(root) }],
            free: Vec::new(),
            root: KeyId { index: 0, generation: 0 },
            securities: alloc::vec![default_security()],
            sequence: 1,
            file_name: Vec::new(),
            bytes,
            keys: 1,
        }
    }

    pub fn root(&self) -> KeyId {
        self.root
    }

    /// The key, or None if it was deleted.
    pub fn key(&self, id: KeyId) -> Option<&Key> {
        let s = self.slots.get(id.index as usize)?;
        if s.generation != id.generation {
            return None;
        }
        s.key.as_ref()
    }

    fn key_mut(&mut self, id: KeyId) -> Option<&mut Key> {
        let s = self.slots.get_mut(id.index as usize)?;
        if s.generation != id.generation {
            return None;
        }
        s.key.as_mut()
    }

    fn get(&self, id: KeyId) -> Result<&Key> {
        self.key(id).ok_or(Error::NotFound)
    }

    /// Keys in the hive.
    pub fn key_count(&self) -> usize {
        self.keys
    }

    /// Approximate memory the hive's keys and values take, for limits.
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// The security descriptor of a key.
    pub fn security(&self, id: KeyId) -> Option<&[u8]> {
        let k = self.key(id)?;
        self.securities.get(k.security as usize).map(|s| &s[..])
    }

    /// Levels between the root (0) and the key.
    pub fn depth(&self, id: KeyId) -> usize {
        let mut d = 0;
        let mut k = id;
        while let Some(p) = self.key(k).and_then(|k| k.parent) {
            d += 1;
            k = p;
        }
        d
    }

    /// Where `name` is (Ok) or would go (Err) in a sorted subkey list.
    fn position(&self, list: &[KeyId], name: &[u16]) -> core::result::Result<usize, usize> {
        list.binary_search_by(|&c| match self.key(c) {
            Some(k) => name::compare(&k.name, name),
            None => core::cmp::Ordering::Less,
        })
    }

    /// The subkey of `parent` called `name` (any case).
    pub fn find(&self, parent: KeyId, name: &[u16]) -> Option<KeyId> {
        let p = self.key(parent)?;
        if let Ok(i) = self.position(&p.subkeys, name) {
            return Some(p.subkeys[i]);
        }
        self.position(&p.volatile_subkeys, name).ok().map(|i| p.volatile_subkeys[i])
    }

    fn new_slot(&mut self, key: Key) -> Result<KeyId> {
        if let Some(i) = self.free.pop() {
            let s = &mut self.slots[i as usize];
            s.key = Some(key);
            return Ok(KeyId { index: i, generation: s.generation });
        }
        if self.slots.len() >= u32::MAX as usize {
            return Err(Error::NoMemory);
        }
        room(&mut self.slots)?;
        self.slots.push(Slot { generation: 0, key: Some(key) });
        Ok(KeyId { index: (self.slots.len() - 1) as u32, generation: 0 })
    }

    /// Creates subkey `name` of `parent`. Fails with [`Error::Exists`] if it
    /// is there already (the caller opens it instead).
    pub fn create(&mut self, parent: KeyId, name: &[u16], class: &[u16], volatile: bool, time: u64) -> Result<KeyId> {
        check_key_name(name)?;
        if class.len() > u16::MAX as usize / 2 {
            return Err(Error::InvalidName);
        }
        let p = self.get(parent)?;
        if p.volatile && !volatile {
            return Err(Error::ChildMustBeVolatile);
        }
        if self.find(parent, name).is_some() {
            return Err(Error::Exists);
        }
        if self.depth(parent) + 1 > MAX_DEPTH {
            return Err(Error::TooDeep);
        }
        let security = p.security;
        let list = if volatile { &p.volatile_subkeys } else { &p.subkeys };
        let Err(at) = self.position(list, name) else { return Err(Error::Exists) };
        self.free.try_reserve(1).map_err(|_| Error::NoMemory)?;
        let key = Key {
            name: try_copy(name)?,
            class: try_copy(class)?,
            parent: Some(parent),
            subkeys: Vec::new(),
            volatile_subkeys: Vec::new(),
            values: Vec::new(),
            last_write: time,
            volatile,
            kept_flags: 0,
            security,
            maxima: Maxima::default(),
        };
        let cost = key.cost();
        {
            let p = self.key_mut(parent).ok_or(Error::NotFound)?;
            room(if volatile { &mut p.volatile_subkeys } else { &mut p.subkeys })?;
        }
        let id = self.new_slot(key)?;
        let p = self.key_mut(parent).ok_or(Error::NotFound)?;
        if volatile { &mut p.volatile_subkeys } else { &mut p.subkeys }.insert(at, id);
        p.maxima.name = p.maxima.name.max(2 * name.len() as u32);
        p.maxima.class = p.maxima.class.max(2 * class.len() as u32);
        p.last_write = time;
        self.bytes += cost;
        self.keys += 1;
        Ok(id)
    }

    /// Deletes a key that has no subkeys (not the root).
    pub fn delete(&mut self, id: KeyId, time: u64) -> Result<()> {
        let k = self.get(id)?;
        let Some(parent) = k.parent else { return Err(Error::CannotDelete) };
        if k.subkey_count() != 0 {
            return Err(Error::HasSubkeys);
        }
        let volatile = k.volatile;
        let cost = k.cost() + k.values.iter().map(|v| value_cost(&v.name, &v.data)).sum::<usize>();
        let p = self.get(parent)?;
        let list = if volatile { &p.volatile_subkeys } else { &p.subkeys };
        let at = self.position(list, &k.name).map_err(|_| Error::Corrupt("a key is missing from its parent's list"))?;
        let p = self.key_mut(parent).ok_or(Error::NotFound)?;
        if volatile { &mut p.volatile_subkeys } else { &mut p.subkeys }.remove(at);
        if p.subkey_count() == 0 {
            p.maxima.name = 0;
            p.maxima.class = 0;
        }
        p.last_write = time;
        let s = &mut self.slots[id.index as usize];
        s.key = None;
        s.generation = s.generation.wrapping_add(1);
        // (Reserved in `create`.)
        self.free.push(id.index);
        self.bytes -= cost;
        self.keys -= 1;
        Ok(())
    }

    /// Sets value `name` (empty: the default value) of a key.
    pub fn set_value(&mut self, id: KeyId, name: &[u16], kind: u32, data: &[u8], time: u64) -> Result<()> {
        if name.len() > MAX_VALUE_NAME {
            return Err(Error::InvalidName);
        }
        if data.len() > MAX_DATA {
            return Err(Error::TooLarge);
        }
        let k = self.get(id)?;
        let at = k.values.iter().position(|v| name::same(&v.name, name));
        let new_data = try_copy(data)?;
        let k = self.key_mut(id).ok_or(Error::NotFound)?;
        let added = match at {
            Some(i) => {
                let v = &mut k.values[i];
                let old = v.data.len();
                v.kind = kind;
                v.data = new_data;
                data.len() as isize - old as isize
            }
            None => {
                let new_name = try_copy(name)?;
                room(&mut k.values)?;
                k.values.push(Value { name: new_name, kind, data: new_data });
                value_cost(name, data) as isize
            }
        };
        k.maxima.value_name = k.maxima.value_name.max(2 * name.len() as u32);
        k.maxima.value_data = k.maxima.value_data.max(data.len() as u32);
        k.last_write = time;
        self.bytes = (self.bytes as isize + added) as usize;
        Ok(())
    }

    /// Deletes value `name` of a key.
    pub fn delete_value(&mut self, id: KeyId, name: &[u16], time: u64) -> Result<()> {
        let k = self.key_mut(id).ok_or(Error::NotFound)?;
        let i = k.values.iter().position(|v| name::same(&v.name, name)).ok_or(Error::NotFound)?;
        let v = k.values.remove(i);
        if k.values.is_empty() {
            k.maxima.value_name = 0;
            k.maxima.value_data = 0;
        }
        k.last_write = time;
        self.bytes -= value_cost(&v.name, &v.data);
        Ok(())
    }

    /// Reads a hive file.
    pub fn read(data: &[u8]) -> Result<Hive> {
        read::read(data)
    }

    /// The hive as a file (volatile keys left out), stamped with `time`.
    pub fn write(&self, time: u64) -> Result<Vec<u8>> {
        write::write(self, time)
    }
}
