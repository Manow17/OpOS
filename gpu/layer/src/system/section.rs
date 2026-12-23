//! Memory as the kernel gives it: a section, seen through a view.

use opos_gputypes::{Error, Memory};

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtDuplicateObject(from: usize, handle: usize, to: usize, out: *mut usize, access: u32, attributes: u32, options: u32) -> i32;
    fn NtMapViewOfSection(section: usize, process: usize, base: *mut *mut u8, zero_bits: usize, commit: usize, offset: *const i64, size: *mut usize, inherit: u32, kind: u32, protect: u32) -> i32;
    fn NtUnmapViewOfSection(process: usize, base: *mut u8) -> i32;
    fn NtClose(h: usize) -> i32;
}

const THIS_PROCESS: usize = usize::MAX;

/// The layer's error for an NTSTATUS.
fn error(status: i32) -> Error {
    match status as u32 {
        0xC000_02B6 => Error::Lost,        // STATUS_DEVICE_REMOVED
        0xC000_00BB => Error::Unsupported, // STATUS_NOT_SUPPORTED
        // NO_MEMORY, SECTION_TOO_BIG, INSUFFICIENT_RESOURCES, COMMITMENT_LIMIT
        0xC000_0017 | 0xC000_0040 | 0xC000_009A | 0xC000_012D => Error::NoMemory,
        _ => Error::Os(status),
    }
}

pub fn check(status: i32) -> Result<i32, Error> {
    if status < 0 { Err(error(status)) } else { Ok(status) }
}

/// A handle of ours, closed when it goes.
pub struct Handle(pub usize);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: ours, and closed only here.
        unsafe { NtClose(self.0) };
    }
}

/// Maps `size` bytes of a section whose handle is ours.
pub fn map(section: Handle, size: u64, write: bool) -> Result<Memory, Error> {
    let (mut base, mut bytes) = (core::ptr::null_mut(), size as usize);
    let protect = if write { 4 } else { 2 }; // PAGE_READWRITE, PAGE_READONLY
    // SAFETY: a new view at an address the kernel chooses (ViewUnmap).
    check(unsafe { NtMapViewOfSection(section.0, THIS_PROCESS, &mut base, 0, 0, core::ptr::null(), &mut bytes, 2, 0, protect) })?;
    let handle = section.0 as u64;
    core::mem::forget(section); // `free` closes it
    Ok(Memory { handle, size: bytes as u64, cpu: base, address: 0, owner: None })
}

/// Maps a section whose handle stays the caller's.
pub fn import(section: u64, size: u64, write: bool) -> Result<Memory, Error> {
    const DUPLICATE_SAME_ACCESS: u32 = 2;
    let mut own = 0;
    // SAFETY: a plain call; `own` is ours if it succeeds.
    check(unsafe { NtDuplicateObject(THIS_PROCESS, section as usize, THIS_PROCESS, &mut own, 0, 0, DUPLICATE_SAME_ACCESS) })?;
    map(Handle(own), size, write)
}

/// Undoes [`map`].
pub fn free(memory: &Memory) {
    // SAFETY: the view and the handle `map` made, which nobody uses any more.
    unsafe {
        NtUnmapViewOfSection(THIS_PROCESS, memory.cpu);
        NtClose(memory.handle as usize);
    }
}
