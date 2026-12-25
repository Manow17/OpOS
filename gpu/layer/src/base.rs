//! What everything made from a device shares and keeps alive: the system,
//! the back end, its shaders' code, and where the device's memory lies.

use crate::fence::Counter;
use crate::heap::{Found, Table};
use crate::pipeline::Shaders;
use crate::pool::{Block, Piece};
use crate::sync::Lock;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};
use opos_gputypes::backend::{Backend, Point, Purpose, System};
use opos_gputypes::{Buffer, Error, Memory, Owner};
use opos_winabi::gpu as abi;

pub const PAGE: u64 = 4096;

pub struct Core {
    pub back: Arc<dyn Backend>,
    pub system: Arc<dyn System>,
    /// By GPU address.
    memories: Lock<BTreeMap<u64, Weak<Memory>>>,
    /// Addresses of memory that only the program may write: heaps, and what
    /// was imported to be read.
    read_only: Lock<BTreeSet<u64>>,
    /// What is only a part of a pool's block, by GPU address.
    pieces: Lock<BTreeMap<u64, Arc<Block>>>,
    /// View and sampler heaps, by GPU address.
    heaps: Lock<BTreeMap<u64, Table>>,
    pub shaders: Shaders,
    lost: AtomicBool,
    state: Lock<Option<abi::DeviceState>>,
    /// Events that wait for a fence's value, for the loss to set.
    events: Lock<Vec<(Weak<Counter>, u64, u64)>>,
}

impl Core {
    pub fn new(system: Arc<dyn System>, back: Arc<dyn Backend>) -> Arc<Core> {
        Arc::new(Core { back, system, memories: Lock::default(), read_only: Lock::default(), pieces: Lock::default(), heaps: Lock::default(), shaders: Shaders::default(), lost: AtomicBool::new(false), state: Lock::default(), events: Lock::default() })
    }

    // -------------------------------------------------------- loss ----

    /// An error once the loss of the device is known.
    pub fn well(&self) -> Result<(), Error> {
        if self.lost.load(Ordering::Acquire) { Err(Error::Lost) } else { Ok(()) }
    }

    /// Asks the system and the back end whether the device is lost. It stays so.
    pub fn look(&self) -> Option<abi::DeviceState> {
        let known = *self.state.lock();
        if known.is_some() {
            return known;
        }
        let state = self.system.state().or_else(|| self.back.state())?;
        self.lose(state);
        Some(state)
    }

    fn lose(&self, state: abi::DeviceState) {
        self.state.lock().get_or_insert(state);
        self.lost.store(true, Ordering::Release);
        // The work that would have reached their values may never come.
        let events = core::mem::take(&mut *self.events.lock());
        for (fence, value, event) in events {
            if let Some(fence) = fence.upgrade()
                && self.system.value(fence.handle) < value
            {
                let _ = self.system.event(Point { fence: fence.handle, value: 0 }, event);
            }
        }
    }

    /// Has an event set at a fence's value, or when the device is lost.
    pub fn event(&self, fence: &Arc<Counter>, value: u64, event: u64) -> Result<(), Error> {
        {
            let mut events = self.events.lock();
            if events.len() == events.capacity() {
                events.retain(|(f, v, _)| f.upgrade().is_some_and(|f| self.system.value(f.handle) < *v));
            }
            events.push((Arc::downgrade(fence), value, event));
        }
        // One lost before this looks for itself; one lost after it finds
        // the event in the list.
        let value = if self.look().is_some() { 0 } else { value };
        self.system.event(Point { fence: fence.handle, value }, event)
    }

    /// Passes a result on, and remembers the loss it may speak of.
    pub fn heed<T>(&self, result: Result<T, Error>) -> Result<T, Error> {
        if matches!(result, Err(Error::Lost)) && self.look().is_none() {
            self.lose(abi::DeviceState { state: abi::DEVICE_GONE, queue: 0, address: 0 });
        }
        result
    }

    // ------------------------------------------------------ memory ----

    /// New memory; `flags` are MEMORY_*.
    pub fn memory(self: &Arc<Core>, size: u64, flags: u32, purpose: Purpose) -> Result<Arc<Memory>, Error> {
        self.well()?;
        if size == 0 {
            return Err(Error::Invalid("memory of no bytes"));
        }
        let size = size.checked_next_multiple_of(PAGE).ok_or(Error::NoMemory)?;
        let memory = self.heed(self.system.memory(size, flags))?;
        let write = matches!(purpose, Purpose::Data);
        self.adopt(memory, purpose, write)
    }

    pub fn import(self: &Arc<Core>, section: u64, size: u64, write: bool) -> Result<Arc<Memory>, Error> {
        self.well()?;
        if size == 0 {
            return Err(Error::Invalid("memory of no bytes"));
        }
        let memory = self.heed(self.system.import(section, size, write))?;
        self.adopt(memory, Purpose::Data, write)
    }

    /// Gives memory its address and its owner.
    fn adopt(self: &Arc<Core>, mut memory: Memory, purpose: Purpose, write: bool) -> Result<Arc<Memory>, Error> {
        match self.heed(self.back.bind(&memory, purpose, write)) {
            Ok(address) => memory.address = address,
            Err(e) => {
                self.system.free(&memory);
                return Err(e);
            }
        }
        if !write {
            self.read_only.lock().insert(memory.address);
        }
        Ok(self.list(memory))
    }

    /// Makes memory one of the device's: found by its address, and given
    /// back here.
    fn list(self: &Arc<Core>, mut memory: Memory) -> Arc<Memory> {
        memory.owner = Some(self.clone());
        let memory = Arc::new(memory);
        self.memories.lock().insert(memory.address, Arc::downgrade(&memory));
        memory
    }

    /// Memory for a pool, that no address is found in: only its pieces are.
    pub fn block(self: &Arc<Core>, size: u64, flags: u32) -> Result<Arc<Memory>, Error> {
        let memory = self.memory(size, flags, Purpose::Data)?;
        self.memories.lock().remove(&memory.address);
        Ok(memory)
    }

    /// A part of a block as memory like any other; the block has it back when
    /// its last Arc goes.
    pub fn piece(self: &Arc<Core>, piece: &Piece) -> Arc<Memory> {
        let memory = piece.memory();
        self.pieces.lock().insert(memory.address, piece.block.clone());
        self.list(memory)
    }

    /// The memory in which `size` bytes at `address` lie, and where in it.
    pub fn find(&self, address: u64, size: u64) -> Option<(Arc<Memory>, u64)> {
        let memory = self.memories.lock().range(..=address).next_back()?.1.upgrade()?;
        let offset = address - memory.address;
        let inside = offset < memory.size && size <= memory.size - offset;
        inside.then_some((memory, offset))
    }

    /// An error for memory that may only be read.
    pub fn writable(&self, memory: &Memory) -> Result<(), Error> {
        if self.read_only.lock().contains(&memory.address) { Err(Error::Invalid("a write into memory that is only read")) } else { Ok(()) }
    }

    /// Whether memory was made here.
    pub fn owns(&self, memory: &Memory) -> bool {
        memory.owner.as_ref().is_some_and(|o| core::ptr::addr_eq(Arc::as_ptr(o), self))
    }

    /// Whether a buffer is one of this device, inside its memory.
    pub fn buffer(&self, buffer: &Buffer) -> Result<(), Error> {
        if !self.owns(&buffer.memory) {
            return Err(Error::Invalid("a buffer of another device"));
        }
        if buffer.size == 0 || buffer.offset.checked_add(buffer.size).is_none_or(|end| end > buffer.memory.size) {
            return Err(Error::Invalid("a buffer outside its memory"));
        }
        Ok(())
    }

    // ------------------------------------------------------- heaps ----

    /// Lists find a heap by its address, until its memory goes.
    pub fn add_heap(&self, address: u64, heap: Table) {
        self.heaps.lock().insert(address, heap);
    }

    pub fn heap(&self, address: u64) -> Option<Found> {
        self.heaps.lock().get(&address)?.find()
    }
}

impl Owner for Core {
    fn free(&self, memory: &Memory) {
        // First, so that nobody finds what may be given out anew.
        self.memories.lock().remove(&memory.address);
        let block = self.pieces.lock().remove(&memory.address);
        if let Some(block) = block {
            return block.give(memory);
        }
        self.heaps.lock().remove(&memory.address);
        self.read_only.lock().remove(&memory.address);
        self.back.unbind(memory);
        self.system.free(memory);
    }
}
