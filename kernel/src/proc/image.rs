//! Executable images (PE32+) and their shared page templates.
//!
//! An image is laid out once, at its preferred base, into a template: one
//! frame per page with the headers and sections copied in and the rest
//! zeroed. Every process running the image maps these frames read-only and
//! gets a private copy of a page only when it writes to it.
//!
//! Supported for now: x86-64 PE32+ executables with 4 KiB section
//! alignment and no imports (DLL loading and imports arrive in Phase 4).
//!
//! A program on disk is never read whole: the headers (at most 64 KiB)
//! come into a small buffer and each section is read straight into its
//! template frames, which count against the user memory budget.

use crate::initrd;
use crate::mm::aspace::{USER_BASE, USER_LIMIT, prot};
use crate::mm::{HHDM, PAGE_SIZE, pmm};
use crate::ntstatus::*;
use crate::sync::SpinLock;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;

const MAX_IMAGE: u64 = 256 << 20;
const SCN_EXECUTE: u32 = 0x2000_0000;
const SCN_READ: u32 = 0x4000_0000;
const SCN_WRITE: u32 = 0x8000_0000;

pub struct Image {
    pub name: String,
    pub base: u64,
    pub size: u64,
    pub entry: u64,
    pub stack_reserve: u64,
    frames: Vec<u64>,
    prots: Vec<u32>,
}

impl Image {
    /// Template frame of page `i` (the template keeps one reference).
    pub fn frame(&self, i: usize) -> u64 {
        self.frames[i]
    }

    pub fn prots(&self) -> &[u32] {
        &self.prots
    }
}

impl Drop for Image {
    fn drop(&mut self) {
        for &f in &self.frames {
            pmm::put_frame(f);
        }
    }
}

static CACHE: SpinLock<Vec<Arc<Image>>> = SpinLock::new(Vec::new());

/// Bytes of an image file, read on demand.
trait Source {
    fn len(&self) -> u64;
    /// Fills `buf` from `offset`; fails if the file is shorter.
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<(), NtStatus>;
}

impl Source for [u8] {
    fn len(&self) -> u64 {
        <[u8]>::len(self) as u64
    }
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<(), NtStatus> {
        let o = usize::try_from(offset).map_err(|_| INVALID_IMAGE_FORMAT)?;
        let src = self.get(o..o.checked_add(buf.len()).ok_or(INVALID_IMAGE_FORMAT)?).ok_or(INVALID_IMAGE_FORMAT)?;
        buf.copy_from_slice(src);
        Ok(())
    }
}

struct FileSource {
    file: Arc<crate::fs::File>,
    size: u64,
}

impl Source for FileSource {
    fn len(&self) -> u64 {
        self.size
    }
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<(), NtStatus> {
        let mut done = 0;
        while done < buf.len() {
            let n = self.file.read(offset + done as u64, &mut buf[done..]).map_err(crate::syscall::file_status)?;
            if n == 0 {
                return Err(INVALID_IMAGE_FORMAT);
            }
            done += n;
        }
        Ok(())
    }
}

/// Most header bytes read from an image file.
const MAX_HEADERS: usize = 64 * 1024;

/// The image for program `name`: a boot program (loaded from the initrd
/// once and cached), or a path `X:\dir\file.exe` (read from the file
/// system each time, since the file may change).
pub fn get(name: &str) -> Result<Arc<Image>, NtStatus> {
    if name.contains(['\\', ':']) {
        let (vol, rel) = crate::fs::parse_dos_path(name).ok_or(OBJECT_PATH_NOT_FOUND)?;
        // Read and execute access; others may read or delete it meanwhile.
        let access = crate::fs::Access { rights: crate::fs::READ_DATA | crate::fs::EXECUTE, share: crate::fs::SHARE_READ | crate::fs::SHARE_DELETE, nt: true, max_allowed: false };
        let (file, _) = crate::fs::open_as(&vol, &rel, crate::fs::Disposition::Open, Some(false), false, access).map_err(crate::syscall::file_status)?;
        let size = file.info().map_err(crate::syscall::file_status)?.size;
        return Ok(Arc::new(build(name, &FileSource { file, size })?));
    }
    if let Some(i) = CACHE.lock().iter().find(|i| i.name.eq_ignore_ascii_case(name)) {
        return Ok(i.clone());
    }
    let file = initrd::find(name).ok_or(OBJECT_NAME_NOT_FOUND)?;
    let image = Arc::new(build(file.name, file.data)?);
    let mut cache = CACHE.lock();
    if let Some(i) = cache.iter().find(|i| i.name.eq_ignore_ascii_case(name)) {
        return Ok(i.clone()); // another CPU won the race
    }
    cache.push(image.clone());
    Ok(image)
}

/// Number of cached image templates.
pub fn cached() -> usize {
    CACHE.lock().len()
}

/// Validates `data` as a loadable image without caching it (tests).
pub fn check(name: &str, data: &[u8]) -> Result<(), NtStatus> {
    build(name, data).map(drop)
}

fn u16_at(d: &[u8], o: usize) -> Result<u16, NtStatus> {
    Ok(u16::from_le_bytes(d.get(o..o + 2).ok_or(INVALID_IMAGE_FORMAT)?.try_into().unwrap()))
}

fn u32_at(d: &[u8], o: usize) -> Result<u32, NtStatus> {
    Ok(u32::from_le_bytes(d.get(o..o + 4).ok_or(INVALID_IMAGE_FORMAT)?.try_into().unwrap()))
}

fn u64_at(d: &[u8], o: usize) -> Result<u64, NtStatus> {
    Ok(u64::from_le_bytes(d.get(o..o + 8).ok_or(INVALID_IMAGE_FORMAT)?.try_into().unwrap()))
}

fn reject(name: &str, why: &str) -> NtStatus {
    kprintln!("image {name}: {why}");
    INVALID_IMAGE_FORMAT
}

/// Parses the image in `src` and lays it out into a fresh template.
fn build(name: &str, src: &(impl Source + ?Sized)) -> Result<Image, NtStatus> {
    let mut d = vec![0u8; src.len().min(MAX_HEADERS as u64) as usize];
    src.read_at(0, &mut d)?;
    let d = &d[..];
    if d.len() < 64 || &d[..2] != b"MZ" {
        return Err(reject(name, "not an MZ/PE file"));
    }
    let pe = u32_at(d, 0x3C)? as usize;
    if d.get(pe..pe + 4) != Some(b"PE\0\0".as_slice()) {
        return Err(reject(name, "no PE signature"));
    }
    let coff = pe + 4;
    if u16_at(d, coff)? != 0x8664 {
        return Err(reject(name, "not an x86-64 image"));
    }
    let sections = u16_at(d, coff + 2)? as usize;
    let opt_size = u16_at(d, coff + 16)? as usize;
    let characteristics = u16_at(d, coff + 18)?;
    if characteristics & 0x0002 == 0 || characteristics & 0x2000 != 0 {
        return Err(reject(name, "not an executable (DLLs come with Phase 4)"));
    }
    let opt = coff + 20;
    if u16_at(d, opt)? != 0x20B {
        return Err(reject(name, "not PE32+"));
    }
    let entry_rva = u64::from(u32_at(d, opt + 16)?);
    let base = u64_at(d, opt + 24)?;
    let section_align = u32_at(d, opt + 32)?;
    let size = u64::from(u32_at(d, opt + 56)?);
    let headers = u32_at(d, opt + 60)? as usize;
    let stack_reserve = u64_at(d, opt + 72)?;
    let data_dirs = u32_at(d, opt + 108)? as usize;
    if section_align as u64 != PAGE_SIZE {
        return Err(reject(name, "section alignment is not 4 KiB"));
    }
    if size == 0 || size > MAX_IMAGE || base % 0x1_0000 != 0 || base < USER_BASE || base.checked_add(size).is_none_or(|e| e > USER_LIMIT) {
        return Err(reject(name, "bad image base or size"));
    }
    if headers > d.len() || headers as u64 > size || opt_size < 112 + 8 * data_dirs.min(16) {
        return Err(reject(name, "bad headers (or more than 64 KiB of them)"));
    }
    if data_dirs > 1 && u32_at(d, opt + 112 + 8 + 4)? != 0 {
        return Err(reject(name, "imports DLLs (supported from Phase 4)"));
    }

    let pages = size.div_ceil(PAGE_SIZE) as usize;
    // The page tables of the template come from kernel memory: fallibly,
    // and never from the kernel's reserve.
    let mut frames = Vec::new();
    let mut prots = Vec::new();
    if frames.try_reserve_exact(pages).is_err() || prots.try_reserve_exact(pages).is_err() || !pmm::user_headroom((pages * 9).div_ceil(PAGE_SIZE as usize) + 1) {
        return Err(NO_MEMORY);
    }
    prots.resize(pages, prot::NOACCESS);
    for _ in 0..pages {
        match pmm::alloc_user_frame() {
            Some(f) => frames.push(f),
            None => {
                for f in frames {
                    pmm::put_frame(f);
                }
                return Err(NO_MEMORY);
            }
        }
    }
    let mut image = Image {
        name: String::from(name),
        base,
        size: pages as u64 * PAGE_SIZE,
        entry: base + entry_rva,
        stack_reserve: if stack_reserve == 0 { 1 << 20 } else { stack_reserve },
        prots,
        frames,
    };
    // From here on, dropping `image` returns the frames. Bytes go straight
    // from the source into the template, a page at a time.
    let fill = |image: &Image, offset: u64, from: u64, len: usize| -> Result<(), NtStatus> {
        let mut done = 0usize;
        while done < len {
            if crate::proc::current_killed() {
                return Err(THREAD_IS_TERMINATING);
            }
            let at = offset + done as u64;
            let page = (at / PAGE_SIZE) as usize;
            let in_page = (at % PAGE_SIZE) as usize;
            let n = (PAGE_SIZE as usize - in_page).min(len - done);
            // SAFETY: template frames are ours, in the direct map, and not
            // mapped anywhere else yet.
            let dst = unsafe { core::slice::from_raw_parts_mut((HHDM + image.frames[page] + in_page as u64) as *mut u8, n) };
            src.read_at(from + done as u64, dst)?;
            done += n;
        }
        Ok(())
    };
    fill(&image, 0, 0, headers)?;
    for p in 0..(headers as u64).div_ceil(PAGE_SIZE) as usize {
        image.prots[p] = prot::READONLY;
    }
    let table = opt + opt_size;
    // Sections must follow each other in memory without overlapping (as
    // Windows requires), so no part of the image is read twice.
    let mut next_va = (headers as u64).div_ceil(PAGE_SIZE) * PAGE_SIZE;
    for i in 0..sections {
        let s = table + i * 40;
        let vsize = u64::from(u32_at(d, s + 8)?);
        let va = u64::from(u32_at(d, s + 12)?);
        let raw_size = u32_at(d, s + 16)? as usize;
        let raw_ptr = u32_at(d, s + 20)? as usize;
        let ch = u32_at(d, s + 36)?;
        let span = if vsize == 0 { raw_size as u64 } else { vsize };
        if va % PAGE_SIZE != 0 || va.checked_add(span).is_none_or(|e| e > image.size) {
            return Err(reject(name, "section outside the image"));
        }
        if va < next_va {
            return Err(reject(name, "sections out of order or overlapping"));
        }
        next_va = (va + span).div_ceil(PAGE_SIZE) * PAGE_SIZE;
        let copy = raw_size.min(span as usize);
        if (raw_ptr as u64).checked_add(copy as u64).is_none_or(|e| e > src.len()) {
            return Err(reject(name, "section data outside the file"));
        }
        fill(&image, va, raw_ptr as u64, copy)?;
        let p = match (ch & SCN_EXECUTE != 0, ch & SCN_WRITE != 0, ch & SCN_READ != 0) {
            (true, true, _) => prot::EXECUTE_READWRITE,
            (true, false, _) => prot::EXECUTE_READ,
            (false, true, _) => prot::READWRITE,
            (false, false, true) => prot::READONLY,
            (false, false, false) => prot::NOACCESS,
        };
        for page in (va / PAGE_SIZE)..(va + span).div_ceil(PAGE_SIZE) {
            image.prots[page as usize] = p;
        }
    }
    let entry_page = (entry_rva / PAGE_SIZE) as usize;
    if entry_rva >= image.size || image.prots[entry_page] < prot::EXECUTE {
        return Err(reject(name, "entry point is not in executable code"));
    }
    Ok(image)
}
