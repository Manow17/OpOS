//! Per-process handle tables (NT style: handle values are multiples of 4,
//! 0 is never valid, -1 and -2 are the current process and thread).

use super::Process;
use super::event::Event;
use crate::mm::{PAGE_SIZE, pmm};
use crate::ntstatus::*;
use crate::sched::Thread;
use alloc::sync::Arc;
use alloc::vec::Vec;

pub const MAX_HANDLES: usize = 16 * 1024;

#[derive(Clone)]
pub enum Object {
    Process(Arc<Process>),
    Thread(Arc<Thread>),
    Event(Arc<Event>),
    File(Arc<crate::fs::File>),
}

/// A free slot links to the next free one, so freeing never allocates.
enum Slot {
    Used(Object),
    Free(Option<usize>),
}

pub struct HandleTable {
    slots: Vec<Slot>,
    free: Option<usize>,
    used: usize,
}

fn index(h: u64) -> Option<usize> {
    if h == 0 || h % 4 != 0 || h > (MAX_HANDLES as u64) * 4 { None } else { Some((h / 4 - 1) as usize) }
}

impl HandleTable {
    pub const fn new() -> Self {
        Self { slots: Vec::new(), free: None, used: 0 }
    }

    /// Adds `object` and returns its handle. On failure the object comes
    /// back with the status, so the caller can release it after dropping
    /// the table's lock (releasing a file can sleep on disk I/O).
    pub fn insert(&mut self, object: Object) -> Result<u64, (NtStatus, Object)> {
        let i = match self.free {
            Some(i) => {
                let Slot::Free(next) = self.slots[i] else { unreachable!("free list points at a used slot") };
                self.free = next;
                i
            }
            None if self.slots.len() < MAX_HANDLES => {
                if self.slots.len() == self.slots.capacity() {
                    // Growing takes kernel heap: never the kernel's reserve,
                    // and failure is an error, not a panic.
                    let bytes = (self.slots.capacity() * 2).max(16) * size_of::<Slot>();
                    if !pmm::user_headroom(bytes.div_ceil(PAGE_SIZE as usize) + 1) || self.slots.try_reserve(1).is_err() {
                        return Err((INSUFFICIENT_RESOURCES, object));
                    }
                }
                self.slots.push(Slot::Free(None));
                self.slots.len() - 1
            }
            None => return Err((INSUFFICIENT_RESOURCES, object)),
        };
        self.slots[i] = Slot::Used(object);
        self.used += 1;
        Ok((i as u64 + 1) * 4)
    }

    pub fn get(&self, h: u64) -> Option<Object> {
        match self.slots.get(index(h)?)? {
            Slot::Used(o) => Some(o.clone()),
            Slot::Free(_) => None,
        }
    }

    pub fn remove(&mut self, h: u64) -> Option<Object> {
        let i = index(h)?;
        let slot = self.slots.get_mut(i)?;
        if matches!(slot, Slot::Free(_)) {
            return None;
        }
        let Slot::Used(o) = core::mem::replace(slot, Slot::Free(self.free)) else { unreachable!() };
        self.free = Some(i);
        self.used -= 1;
        Some(o)
    }

    /// Empties the table (process exit) without allocating. Drop the result
    /// outside any lock: that releases the objects.
    pub fn take_all(&mut self) -> HandleTable {
        core::mem::replace(self, HandleTable::new())
    }

    pub fn len(&self) -> usize {
        self.used
    }
}
