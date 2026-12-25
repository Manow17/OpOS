//! Data sections: memory shared between processes and files mapped into
//! memory (sections that are not images).
//!
//! A *segment* holds the pages: one frame per page once the page is in
//! memory, shared by every view that maps it. A section of memory (backed
//! by the page file on Windows; OpOS has none, so its pages stay in RAM)
//! has a segment of its own. A file has one segment, linked from its node
//! and shared by every section made from it, so views of different
//! sections and reads and writes through any handle of the file agree, as
//! on Windows.
//!
//! * Pages of a memory section are zero until written. SEC_COMMIT charges
//!   them all against the commit limit when the section is made;
//!   SEC_RESERVE charges a page when a view commits it.
//! * Pages of a file come in from the file when a view first touches them:
//!   the fault leaves the address-space lock and reads the page. Each page
//!   in memory is charged, as nothing evicts pages yet. A page made
//!   writable in a view is marked written; written pages go back to the
//!   file on a flush, when a view of them is unmapped and when the file's
//!   last section goes.
//! * Reads through the file's handles take the pages in memory from
//!   memory, and writes update them. The file's data lock orders writes,
//!   size changes and page reads, so a page read in never misses a write.
//! * A segment of memory may be uncached or write-combining: every view maps
//!   its pages so, whatever it asks for itself (as on Windows), and no page
//!   is ever mapped in two ways.

use super::aspace::{self, prot};
use super::vmm::{self, Cache};
use super::{HHDM, PAGE_SIZE, pmm};
use crate::fs::File;
use crate::ntstatus::*;
use crate::sched::Mutex;
use crate::sync::SpinLock;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicUsize, Ordering};

/// Page flags: committed (SEC_RESERVE segments), written through a view
/// since it came from the file.
const COMMITTED: u8 = 1;
const WRITTEN: u8 = 2;

pub struct Segment {
    /// The file's pages come from and go back to (a handle of the segment's
    /// own, which takes no part in share access); None for memory.
    file: Option<Arc<File>>,
    /// SEC_RESERVE: pages are committed one by one through views.
    reserve: bool,
    state: SpinLock<State>,
    /// Sections using a file's segment; the last one unlinks it from the
    /// file. Changed under the file's data lock.
    users: AtomicUsize,
    /// How programs' views map the pages (a file's: always cached).
    pub cache: Cache,
}

struct State {
    /// Per page: its frame (the segment holds one reference), or 0.
    frames: Vec<u64>,
    flags: Vec<u8>,
    /// Pages charged against the commit limit.
    charged: u64,
}

/// What a view finds for a page of its segment.
pub enum Lookup {
    /// The page's frame, with a reference taken for the mapping.
    Frame(u64),
    /// The page must be read from the file first ([`Segment::page_in`]).
    Read,
    /// A SEC_RESERVE page that is not committed.
    NotCommitted,
    NoMemory,
}

fn page_slice<'a>(frame: u64) -> &'a mut [u8] {
    // SAFETY: frames are in the direct map; the caller holds a reference.
    unsafe { core::slice::from_raw_parts_mut((HHDM + frame) as *mut u8, PAGE_SIZE as usize) }
}

impl Segment {
    fn new(file: Option<Arc<File>>, pages: u64, reserve: bool, cache: Cache) -> Result<Arc<Segment>, NtStatus> {
        let n = usize::try_from(pages).map_err(|_| SECTION_TOO_BIG)?;
        // Nine bytes of kernel heap per page: never from the kernel's
        // reserve, and failure is an error.
        if !pmm::user_headroom(n.saturating_mul(9).div_ceil(PAGE_SIZE as usize) + 2) {
            return Err(INSUFFICIENT_RESOURCES);
        }
        let (mut frames, mut flags) = (Vec::new(), Vec::new());
        if frames.try_reserve_exact(n).is_err() || flags.try_reserve_exact(n).is_err() {
            return Err(INSUFFICIENT_RESOURCES);
        }
        frames.resize(n, 0);
        flags.resize(n, 0);
        Ok(Arc::new(Segment { file, reserve, state: SpinLock::new(State { frames, flags, charged: 0 }), users: AtomicUsize::new(0), cache }))
    }

    /// A segment of `pages` pages of memory; without `reserve` they are all
    /// charged now (STATUS_COMMITMENT_LIMIT when they do not fit).
    pub fn memory(pages: u64, reserve: bool, cache: Cache) -> Result<Arc<Segment>, NtStatus> {
        if !reserve {
            aspace::charge_pages(pages)?;
        }
        match Self::new(None, pages, reserve, cache) {
            Ok(s) => {
                s.state.lock().charged = if reserve { 0 } else { pages };
                Ok(s)
            }
            Err(e) => {
                if !reserve {
                    aspace::uncharge_pages(pages);
                }
                Err(e)
            }
        }
    }

    /// A segment whose `pages` pages of memory are all there from the
    /// start, below physical address `limit`: a device plays them. Their
    /// frames, in order, stay the same until the segment is dropped.
    pub fn resident(pages: u64, limit: u64) -> Result<(Arc<Segment>, Vec<u64>), NtStatus> {
        let segment = Self::memory(pages, false, Cache::WriteBack)?;
        let mut frames = Vec::new();
        frames.try_reserve_exact(pages as usize).map_err(|_| INSUFFICIENT_RESOURCES)?;
        for _ in 0..pages {
            let Some(f) = pmm::alloc_user_frame_below(limit) else {
                frames.into_iter().for_each(pmm::put_frame);
                return Err(NO_MEMORY);
            };
            frames.push(f);
        }
        segment.state.lock().frames.copy_from_slice(&frames);
        Ok((segment, frames))
    }

    pub fn pages(&self) -> u64 {
        self.state.lock().frames.len() as u64
    }

    pub fn is_file(&self) -> bool {
        self.file.is_some()
    }

    /// Whether page `i` is committed (always, unless SEC_RESERVE).
    pub fn committed(&self, i: u64) -> bool {
        !self.reserve || self.state.lock().flags.get(i as usize).is_some_and(|f| f & COMMITTED != 0)
    }

    /// Commits pages `[from, to)` of a SEC_RESERVE segment, charging the
    /// ones not committed yet.
    pub fn commit(&self, from: u64, to: u64) -> Result<(), NtStatus> {
        if !self.reserve {
            return Ok(());
        }
        let mut st = self.state.lock();
        let range = from as usize..(to as usize).min(st.flags.len());
        let new = st.flags[range.clone()].iter().filter(|&&f| f & COMMITTED == 0).count() as u64;
        aspace::charge_pages(new)?;
        st.charged += new;
        for f in &mut st.flags[range] {
            *f |= COMMITTED;
        }
        Ok(())
    }

    /// The frame of page `i`, if it is in memory (0 if not).
    pub fn frame(&self, i: u64) -> u64 {
        self.state.lock().frames.get(i as usize).copied().unwrap_or(0)
    }

    /// The frame of page `i` for a view to map. A page of memory gets a
    /// zeroed frame on first use. Called with the address-space lock held.
    pub fn lookup(&self, i: u64) -> Lookup {
        let mut st = self.state.lock();
        let Some(&f) = st.frames.get(i as usize) else { return Lookup::NotCommitted };
        if self.reserve && st.flags[i as usize] & COMMITTED == 0 {
            return Lookup::NotCommitted;
        }
        let f = if f != 0 {
            f
        } else if self.file.is_some() {
            return Lookup::Read;
        } else {
            // Charged when committed.
            let Some(new) = pmm::alloc_user_frame() else { return Lookup::NoMemory };
            if self.cache != Cache::WriteBack {
                vmm::flush_lines(new);
            }
            st.frames[i as usize] = new;
            new
        };
        if pmm::get_frame(f) { Lookup::Frame(f) } else { Lookup::NoMemory }
    }

    /// Notes that page `i` was made writable in a view: it goes back to the
    /// file on the next flush.
    pub fn mark_written(&self, i: u64) {
        if let Some(f) = self.state.lock().flags.get_mut(i as usize) {
            *f |= WRITTEN;
        }
    }

    /// Reads page `i` of the file into memory, charging it. Sleeps (it
    /// reads the disk): called with no spinlock held.
    pub fn page_in(&self, i: u64) -> Result<(), NtStatus> {
        let Some(file) = &self.file else { return Ok(()) };
        let _order = file.data_lock();
        {
            let st = self.state.lock();
            match st.frames.get(i as usize) {
                None => return Err(IN_PAGE_ERROR),
                Some(&f) if f != 0 => return Ok(()), // another thread read it
                Some(_) => {}
            }
        }
        aspace::charge_pages(1)?;
        let Some(frame) = pmm::alloc_user_frame() else {
            aspace::uncharge_pages(1);
            return Err(NO_MEMORY);
        };
        // The frame is zeroed: past the end of the file the page stays so.
        let page = page_slice(frame);
        let mut done = 0;
        while done < page.len() {
            match file.read_direct(i * PAGE_SIZE + done as u64, &mut page[done..]) {
                Ok(0) => break,
                Ok(n) => done += n,
                Err(_) => {
                    pmm::put_frame(frame);
                    aspace::uncharge_pages(1);
                    return Err(IN_PAGE_ERROR);
                }
            }
        }
        let mut st = self.state.lock();
        st.frames[i as usize] = frame;
        st.charged += 1;
        Ok(())
    }

    /// Copies the pages in memory over `buf`, which holds the file's bytes
    /// from `offset` as the file system has them.
    pub fn overlay(&self, offset: u64, buf: &mut [u8]) {
        self.each_page(offset, buf.len(), |frame, in_page, at, n| buf[at..at + n].copy_from_slice(&page_slice(frame)[in_page..in_page + n]));
    }

    /// Copies `data`, just written to the file at `offset`, into the pages
    /// in memory.
    pub fn update(&self, offset: u64, data: &[u8]) {
        self.each_page(offset, data.len(), |frame, in_page, at, n| page_slice(frame)[in_page..in_page + n].copy_from_slice(&data[at..at + n]));
    }

    /// Calls `f(frame, offset in page, offset in buffer, length)` for each
    /// page in memory among `len` bytes from file offset `offset`, holding
    /// the lock for one page at a time.
    fn each_page(&self, offset: u64, len: usize, mut f: impl FnMut(u64, usize, usize, usize)) {
        let mut at = 0usize;
        while at < len {
            let pos = offset + at as u64;
            let in_page = (pos % PAGE_SIZE) as usize;
            let n = (PAGE_SIZE as usize - in_page).min(len - at);
            let st = self.state.lock();
            match st.frames.get((pos / PAGE_SIZE) as usize) {
                None => return,
                Some(&frame) if frame != 0 => f(frame, in_page, at, n),
                Some(_) => {}
            }
            drop(st);
            at += n;
        }
    }

    /// Writes the written pages among `[from, to)` back to the file (the
    /// part of each that lies inside the file). Sleeps.
    pub fn write_back(&self, from: u64, to: u64) -> Result<(), NtStatus> {
        let Some(file) = &self.file else { return Ok(()) };
        let _order = file.data_lock();
        self.write_back_locked(file, from, to)
    }

    fn write_back_locked(&self, file: &File, from: u64, to: u64) -> Result<(), NtStatus> {
        let size = file.info().map_err(crate::syscall::file_status)?.size;
        for i in from..to {
            let frame = {
                let st = self.state.lock();
                match (st.frames.get(i as usize), st.flags.get(i as usize)) {
                    (Some(&f), Some(&fl)) if f != 0 && fl & WRITTEN != 0 => f,
                    (None, _) => break,
                    _ => continue,
                }
            };
            let at = i * PAGE_SIZE;
            if at >= size {
                break;
            }
            // Frames stay until the segment goes, and the caller holds it.
            let n = (size - at).min(PAGE_SIZE) as usize;
            file.write_direct(at, &page_slice(frame)[..n]).map_err(crate::syscall::file_status)?;
        }
        Ok(())
    }

    /// One section less uses this file segment: the last one writes the
    /// written pages back and unlinks the segment from its file.
    fn release(&self) {
        let Some(file) = &self.file else { return };
        let order = file.data_lock();
        let mut unlinked = None;
        if self.users.fetch_sub(1, Ordering::AcqRel) == 1 {
            let pages = self.pages();
            if let Err(e) = self.write_back_locked(file, 0, pages) {
                kprintln!("section: writing back {}: {}", file.path(), crate::ntstatus::name(e));
            }
            if file.mapping().is_some_and(|s| core::ptr::eq(Arc::as_ptr(&s), self)) {
                unlinked = file.set_mapping(None);
            }
        }
        drop(order);
        drop(unlinked); // the section still holds the segment: not the last
    }

    /// Grows a file's segment to `pages` (a later section maps more of the
    /// file).
    fn grow(&self, pages: u64) -> Result<(), NtStatus> {
        let n = usize::try_from(pages).map_err(|_| SECTION_TOO_BIG)?;
        let mut st = self.state.lock();
        if n <= st.frames.len() {
            return Ok(());
        }
        let more = n - st.frames.len();
        if !pmm::user_headroom(more.saturating_mul(9).div_ceil(PAGE_SIZE as usize) + 2) || st.frames.try_reserve_exact(more).is_err() || st.flags.try_reserve_exact(more).is_err() {
            return Err(INSUFFICIENT_RESOURCES);
        }
        st.frames.resize(n, 0);
        st.flags.resize(n, 0);
        Ok(())
    }
}

impl Drop for Segment {
    fn drop(&mut self) {
        let st = self.state.lock();
        for &f in st.frames.iter().filter(|&&f| f != 0) {
            pmm::put_frame(f);
        }
        aspace::uncharge_pages(st.charged);
        // A file segment's own handle closes now.
    }
}

/// Whether a device may use a section's pages.
#[allow(dead_code)] // Phase 8's pieces 2 and 14 read them
pub enum Pages {
    /// No: they come and go as views need them, or are another device's.
    Plain,
    /// Yes: they never move (`\Device\Gpu`'s MEMORY made the section).
    /// The frames, in order.
    Resident(Arc<[u64]>),
    /// Yes, and the screen's hardware can show them (MEMORY_SCREEN).
    Screen(Arc<[u64]>),
}

/// A section object's data: what its views map.
pub struct DataSection {
    pub segment: Arc<Segment>,
    /// Bytes from the start of the segment that views may cover.
    pub size: u64,
    /// The section's page protection: the most its views may have.
    pub prot: u32,
    pub pages: Pages,
    /// The file the section was made from. As on Windows, the file object
    /// stays open (and its share access with it) while the section lives.
    file: Option<Arc<File>>,
}

impl DataSection {
    /// A section of `size` bytes of memory.
    pub fn memory(size: u64, prot: u32, reserve: bool) -> Result<Arc<DataSection>, NtStatus> {
        Self::memory_cached(size, prot, reserve, Cache::WriteBack)
    }

    /// The same, mapped with `cache` by every view.
    pub fn memory_cached(size: u64, prot: u32, reserve: bool, cache: Cache) -> Result<Arc<DataSection>, NtStatus> {
        let segment = Segment::memory(size.div_ceil(PAGE_SIZE), reserve, cache)?;
        Ok(Arc::new(DataSection { segment, size, prot, pages: Pages::Plain, file: None }))
    }

    /// A read-write section of `size` bytes of memory that the sound card
    /// reads too, and its frames (see [`Segment::resident`]). No other
    /// device may use it.
    pub fn resident(size: u64, limit: u64) -> Result<(Arc<DataSection>, Vec<u64>), NtStatus> {
        let (segment, frames) = Segment::resident(size.div_ceil(PAGE_SIZE), limit)?;
        Ok((Arc::new(DataSection { segment, size, prot: prot::READWRITE, pages: Pages::Plain, file: None }), frames))
    }

    /// A read-write section of `size` bytes of memory whose pages a GPU may
    /// use, and show if it is for the `screen`.
    #[allow(dead_code)] // Phase 8's piece 2 makes them
    pub fn for_gpu(size: u64, screen: bool) -> Result<Arc<DataSection>, NtStatus> {
        let (segment, frames) = Segment::resident(size.div_ceil(PAGE_SIZE), u64::MAX)?;
        let frames = shared(frames)?;
        let pages = if screen { Pages::Screen(frames) } else { Pages::Resident(frames) };
        Ok(Arc::new(DataSection { segment, size, prot: prot::READWRITE, pages, file: None }))
    }

    /// A section of the first `size` bytes of `file` (the file already
    /// holds them), sharing the file's segment with its other sections.
    pub fn of_file(file: &Arc<File>, size: u64, prot: u32) -> Result<Arc<DataSection>, NtStatus> {
        // The file's size is read, and extended, in the same hold of the
        // data lock that links the section: two sections made at once
        // cannot shrink the file under each other, and a size change
        // cannot cut into a section that has just been made.
        let order = file.data_lock();
        let len = file.info().map_err(crate::syscall::file_status)?.size;
        let size = match size {
            0 if len == 0 => return Err(MAPPED_FILE_SIZE_ZERO),
            0 => len,
            s => s,
        };
        // A writable section longer than its file extends the file.
        if size > len {
            if prot != prot::READWRITE && prot != prot::EXECUTE_READWRITE {
                return Err(SECTION_TOO_BIG);
            }
            file.set_size_locked(size).map_err(crate::syscall::file_status)?;
        }
        let pages = size.div_ceil(PAGE_SIZE);
        let segment = match file.mapping() {
            Some(s) => {
                s.grow(pages)?;
                s
            }
            None => {
                let s = Segment::new(Some(file.twin()), pages, false, Cache::WriteBack)?;
                drop(file.set_mapping(Some(s.clone())));
                s
            }
        };
        segment.users.fetch_add(1, Ordering::AcqRel);
        drop(order);
        file.volume.watches.tell(); // of a file made longer
        Ok(Arc::new(DataSection { segment, size, prot, pages: Pages::Plain, file: Some(file.clone()) }))
    }

    /// The Win32 path of the section's file; None for memory.
    pub fn path(&self) -> Option<String> {
        let file = self.file.as_ref()?;
        Some(alloc::format!("{}\\{}", file.volume.name(), file.path()))
    }

    pub fn executable(&self) -> bool {
        self.prot >= prot::EXECUTE
    }
}

impl Drop for DataSection {
    fn drop(&mut self) {
        self.segment.release();
    }
}

/// A view of a data section in an address space.
pub struct View {
    pub section: Arc<DataSection>,
    /// The segment page the view starts at.
    pub first: u64,
    /// The protection it was mapped with; it may ask for a cache kind
    /// (PAGE_NOCACHE, PAGE_WRITECOMBINE).
    pub prot: u32,
}

impl View {
    /// Whether pages of this view may be given protection `p`: no more
    /// than the view was mapped with, except that any readable view may
    /// become copy-on-write (a copy never writes the section; Windows
    /// allows it in a FILE_MAP_READ view), executable only in an
    /// executable section.
    pub fn allows(&self, p: u32) -> bool {
        let exec = p >= prot::EXECUTE;
        if exec && !self.section.executable() {
            return false;
        }
        let base = match p {
            prot::EXECUTE => prot::READONLY,
            prot::EXECUTE_READ => prot::READONLY,
            prot::EXECUTE_READWRITE => prot::READWRITE,
            prot::EXECUTE_WRITECOPY => prot::WRITECOPY,
            other => other,
        };
        let view = match self.prot & prot::ACCESS {
            prot::EXECUTE_READ => prot::READONLY,
            prot::EXECUTE_READWRITE => prot::READWRITE,
            prot::EXECUTE_WRITECOPY => prot::WRITECOPY,
            other => other,
        };
        match base {
            prot::NOACCESS | prot::READONLY => true,
            prot::READWRITE => view == prot::READWRITE,
            prot::WRITECOPY => matches!(view, prot::READONLY | prot::READWRITE | prot::WRITECOPY),
            _ => false,
        }
    }
}

/// `frames`, shared: one block of eight bytes a page. An `Arc` that finds no
/// room for it panics, so room for two is looked for first, by one thread at
/// a time.
#[allow(dead_code)] // Phase 8's piece 2 makes them
fn shared(frames: Vec<u64>) -> Result<Arc<[u64]>, NtStatus> {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock();
    let words = frames.len() + 2;
    if !pmm::user_headroom((words * 16).div_ceil(PAGE_SIZE as usize) + 1) {
        return Err(INSUFFICIENT_RESOURCES);
    }
    let mut room: Vec<u64> = Vec::new();
    room.try_reserve_exact(words * 2).map_err(|_| INSUFFICIENT_RESOURCES)?;
    drop(room);
    Ok(Arc::from(frames))
}
