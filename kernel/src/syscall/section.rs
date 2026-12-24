//! Section objects and views: NtCreateSection, NtOpenSection,
//! NtMapViewOfSection, NtUnmapViewOfSection and NtFlushVirtualMemory.
//!
//! * Image sections: `NtOpenSection(\KnownDlls\<name>)` gives the image
//!   section of a system DLL from the initrd, `NtCreateSection(SEC_IMAGE,
//!   file)` one of an open `.exe`/`.dll` (templates are shared between
//!   processes, see proc/image.rs). A view goes at the image's preferred
//!   base when that range is free, else elsewhere with the image relocated
//!   for it (STATUS_IMAGE_NOT_AT_BASE).
//! * Data sections (mm/section.rs): memory (no file; SEC_COMMIT or
//!   SEC_RESERVE) or the pages of a file. They can be named in
//!   `\BaseNamedObjects` and opened by name. A view maps a range of the
//!   section from a 64 KiB aligned offset, anywhere or at a requested
//!   address, with a protection that the handle's access and the section's
//!   protection allow.
//!
//! * SEC_NOCACHE and SEC_WRITECOMBINE give all views of a section of memory
//!   that cache kind; for a file they mean nothing (on Windows they do for
//!   one that nobody has read, written or mapped yet). What a view asks for
//!   itself (PAGE_NOCACHE, PAGE_WRITECOMBINE) hardly matters: mm/aspace.rs.
//!
//! Handles carry their access (SECTION_MAP_READ, _WRITE, _EXECUTE), which
//! Windows checks when a view is mapped. Views go only into the calling
//! process.

use super::sync::{attributes, give};
use super::{SysResult, arg, object, own_process};
use crate::fs;
use crate::mm::PAGE_SIZE;
use crate::mm::aspace::{GRANULARITY, USER_LIMIT, prot, split};
use crate::mm::section::{DataSection, View};
use crate::mm::uaccess::{read, write};
use crate::mm::vmm::Cache;
use crate::ntstatus::*;
use crate::proc::Process;
use crate::proc::handle::Object;
use crate::proc::image::{self, Image};
use crate::proc::names::{self, Kind};
use alloc::sync::Arc;

/// An open handle to a section: the object and the access it grants.
pub struct SectionHandle {
    pub object: Arc<SectionObject>,
    pub access: u32,
}

/// A section object (what a name refers to; only handles hold it).
pub enum SectionObject {
    Image(Arc<Image>),
    Data(Arc<DataSection>),
}

const SEC_FILE: u32 = 0x0080_0000;
const SEC_IMAGE: u32 = 0x0100_0000;
const SEC_RESERVE: u32 = 0x0400_0000;
const SEC_COMMIT: u32 = 0x0800_0000;
const SEC_NOCACHE: u32 = 0x1000_0000;
const SEC_WRITECOMBINE: u32 = 0x4000_0000;
const SEC_LARGE_PAGES: u32 = 0x8000_0000;

const SECTION_QUERY: u32 = 0x1;
const SECTION_MAP_WRITE: u32 = 0x2;
const SECTION_MAP_READ: u32 = 0x4;
const SECTION_MAP_EXECUTE: u32 = 0x8;
/// FILE_MAP_EXECUTE.
const SECTION_MAP_EXECUTE_EXPLICIT: u32 = 0x20;
const SECTION_ALL_ACCESS: u32 = 0xF_001F;
const READ_CONTROL: u32 = 0x2_0000;
const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;
const GENERIC_EXECUTE: u32 = 0x2000_0000;
const GENERIC_ALL: u32 = 0x1000_0000;
const MAXIMUM_ALLOWED: u32 = 0x0200_0000;

const MEM_RESERVE: u32 = 0x2000;
const MEM_TOP_DOWN: u32 = 0x10_0000;
const MEM_LARGE_PAGES: u32 = 0x2000_0000;

/// STATUS_IMAGE_NOT_AT_BASE (a success code).
const IMAGE_NOT_AT_BASE: NtStatus = 0x4000_0003;
/// STATUS_INVALID_PARAMETER_6: the allocation attributes.
const INVALID_PARAMETER_6: NtStatus = 0xC000_00F4_u32 as NtStatus;

/// Expands generic rights into section rights.
pub fn map_access(a: u32) -> u32 {
    let mut m = a & !(GENERIC_ALL | GENERIC_EXECUTE | GENERIC_WRITE | GENERIC_READ | MAXIMUM_ALLOWED);
    if a & (GENERIC_ALL | MAXIMUM_ALLOWED) != 0 {
        m |= SECTION_ALL_ACCESS | SECTION_MAP_EXECUTE_EXPLICIT;
    }
    if a & GENERIC_READ != 0 {
        m |= SECTION_QUERY | SECTION_MAP_READ | READ_CONTROL;
    }
    if a & GENERIC_WRITE != 0 {
        m |= SECTION_MAP_WRITE;
    }
    if a & GENERIC_EXECUTE != 0 {
        m |= SECTION_MAP_EXECUTE;
    }
    m
}

/// A handle object for `object` with `access`.
fn handle(object: Arc<SectionObject>, access: u32) -> Object {
    Object::Section(Arc::new(SectionHandle { object, access }))
}

/// The protections a section or a view may have.
fn valid(p: u32) -> bool {
    matches!(p, prot::READONLY | prot::READWRITE | prot::WRITECOPY | prot::EXECUTE_READ | prot::EXECUTE_READWRITE | prot::EXECUTE_WRITECOPY)
}

fn executable(p: u32) -> bool {
    p >= prot::EXECUTE
}

/// `p` without execute (PAGE_EXECUTE_READ is PAGE_READONLY, ...).
fn data_part(p: u32) -> u32 {
    match p {
        prot::EXECUTE_READ => prot::READONLY,
        prot::EXECUTE_READWRITE => prot::READWRITE,
        prot::EXECUTE_WRITECOPY => prot::WRITECOPY,
        p => p,
    }
}

/// NtCreateSection(out, access, attributes, maximum size*, protection,
/// allocation attributes, file or 0).
pub fn create_section(f: &crate::arch::idt::InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (out, access, oa, size_ptr) = (arg(f, 0)?, arg(f, 1)? as u32, arg(f, 2)?, arg(f, 3)?);
    let (protect, attrs, file) = (arg(f, 4)? as u32, arg(f, 5)? as u32, arg(f, 6)?);
    write::<u64>(out, 0)?;
    if attrs & SEC_IMAGE != 0 {
        if file == 0 {
            return Err(INVALID_FILE_FOR_SECTION);
        }
        let Object::File(file) = object(p, file)? else { return Err(OBJECT_TYPE_MISMATCH) };
        if file.access.load(core::sync::atomic::Ordering::Acquire) & (fs::READ_DATA | fs::EXECUTE) == 0 {
            return Err(ACCESS_DENIED);
        }
        let path = file.path();
        let image = image::from_file(&file, &path, None)?;
        give(p, out, handle(Arc::new(SectionObject::Image(image)), map_access(access)), false)?;
        return Ok(SUCCESS);
    }
    let a = attributes(oa)?;
    if !valid(protect) {
        return Err(INVALID_PAGE_PROTECTION);
    }
    let reserve = attrs & SEC_RESERVE != 0;
    if (reserve && attrs & SEC_COMMIT != 0) || attrs & !(SEC_FILE | SEC_RESERVE | SEC_COMMIT | SEC_NOCACHE | SEC_WRITECOMBINE | SEC_LARGE_PAGES) != 0 {
        return Err(INVALID_PARAMETER);
    }
    // Both kinds: uncached. A kind needs SEC_COMMIT or SEC_RESERVE.
    let cache = match (attrs & SEC_NOCACHE != 0, attrs & SEC_WRITECOMBINE != 0) {
        (false, false) => Cache::WriteBack,
        (true, _) => Cache::Uncached,
        (false, true) => Cache::WriteCombining,
    };
    if cache != Cache::WriteBack && attrs & (SEC_COMMIT | SEC_RESERVE) == 0 {
        return Err(INVALID_PARAMETER_6);
    }
    if cache == Cache::WriteCombining && executable(protect) {
        return Err(INVALID_PAGE_PROTECTION);
    }
    let size = if size_ptr == 0 { 0 } else { u64::try_from(read::<i64>(size_ptr)?).map_err(|_| INVALID_PARAMETER_4)? };
    let access = map_access(access);
    // A section of that name already there is opened (OBJ_OPENIF), and
    // nothing new is made: the existing one keeps its size and protection.
    let name = match &a.name {
        Some(n) => Some(names::parse(n)?),
        None => None,
    };
    if let Some(n) = name {
        match names::open(n, a.case_insensitive, Kind::Section) {
            Ok(Object::Section(h)) if a.open_if => {
                give(p, out, handle(h.object.clone(), access), a.inherit)?;
                return Ok(OBJECT_NAME_EXISTS);
            }
            Ok(_) => return Err(OBJECT_NAME_COLLISION),
            Err(OBJECT_NAME_NOT_FOUND) => {}
            Err(e) => return Err(e),
        }
    }
    let data = if file == 0 {
        // Memory ("backed by the page file").
        if attrs & SEC_LARGE_PAGES != 0 || size == 0 {
            return Err(INVALID_PARAMETER);
        }
        if size > USER_LIMIT {
            return Err(SECTION_TOO_BIG);
        }
        DataSection::memory_cached(size, protect, reserve, cache)?
    } else {
        let Object::File(file) = object(p, file)? else { return Err(OBJECT_TYPE_MISMATCH) };
        if file.dir {
            return Err(INVALID_FILE_FOR_SECTION);
        }
        // The handle must allow what the section's views may do.
        let rights = file.access.load(core::sync::atomic::Ordering::Acquire);
        let mut need = fs::READ_DATA;
        if data_part(protect) == prot::READWRITE {
            need |= fs::WRITE_DATA;
        }
        if executable(protect) {
            need |= fs::EXECUTE;
        }
        if rights & need != need {
            return Err(ACCESS_DENIED);
        }
        // Size 0: the file's length (read with the section's lock held).
        DataSection::of_file(&file, size, protect)?
    };
    let object = Arc::new(SectionObject::Data(data));
    let (o, existed) = match name {
        None => (handle(object, access), false),
        Some(n) => names::create(n, a.case_insensitive, a.open_if, Kind::Section, || handle(object, access))?,
    };
    // A section another thread created meanwhile: a handle with our access.
    let o = match o {
        Object::Section(h) if existed => handle(h.object.clone(), access),
        o => o,
    };
    give(p, out, o, a.inherit)?;
    Ok(if existed { OBJECT_NAME_EXISTS } else { SUCCESS })
}

/// NtOpenSection(out, access, attributes): a named section, or a system
/// DLL's image as `\KnownDlls\<name>`.
pub fn open_section(f: &crate::arch::idt::InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (out, access, oa) = (arg(f, 0)?, arg(f, 1)? as u32, arg(f, 2)?);
    write::<u64>(out, 0)?;
    let a = attributes(oa)?;
    let name = a.name.ok_or(OBJECT_NAME_INVALID)?;
    let access = map_access(access);
    if let Some(dll) = name.strip_prefix("\\KnownDlls\\") {
        let image = image::known_dll(dll)?;
        give(p, out, handle(Arc::new(SectionObject::Image(image)), access), a.inherit)?;
        return Ok(SUCCESS);
    }
    let Object::Section(h) = names::open(names::parse(&name)?, a.case_insensitive, Kind::Section)? else { return Err(OBJECT_TYPE_MISMATCH) };
    give(p, out, handle(h.object.clone(), access), a.inherit)?;
    Ok(SUCCESS)
}

/// A new handle to the section of `h` with `access` (NtDuplicateObject
/// without DUPLICATE_SAME_ACCESS).
pub fn with_access(h: &SectionHandle, access: u32) -> Object {
    handle(h.object.clone(), map_access(access))
}

/// NtMapViewOfSection(section, process, base* (in/out), zero bits, commit
/// size, offset* or 0, view size* (in/out), inherit disposition,
/// allocation type, protection).
pub fn map_view(f: &crate::arch::idt::InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (section, process, base_ptr, size_ptr) = (arg(f, 0)?, arg(f, 1)?, arg(f, 2)?, arg(f, 6)?);
    own_process(p, process)?;
    let Object::Section(h) = object(p, section)? else { return Err(OBJECT_TYPE_MISMATCH) };
    let want = read::<u64>(base_ptr)?;
    let size = read::<u64>(size_ptr)?;
    match &*h.object {
        SectionObject::Image(image) => map_image(p, image, want, base_ptr, size_ptr),
        SectionObject::Data(d) => {
            let (zero_bits, commit, offset_ptr) = (arg(f, 3)?, arg(f, 4)?, arg(f, 5)?);
            let (inherit, alloc_type, protect) = (arg(f, 7)? as u32, arg(f, 8)? as u32, arg(f, 9)? as u32);
            if zero_bits > 53 || !matches!(inherit, 1 | 2) || alloc_type & !(MEM_TOP_DOWN | MEM_RESERVE | MEM_LARGE_PAGES) != 0 {
                return Err(INVALID_PARAMETER);
            }
            // A view may also have no access at all (MapViewOfFile with an
            // access of 0); a section may not.
            let asked = protect;
            let (protect, _) = split(asked).filter(|&(p, _)| valid(p) || p == prot::NOACCESS).ok_or(INVALID_PAGE_PROTECTION)?;
            // The handle's access first, then the section's protection.
            let mut need = if data_part(protect) == prot::READWRITE { SECTION_MAP_WRITE } else { SECTION_MAP_READ };
            if executable(protect) {
                need |= SECTION_MAP_EXECUTE;
            }
            let mut granted = h.access;
            if granted & SECTION_MAP_EXECUTE_EXPLICIT != 0 {
                granted |= SECTION_MAP_EXECUTE;
            }
            if granted & need != need {
                return Err(ACCESS_DENIED);
            }
            if (executable(protect) && !executable(d.prot)) || (data_part(protect) == prot::READWRITE && data_part(d.prot) != prot::READWRITE) {
                return Err(SECTION_PROTECTION);
            }
            let offset = if offset_ptr == 0 { 0 } else { u64::try_from(read::<i64>(offset_ptr)?).map_err(|_| INVALID_VIEW_SIZE)? };
            if offset % GRANULARITY != 0 || want % GRANULARITY != 0 {
                return Err(MAPPED_ALIGNMENT);
            }
            if offset >= d.size {
                return Err(INVALID_VIEW_SIZE);
            }
            let len = if size == 0 { d.size - offset } else { size };
            if offset.checked_add(len).is_none_or(|e| e > d.size) {
                return Err(INVALID_VIEW_SIZE);
            }
            let (first, pages) = (offset / PAGE_SIZE, len.div_ceil(PAGE_SIZE));
            // SEC_RESERVE: the commit size is committed now.
            if commit != 0 {
                d.segment.commit(first, first + commit.min(len).div_ceil(PAGE_SIZE))?;
            }
            let view = Arc::new(View { section: d.clone(), first, prot: asked });
            let base = p.aspace.map_view(view, (want != 0).then_some(want), pages)?;
            let undo = |e| {
                drop(p.aspace.unmap_view(base));
                e
            };
            write(base_ptr, base).map_err(undo)?;
            write(size_ptr, pages * PAGE_SIZE).map_err(undo)?;
            Ok(SUCCESS)
        }
    }
}

fn map_image(p: &Arc<Process>, image: &Arc<Image>, want: u64, base_ptr: u64, size_ptr: u64) -> SysResult {
    let mapped = if want == 0 || want == image.base {
        match p.aspace.map_image(image) {
            Ok(()) => Some(image.clone()),
            Err(CONFLICTING_ADDRESSES) if want == 0 => None,
            Err(e) => return Err(e),
        }
    } else {
        None
    };
    let mapped = match mapped {
        Some(i) => i,
        None => {
            // The range is taken (or another base was asked for): lay the
            // image out again, relocated, where there is room.
            let mut tries = 0;
            loop {
                let base = if want != 0 { want } else { p.aspace.free_range(image.size).ok_or(NO_MEMORY)? };
                let moved = relocated(image, base)?;
                match p.aspace.map_image(&moved) {
                    Ok(()) => break moved,
                    Err(CONFLICTING_ADDRESSES) if want == 0 && tries < 4 => tries += 1,
                    Err(e) => return Err(e),
                }
            }
        }
    };
    let undo = |e| {
        drop(p.aspace.unmap_view(mapped.base));
        e
    };
    write(base_ptr, mapped.base).map_err(undo)?;
    write(size_ptr, mapped.size).map_err(undo)?;
    Ok(if mapped.base == mapped.preferred { SUCCESS } else { IMAGE_NOT_AT_BASE })
}

/// `image` laid out again at `base`.
fn relocated(image: &Arc<Image>, base: u64) -> Result<Arc<Image>, NtStatus> {
    match image.file() {
        Some(file) => image::from_file(&file, &image.name, Some(base)),
        None => image::initrd_image(&image.name, Some(base)),
    }
}

/// NtUnmapViewOfSection(process, any address in the view). What a view of
/// a file wrote goes back to the file.
pub fn unmap_view(f: &crate::arch::idt::InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (process, base) = (arg(f, 0)?, arg(f, 1)?);
    own_process(p, process)?;
    if let Some((view, pages)) = p.aspace.unmap_view(base)? {
        if let Err(e) = view.section.segment.write_back(view.first, view.first + pages) {
            kprintln!("section: writing back an unmapped view: {}", crate::ntstatus::name(e));
        }
    }
    Ok(SUCCESS)
}

/// NtFlushVirtualMemory(process, base* (in/out), size* (in/out),
/// IO_STATUS_BLOCK*): writes what views of a file wrote in the range back
/// to the file. The range must lie in one view (STATUS_NOT_MAPPED_VIEW).
pub fn flush_virtual_memory(f: &crate::arch::idt::InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (process, base_ptr, size_ptr, iosb) = (arg(f, 0)?, arg(f, 1)?, arg(f, 2)?, arg(f, 3)?);
    own_process(p, process)?;
    let base = read::<u64>(base_ptr)?;
    let size = read::<u64>(size_ptr)?;
    // The status block must be writable before anything is done.
    super::file::io_status(iosb, SUCCESS, 0)?;
    let start = base & !(PAGE_SIZE - 1);
    let (status, flushed) = match p.aspace.view_range(base, size)? {
        Some((view, from, to)) => (view.section.segment.write_back(from, to).err().unwrap_or(SUCCESS), (to - from) * PAGE_SIZE),
        None => (SUCCESS, size.next_multiple_of(PAGE_SIZE)),
    };
    write(base_ptr, start)?;
    write(size_ptr, flushed)?;
    super::file::io_status(iosb, status, 0)?;
    if status < 0 { Err(status) } else { Ok(SUCCESS) }
}
