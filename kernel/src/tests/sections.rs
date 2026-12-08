//! Self-tests for shared images and sections: disk image templates shared
//! between processes, sections backed by memory and by files.

use super::TestResult;
use crate::arch::cpu;
use crate::fs::{self as vfs, Disposition, FsKind};
use crate::mm::aspace::{AddressSpace, Fault, commit_stats, prot};
use crate::mm::section::{DataSection, View};
use crate::mm::{HHDM, PAGE_SIZE, pmm};
use crate::ntstatus as nt;
use crate::proc::{self, image};
use crate::{sched, time};
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;

macro_rules! check {
    ($cond:expr) => {
        if !$cond {
            return Err(format!("check failed: {}", stringify!($cond)));
        }
    };
    ($cond:expr, $($msg:tt)+) => {
        if !$cond {
            return Err(format!($($msg)+));
        }
    };
}

fn opfs_volume() -> Result<Arc<vfs::Volume>, String> {
    vfs::volumes().into_iter().find(|v| v.letter.is_some() && matches!(&*v.fs.lock(), FsKind::Opfs(_))).ok_or_else(|| String::from("no OpFS volume with a letter"))
}

/// Polls `cond` for up to `ms` milliseconds.
fn eventually(ms: u64, cond: impl Fn() -> bool) -> bool {
    let end = cpu::rdtsc() + time::us_to_ticks(ms * 1000);
    loop {
        if cond() {
            return true;
        }
        if cpu::rdtsc() >= end {
            return false;
        }
        sched::sleep_ms(1);
    }
}

fn elapsed_us(t0: u64) -> u64 {
    time::ticks_to_ns(cpu::rdtsc() - t0) / 1000
}

/// spin.exe's argument that makes it sleep forever.
const SLEEP_FOREVER: u64 = u64::MAX - 1;

pub fn disk_images_shared_between_processes() -> TestResult {
    let v = opfs_volume()?;
    let l = v.letter.unwrap();
    let spin = crate::initrd::find("spin.exe").ok_or("spin.exe missing")?.data;
    let hello = crate::initrd::find("hello.exe").ok_or("hello.exe missing")?.data;
    let rel = r"\Programs\Shared Spin.exe";
    let path = format!(r"{l}:{rel}");
    let put = |data: &[u8]| -> TestResult {
        let (d, _) = vfs::open(&v, r"\Programs", Disposition::OpenIf, None, true).map_err(|e| format!("mkdir: {e:?}"))?;
        drop(d);
        let (f, _) = vfs::open(&v, rel, Disposition::OverwriteIf, Some(false), false).map_err(|e| format!("create {rel}: {e:?}"))?;
        f.write(0, data).map_err(|e| format!("write {rel}: {e:?}"))?;
        Ok(())
    };
    put(spin)?;
    let before = image::disk_templates();

    // Two launches of one program from the disk: the second finds the
    // template the first built.
    let t0 = cpu::rdtsc();
    let a = proc::spawn(&path, SLEEP_FOREVER).map_err(|e| format!("spawn A: {}", nt::name(e)))?;
    let first = elapsed_us(t0);
    let t1 = cpu::rdtsc();
    let b = proc::spawn(&path, SLEEP_FOREVER);
    let second = elapsed_us(t1);
    let result = (|| {
        let b = b.as_ref().map_err(|&e| format!("spawn B: {}", nt::name(e)))?;
        check!(Arc::ptr_eq(&a.image, &b.image), "the two processes got templates of their own");
        check!(image::disk_templates() == before + 1, "{} disk templates, expected {}", image::disk_templates(), before + 1);
        // Both run the same frames.
        let entry = a.image.entry & !0xFFF;
        check!(eventually(2_000, || a.aspace.translate(entry).is_some() && b.aspace.translate(entry).is_some()), "the entry pages were never mapped");
        check!(a.aspace.translate(entry) == b.aspace.translate(entry), "the two processes have private copies of the program's code");
        // While the template lives its file cannot be written.
        let write = vfs::Access { rights: vfs::WRITE_DATA, share: vfs::SHARE_ALL, nt: true, max_allowed: false };
        let w = vfs::open_as(&v, rel, Disposition::Open, Some(false), false, write);
        check!(matches!(w, Err(opos_storage::Error::SharingViolation)), "the running program's file opened for writing: {:?}", w.as_ref().err());
        // Another handle to the file (as ntdll opens a DLL) gets the same
        // template for its image section.
        let read = vfs::Access { rights: vfs::READ_DATA | vfs::EXECUTE, share: vfs::SHARE_READ | vfs::SHARE_DELETE, nt: true, max_allowed: false };
        let (f, _) = vfs::open_as(&v, rel, Disposition::Open, Some(false), false, read).map_err(|e| format!("open: {e:?}"))?;
        let section = image::from_file(&f, rel, None).map_err(|e| format!("image section: {}", nt::name(e)))?;
        check!(Arc::ptr_eq(&section, &a.image), "an image section of the file got a template of its own");
        Ok(())
    })();
    proc::terminate(&a, 0);
    if let Ok(b) = &b {
        proc::terminate(b, 0);
        proc::wait_exit(b, 2_000);
    }
    proc::wait_exit(&a, 2_000);
    drop((a, b));
    result?;
    // Once nothing uses it the template goes, and with it the file's
    // handle: the file can be replaced, and the next launch reads the new
    // program.
    check!(eventually(2_000, || image::disk_templates() == before), "the template outlived its processes ({} left)", image::disk_templates());
    put(hello)?;
    let status = super::run_user(&path, SLEEP_FOREVER, 10_000)?;
    check!(status == nt::SUCCESS, "the replaced program exited with {:#x}", status as u32);

    // What a second process loading a large DLL from the disk saves: the
    // largest system DLL, copied to the disk, gets an image section twice.
    let dll = crate::initrd::files().iter().filter(|f| f.name.ends_with(".dll")).max_by_key(|f| f.data.len()).ok_or("no DLL in the initrd")?;
    let rel = r"\Programs\Shared Copy.dll";
    let (f, _) = vfs::open(&v, rel, Disposition::OverwriteIf, Some(false), false).map_err(|e| format!("create {rel}: {e:?}"))?;
    f.write(0, dll.data).map_err(|e| format!("write {rel}: {e:?}"))?;
    drop(f);
    let read = vfs::Access { rights: vfs::READ_DATA | vfs::EXECUTE, share: vfs::SHARE_READ | vfs::SHARE_DELETE, nt: true, max_allowed: false };
    let (f1, _) = vfs::open_as(&v, rel, Disposition::Open, Some(false), false, read).map_err(|e| format!("open: {e:?}"))?;
    let (f2, _) = vfs::open_as(&v, rel, Disposition::Open, Some(false), false, read).map_err(|e| format!("open: {e:?}"))?;
    let t0 = cpu::rdtsc();
    let s1 = image::from_file(&f1, rel, None).map_err(|e| format!("image section: {}", nt::name(e)))?;
    let dll_first = elapsed_us(t0);
    let t1 = cpu::rdtsc();
    let s2 = image::from_file(&f2, rel, None).map_err(|e| format!("image section: {}", nt::name(e)))?;
    let dll_second = elapsed_us(t1);
    check!(Arc::ptr_eq(&s1, &s2), "two image sections of one DLL got templates of their own");
    drop((s1, s2, f1, f2));
    check!(eventually(2_000, || image::disk_templates() == before), "the DLL's template outlived its sections");
    kprintln!("OPOS-METRIC disk_image_us program_first={first} program_second={second} dll_kib={} dll_first={dll_first} dll_second={dll_second}", dll.data.len() / 1024);
    Ok(())
}

/// The bytes at `va` in `a`, read through its page tables (the pages must
/// be present).
fn peek(a: &AddressSpace, va: u64, n: usize) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(n);
    while out.len() < n {
        let at = va + out.len() as u64;
        let phys = a.translate(at).ok_or_else(|| format!("{at:#x} is not mapped"))?;
        let k = ((PAGE_SIZE - at % PAGE_SIZE) as usize).min(n - out.len());
        // SAFETY: a present user page, read through the direct map.
        out.extend_from_slice(unsafe { core::slice::from_raw_parts((HHDM + phys) as *const u8, k) });
    }
    Ok(out)
}

fn view(section: &Arc<DataSection>, first: u64, prot: u32) -> Arc<View> {
    Arc::new(View { section: section.clone(), first, prot })
}

/// A user read (4) or write (2 | 4) fault, which may sleep.
fn touch(a: &AddressSpace, va: u64, write: bool) -> bool {
    matches!(a.handle_fault(va, if write { 6 } else { 4 }, true), Fault::Handled)
}

/// Sections of memory: one frame per page whatever maps it, charged against
/// the commit limit when made (SEC_COMMIT) or when committed (SEC_RESERVE),
/// copy-on-write views charged for their pages when mapped, and everything
/// given back when the last view and the section go.
pub fn memory_sections_shared_and_charged() -> TestResult {
    let frames = pmm::user_frames();
    let (charged, _) = commit_stats();
    let s = DataSection::memory(5 * PAGE_SIZE, prot::READWRITE, false).map_err(|e| format!("section: {}", nt::name(e)))?;
    check!(commit_stats().0 == charged + 5, "a 5-page section charged {} pages", commit_stats().0 - charged);
    let a = AddressSpace::new().ok_or("no memory for an address space")?;
    let b = AddressSpace::new().ok_or("no memory for an address space")?;
    // What the section itself has charged: the address spaces' own
    // charges (page tables, copy-on-write views) left out.
    let section = || commit_stats().0 - charged - a.committed_pages() - b.committed_pages();
    let result = (|| {
        let va = a.map_view(view(&s, 0, prot::READWRITE), None, 5).map_err(|e| format!("map A: {}", nt::name(e)))?;
        let vb = b.map_view(view(&s, 1, prot::READONLY), None, 4).map_err(|e| format!("map B: {}", nt::name(e)))?;
        a.write_bytes(va + PAGE_SIZE + 8, b"shared").map_err(|e| format!("write A: {}", nt::name(e)))?;
        check!(touch(&b, vb + 8, false), "B could not read its view");
        check!(peek(&b, vb + 8, 6)? == b"shared", "B's view does not show A's write");
        check!(a.translate(va + PAGE_SIZE) == b.translate(vb), "the two views have different frames for one page");
        check!(!touch(&b, vb, true), "a write to a read-only view was allowed");
        check!(section() == 5, "touching the views changed the section's charge to {}", section());
        // A copy-on-write view: its pages are charged to the process when
        // it is mapped, and a write copies a page without charging again.
        let mapped = b.committed_pages();
        let vc = b.map_view(view(&s, 0, prot::WRITECOPY), None, 5).map_err(|e| format!("map C: {}", nt::name(e)))?;
        check!(b.committed_pages() == mapped + 5, "the copy-on-write view charged {} pages", b.committed_pages() - mapped);
        check!(touch(&b, vc + PAGE_SIZE, false), "B could not read its copy-on-write view");
        let touched = b.committed_pages();
        b.write_bytes(vc + PAGE_SIZE + 8, b"copied").map_err(|e| format!("write C: {}", nt::name(e)))?;
        check!(peek(&b, vc + PAGE_SIZE + 8, 6)? == b"copied", "the copy does not hold the write");
        check!(peek(&a, va + PAGE_SIZE + 8, 6)? == b"shared", "a write to a copy reached the section");
        check!(b.committed_pages() == touched, "the copy charged again");
        b.unmap_view(vc + 0x123).map_err(|e| format!("unmap C: {}", nt::name(e)))?;
        check!(b.committed_pages() == touched - 5, "unmapping the copy-on-write view gave back {} pages", touched - b.committed_pages());
        check!(b.unmap_view(vc).is_err(), "unmapped twice");
        check!(section() == 5, "the section's charge changed to {}", section());
        Ok(())
    })();
    drop((a, b));
    result?;
    check!(commit_stats().0 == charged + 5, "the section lost its charge with its views");
    drop(s);
    check!(commit_stats().0 == charged, "the section's charge stayed: {} pages", commit_stats().0 - charged);

    // SEC_RESERVE: nothing charged until committed, each page once.
    let r = DataSection::memory(4 * PAGE_SIZE, prot::READWRITE, true).map_err(|e| format!("reserve: {}", nt::name(e)))?;
    check!(commit_stats().0 == charged, "a reserved section charged pages");
    r.segment.commit(1, 3).map_err(|e| format!("commit: {}", nt::name(e)))?;
    check!(commit_stats().0 == charged + 2, "committing 2 pages charged {}", commit_stats().0 - charged);
    check!(!r.segment.committed(0) && r.segment.committed(1) && r.segment.committed(2) && !r.segment.committed(3), "wrong pages committed");
    r.segment.commit(0, 2).map_err(|e| format!("commit: {}", nt::name(e)))?;
    check!(commit_stats().0 == charged + 3, "committing a committed page charged it again");
    drop(r);
    check!(commit_stats().0 == charged, "the reserved section's charge stayed");
    check!(eventually(1_000, || pmm::user_frames() == frames), "user frames {} -> {}", frames, pmm::user_frames());
    Ok(())
}

/// Sections of a file: pages read when first touched (and charged then),
/// writes through a view seen by reads of the file at once and written to
/// the disk on a flush and when the last section goes, writes to the file
/// seen by views, bytes past the end of the file never written to it, and
/// a file that may not shrink while mapped.
pub fn file_sections_coherent_with_file_io() -> TestResult {
    let v = opfs_volume()?;
    let rel = r"\Mapped Section.bin";
    let (f, _) = vfs::open(&v, rel, Disposition::OverwriteIf, Some(false), false).map_err(|e| format!("create {rel}: {e:?}"))?;
    let data: Vec<u8> = (0..10_000u32).map(|i| (i * 7 + 1) as u8).collect();
    f.write(0, &data).map_err(|e| format!("write: {e:?}"))?;
    let (charged, _) = commit_stats();
    let s = DataSection::of_file(&f, data.len() as u64, prot::READWRITE).map_err(|e| format!("section: {}", nt::name(e)))?;
    check!(f.mapping().is_some(), "the file has no segment");
    check!(f.shrink_blocked(5_000) && !f.shrink_blocked(20_000), "shrinking a mapped file is not refused");
    // Cutting it short is refused while it is mapped, also by an open
    // that truncates (STATUS_USER_MAPPED_FILE, as on Windows).
    check!(f.set_size(5_000) == Err(opos_storage::Error::Mapped), "a mapped file was cut short");
    for disp in [Disposition::Overwrite, Disposition::OverwriteIf, Disposition::Supersede] {
        let r = vfs::open(&v, rel, disp, Some(false), false);
        check!(matches!(r, Err(opos_storage::Error::Mapped)), "a mapped file was opened with {disp:?}: {:?}", r.map(|(_, o)| o));
    }
    check!(f.info().map_err(|e| format!("info: {e:?}"))?.size == 10_000, "the mapped file changed size");
    let s2 = DataSection::of_file(&f, data.len() as u64, prot::READONLY).map_err(|e| format!("section: {}", nt::name(e)))?;
    check!(Arc::ptr_eq(&s.segment, &s2.segment), "two sections of one file have segments of their own");
    drop(s2);
    let a = AddressSpace::new().ok_or("no memory for an address space")?;
    // The file's pages charged (the address space's page tables left out).
    let section = || commit_stats().0 - charged - a.committed_pages();
    let result = (|| {
        let va = a.map_view(view(&s, 0, prot::READWRITE), None, 3).map_err(|e| format!("map: {}", nt::name(e)))?;
        check!(section() == 0, "mapping a file charged pages before they were read");
        check!(touch(&a, va + 100, false), "the first page could not be read");
        check!(section() == 1, "reading one page charged {}", section());
        check!(peek(&a, va, 64)? == data[..64], "the view does not hold the file");

        // Writes through the view: reads of the file see them at once, the
        // disk once flushed.
        a.write_bytes(va + 100, b"through the view").map_err(|e| format!("write the view: {}", nt::name(e)))?;
        let mut buf = [0u8; 17];
        f.read(100, &mut buf[..16]).map_err(|e| format!("read: {e:?}"))?;
        check!(&buf[..16] == b"through the view", "a read of the file misses the view's write");
        f.read_direct(100, &mut buf[..16]).map_err(|e| format!("read: {e:?}"))?;
        check!(buf[..16] == data[100..116], "the view's write reached the disk before a flush");
        // Writes to the file: the view sees them, in memory or not yet.
        f.write(200, b"through WriteFile").map_err(|e| format!("write: {e:?}"))?;
        check!(peek(&a, va + 200, 17)? == b"through WriteFile", "the view misses a write to the file");
        f.write(0x1800, b"not in memory yet").map_err(|e| format!("write: {e:?}"))?;
        check!(touch(&a, va + 0x1800, false), "the second page could not be read");
        check!(peek(&a, va + 0x1800, 17)? == b"not in memory yet", "a page read later misses a write to the file");
        // The last page: bytes past the end of the file stay in memory.
        check!(touch(&a, va + 0x2000, true), "the last page could not be written");
        a.write_bytes(va + 9_990, b"tail and past it").map_err(|e| format!("write the view: {}", nt::name(e)))?;
        s.segment.write_back(0, 3).map_err(|e| format!("flush: {}", nt::name(e)))?;
        f.read_direct(100, &mut buf[..16]).map_err(|e| format!("read: {e:?}"))?;
        check!(&buf[..16] == b"through the view", "a flush did not write the view's write");
        f.read_direct(9_990, &mut buf[..10]).map_err(|e| format!("read: {e:?}"))?;
        check!(&buf[..10] == b"tail and p", "a flush did not write the last page");
        check!(f.info().map_err(|e| format!("info: {e:?}"))?.size == 10_000, "a flush grew the file");
        check!(section() == 3, "three pages read charged {}", section());
        a.write_bytes(va + 300, b"written then unmapped").map_err(|e| format!("write the view: {}", nt::name(e)))?;
        a.unmap_view(va).map_err(|e| format!("unmap: {}", nt::name(e)))?;
        Ok(())
    })();
    drop(a);
    result?;
    // The last section goes: what the views wrote reaches the disk, the
    // pages and their charge are given back, and the file may shrink.
    drop(s);
    check!(f.mapping().is_none(), "the file kept its segment");
    check!(commit_stats().0 == charged, "the file's pages stayed charged: {}", commit_stats().0 - charged);
    let mut buf = [0u8; 21];
    f.read_direct(300, &mut buf).map_err(|e| format!("read: {e:?}"))?;
    check!(&buf == b"written then unmapped", "the last write did not reach the disk");
    check!(!f.shrink_blocked(5_000), "the file may still not shrink");
    // Sections that ask for more than the file holds extend it; one that
    // asks for less, or for the file's size (0), never shrinks it.
    let big = DataSection::of_file(&f, 16_000, prot::READWRITE).map_err(|e| format!("section: {}", nt::name(e)))?;
    let small = DataSection::of_file(&f, 12_000, prot::READWRITE).map_err(|e| format!("section: {}", nt::name(e)))?;
    let whole = DataSection::of_file(&f, 0, prot::READONLY).map_err(|e| format!("section: {}", nt::name(e)))?;
    check!(f.info().map_err(|e| format!("info: {e:?}"))?.size == 16_000 && whole.size == 16_000, "sections of 16000 and 12000 bytes left a file of {:?} bytes, a whole-file section of {}", f.info().map(|i| i.size), whole.size);
    check!(DataSection::of_file(&f, 20_000, prot::READONLY).err() == Some(nt::SECTION_TOO_BIG), "a read-only section extended the file");
    drop((big, small, whole));
    check!(f.set_size(10_000).is_ok(), "the file could not shrink once its sections were gone");
    drop(f);
    vfs::delete(&v, rel).map_err(|e| format!("delete {rel}: {e:?}"))?;
    Ok(())
}
