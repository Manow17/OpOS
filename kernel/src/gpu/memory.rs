//! GPU memory: sections whose pages never move, and GPU addresses.

use crate::mm::aspace::prot;
use crate::mm::section::{DataSection, Pages};
use crate::ntstatus::*;
use crate::proc::Process;
use crate::proc::handle::Object;
use crate::syscall::section::SectionObject;
use alloc::sync::Arc;

const SECTION_MAP_WRITE: u32 = 0x2;
const SECTION_MAP_READ: u32 = 0x4;

/// The section made by MEMORY behind a handle of `process`, with its frames,
/// for a device to read and, if asked, to `write`.
pub fn memory_of(process: &Process, handle: u64, write: bool) -> Result<(Arc<DataSection>, Arc<[u64]>), NtStatus> {
    let Object::Section(s) = process.handles.lock().get(handle).ok_or(INVALID_HANDLE)? else {
        return Err(OBJECT_TYPE_MISMATCH);
    };
    let need = SECTION_MAP_READ | if write { SECTION_MAP_WRITE } else { 0 };
    if s.access & need != need {
        return Err(ACCESS_DENIED);
    }
    let SectionObject::Data(d) = &s.object.as_ref() else { return Err(INVALID_PARAMETER) };
    let (Pages::Resident(frames) | Pages::Screen(frames)) = &d.pages else { return Err(INVALID_PARAMETER) };
    if write && d.prot != prot::READWRITE {
        return Err(ACCESS_DENIED);
    }
    Ok((d.clone(), frames.clone()))
}
