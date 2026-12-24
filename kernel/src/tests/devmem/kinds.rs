//! Cache kinds in programs' mappings: what the page tables say for every way
//! of mapping, also after a change of protection and a copy on write. (What
//! programs see is compared with Windows in `win/tests/c/memkind.c`.)

use super::TestResult;
use crate::drivers::block::{self, BlockDevice, IoError};
use crate::fs::{self as vfs, Disposition};
use crate::mm::aspace::{AddressSpace, Fault, Kind, MEM_COMMIT, MEM_RESERVE, commit_stats, prot, split};
use crate::mm::section::{DataSection, View};
use crate::mm::vmm::Cache;
use crate::mm::{HHDM, PAGE_SIZE, pmm};
use crate::ntstatus::{self as nt, NtStatus};
use crate::sync::SpinLock;
use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_storage::{gpt, opfs};

/// The kinds with the bit that asks for them.
const KINDS: [(Cache, u32); 3] = [(Cache::WriteBack, 0), (Cache::Uncached, prot::NOCACHE), (Cache::WriteCombining, prot::WRITECOMBINE)];

fn named(what: &str) -> impl Fn(NtStatus) -> String {
    move |e| format!("{what}: {}", nt::name(e))
}

/// Touches the page at `va`, then checks how it is mapped (`cache`) and what
/// VirtualQuery says about it (`protect`); its frame.
fn check_page(a: &AddressSpace, va: u64, write: bool, cache: Cache, protect: u32) -> Result<u64, String> {
    check!(matches!(a.handle_fault(va, if write { 6 } else { 4 }, true), Fault::Handled), "the page cannot be touched");
    let t = a.mapped(va).ok_or("the page is not mapped")?;
    check!(t.cache() == Some(cache), "mapped {:?} ({:#x}) instead of {cache:?}", t.cache(), t.flags);
    let q = a.query(va).ok_or("no answer to a query")?;
    check!(q.protect == protect, "the protection is {:#x} instead of {protect:#x}", q.protect);
    Ok(t.phys)
}

/// The first bytes of a page of `a`, as the kernel finds them in memory.
fn starts_with(a: &AddressSpace, va: u64, text: &[u8]) -> bool {
    // SAFETY: a frame of a mapped page, read through the direct map.
    a.translate(va).is_some_and(|phys| unsafe { core::slice::from_raw_parts((HHDM + phys) as *const u8, text.len()) } == text)
}

fn view(section: &Arc<DataSection>, prot: u32) -> Arc<View> {
    Arc::new(View { section: section.clone(), first: 0, prot })
}

/// Runs `test` on two new address spaces; afterwards all frames and all
/// committed memory must have been given back.
fn with_spaces(test: impl FnOnce(&AddressSpace, &AddressSpace) -> TestResult) -> TestResult {
    let (frames, charged) = (pmm::user_frames(), commit_stats().0);
    {
        let a = AddressSpace::new().ok_or("no memory for an address space")?;
        let b = AddressSpace::new().ok_or("no memory for an address space")?;
        test(&a, &b)?;
    }
    check!(pmm::user_frames() == frames, "user frames {frames} -> {}", pmm::user_frames());
    check!(commit_stats().0 == charged, "pages charged {charged} -> {}", commit_stats().0);
    Ok(())
}

/// Which protections ask for which kind, and which are refused.
pub fn protections_name_a_kind() -> TestResult {
    for access in [0x01, 0x02, 0x04, 0x08, 0x10, 0x20, 0x40, 0x80] {
        check!(split(access) == Some((access, Cache::WriteBack)), "{access:#x}");
        let uncached = (access != prot::NOACCESS).then_some((access, Cache::Uncached));
        check!(split(access | prot::NOCACHE) == uncached, "{access:#x} uncached");
        let combined = (access != prot::NOACCESS && access < prot::EXECUTE).then_some((access, Cache::WriteCombining));
        check!(split(access | prot::WRITECOMBINE) == combined, "{access:#x} write-combining");
        for refused in [prot::NOCACHE | prot::WRITECOMBINE, 0x100, 0x800, 0x1000, 0x8000_0000] {
            check!(split(access | refused).is_none(), "{:#x} was accepted", access | refused);
        }
    }
    check!([0, 0x03, 0x06, 0xFF, 0x200, 0x400].iter().all(|&p| split(p).is_none()), "not one access");
    Ok(())
}

/// A program's own memory keeps the kind it was reserved with.
pub fn own_memory_keeps_its_kind() -> TestResult {
    with_spaces(|a, _| {
        for (cache, bit) in KINDS {
            let name = |what: &'static str| move |e: String| format!("{cache:?}, {what}: {e}");
            let (va, _) = a.allocate(0, 4 * PAGE_SIZE, MEM_RESERVE | MEM_COMMIT, prot::READWRITE | bit, Kind::Private).map_err(named("allocate"))?;
            let frame = check_page(a, va, true, cache, prot::READWRITE | bit).map_err(name("fresh"))?;
            check!(a.query(va).is_some_and(|q| q.allocation_protect == prot::READWRITE | bit));
            a.write_bytes(va, b"kept").map_err(named("write"))?;

            // Other protections, also ones that ask for another kind, and
            // none at all: the kind, the frame and its content stay.
            for ask in [prot::READONLY, prot::READWRITE | prot::NOCACHE, prot::READONLY | prot::WRITECOMBINE, prot::NOACCESS, prot::READWRITE] {
                let (_, _, old) = a.protect(va, PAGE_SIZE, ask).map_err(named("protect"))?;
                check!(old & !(prot::ACCESS | bit) == 0, "{cache:?}: the old protection was {old:#x}");
                if ask == prot::NOACCESS {
                    check!(a.mapped(va).is_none() && a.query(va).is_some_and(|q| q.protect == prot::NOACCESS), "{cache:?}: a page without access is mapped");
                    check!(!matches!(a.handle_fault(va, 4, true), Fault::Handled), "{cache:?}: a page without access was read");
                    continue;
                }
                let access = ask & prot::ACCESS;
                check!(check_page(a, va, false, cache, access | bit).map_err(name("protected"))? == frame, "{cache:?}: another frame after a change of protection");
                check!(starts_with(a, va, b"kept"), "{cache:?}: the content is gone");
            }
            // Committed later, asking for the other kinds.
            let (r, _) = a.allocate(0, 4 * PAGE_SIZE, MEM_RESERVE, prot::READWRITE | bit, Kind::Private).map_err(named("reserve"))?;
            for (i, (_, other)) in KINDS.into_iter().enumerate() {
                let at = r + i as u64 * PAGE_SIZE;
                a.allocate(at, PAGE_SIZE, MEM_COMMIT, prot::READWRITE | other, Kind::Private).map_err(named("commit"))?;
                check_page(a, at, true, cache, prot::READWRITE | bit).map_err(name("committed later"))?;
            }
            // Code can be uncached, but not write-combining.
            let code = a.protect(va, PAGE_SIZE, prot::EXECUTE_READ).map(|_| ());
            if cache == Cache::WriteCombining {
                check!(code == Err(nt::INVALID_PAGE_PROTECTION), "write-combining code: {code:?}");
                let late = a.allocate(r + 3 * PAGE_SIZE, PAGE_SIZE, MEM_COMMIT, prot::EXECUTE_READ, Kind::Private).map(|_| ());
                check!(late == Err(nt::INVALID_PAGE_PROTECTION), "write-combining code committed: {late:?}");
            } else {
                code.map_err(named("code"))?;
                check_page(a, va, false, cache, prot::EXECUTE_READ | bit).map_err(name("code"))?;
            }
            for at in [va, r] {
                a.free(at, 0, 0x8000).map_err(named("free"))?;
            }
        }
        Ok(())
    })
}

/// Whether an untouched page of `a` shows `protect`, also as the view's own.
fn untouched(a: &AddressSpace, va: u64, protect: u32) -> bool {
    a.mapped(va).is_none() && a.query(va).is_some_and(|q| q.protect == protect && q.allocation_protect == protect)
}

/// A section's kind is that of all its views, whatever they ask for. One
/// that only the view asked for is shown until a page is touched, and goes to
/// a copy of a page that nobody had touched.
pub fn views_have_their_sections_kind() -> TestResult {
    with_spaces(|a, b| {
        for (cache, bit) in KINDS {
            for (own, asked) in KINDS {
                let name = |what: &'static str| move |e: String| format!("section {cache:?}, view {own:?}, {what}: {e}");
                let (first, first_bit) = if bit == 0 { (own, asked) } else { (cache, bit) };
                let s = DataSection::memory_cached(3 * PAGE_SIZE, prot::READWRITE, false, cache).map_err(named("section"))?;
                let va = a.map_view(view(&s, prot::READWRITE | asked), None, 3).map_err(named("map"))?;
                check!(untouched(a, va, prot::READWRITE | first_bit), "{}", name("untouched")(String::from("another protection")));
                let frame = check_page(a, va, true, cache, prot::READWRITE | bit).map_err(name("fresh"))?;
                a.write_bytes(va, b"shared").map_err(named("write"))?;

                // A copy-on-write view of another process: a page that is
                // read first or was touched by others, then copied.
                let vb = b.map_view(view(&s, prot::WRITECOPY | asked), None, 3).map_err(named("map the copy"))?;
                check!(untouched(b, vb, prot::WRITECOPY | first_bit), "{}", name("untouched copy")(String::from("another protection")));
                check!(check_page(b, vb, false, cache, prot::WRITECOPY | bit).map_err(name("not yet copied"))? == frame, "two frames for one page");
                check!(b.write_bytes(vb, b"copied").is_ok() && !starts_with(a, va, b"copied"), "a write to a copy reached the section");
                check!(check_page(b, vb, true, cache, prot::READWRITE | bit).map_err(name("copied"))? != frame, "a write to a copy goes to the section");
                // One nobody has touched, written at once: a copy of the
                // view's kind, which it keeps while it can be accessed.
                b.write_bytes(vb + PAGE_SIZE, b"at once").map_err(named("write the copy"))?;
                let copy = check_page(b, vb + PAGE_SIZE, true, first, prot::READWRITE | first_bit).map_err(name("copied at once"))?;
                b.protect(vb + PAGE_SIZE, PAGE_SIZE, prot::READONLY).map_err(named("protect the copy"))?;
                check!(check_page(b, vb + PAGE_SIZE, false, first, prot::READONLY | first_bit).map_err(name("copy protected"))? == copy, "another frame");
                b.protect(vb + PAGE_SIZE, PAGE_SIZE, prot::NOACCESS).map_err(named("take access to the copy away"))?;
                b.protect(vb + PAGE_SIZE, PAGE_SIZE, prot::READONLY).map_err(named("give access to the copy back"))?;
                check!(check_page(b, vb + PAGE_SIZE, false, cache, prot::READONLY | bit).map_err(name("copy accessible again"))? == copy, "another frame");
                check!(starts_with(b, vb + PAGE_SIZE, b"at once"), "the copy lost its content");

                // Another protection: the section's kind stays, for a page
                // touched before and for one that was not.
                a.protect(va, 2 * PAGE_SIZE, prot::READONLY).map_err(named("protect"))?;
                check!(check_page(a, va, false, cache, prot::READONLY | bit).map_err(name("protected"))? == frame, "another frame after a change of protection");
                check_page(a, va + PAGE_SIZE, false, cache, prot::READONLY | bit).map_err(name("touched after it was protected"))?;
                a.protect(va, PAGE_SIZE, prot::NOACCESS).map_err(named("take access away"))?;
                check!(a.mapped(va).is_none(), "a page without access is mapped");
                a.protect(va, PAGE_SIZE, prot::READWRITE).map_err(named("give access back"))?;
                check!(check_page(a, va, true, cache, prot::READWRITE | bit).map_err(name("access given back"))? == frame, "another frame after it had no access");
                check!(starts_with(a, va, b"shared"), "the section lost what was written");
                // No kind can be asked for later.
                for bit in [prot::NOCACHE, prot::WRITECOMBINE] {
                    check!(a.protect(va, PAGE_SIZE, prot::READWRITE | bit).err() == Some(nt::INVALID_PARAMETER_4), "a view took another kind");
                    check!(a.allocate(va, PAGE_SIZE, MEM_COMMIT, prot::READWRITE | bit, Kind::Private).err() == Some(nt::INVALID_PAGE_PROTECTION), "committing changed a view's kind");
                }
                a.unmap_view(va).map_err(named("unmap"))?;
                b.unmap_view(vb).map_err(named("unmap the copy"))?;
            }
        }
        // A view without access has no kind, so such a section has none.
        let s = DataSection::memory_cached(PAGE_SIZE, prot::READWRITE, false, Cache::Uncached).map_err(named("section"))?;
        check!(a.map_view(view(&s, prot::NOACCESS), None, 1) == Err(nt::INVALID_PAGE_PROTECTION), "an uncached section was mapped without access");
        Ok(())
    })
}

/// A disk in memory, its pages made when they are written.
struct RamDisk {
    sectors: u64,
    pages: SpinLock<Vec<Option<Box<[u8; 4096]>>>>,
}

const SECTOR: usize = 512;

impl RamDisk {
    fn new(sectors: u64) -> Arc<RamDisk> {
        let pages = (0..sectors as usize * SECTOR / 4096).map(|_| None).collect();
        Arc::new(RamDisk { sectors, pages: SpinLock::new(pages) })
    }
}

impl BlockDevice for RamDisk {
    fn describe(&self) -> String {
        String::from("a disk in memory")
    }
    fn sector_size(&self) -> u32 {
        SECTOR as u32
    }
    fn sectors(&self) -> u64 {
        self.sectors
    }
    fn read(&self, lba: u64, buf: &mut [u8]) -> Result<(), IoError> {
        block::check(self, lba, buf.len())?;
        let pages = self.pages.lock();
        for (i, sector) in buf.chunks_exact_mut(SECTOR).enumerate() {
            let at = (lba as usize + i) * SECTOR;
            match &pages[at / 4096] {
                Some(page) => sector.copy_from_slice(&page[at % 4096..][..SECTOR]),
                None => sector.fill(0),
            }
        }
        Ok(())
    }
    fn write(&self, lba: u64, buf: &[u8]) -> Result<(), IoError> {
        block::check(self, lba, buf.len())?;
        let mut pages = self.pages.lock();
        for (i, sector) in buf.chunks_exact(SECTOR).enumerate() {
            let at = (lba as usize + i) * SECTOR;
            pages[at / 4096].get_or_insert_with(|| Box::new([0; 4096]))[at % 4096..][..SECTOR].copy_from_slice(sector);
        }
        Ok(())
    }
    fn flush(&self) -> Result<(), IoError> {
        Ok(())
    }
}

/// A file's pages are cached whatever a view of them asks for, on a volume in
/// memory (this machine may have no disk).
pub fn file_views_are_cached() -> TestResult {
    let failed = |what: &'static str| move |e: opos_storage::Error| format!("{what}: {e:?}");
    let disk = RamDisk::new((16 << 20) / SECTOR as u64);
    let mut seed = 0x00DE_F11E;
    let parts = [gpt::NewPartition { type_guid: gpt::OPFS, unique_guid: gpt::Guid::random(&mut seed), sectors: 0, name: "ram" }];
    let laid = gpt::write(&mut vfs::KernelDisk(disk.clone()), gpt::Guid::random(&mut seed), &parts).map_err(failed("gpt"))?;
    let part = opos_storage::Part { disk: vfs::KernelDisk(disk.clone()), start: laid[0].first_lba, len: laid[0].sectors() };
    let options = opfs::FormatOptions { label: "RAM", uuid: parts[0].unique_guid.0, journal_blocks: 0, inodes: 0 };
    opfs::Opfs::format(part, &options, vfs::clock).and_then(|f| f.unmount()).map_err(failed("format"))?;
    let index = block::register(disk);
    let result = (|| {
        check!(vfs::mount_disk(index) == 1, "the volume did not mount");
        let volume = vfs::volumes().into_iter().find(|v| v.disk == index).ok_or("no volume")?;
        let (file, _) = vfs::open(&volume, r"\kinds.bin", Disposition::Create, Some(false), false).map_err(failed("create"))?;
        with_spaces(|a, b| {
            for (cache, bit) in KINDS {
                let name = |what: &'static str| move |e: String| format!("{cache:?}, {what}: {e}");
                file.write(0, &[b'f'; 2 * PAGE_SIZE as usize]).map_err(failed("write"))?;
                let s = DataSection::of_file(&file, 0, prot::READWRITE).map_err(named("section"))?;
                let va = a.map_view(view(&s, prot::READWRITE | bit), None, 2).map_err(named("map"))?;
                check!(untouched(a, va, prot::READWRITE | bit), "{cache:?}: another protection before the first touch");
                check_page(a, va, false, Cache::WriteBack, prot::READWRITE).map_err(name("read"))?;
                check!(starts_with(a, va, b"ffff"), "{cache:?}: the view does not hold the file");
                let frame = check_page(a, va, true, Cache::WriteBack, prot::READWRITE).map_err(name("written"))?;
                // Both ways between the view and the file.
                a.write_bytes(va, b"view").map_err(named("write the view"))?;
                let mut buf = [0; 4];
                file.read(0, &mut buf).map_err(failed("read"))?;
                check!(&buf == b"view", "{cache:?}: a read of the file misses the view's write");
                file.write(0, b"file").map_err(failed("write"))?;
                check!(starts_with(a, va, b"file"), "{cache:?}: the view misses a write to the file");
                let vb = b.map_view(view(&s, prot::WRITECOPY | bit), None, 2).map_err(named("map the copy"))?;
                check!(check_page(b, vb, false, Cache::WriteBack, prot::WRITECOPY).map_err(name("not yet copied"))? == frame, "two frames for one page");
                check!(check_page(b, vb, true, Cache::WriteBack, prot::READWRITE).map_err(name("copied"))? != frame, "a write to a copy goes to the file");
                check!(starts_with(b, vb, b"file"), "{cache:?}: the copy lost the content");
                a.protect(va, PAGE_SIZE, prot::READONLY).map_err(named("protect"))?;
                check!(check_page(a, va, false, Cache::WriteBack, prot::READONLY).map_err(name("protected"))? == frame, "another frame after a change of protection");
                a.unmap_view(va).map_err(named("unmap"))?;
                b.unmap_view(vb).map_err(named("unmap the copy"))?;
                // Written at once.
                let vb = b.map_view(view(&s, prot::WRITECOPY | bit), None, 2).map_err(named("map another copy"))?;
                b.write_bytes(vb, b"copy").map_err(named("write another copy"))?;
                check!(check_page(b, vb, true, Cache::WriteBack, prot::READWRITE).map_err(name("copied at once"))? != frame, "a write to a copy goes to the file");
                b.unmap_view(vb).map_err(named("unmap another copy"))?;
                drop(s);
                file.read_direct(0, &mut buf).map_err(failed("read the disk"))?;
                check!(&buf == b"file", "{cache:?}: the disk holds {buf:?}");
            }
            Ok(())
        })
    })();
    let unmounted = vfs::unmount_disk(index);
    // A disk cannot leave the list; an empty one stays there.
    block::replace(index, RamDisk::new(0));
    result?;
    check!(unmounted, "the volume is still in use");
    Ok(())
}
