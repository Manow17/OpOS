//! Heaps of views and samplers, which shaders index.
//!
//! A heap keeps nothing alive, as Direct3D 12's: it only remembers which
//! memory its views name. A list that holds what it uses takes that memory
//! when it is submitted ([`Heap::named`]), so what a view names must live
//! until then.
//!
//! A plain heap is only memory: its caller packs the entries, copies them and
//! knows what they name.

use crate::base::Core;
use crate::desc::{self, need};
use crate::sync::Lock;
use alloc::collections::BTreeMap;
use alloc::sync::{Arc, Weak};
use alloc::vec;
use alloc::vec::Vec;
use core::cmp::Ordering;
use opos_gputypes::backend::Purpose;
use opos_gputypes::{Error, Memory, SAMPLER_BYTES, SamplerDesc, VIEW_BYTES, ViewDesc};

/// What a slot names: a view's memory, and a counter's.
type Named = [Option<Weak<Memory>>; 2];

#[derive(Default)]
struct Names {
    slots: Vec<Named>,
    /// How many slots name each memory, by where it lies in the program.
    memories: BTreeMap<usize, (Weak<Memory>, u32)>,
}

impl Names {
    fn set(&mut self, slot: usize, named: Named) {
        for new in named.iter().flatten() {
            self.memories.entry(new.as_ptr() as usize).or_insert_with(|| (new.clone(), 0)).1 += 1;
        }
        for old in core::mem::replace(&mut self.slots[slot], named).iter().flatten() {
            let key = old.as_ptr() as usize;
            if let Some((_, count)) = self.memories.get_mut(&key) {
                *count -= 1;
                if *count == 0 {
                    self.memories.remove(&key);
                }
            }
        }
    }
}

/// The memory of a heap and what it holds, whichever kind it is.
pub struct Heap {
    core: Arc<Core>,
    memory: Arc<Memory>,
    pub count: u32,
    pub samplers: bool,
    /// Held while slots' bytes are written, too.
    names: Lock<Names>,
}

impl Heap {
    fn new(core: &Arc<Core>, count: u32, samplers: bool) -> Result<Arc<Heap>, Error> {
        let (bytes, purpose) = if samplers { (SAMPLER_BYTES, Purpose::Samplers) } else { (VIEW_BYTES, Purpose::Views) };
        if count == 0 {
            return Err(Error::Invalid("a heap without room"));
        }
        let memory = core.memory(u64::from(count) * bytes as u64, 0, purpose)?;
        let slots = if samplers { Vec::new() } else { vec![[None, None]; count as usize] };
        let heap = Arc::new(Heap { core: core.clone(), memory, count, samplers, names: Lock::new(Names { slots, memories: BTreeMap::new() }) });
        core.add_heap(heap.address(), Table::Known(Arc::downgrade(&heap)));
        Ok(heap)
    }

    pub fn address(&self) -> u64 {
        self.memory.address
    }

    /// The memory its views name and that still lives.
    pub fn named(&self) -> Vec<Arc<Memory>> {
        self.names.lock().memories.values().filter_map(|(m, _)| m.upgrade()).collect()
    }

    fn write(&self, index: u32, bytes: &[u8]) {
        let at = index as usize * bytes.len();
        debug_assert!(at + bytes.len() <= self.memory.size as usize);
        // SAFETY: inside the heap's memory (the callers checked the index),
        // which is mapped while it lives. The GPU may read it meanwhile:
        // changing a slot in use is the caller's mistake, as in Direct3D 12.
        unsafe { core::ptr::copy_nonoverlapping(bytes.as_ptr(), self.memory.cpu.add(at), bytes.len()) };
    }

    fn inside(&self, index: u32) -> Result<(), Error> {
        if index < self.count { Ok(()) } else { Err(Error::Invalid("a slot outside its heap")) }
    }

    /// Copies slots; what lies outside either heap is left out, and all of it
    /// from a heap of another device, whose addresses say nothing here.
    fn copy(&self, index: u32, from: &Heap, first: u32, count: u32, bytes: usize) {
        let count = count.min(self.count.saturating_sub(index)).min(from.count.saturating_sub(first)) as usize;
        let (index, first) = (index as usize, first as usize);
        if count == 0 || !Arc::ptr_eq(&self.core, &from.core) {
            return;
        }
        // Both locks until the bytes are there too, the same one first
        // whichever way another thread copies.
        let (mut own, other) = match (&raw const *self).cmp(&(&raw const *from)) {
            Ordering::Less => {
                let own = self.names.lock();
                (own, Some(from.names.lock()))
            }
            Ordering::Equal => (self.names.lock(), None),
            Ordering::Greater => {
                let other = from.names.lock();
                (self.names.lock(), Some(other))
            }
        };
        if !self.samplers {
            let names = other.as_deref().unwrap_or(&own).slots[first..first + count].to_vec();
            for (i, named) in names.into_iter().enumerate() {
                own.set(index + i, named);
            }
        }
        // SAFETY: both ranges lie inside their heaps, and may overlap.
        unsafe { core::ptr::copy(from.memory.cpu.add(first * bytes), self.memory.cpu.add(index * bytes), count * bytes) };
    }
}

/// A heap as the device keeps it, to be found by its address.
pub enum Table {
    Known(Weak<Heap>),
    Plain { memory: Weak<Memory>, samplers: bool },
}

/// A heap as a list finds it.
pub struct Found {
    pub memory: Arc<Memory>,
    pub count: u64,
    pub samplers: bool,
    /// None of a plain one.
    pub known: Option<Arc<Heap>>,
}

impl Table {
    pub fn find(&self) -> Option<Found> {
        Some(match self {
            Table::Known(heap) => {
                let heap = heap.upgrade()?;
                Found { memory: heap.memory.clone(), count: heap.count.into(), samplers: heap.samplers, known: Some(heap) }
            }
            Table::Plain { memory, samplers } => {
                let memory = memory.upgrade()?;
                let entry = if *samplers { SAMPLER_BYTES } else { VIEW_BYTES };
                Found { count: memory.size / entry as u64, memory, samplers: *samplers, known: None }
            }
        })
    }
}

/// A heap that is only memory.
pub fn plain(core: &Arc<Core>, purpose: Purpose, bytes: u64) -> Result<Arc<Memory>, Error> {
    need(matches!(purpose, Purpose::Views | Purpose::Samplers), "a heap holds views or samplers")?;
    let memory = core.memory(bytes, 0, purpose)?;
    core.add_heap(memory.address, Table::Plain { memory: Arc::downgrade(&memory), samplers: purpose == Purpose::Samplers });
    Ok(memory)
}

/// The bytes of a view in a heap.
pub fn pack_view(core: &Core, desc: &ViewDesc) -> Result<[u8; VIEW_BYTES], Error> {
    desc::view(core, desc)?;
    let mut bytes = [0; VIEW_BYTES];
    core.heed(core.back.view(desc, &mut bytes))?;
    Ok(bytes)
}

/// The bytes of a sampler in a heap.
pub fn pack_sampler(core: &Core, desc: &SamplerDesc) -> Result<[u8; SAMPLER_BYTES], Error> {
    desc::sampler(desc)?;
    let mut bytes = [0; SAMPLER_BYTES];
    core.heed(core.back.sampler(desc, &mut bytes))?;
    Ok(bytes)
}

/// Room for views of buffers and textures.
pub struct ViewHeap {
    pub(crate) inner: Arc<Heap>,
}

impl ViewHeap {
    pub(crate) fn new(core: &Arc<Core>, count: u32) -> Result<ViewHeap, Error> {
        Ok(ViewHeap { inner: Heap::new(core, count, false)? })
    }

    /// For `Command::Heaps`.
    pub fn address(&self) -> u64 {
        self.inner.address()
    }

    pub fn set(&self, index: u32, desc: &ViewDesc) -> Result<(), Error> {
        let heap = &*self.inner;
        heap.inside(index)?;
        let bytes = pack_view(&heap.core, desc)?;
        let named = match desc {
            ViewDesc::Null(_) => [None, None],
            ViewDesc::Buffer { buffer, counter, .. } => [Some(Arc::downgrade(&buffer.memory)), counter.as_ref().map(|c| Arc::downgrade(&c.memory))],
            ViewDesc::Texture { texture, .. } => [Some(Arc::downgrade(&texture.memory)), None],
        };
        // One lock for both, so that a slot names what its bytes lead to.
        let mut names = heap.names.lock();
        names.set(index as usize, named);
        heap.write(index, &bytes);
        Ok(())
    }

    /// Copies `count` views from another heap or this one. What lies outside
    /// either is left out.
    pub fn copy(&self, index: u32, from: &ViewHeap, first: u32, count: u32) {
        self.inner.copy(index, &from.inner, first, count, VIEW_BYTES);
    }
}

/// Room for samplers.
pub struct SamplerHeap {
    inner: Arc<Heap>,
}

impl SamplerHeap {
    pub(crate) fn new(core: &Arc<Core>, count: u32) -> Result<SamplerHeap, Error> {
        Ok(SamplerHeap { inner: Heap::new(core, count, true)? })
    }

    /// For `Command::Heaps`.
    pub fn address(&self) -> u64 {
        self.inner.address()
    }

    pub fn set(&self, index: u32, desc: &SamplerDesc) -> Result<(), Error> {
        let heap = &*self.inner;
        heap.inside(index)?;
        let bytes = pack_sampler(&heap.core, desc)?;
        let _one_at_a_time = heap.names.lock();
        heap.write(index, &bytes);
        Ok(())
    }

    /// As [`ViewHeap::copy`].
    pub fn copy(&self, index: u32, from: &SamplerHeap, first: u32, count: u32) {
        self.inner.copy(index, &from.inner, first, count, SAMPLER_BYTES);
    }
}
