//! Section objects and views: how ntdll's loader maps DLLs.
//!
//! * `NtOpenSection(\KnownDlls\<name>)` gives the image section of a system
//!   DLL from the initrd.
//! * `NtCreateSection(SEC_IMAGE, file)` makes an image section from an open
//!   `.exe`/`.dll` file.
//! * `NtMapViewOfSection` maps an image section into the caller's own
//!   process: at the image's preferred base when that range is free, else
//!   at another free range with the image relocated for it
//!   (STATUS_IMAGE_NOT_AT_BASE). `NtUnmapViewOfSection` removes it.
//!
//! Views go only into the calling process. Sections backed by memory (not
//! images) are not supported yet.

use super::file::{insert_handle, read_unicode};
use super::{SysResult, arg, object, own_process};
use crate::mm::uaccess::{read, write};
use crate::ntstatus::*;
use crate::proc::Process;
use crate::proc::handle::Object;
use crate::proc::image::{self, Image};
use alloc::sync::Arc;

const SEC_IMAGE: u32 = 0x0100_0000;
/// STATUS_IMAGE_NOT_AT_BASE (a success code).
const IMAGE_NOT_AT_BASE: NtStatus = 0x4000_0003;

pub enum Section {
    Image(Arc<Image>),
}

/// The object name of an OBJECT_ATTRIBUTES (required).
fn object_name(oa: u64) -> Result<alloc::string::String, NtStatus> {
    if oa == 0 || read::<u32>(oa)? < 48 {
        return Err(INVALID_PARAMETER);
    }
    let name = read::<u64>(oa + 16)?;
    if name == 0 {
        return Err(OBJECT_NAME_INVALID);
    }
    read_unicode(name)
}

pub fn open_section(f: &crate::arch::idt::InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (out, oa) = (arg(f, 0)?, arg(f, 2)?);
    write::<u64>(out, 0)?;
    let name = object_name(oa)?;
    let dll = name.strip_prefix("\\KnownDlls\\").ok_or(OBJECT_NAME_NOT_FOUND)?;
    let image = image::known_dll(dll)?;
    let h = insert_handle(p, Object::Section(Arc::new(Section::Image(image))))?;
    write(out, h).inspect_err(|_| drop(p.handles.lock().remove(h)))?;
    Ok(SUCCESS)
}

pub fn create_section(f: &crate::arch::idt::InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (out, attrs, file) = (arg(f, 0)?, arg(f, 5)? as u32, arg(f, 6)?);
    write::<u64>(out, 0)?;
    if attrs & SEC_IMAGE == 0 {
        return Err(NOT_SUPPORTED);
    }
    let Object::File(file) = object(p, file)? else { return Err(OBJECT_TYPE_MISMATCH) };
    let path = file.path();
    let image = image::from_file(&file, &path, None)?;
    let h = insert_handle(p, Object::Section(Arc::new(Section::Image(image))))?;
    write(out, h).inspect_err(|_| drop(p.handles.lock().remove(h)))?;
    Ok(SUCCESS)
}

pub fn map_view(f: &crate::arch::idt::InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (section, process, base_ptr, size_ptr) = (arg(f, 0)?, arg(f, 1)?, arg(f, 2)?, arg(f, 6)?);
    own_process(p, process)?;
    let Object::Section(s) = object(p, section)? else { return Err(OBJECT_TYPE_MISMATCH) };
    let want = read::<u64>(base_ptr)?;
    read::<u64>(size_ptr)?;
    let Section::Image(image) = &*s;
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
        let _ = p.aspace.unmap_image(mapped.base);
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

pub fn unmap_view(f: &crate::arch::idt::InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (process, base) = (arg(f, 0)?, arg(f, 1)?);
    own_process(p, process)?;
    p.aspace.unmap_image(base)?;
    Ok(SUCCESS)
}
