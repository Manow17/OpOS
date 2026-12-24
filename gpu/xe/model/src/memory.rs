//! Memory as the engines see it: the global table, the programs' tables of
//! four levels, and a cache of addresses in front of each (vol 6).
//!
//! A cache keeps an entry until it is told to drop it, longer than a chip
//! has to: what was taken away without a flush is still used, and noted.

use crate::{Breach, Log};
use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use opos_xe::Frames;

const PAGE: u64 = 0xFFF;
/// Bits 45:12 of a global entry, 38:12 of the others (6:16, 6:26).
const GLOBAL_FRAME: u64 = 0x3FFF_FFFF_F000;
const FRAME: u64 = 0x7F_FFFF_F000;
const GLOBAL_PAGES: u64 = 1 << 20;
/// Entries of a cache; a full one is emptied.
const ROOM: usize = 8192;

/// Whose addresses.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Space {
    Global,
    /// The physical address of the top table (PDP0).
    Program(u64),
}

/// What a page is.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Page {
    frame: u64,
    write: bool,
    /// Reads give zero and writes are dropped (6:33).
    null: bool,
}

/// An address that nothing lies behind.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Fault {
    pub space: Space,
    pub address: u64,
    pub write: bool,
}

/// One engine's cache of addresses, by space and page.
#[derive(Default)]
pub struct Cache {
    pages: BTreeMap<(Space, u64), (Page, bool)>,
    /// Goes up with each entry that comes or goes.
    changes: u64,
}

impl Cache {
    pub fn flush(&mut self) {
        self.pages.clear();
        self.changes += 1;
    }
    pub fn flush_global(&mut self) {
        self.pages.retain(|key, _| key.0 != Space::Global);
        self.changes += 1;
    }
    /// The same number twice: all that was used in between was there.
    pub fn changes(&self) -> u64 {
        self.changes
    }
}

pub struct Memory {
    frames: Arc<dyn Frames>,
    global: BTreeMap<u32, u64>,
}

impl Memory {
    pub fn new(frames: Arc<dyn Frames>) -> Memory {
        Memory { frames, global: BTreeMap::new() }
    }

    pub fn now(&self) -> u64 {
        self.frames.now()
    }

    /// A word of real memory.
    pub fn word(&self, address: u64) -> u32 {
        (self.frames.read(address & !7) >> ((address & 4) * 8)) as u32
    }

    pub fn global_entry(&self, page: u32) -> u64 {
        self.global.get(&page).copied().unwrap_or(0)
    }

    pub fn set_global_entry(&mut self, page: u32, entry: u64, log: &mut Log) {
        if entry >> 46 != 0 {
            log.note(Breach {
                name: "Global GTT entry",
                place: "6:16",
                rule: "reserved bits have to be zero",
                address: (page as u64) << 12,
                value: entry,
            });
        }
        if entry == 0 {
            self.global.remove(&page);
        } else {
            self.global.insert(page, entry);
        }
    }

    /// Reads the tables, not the cache.
    fn walk(&self, space: Space, address: u64) -> Option<Page> {
        let top = match space {
            Space::Global => {
                let page = address >> 12;
                let entry = if page < GLOBAL_PAGES { self.global_entry(page as u32) } else { 0 };
                return (entry & 1 != 0).then_some(Page { frame: entry & GLOBAL_FRAME, write: true, null: false });
            }
            Space::Program(top) => top,
        };
        if address >> 48 != 0 && !crate::decode::canonical(address) {
            return None;
        }
        let mut table = top & FRAME;
        let mut write = true;
        for level in (0..4).rev() {
            let shift = 12 + 9 * level;
            let index = address >> shift & 0x1FF;
            let entry = self.frames.read(table + index * 8);
            write &= entry & 2 != 0;
            let null = entry & 1 << 9 != 0;
            if null && level < 3 {
                return Some(Page { frame: 0, write, null });
            }
            if entry & 1 == 0 {
                return None;
            }
            // 1 GB and 2 MB pages have bit 7 of their entry set.
            if level == 0 || level < 3 && entry & 1 << 7 != 0 {
                let inside = address & ((1 << shift) - 1) & !PAGE;
                let base = entry & FRAME & !((1 << shift) - 1);
                return Some(Page { frame: base | inside, write, null });
            }
            // Bit 11 of a directory's entry: pages of 64 KB, whose sixteen
            // entries are read as the first (6:33).
            if level == 1 && entry & 1 << 11 != 0 {
                let first = self.frames.read((entry & FRAME) + (address >> 12 & 0x1F0) * 8);
                if first & 1 == 0 {
                    return None;
                }
                let frame = first & FRAME & !0xFFFF | address & 0xF000;
                return Some(Page { frame, write: write && first & 2 != 0, null: first & 1 << 9 != 0 });
            }
            table = entry & FRAME;
        }
        None
    }

    /// Where `address` lies; `None` for a page of zeros.
    fn find(&self, cache: &mut Cache, log: &mut Log, space: Space, address: u64, write: bool) -> Result<Option<u64>, Fault> {
        let key = (space, address >> 12);
        let page = match cache.pages.get_mut(&key) {
            Some((page, noted)) => {
                if !*noted && self.walk(space, address) != Some(*page) {
                    *noted = true;
                    log.note(Breach {
                        name: "Address cache",
                        place: "6:24",
                        rule: "an entry of the tables was changed without a flush, and is still used",
                        address,
                        value: page.frame,
                    });
                }
                *page
            }
            None => {
                let page = self.walk(space, address).ok_or(Fault { space, address, write })?;
                if cache.pages.len() >= ROOM {
                    cache.flush();
                }
                cache.pages.insert(key, (page, false));
                cache.changes += 1;
                page
            }
        };
        if write && !page.write {
            return Err(Fault { space, address, write });
        }
        Ok((!page.null).then_some(page.frame | address & PAGE))
    }
}

/// Memory through one engine's cache.
pub struct Port<'a> {
    pub memory: &'a mut Memory,
    pub cache: &'a mut Cache,
    pub log: &'a mut Log,
}

impl Port<'_> {
    pub fn read(&mut self, space: Space, address: u64) -> Result<u32, Fault> {
        let place = self.memory.find(self.cache, self.log, space, address & !3, false)?;
        Ok(place.map_or(0, |p| (self.memory.frames.read(p & !7) >> (p & 4) * 8) as u32))
    }

    pub fn read_long(&mut self, space: Space, address: u64) -> Result<u64, Fault> {
        Ok(self.read(space, address)? as u64 | (self.read(space, address.wrapping_add(4))? as u64) << 32)
    }

    pub fn write(&mut self, space: Space, address: u64, value: u32) -> Result<(), Fault> {
        if let Some(p) = self.memory.find(self.cache, self.log, space, address & !3, true)? {
            let shift = (p & 4) * 8;
            let old = self.memory.frames.read(p & !7);
            self.memory.frames.write(p & !7, old & !(0xFFFF_FFFF << shift) | (value as u64) << shift);
        }
        Ok(())
    }

    /// Both halves at once where the address allows it, so that a reader
    /// never sees one without the other.
    pub fn write_long(&mut self, space: Space, address: u64, value: u64) -> Result<(), Fault> {
        if address & 7 != 0 {
            self.write(space, address, value as u32)?;
            return self.write(space, address.wrapping_add(4), (value >> 32) as u32);
        }
        if let Some(p) = self.memory.find(self.cache, self.log, space, address, true)? {
            self.memory.frames.write(p, value);
        }
        Ok(())
    }
}
