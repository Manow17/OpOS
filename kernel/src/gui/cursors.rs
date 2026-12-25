//! The pictures of programs' own cursors. A cursor's shape is a number
//! ([`super::router`]): below [`FIRST`] one of the system's, from there on
//! one of these. User32 brings a picture the first time a thread takes the
//! cursor and drops it with the cursor; the compositor reads the one that
//! shows, and any process may (GetIconInfo of what GetCursorInfo said).

use crate::ntstatus::*;
use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_winabi::rawinput::{CURSOR_SIDE, OWN_CURSOR as FIRST};

/// What one process's cursors may take.
const MOST: usize = 1024;
const MOST_BYTES: usize = 16 << 20;

pub struct Picture {
    pid: u64,
    pub size: [u32; 2],
    pub hot: [u32; 2],
    /// Premultiplied BGRA, rows from the top.
    pub pixels: Vec<u8>,
}

pub struct Table {
    pictures: BTreeMap<u32, Arc<Picture>>,
    next: u32,
}

impl Table {
    pub const fn new() -> Self {
        Self { pictures: BTreeMap::new(), next: FIRST }
    }

    /// Keeps a picture for process `pid`; its number.
    pub fn add(&mut self, pid: u64, size: [u32; 2], hot: [u32; 2], pixels: Vec<u8>) -> Result<u32, NtStatus> {
        let (n, bytes) = self.pictures.values().filter(|p| p.pid == pid).fold((0, 0), |(n, b), p| (n + 1, b + p.pixels.len()));
        if n >= MOST || bytes + pixels.len() > MOST_BYTES {
            return Err(NO_MEMORY);
        }
        // (A number comes again only after all the others: whoever still
        // has an old one does not see another's picture.)
        while self.pictures.contains_key(&self.next) {
            self.next = Self::after(self.next);
        }
        let id = self.next;
        self.next = Self::after(id);
        self.pictures.insert(id, Arc::new(Picture { pid, size, hot, pixels }));
        Ok(id)
    }

    /// The numbers fit into a handle's 24 bits.
    fn after(id: u32) -> u32 {
        if id >= 0xFF_FFFF { FIRST } else { id + 1 }
    }

    pub fn get(&self, id: u32) -> Option<Arc<Picture>> {
        self.pictures.get(&id).cloned()
    }

    /// Drops process `pid`'s picture `id`.
    pub fn remove(&mut self, pid: u64, id: u32) -> bool {
        self.pictures.get(&id).is_some_and(|p| p.pid == pid) && self.pictures.remove(&id).is_some()
    }

    pub fn process_gone(&mut self, pid: u64) {
        self.pictures.retain(|_, p| p.pid != pid);
    }
}

/// Whether a picture may have this size.
pub fn fits(size: [u32; 2]) -> bool {
    size.iter().all(|s| (1..=CURSOR_SIDE).contains(s))
}
