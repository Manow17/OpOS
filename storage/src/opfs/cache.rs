//! The OpFS block cache.
//!
//! Every block the file system reads or writes goes through here. A block
//! is in one of three states:
//!
//! * clean: it matches the disk and may be evicted at any time;
//! * data: file contents not written yet; written back in place on
//!   eviction or before the next commit;
//! * meta: changed metadata of the running transaction. It is pinned until
//!   the journal commits it: its home location must not see the change
//!   before the journal does.
//!
//! Eviction is least-recently-used among blocks that are not pinned.
//!
//! While a step of an operation runs, the cache can keep an undo log: the
//! state of every block before the step first made it metadata (or a copy
//! of it if it already was), and unwritten file data the step dropped. A
//! failed step is rolled back with it, so a later commit never makes half
//! of an operation durable.

use super::layout::BLOCK;
use crate::{Disk, Error, Result};
use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::vec::Vec;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Clean,
    Data,
    Meta,
}

struct Buf {
    data: Box<[u8]>,
    state: State,
    tick: u64,
}

/// What undoing a step does to one block: drop its buffer (the disk holds
/// the old contents), or put these contents back in this state.
type Undo = Option<(Box<[u8]>, State)>;

pub struct Cache {
    bufs: BTreeMap<u64, Buf>,
    /// Access order: tick -> block.
    lru: BTreeMap<u64, u64>,
    tick: u64,
    capacity: usize,
    /// Buffers in the meta state.
    metas: usize,
    /// The running step's undo log, if one is kept (first change per block).
    undo: Option<BTreeMap<u64, Undo>>,
    /// The volume is read-only: unwritten file data stays in memory (the
    /// cache grows rather than write it back).
    pub frozen: bool,
    pub hits: u64,
    pub misses: u64,
}

pub fn sectors_per_block<D: Disk>(disk: &D) -> u64 {
    (BLOCK as u64) / u64::from(disk.sector_size())
}

pub fn read_block<D: Disk>(disk: &mut D, b: u64, buf: &mut [u8]) -> Result<()> {
    let spb = sectors_per_block(disk);
    disk.read(b.checked_mul(spb).ok_or(Error::InvalidArgument)?, &mut buf[..BLOCK])
}

pub fn write_block<D: Disk>(disk: &mut D, b: u64, buf: &[u8]) -> Result<()> {
    let spb = sectors_per_block(disk);
    disk.write(b.checked_mul(spb).ok_or(Error::InvalidArgument)?, &buf[..BLOCK])
}

/// A block of zeros, or NoMemory.
fn zeroed() -> Result<Box<[u8]>> {
    let mut v = Vec::new();
    v.try_reserve_exact(BLOCK).map_err(|_| Error::NoMemory)?;
    v.resize(BLOCK, 0);
    Ok(v.into_boxed_slice())
}

/// A copy of a block, or NoMemory.
fn copy_of(b: &[u8]) -> Result<Box<[u8]>> {
    let mut v = Vec::new();
    v.try_reserve_exact(BLOCK).map_err(|_| Error::NoMemory)?;
    v.extend_from_slice(&b[..BLOCK]);
    Ok(v.into_boxed_slice())
}

/// Changes a buffer's state, keeping the meta count right.
fn retag(metas: &mut usize, buf: &mut Buf, state: State) {
    if buf.state == State::Meta {
        *metas -= 1;
    }
    if state == State::Meta {
        *metas += 1;
    }
    buf.state = state;
}

impl Cache {
    pub fn new(capacity: usize) -> Cache {
        Cache {
            bufs: BTreeMap::new(),
            lru: BTreeMap::new(),
            tick: 0,
            capacity: capacity.max(64),
            metas: 0,
            undo: None,
            frozen: false,
            hits: 0,
            misses: 0,
        }
    }

    /// Changes how many blocks the cache may hold. Nothing is dropped here:
    /// unpinned blocks go as new ones come in.
    pub fn set_capacity(&mut self, capacity: usize) {
        self.capacity = capacity.max(64);
    }

    fn touch(&mut self, b: u64) {
        self.tick += 1;
        let t = self.tick;
        if let Some(buf) = self.bufs.get_mut(&b) {
            self.lru.remove(&buf.tick);
            buf.tick = t;
            self.lru.insert(t, b);
        }
    }

    fn remove(&mut self, b: u64) -> Option<Buf> {
        let buf = self.bufs.remove(&b)?;
        self.lru.remove(&buf.tick);
        if buf.state == State::Meta {
            self.metas -= 1;
        }
        Some(buf)
    }

    fn put(&mut self, b: u64, data: Box<[u8]>, state: State) {
        self.remove(b);
        self.tick += 1;
        self.lru.insert(self.tick, b);
        if state == State::Meta {
            self.metas += 1;
        }
        self.bufs.insert(b, Buf { data, state, tick: self.tick });
    }

    /// Makes room for one more block.
    fn evict<D: Disk>(&mut self, disk: &mut D) -> Result<()> {
        if self.frozen {
            return self.evict_clean();
        }
        while self.bufs.len() >= self.capacity {
            if self.metas >= self.bufs.len() {
                return Ok(()); // everything is pinned: grow
            }
            let victim = self.lru.values().copied().find(|b| self.bufs.get(b).is_some_and(|x| x.state != State::Meta));
            let Some(b) = victim else { return Ok(()) };
            if let Some(x) = self.bufs.get(&b) {
                if x.state == State::Data {
                    // Written first: if that fails, nothing is lost.
                    write_block(disk, b, &x.data)?;
                }
            }
            self.remove(b);
        }
        Ok(())
    }

    /// Eviction on a read-only volume: only clean blocks go (file data that
    /// was never written stays in memory, so nothing reaches the disk). The
    /// cache grows when nothing else is left; it cannot grow far, as no new
    /// data can be written.
    #[inline(never)]
    fn evict_clean(&mut self) -> Result<()> {
        while self.bufs.len() >= self.capacity {
            let victim = self.lru.values().copied().find(|b| self.bufs.get(b).is_some_and(|x| x.state == State::Clean));
            let Some(b) = victim else { return Ok(()) }; // everything is pinned: grow
            self.remove(b);
        }
        Ok(())
    }

    fn insert<D: Disk>(&mut self, disk: &mut D, b: u64, data: Box<[u8]>, state: State) -> Result<()> {
        self.evict(disk)?;
        self.put(b, data, state);
        Ok(())
    }

    fn load<D: Disk>(&mut self, disk: &mut D, b: u64) -> Result<&mut Buf> {
        if self.bufs.contains_key(&b) {
            self.hits += 1;
            self.touch(b);
        } else {
            self.misses += 1;
            let mut data = zeroed()?;
            read_block(disk, b, &mut data)?;
            self.insert(disk, b, data, State::Clean)?;
        }
        self.bufs.get_mut(&b).ok_or(Error::Io)
    }

    /// Notes how to undo the running step's first change to `b`.
    fn log(&mut self, b: u64) -> Result<()> {
        let Some(undo) = &mut self.undo else { return Ok(()) };
        if undo.contains_key(&b) {
            return Ok(());
        }
        let rec = match self.bufs.get(&b) {
            // Unwritten contents: keep a copy.
            Some(x) if x.state != State::Clean => Some((copy_of(&x.data)?, x.state)),
            // The disk has the contents.
            _ => None,
        };
        undo.insert(b, rec);
        Ok(())
    }

    pub fn read<D: Disk>(&mut self, disk: &mut D, b: u64) -> Result<&[u8]> {
        Ok(&self.load(disk, b)?.data)
    }

    /// The block for changing as metadata of the running transaction.
    pub fn meta<D: Disk>(&mut self, disk: &mut D, b: u64) -> Result<&mut [u8]> {
        self.load(disk, b)?;
        self.log(b)?;
        let buf = self.bufs.get_mut(&b).ok_or(Error::Io)?;
        retag(&mut self.metas, buf, State::Meta);
        Ok(&mut buf.data)
    }

    /// The block for changing as file data.
    pub fn data<D: Disk>(&mut self, disk: &mut D, b: u64) -> Result<&mut [u8]> {
        if self.load(disk, b)?.state == State::Meta {
            self.log(b)?;
        }
        let buf = self.bufs.get_mut(&b).ok_or(Error::Io)?;
        if buf.state == State::Clean {
            buf.state = State::Data;
        }
        Ok(&mut buf.data)
    }

    /// A new, zeroed block (no read) in the given state.
    pub fn fresh<D: Disk>(&mut self, disk: &mut D, b: u64, state: State) -> Result<&mut [u8]> {
        let cur = self.bufs.get(&b).map(|x| x.state);
        if cur == Some(State::Meta) || state == State::Meta {
            self.log(b)?;
        }
        if cur.is_some() {
            let buf = self.bufs.get_mut(&b).ok_or(Error::Io)?;
            buf.data.fill(0);
            if buf.state != State::Meta {
                retag(&mut self.metas, buf, state);
            }
            self.touch(b);
        } else {
            let data = zeroed()?;
            self.insert(disk, b, data, state)?;
        }
        Ok(&mut self.bufs.get_mut(&b).ok_or(Error::Io)?.data)
    }

    /// Drops a freed block: unwritten file data is discarded (kept in the
    /// undo log while a step runs). Pinned metadata stays (the transaction
    /// still records it).
    pub fn forget(&mut self, b: u64) {
        if !self.bufs.get(&b).is_some_and(|x| x.state != State::Meta) {
            return;
        }
        if let Some(buf) = self.remove(b) {
            if buf.state == State::Data {
                if let Some(undo) = &mut self.undo {
                    undo.entry(b).or_insert(Some((buf.data, State::Data)));
                }
            }
        }
    }

    /// [`forget`](Cache::forget) for blocks `start..end`.
    pub fn forget_range(&mut self, start: u64, end: u64) {
        let gone: Vec<u64> = self.bufs.range(start..end).filter(|(_, x)| x.state != State::Meta).map(|(&b, _)| b).collect();
        for b in gone {
            self.forget(b);
        }
    }

    /// Starts an undo log for a new step (dropping any previous one).
    pub fn begin_undo(&mut self) {
        self.undo = Some(BTreeMap::new());
    }

    /// Ends the step: its changes stay.
    pub fn end_undo(&mut self) {
        self.undo = None;
    }

    /// Undoes the running step's changes to metadata and ends it.
    pub fn rollback(&mut self) {
        let Some(undo) = self.undo.take() else { return };
        for (b, rec) in undo {
            match rec {
                Some((data, state)) => self.put(b, data, state),
                None => {
                    self.remove(b);
                }
            }
        }
    }

    pub fn state(&self, b: u64) -> Option<State> {
        self.bufs.get(&b).map(|x| x.state)
    }

    /// Blocks in the given state, in block order.
    pub fn blocks_in(&self, state: State) -> Vec<u64> {
        self.bufs.iter().filter(|(_, x)| x.state == state).map(|(&b, _)| b).collect()
    }

    pub fn count_in(&self, state: State) -> usize {
        if state == State::Meta {
            return self.metas;
        }
        self.bufs.values().filter(|x| x.state == state).count()
    }

    pub fn contents(&self, b: u64) -> Option<&[u8]> {
        self.bufs.get(&b).map(|x| &*x.data)
    }

    pub fn mark_clean(&mut self, b: u64) {
        if let Some(x) = self.bufs.get_mut(&b) {
            retag(&mut self.metas, x, State::Clean);
        }
    }

    /// Writes back every block holding file data.
    pub fn write_data<D: Disk>(&mut self, disk: &mut D) -> Result<usize> {
        let blocks = self.blocks_in(State::Data);
        for &b in &blocks {
            if let Some(x) = self.bufs.get(&b) {
                write_block(disk, b, &x.data)?;
            }
            self.mark_clean(b);
        }
        Ok(blocks.len())
    }

    /// Forgets everything (after recovery rewrote blocks behind our back).
    pub fn clear(&mut self) {
        self.bufs.clear();
        self.lru.clear();
        self.metas = 0;
        self.undo = None;
    }

    pub fn len(&self) -> usize {
        self.bufs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bufs.is_empty()
    }
}
