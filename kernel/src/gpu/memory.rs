//! Memory for engines, and GPU addresses.
//!
//! MEMORY makes a section whose pages are all there and never move; a
//! program maps it, shares it and closes it like any section, and nothing
//! else has pages an engine may use ([`Pages`]). A list of those that live
//! is what a process's share of the machine's memory is counted by.
//!
//! BIND puts pages of such a section at an address of the device, or takes
//! them away. A binding holds its section, so closing the handle does not
//! free memory an engine uses. Pages are let go only once the engine's
//! [`Space::unbind`] has returned; if it says that the engine may still reach
//! them, never.

use super::adapter::Slot;
use super::device::Device;
use super::share::{Kind, Share};
use super::{Space, abi, adapter, give, worker};
use crate::mm::aspace;
use crate::mm::section::{DataSection, Pages};
use crate::mm::{PAGE_SIZE, pmm};
use crate::ntstatus::*;
use crate::proc::Process;
use crate::proc::handle::Object;
use alloc::boxed::Box;
use crate::sched::Mutex;
use crate::syscall::section::{SectionHandle, SectionObject, map_access};
use alloc::collections::BTreeMap;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;

const SECTION_MAP_WRITE: u32 = 0x2;
const SECTION_MAP_READ: u32 = 0x4;
const GENERIC_READ_WRITE: u32 = 0xC000_0000;

/// Most sections a process may have from MEMORY.
const MAX_SECTIONS: usize = 1 << 16;
/// Bindings taken away in one go: their list fits a page.
const CUT: usize = 48;

// ------------------------------------------------------------- memory ----

/// A section made by MEMORY, as long as it lives.
struct Made {
    section: Weak<DataSection>,
    pid: u64,
    adapter: u32,
    bytes: u64,
}

struct Table {
    made: Vec<Made>,
    /// Being made: whose, and how many bytes.
    coming: Vec<(u64, u64)>,
}

static TABLE: Mutex<Table> = Mutex::new(Table { made: Vec::new(), coming: Vec::new() });

/// Bytes a process may have.
pub fn limit() -> u64 {
    adapter::half_of_memory() & !(PAGE_SIZE - 1)
}

impl Table {
    /// Forgets the sections that are gone.
    fn prune(&mut self) {
        self.made.retain(|m| m.section.strong_count() > 0);
    }

    fn used(&mut self, pid: u64) -> u64 {
        self.prune();
        let coming = self.coming.iter().filter(|(p, _)| *p == pid).map(|(_, b)| b);
        self.made.iter().filter(|m| m.pid == pid).map(|m| &m.bytes).chain(coming).sum()
    }
}

/// Bytes the process (0: all) has from MEMORY on an adapter's devices.
pub fn used(adapter: u32, pid: u64) -> u64 {
    let mut t = TABLE.lock();
    t.prune();
    t.made.iter().filter(|m| m.adapter == adapter && (pid == 0 || m.pid == pid)).map(|m| m.bytes).sum()
}

/// MEMORY.
pub fn make(p: &Arc<Process>, adapter: u32, how: &abi::NewMemory) -> Result<abi::NewHandle, NtStatus> {
    if how.reserved != 0 || how.size == 0 || how.size % PAGE_SIZE != 0 || how.flags & !(abi::MEMORY_SCREEN | abi::MEMORY_CARD) != 0 {
        return Err(INVALID_PARAMETER);
    }
    if how.flags & abi::MEMORY_CARD != 0 {
        return Err(NOT_SUPPORTED);
    }
    {
        let mut t = TABLE.lock();
        if t.used(p.pid).checked_add(how.size).is_none_or(|sum| sum > limit()) {
            return Err(NO_MEMORY);
        }
        if t.made.iter().filter(|m| m.pid == p.pid).count() >= MAX_SECTIONS {
            return Err(INSUFFICIENT_RESOURCES);
        }
        let more = t.coming.len() + 1;
        t.made.try_reserve(more).map_err(|_| INSUFFICIENT_RESOURCES)?;
        t.coming.push((p.pid, how.size));
    }
    let made = DataSection::for_gpu(how.size, how.flags & abi::MEMORY_SCREEN != 0);
    let mut t = TABLE.lock();
    if let Some(i) = t.coming.iter().position(|c| *c == (p.pid, how.size)) {
        t.coming.swap_remove(i);
    }
    let section = made?;
    t.made.push(Made { section: Arc::downgrade(&section), pid: p.pid, adapter, bytes: how.size });
    drop(t);
    let object = Object::Section(Arc::new(SectionHandle { object: Arc::new(SectionObject::Data(section)), access: map_access(GENERIC_READ_WRITE) }));
    Ok(abi::NewHandle { handle: give(p, object)?, size: how.size })
}

/// The section made by MEMORY behind a handle of `process`, with its frames,
/// for a device to read and, if asked, to `write`.
pub fn memory_of(process: &Process, handle: u64, write: bool) -> Result<(Arc<DataSection>, Arc<[u64]>), NtStatus> {
    let object = process.handles.lock().get(handle).ok_or(INVALID_HANDLE)?;
    let Object::Section(h) = object else { return Err(OBJECT_TYPE_MISMATCH) };
    let need = SECTION_MAP_READ | if write { SECTION_MAP_WRITE } else { 0 };
    if h.access & need != need {
        return Err(ACCESS_DENIED);
    }
    // A plain section's pages come and go.
    let SectionObject::Data(section) = &*h.object else { return Err(INVALID_PARAMETER) };
    let (Pages::Resident(frames) | Pages::Screen(frames)) = &section.pages else { return Err(INVALID_PARAMETER) };
    Ok((section.clone(), frames.clone()))
}

/// Sections there are (for the self-tests).
pub fn sections() -> usize {
    let mut t = TABLE.lock();
    t.prune();
    t.made.len()
}

/// A zeroed frame for a page table of an engine, charged like those of a
/// program's own address space.
pub fn map_table() -> Result<u64, NtStatus> {
    aspace::charge_pages(1)?;
    match pmm::alloc_frame_for_user() {
        Some(f) => {
            pmm::note_user_tables(1);
            Ok(f)
        }
        None => {
            aspace::uncharge_pages(1);
            Err(NO_MEMORY)
        }
    }
}

/// Gives back a frame of [`map_table`].
pub fn unmap_table(frame: u64) {
    pmm::free_frame(frame);
    pmm::note_user_tables(-1);
    aspace::uncharge_pages(1);
}

// ---------------------------------------------------------- addresses ----

/// Pages `first..first + pages` of a section, bound for a device.
struct Binding {
    pages: u64,
    _section: Arc<DataSection>,
    frames: Arc<[u64]>,
    first: u64,
    share: Share,
}

const _: () = assert!(CUT * size_of::<(u64, Binding)>() <= PAGE_SIZE as usize);

impl Binding {
    /// Its pages from `from` on, `pages` of them.
    fn part(&self, from: u64, pages: u64) -> Binding {
        Binding { pages, _section: self._section.clone(), frames: self.frames.clone(), first: self.first + from, share: self.share.split() }
    }
}

/// What is bound, by the number of the first page. None overlap.
pub struct Bindings(BTreeMap<u64, Binding>);

impl Bindings {
    pub fn new() -> Bindings {
        Bindings(BTreeMap::new())
    }

    /// Whether a binding reaches into the pages `from..to` and out of them:
    /// parts of it would stay.
    fn is_split(&self, from: u64, to: u64) -> bool {
        let across = |edge: u64| self.0.range(..edge).next_back().is_some_and(|(at, b)| at + b.pages > edge);
        across(from) || across(to)
    }

    /// Takes away whatever is bound in the pages `from..to`.
    pub fn cut(&mut self, slot: &'static Slot, space: &dyn Space, from: u64, to: u64) {
        loop {
            let gone = self.take(from, to);
            let Some(first) = gone.first() else { return };
            // Neighbours together: each call may stop an engine.
            let (mut run, mut let_go) = ((first.0, 0), Ok(()));
            for (at, b) in &gone {
                if *at != run.0 + run.1 {
                    let_go = let_go.and(space.unbind(run.0 * PAGE_SIZE, run.1));
                    run = (*at, 0);
                }
                run.1 += b.pages;
            }
            match let_go.and(space.unbind(run.0 * PAGE_SIZE, run.1)) {
                // Now their pages may be freed.
                Ok(()) => drop(gone),
                Err(_) => {
                    slot.keep(gone);
                    worker::later(Box::new(|| slot.give_up()));
                }
            }
        }
    }

    /// The first bindings among the pages `from..to`, taken out in order;
    /// what they have outside stays.
    fn take(&mut self, from: u64, to: u64) -> Vec<(u64, Binding)> {
        let before = self.0.range(..from).next_back().filter(|(at, b)| **at + b.pages > from).map(|(at, _)| *at);
        let mut all = Vec::with_capacity(CUT);
        all.extend(before);
        all.extend(self.0.range(from..to).map(|(at, _)| *at).take(CUT - all.len()));
        let mut gone = Vec::with_capacity(all.len());
        for at in all {
            let Some(b) = self.0.remove(&at) else { continue };
            let (start, end) = (at.max(from), (at + b.pages).min(to));
            if at < start {
                self.0.insert(at, b.part(0, start - at));
            }
            if end < at + b.pages {
                self.0.insert(end, b.part(end - at, at + b.pages - end));
            }
            gone.push((start, if (start, end) == (at, at + b.pages) { b } else { b.part(start - at, end - start) }));
        }
        gone
    }
}

impl Device {
    /// BIND. What was bound in the range before is taken away, also when the
    /// new pages then find no room for their tables.
    pub(super) fn bind(&self, p: &Process, how: &abi::Bind, address_bits: u32) -> Result<(), NtStatus> {
        let whole = |v: u64| v % PAGE_SIZE == 0;
        let end = how.address.checked_add(how.size).filter(|e| *e <= 1 << address_bits).ok_or(INVALID_PARAMETER)?;
        if how.reserved != 0 || how.size == 0 || !whole(how.address) || !whole(how.size) || !whole(how.offset) || how.flags & !(abi::BIND_WRITE | abi::BIND_UNCACHED) != 0 {
            return Err(INVALID_PARAMETER);
        }
        let (from, to) = (how.address / PAGE_SIZE, end / PAGE_SIZE);
        if how.memory == 0 {
            if how.offset != 0 || how.flags != 0 {
                return Err(INVALID_PARAMETER);
            }
            let mut bindings = self.bindings.lock();
            let space = self.space()?;
            // What stays of a binding needs memory; taking away whole ones
            // always works.
            if bindings.is_split(from, to) {
                drop(Share::new(self.pid, Kind::Binding)?);
                if !pmm::user_headroom(4) {
                    return Err(INSUFFICIENT_RESOURCES);
                }
            }
            bindings.cut(self.slot, &*space, from, to);
            return Ok(());
        }
        let (section, frames) = memory_of(p, how.memory, how.flags & abi::BIND_WRITE != 0)?;
        let last = how.offset.checked_add(how.size).filter(|l| l.div_ceil(PAGE_SIZE) <= frames.len() as u64).ok_or(INVALID_PARAMETER)?;
        let (first, pages) = (how.offset / PAGE_SIZE, to - from);
        let mut bindings = self.bindings.lock();
        let space = self.space()?;
        let share = Share::new(self.pid, Kind::Binding)?;
        if !pmm::user_headroom(4) {
            return Err(INSUFFICIENT_RESOURCES);
        }
        bindings.cut(self.slot, &*space, from, to);
        bindings.0.insert(from, Binding { pages, _section: section, frames: frames.clone(), first, share });
        let bound = space.bind(how.address, &frames[first as usize..(last / PAGE_SIZE) as usize], how.flags);
        if bound.is_err() {
            bindings.cut(self.slot, &*space, from, to);
        }
        bound
    }
}
