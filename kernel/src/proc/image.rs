//! Executable images (PE32+ programs and DLLs) and their shared page
//! templates.
//!
//! An image is laid out once, at the base it will be mapped at, into a
//! template: one frame per page with the headers and sections copied in,
//! base relocations applied if that base is not the image's preferred one,
//! and the rest zeroed. Every process that maps the image at that base maps
//! these frames read-only and gets a private copy of a page only when it
//! writes to it.
//!
//! Boot programs and the system DLLs come from the initrd and their
//! templates are cached for the kernel's lifetime. Templates of images read
//! from a disk are cached by file and base while something uses them, so
//! every process running a program or loading a DLL from a disk shares its
//! frames. Such a template keeps its file open, without write sharing, for
//! as long as it exists: a running program's files cannot be overwritten,
//! as on Windows.
//!
//! A file is never read whole: the headers (at most 64 KiB) come into a
//! small buffer and each section is read straight into its template
//! frames, which count against the user memory budget. All parsing is
//! bounds-checked (opos_rtl::pe); a damaged image is refused, never trusted.

use crate::initrd;
use crate::mm::aspace::{USER_BASE, USER_LIMIT, prot};
use crate::mm::{HHDM, PAGE_SIZE, pmm};
use crate::ntstatus::*;
use crate::sync::SpinLock;
use alloc::string::String;
use alloc::sync::{Arc, Weak};
use alloc::vec;
use alloc::vec::Vec;
use opos_rtl::pe::{self, ImageMem, PeError};

const MAX_IMAGE: u64 = 256 << 20;
/// IMAGE_FILE_RELOCS_STRIPPED: the image can only run at its preferred base.
const RELOCS_STRIPPED: u16 = 0x0001;
/// IMAGE_SUBSYSTEM_WINDOWS_CUI: a console program.
pub const SUBSYSTEM_CONSOLE: u16 = 3;

pub struct Image {
    pub name: String,
    /// Where this template is laid out (and must be mapped).
    pub base: u64,
    /// The base the image asks for.
    pub preferred: u64,
    pub size: u64,
    /// Entry point address (0 for a DLL without one).
    pub entry: u64,
    pub is_dll: bool,
    /// The image imports from other DLLs (needs ntdll's loader).
    pub imports: bool,
    pub subsystem: u16,
    pub subsystem_version: (u16, u16),
    pub stack_reserve: u64,
    pub heap_reserve: u64,
    pub heap_commit: u64,
    /// SECTION_IMAGE_INFORMATION, what NtQueryInformationProcess's
    /// ProcessImageInformation gives (see [`image_information`]).
    pub info: [u8; 0x40],
    frames: Vec<u64>,
    prots: Vec<u32>,
    /// Keeps a disk image's file open (no write sharing) while in use.
    file: Option<Arc<crate::fs::File>>,
}

impl Image {
    /// Template frame of page `i` (the template keeps one reference).
    pub fn frame(&self, i: usize) -> u64 {
        self.frames[i]
    }

    pub fn prots(&self) -> &[u32] {
        &self.prots
    }

    /// The image's Win32 path: a disk image's own, a boot image's in
    /// `C:\Windows\System32`, where programs see the system's files.
    pub fn path(&self) -> String {
        let name = &self.name;
        let whole = |ending: &str| name.to_ascii_lowercase().ends_with(ending);
        if name.contains(':') {
            name.clone()
        } else if whole(".exe") || whole(".dll") {
            alloc::format!("C:\\Windows\\System32\\{name}")
        } else {
            alloc::format!("C:\\Windows\\System32\\{name}.exe")
        }
    }

    /// The file a disk image was read from (None for initrd images).
    pub fn file(&self) -> Option<Arc<crate::fs::File>> {
        self.file.clone()
    }

    /// The address an export of this image resolves to at `self.base`
    /// (None if it does not exist or is a forwarder).
    pub fn export(&self, name: &str) -> Option<u64> {
        let headers = self.headers().ok()?;
        let e = pe::exports(self, headers.dir(pe::DIR_EXPORT)).ok()??;
        match e.by_name(self, name.as_bytes(), 0).ok()?? {
            pe::Export::Rva(r) => Some(self.base + u64::from(r)),
            pe::Export::Forward { .. } => None,
        }
    }

    fn headers(&self) -> Result<pe::Headers, PeError> {
        let mut h = [0u8; 4096];
        self.read(0, &mut h)?;
        pe::parse_headers(&h)
    }
}

impl ImageMem for Image {
    fn size(&self) -> u32 {
        self.size as u32
    }

    fn read(&self, rva: u32, buf: &mut [u8]) -> Result<(), PeError> {
        let end = u64::from(rva).checked_add(buf.len() as u64).ok_or(PeError::OutOfBounds)?;
        if end > self.size {
            return Err(PeError::OutOfBounds);
        }
        let mut done = 0;
        while done < buf.len() {
            let at = u64::from(rva) + done as u64;
            let page = (at / PAGE_SIZE) as usize;
            let off = (at % PAGE_SIZE) as usize;
            let n = (PAGE_SIZE as usize - off).min(buf.len() - done);
            // SAFETY: template frames are in the direct map; the range was
            // checked against the image size.
            let src = unsafe { core::slice::from_raw_parts((HHDM + self.frames[page] + off as u64) as *const u8, n) };
            buf[done..done + n].copy_from_slice(src);
            done += n;
        }
        Ok(())
    }

    fn write(&mut self, rva: u32, buf: &[u8]) -> Result<(), PeError> {
        let end = u64::from(rva).checked_add(buf.len() as u64).ok_or(PeError::OutOfBounds)?;
        if end > self.size {
            return Err(PeError::OutOfBounds);
        }
        let mut done = 0;
        while done < buf.len() {
            let at = u64::from(rva) + done as u64;
            let page = (at / PAGE_SIZE) as usize;
            let off = (at % PAGE_SIZE) as usize;
            let n = (PAGE_SIZE as usize - off).min(buf.len() - done);
            // SAFETY: as in `read`; the template is not mapped anywhere yet
            // while it is being built.
            let dst = unsafe { core::slice::from_raw_parts_mut((HHDM + self.frames[page] + off as u64) as *mut u8, n) };
            dst.copy_from_slice(&buf[done..done + n]);
            done += n;
        }
        Ok(())
    }
}

impl Drop for Image {
    fn drop(&mut self) {
        for &f in &self.frames {
            pmm::put_frame(f);
        }
    }
}

/// Initrd image templates, by (name, base).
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

/// The program image for `name`: a boot program from the initrd (cached),
/// or a path `X:\dir\file.exe` read from its volume (a boot program again,
/// if it is one of [`crate::fs::system`]). DLLs are refused:
/// they cannot be started as programs.
pub fn get(name: &str) -> Result<Arc<Image>, NtStatus> {
    let image = if name.contains(['\\', ':']) {
        let (vol, rel) = crate::fs::parse_dos_path(name).ok_or(OBJECT_PATH_NOT_FOUND)?;
        match crate::fs::system::program(&rel).filter(|_| vol.letter == Some('C')) {
            Some(own) => initrd_image(own, None)?,
            None => open_file_image(&vol, &rel, name, None)?,
        }
    } else {
        initrd_image(name, None)?
    };
    if image.is_dll {
        return Err(reject(name, "a DLL cannot be started as a program"));
    }
    Ok(image)
}

/// How a template holds its file: readable and deletable by others, but
/// not writable while the template lives.
const IMAGE_ACCESS: crate::fs::Access = crate::fs::Access { rights: crate::fs::READ_DATA | crate::fs::EXECUTE, share: crate::fs::SHARE_READ | crate::fs::SHARE_DELETE, nt: true, max_allowed: false };

/// An image file on a volume, laid out at `base` (None = its preferred
/// base): the template already in use for that file and base, or a new
/// one.
pub fn open_file_image(vol: &Arc<crate::fs::Volume>, rel: &str, name: &str, base: Option<u64>) -> Result<Arc<Image>, NtStatus> {
    let (file, _) = crate::fs::open_as(vol, rel, crate::fs::Disposition::Open, Some(false), false, IMAGE_ACCESS).map_err(crate::syscall::file_status)?;
    disk_image(&file, name, base, || Ok(file.clone()))
}

/// The image of an open file (NtCreateSection with SEC_IMAGE), laid out
/// at `base` (None = its preferred base): the template already in use for
/// that file and base, or a new one, which opens the file again for
/// itself (so a handle opened with write access cannot change it).
pub fn from_file(file: &Arc<crate::fs::File>, name: &str, base: Option<u64>) -> Result<Arc<Image>, NtStatus> {
    disk_image(file, name, base, || file.reopen(IMAGE_ACCESS).map_err(crate::syscall::file_status))
}

/// Templates of disk images, by file and base. The cache holds them
/// weakly: a template lives while a section, a view or a process uses it,
/// and holds its file open without write sharing all that time, so the
/// file cannot change under it. A file changed after its last template
/// went gets a new one. The file id names the file only while a handle to
/// it is open, and a live template holds one, so an entry whose template
/// is alive cannot match another file.
struct DiskEntry {
    file: usize,
    base: u64,
    /// Laid out at the image's preferred base.
    preferred: bool,
    image: Weak<Image>,
}

static DISK: SpinLock<Vec<DiskEntry>> = SpinLock::new(Vec::new());

/// The live template of file `file` at `base` (None = the preferred base).
fn disk_lookup(file: usize, base: Option<u64>) -> Option<Arc<Image>> {
    let mut cache = DISK.lock();
    // Dead entries only hold the memory of their (already emptied) image.
    cache.retain(|e| e.image.strong_count() > 0);
    // An upgrade that succeeds is handed out, so no image is dropped (and
    // no file closed) with the lock held.
    cache.iter().filter(|e| e.file == file && base.map_or(e.preferred, |b| b == e.base)).find_map(|e| e.image.upgrade())
}

fn disk_image(file: &Arc<crate::fs::File>, name: &str, base: Option<u64>, own: impl FnOnce() -> Result<Arc<crate::fs::File>, NtStatus>) -> Result<Arc<Image>, NtStatus> {
    let id = file.file_id();
    if let Some(i) = disk_lookup(id, base) {
        return Ok(i);
    }
    let file = own()?;
    let size = file.info().map_err(crate::syscall::file_status)?.size;
    let src = FileSource { file: file.clone(), size };
    let mut image = build(name, &src, base)?;
    image.file = Some(file);
    let image = Arc::new(image);
    let entry = DiskEntry { file: id, base: image.base, preferred: image.base == image.preferred, image: Arc::downgrade(&image) };
    let mut cache = DISK.lock();
    if let Some(other) = cache.iter().filter(|e| e.file == id && e.base == entry.base).find_map(|e| e.image.upgrade()) {
        drop(cache);
        return Ok(other); // another thread built it first; ours goes
    }
    if cache.try_reserve(1).is_ok() {
        cache.push(entry);
    }
    Ok(image)
}

/// Disk image templates alive (for the self-tests).
pub fn disk_templates() -> usize {
    let mut cache = DISK.lock();
    cache.retain(|e| e.image.strong_count() > 0);
    cache.len()
}

/// An initrd image (boot program or system DLL), laid out at `base` (None
/// = its preferred base). Templates are cached by name and base.
pub fn initrd_image(name: &str, base: Option<u64>) -> Result<Arc<Image>, NtStatus> {
    let matches = |i: &Arc<Image>| i.name.eq_ignore_ascii_case(name) && base.is_none_or(|b| b == i.base);
    if let Some(i) = CACHE.lock().iter().find(|i| matches(i)) {
        return Ok(i.clone());
    }
    let file = initrd::find(name).ok_or(OBJECT_NAME_NOT_FOUND)?;
    let image = Arc::new(build(file.name, file.data, base)?);
    let mut cache = CACHE.lock();
    if let Some(i) = cache.iter().find(|i| matches(i)) {
        return Ok(i.clone()); // another CPU won the race
    }
    cache.push(image.clone());
    Ok(image)
}

/// A system DLL ("known DLL") from the initrd, at its preferred base.
pub fn known_dll(name: &str) -> Result<Arc<Image>, NtStatus> {
    if !opos_winabi::dll::KNOWN.iter().any(|(n, _)| n.eq_ignore_ascii_case(name)) {
        return Err(OBJECT_NAME_NOT_FOUND);
    }
    initrd_image(name, None)
}

/// Number of cached image templates.
pub fn cached() -> usize {
    CACHE.lock().len()
}

/// Validates `data` as a startable program without caching it (tests).
pub fn check(name: &str, data: &[u8]) -> Result<(), NtStatus> {
    let image = build(name, data, None)?;
    if image.is_dll {
        return Err(reject(name, "a DLL cannot be started as a program"));
    }
    Ok(())
}

fn reject(name: &str, why: &str) -> NtStatus {
    kprintln!("image {name}: {why}");
    INVALID_IMAGE_FORMAT
}

fn pe_error(name: &str, e: PeError) -> NtStatus {
    match e {
        PeError::BadFormat(why) => reject(name, why),
        PeError::OutOfBounds => reject(name, "a table points outside the image"),
    }
}

/// SECTION_IMAGE_INFORMATION (0x40 bytes) of an image whose headers are
/// `h`, entry point `entry` and file `file_size` bytes long: the layout
/// measured on Windows 11 (win/tests/c/procimage.c), every field from the
/// image's own headers. The flags byte at 0x33 stays 0.
fn image_information(h: &pe::Headers, entry: u64, file_size: u64) -> [u8; 0x40] {
    let mut b = [0u8; 0x40];
    let mut put = |at: usize, v: &[u8]| b[at..at + v.len()].copy_from_slice(v);
    put(0x00, &entry.to_le_bytes());
    put(0x10, &h.stack_reserve.to_le_bytes());
    put(0x18, &h.stack_commit.to_le_bytes());
    put(0x20, &u32::from(h.subsystem).to_le_bytes());
    put(0x24, &h.minor_subsystem_version.to_le_bytes());
    put(0x26, &h.major_subsystem_version.to_le_bytes());
    put(0x28, &h.major_os_version.to_le_bytes());
    put(0x2A, &h.minor_os_version.to_le_bytes());
    put(0x2C, &h.characteristics.to_le_bytes());
    put(0x2E, &h.dll_characteristics.to_le_bytes());
    put(0x30, &0x8664u16.to_le_bytes());
    put(0x32, &[u8::from(h.size_of_code != 0)]);
    put(0x34, &h.loader_flags.to_le_bytes());
    put(0x38, &(file_size.min(u64::from(u32::MAX)) as u32).to_le_bytes());
    put(0x3C, &h.checksum.to_le_bytes());
    b
}

/// Parses the image in `src` and lays it out into a fresh template at
/// `base` (None = the preferred base).
fn build(name: &str, src: &(impl Source + ?Sized), base: Option<u64>) -> Result<Image, NtStatus> {
    let mut d = vec![0u8; src.len().min(MAX_HEADERS as u64) as usize];
    src.read_at(0, &mut d)?;
    let h = pe::parse_headers(&d).map_err(|e| pe_error(name, e))?;
    let preferred = h.image_base;
    let base = base.unwrap_or(preferred);
    let size = u64::from(h.size_of_image);
    let headers = h.size_of_headers as usize;
    if u64::from(h.section_alignment) != PAGE_SIZE {
        return Err(reject(name, "section alignment is not 4 KiB"));
    }
    if size > MAX_IMAGE || base % 0x1_0000 != 0 || base < USER_BASE || base.checked_add(size).is_none_or(|e| e > USER_LIMIT) {
        return Err(reject(name, "bad image base or size"));
    }
    if preferred % 0x1_0000 != 0 {
        return Err(reject(name, "preferred base not 64 KiB aligned"));
    }
    if headers > d.len() || headers as u64 > size || h.section_table.checked_add(40 * h.sections).is_none_or(|e| e > d.len()) {
        return Err(reject(name, "bad headers (or more than 64 KiB of them)"));
    }
    let moved = base != preferred;
    // An image without a relocation table that does not say its
    // relocations were stripped has nothing to fix: it moves as it is (as
    // on Windows; MSVC leaves the table out of a DLL that needs none).
    if moved && h.characteristics & RELOCS_STRIPPED != 0 {
        return Err(reject(name, "cannot be moved from its preferred base (relocations stripped)"));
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
    let entry = if h.entry_rva == 0 { 0 } else { base + u64::from(h.entry_rva) };
    let mut image = Image {
        name: String::from(name),
        base,
        preferred,
        size: pages as u64 * PAGE_SIZE,
        entry,
        info: image_information(&h, entry, src.len()),
        is_dll: h.is_dll(),
        imports: h.dir(pe::DIR_IMPORT).1 != 0,
        subsystem: h.subsystem,
        subsystem_version: (h.major_subsystem_version, h.minor_subsystem_version),
        stack_reserve: if h.stack_reserve == 0 { 1 << 20 } else { h.stack_reserve },
        heap_reserve: h.heap_reserve,
        heap_commit: h.heap_commit,
        prots,
        frames,
        file: None,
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
    // Sections must follow each other in memory without overlapping (as
    // Windows requires), so no part of the image is read twice.
    let mut next_va = (headers as u64).div_ceil(PAGE_SIZE) * PAGE_SIZE;
    for i in 0..h.sections {
        let s = pe::section(&d, &h, i).map_err(|e| pe_error(name, e))?;
        let va = u64::from(s.rva);
        let span = u64::from(s.span());
        if va % PAGE_SIZE != 0 || va.checked_add(span).is_none_or(|e| e > image.size) {
            return Err(reject(name, "section outside the image"));
        }
        if va < next_va {
            return Err(reject(name, "sections out of order or overlapping"));
        }
        next_va = (va + span).div_ceil(PAGE_SIZE) * PAGE_SIZE;
        let copy = (s.raw_size as usize).min(span as usize);
        if u64::from(s.raw_offset).checked_add(copy as u64).is_none_or(|e| e > src.len()) {
            return Err(reject(name, "section data outside the file"));
        }
        fill(&image, va, u64::from(s.raw_offset), copy)?;
        let ch = s.characteristics;
        let p = match (ch & pe::SCN_EXECUTE != 0, ch & pe::SCN_WRITE != 0, ch & pe::SCN_READ != 0) {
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
    if moved {
        pe::relocate(&mut image, h.dir(pe::DIR_BASERELOC), base.wrapping_sub(preferred)).map_err(|e| pe_error(name, e))?;
    }
    let entry_rva = u64::from(h.entry_rva);
    let entry_ok = entry_rva < image.size && image.prots[(entry_rva / PAGE_SIZE) as usize] >= prot::EXECUTE;
    if !(entry_ok || image.is_dll && entry_rva == 0) {
        return Err(reject(name, "entry point is not in executable code"));
    }
    Ok(image)
}
