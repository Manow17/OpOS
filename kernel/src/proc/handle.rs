//! Per-process handle tables (NT style: handle values are multiples of 4,
//! 0 is never valid, -1 and -2 are the current process and thread).

use super::Process;
use super::event::Event;
use super::sync::{Mutant, Semaphore, Timer};
use crate::mm::{PAGE_SIZE, pmm};
use crate::ntstatus::*;
use crate::sched::Thread;
use alloc::sync::Arc;
use alloc::vec::Vec;

pub const MAX_HANDLES: usize = 16 * 1024;

/// Handle flags (HANDLE_FLAG_INHERIT, HANDLE_FLAG_PROTECT_FROM_CLOSE).
pub const INHERIT: u8 = 1;
pub const PROTECT_FROM_CLOSE: u8 = 2;

/// The access a handle grants when nothing narrower was asked for (every
/// right; only process handles opened by id are checked for now).
pub const ALL_ACCESS: u32 = u32::MAX;

#[derive(Clone)]
pub enum Object {
    Process(Arc<Process>),
    Thread(Arc<Thread>),
    Event(Arc<Event>),
    Mutant(Arc<Mutant>),
    Semaphore(Arc<Semaphore>),
    Timer(Arc<Timer>),
    File(Arc<crate::fs::File>),
    Console(Arc<crate::wincon::Endpoint>),
    Section(Arc<crate::syscall::section::SectionHandle>),
    /// An open registry key.
    Key(Arc<crate::registry::KeyObject>),
    /// One end of a pipe instance (named or anonymous).
    Pipe(Arc<crate::npfs::End>),
    /// The named-pipe file system itself (`\??\pipe\`), for WaitNamedPipe.
    PipeRoot,
    /// A directory of the object manager.
    Directory(super::directory::Directory),
    /// A symbolic link of the object manager: its target.
    Link(Arc<str>),
    /// A job.
    Job(Arc<super::job::JobHandle>),
    /// An I/O completion port.
    Port(Arc<crate::io::PortHandle>),
    /// The null device (`NUL`): reads find the end, writes vanish.
    Null(Arc<crate::io::FileIo>),
    /// The display device (gui::display).
    Display(Arc<crate::gui::display::DisplayHandle>),
    /// A socket (`\Device\Afd\Endpoint`).
    Socket(Arc<crate::net::afd::Endpoint>),
    /// An audio device (`\Device\Audio\*`).
    Audio(Arc<crate::audio::Handle>),
    /// The controllers' table (`\Device\Pads`).
    Pads(Arc<crate::pads::Handle>),
    /// The GPU device (`\Device\Gpu`).
    Gpu(Arc<crate::gpu::Handle>),
    /// A GPU fence.
    #[allow(dead_code)] // Phase 8 piece 2 makes them
    Fence(Arc<crate::gpu::fence::Fence>),
}

/// A free slot links to the next free one, so freeing never allocates. A
/// used slot keeps its handle flags ([`INHERIT`]: child processes created
/// with inheritance get it; [`PROTECT_FROM_CLOSE`]) and the access the
/// handle grants.
enum Slot {
    Used(Object, u8, u32),
    Free(Option<usize>),
}

pub struct HandleTable {
    slots: Vec<Slot>,
    free: Option<usize>,
    used: usize,
}

/// The slot of handle value `h`. The low two bits are tag bits, which
/// Windows ignores (OBJ_HANDLE_TAGBITS): `h | 1`, `h | 2` and `h | 3` name
/// the same handle as `h`.
fn index(h: u64) -> Option<usize> {
    let h = h & !3;
    if h == 0 || h > (MAX_HANDLES as u64) * 4 { None } else { Some((h / 4 - 1) as usize) }
}

impl HandleTable {
    pub const fn new() -> Self {
        Self { slots: Vec::new(), free: None, used: 0 }
    }

    /// Adds `object` and returns its handle. On failure the object comes
    /// back with the status, so the caller can release it after dropping
    /// the table's lock (releasing a file can sleep on disk I/O).
    pub fn insert(&mut self, object: Object) -> Result<u64, (NtStatus, Object)> {
        self.insert_flags(object, 0)
    }

    /// [`insert`](Self::insert), inheritable by child processes if
    /// `inherit`.
    pub fn insert_with(&mut self, object: Object, inherit: bool) -> Result<u64, (NtStatus, Object)> {
        self.insert_flags(object, if inherit { INHERIT } else { 0 })
    }

    /// [`insert`](Self::insert) with handle flags.
    pub fn insert_flags(&mut self, object: Object, flags: u8) -> Result<u64, (NtStatus, Object)> {
        self.insert_access(object, flags, ALL_ACCESS)
    }

    /// [`insert`](Self::insert) with handle flags and the access the
    /// handle grants.
    pub fn insert_access(&mut self, object: Object, flags: u8, access: u32) -> Result<u64, (NtStatus, Object)> {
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
        self.slots[i] = Slot::Used(object, flags, access);
        self.used += 1;
        Ok((i as u64 + 1) * 4)
    }

    pub fn get(&self, h: u64) -> Option<Object> {
        match self.slots.get(index(h)?)? {
            Slot::Used(o, _, _) => Some(o.clone()),
            Slot::Free(_) => None,
        }
    }

    /// The handle's object and the access it grants.
    pub fn get_with_access(&self, h: u64) -> Option<(Object, u32)> {
        match self.slots.get(index(h)?)? {
            Slot::Used(o, _, a) => Some((o.clone(), *a)),
            Slot::Free(_) => None,
        }
    }

    /// The handle's flags.
    pub fn flags(&self, h: u64) -> Option<u8> {
        match self.slots.get(index(h)?)? {
            Slot::Used(_, f, _) => Some(*f),
            Slot::Free(_) => None,
        }
    }


    /// Changes the handle's flags; false if there is no such handle.
    pub fn set_flags(&mut self, h: u64, flags: u8) -> bool {
        match index(h).and_then(|i| self.slots.get_mut(i)) {
            Some(Slot::Used(_, f, _)) => {
                *f = flags;
                true
            }
            _ => false,
        }
    }

    /// Whether a handle names this file object.
    pub fn names_file(&self, file: &Arc<crate::fs::File>) -> bool {
        self.slots.iter().any(|s| matches!(s, Slot::Used(Object::File(f), _, _) if Arc::ptr_eq(f, file)))
    }

    pub fn remove(&mut self, h: u64) -> Option<Object> {
        let i = index(h)?;
        let slot = self.slots.get_mut(i)?;
        if matches!(slot, Slot::Free(_)) {
            return None;
        }
        let Slot::Used(o, _, _) = core::mem::replace(slot, Slot::Free(self.free)) else { unreachable!() };
        self.free = Some(i);
        self.used -= 1;
        Some(o)
    }

    /// A new table holding this one's inheritable handles at the same
    /// values (a child created with handle inheritance, as on Windows); with
    /// `only`, which is in order, no others than those.
    pub fn inherited(&self, only: Option<&[u64]>) -> Result<HandleTable, NtStatus> {
        let listed = |i: usize| only.is_none_or(|list| list.binary_search_by_key(&Some(i), |&h| index(h)).is_ok());
        let inheritable = |i: usize| matches!(&self.slots[i], Slot::Used(_, f, _) if f & INHERIT != 0) && listed(i);
        let len = (0..self.slots.len()).rfind(|&i| inheritable(i)).map_or(0, |i| i + 1);
        let mut slots = Vec::new();
        if !pmm::user_headroom((len * size_of::<Slot>()).div_ceil(PAGE_SIZE as usize) + 1) || slots.try_reserve_exact(len).is_err() {
            return Err(INSUFFICIENT_RESOURCES);
        }
        let mut used = 0;
        for (i, s) in self.slots[..len].iter().enumerate() {
            slots.push(match s {
                Slot::Used(o, f, a) if inheritable(i) => {
                    used += 1;
                    Slot::Used(o.clone(), *f, *a)
                }
                _ => Slot::Free(None),
            });
        }
        // The free list, lowest slot first.
        let mut free = None;
        for i in (0..len).rev() {
            if let Slot::Free(next) = &mut slots[i] {
                *next = free;
                free = Some(i);
            }
        }
        Ok(HandleTable { slots, free, used })
    }

    /// The objects its handles refer to.
    pub fn objects(&self) -> impl Iterator<Item = &Object> {
        self.slots.iter().filter_map(|s| match s {
            Slot::Used(o, _, _) => Some(o),
            Slot::Free(_) => None,
        })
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
