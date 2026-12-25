//! The memory of a process, one's own or another: allocating, freeing,
//! protecting, asking, reading and writing. The kernel checks the handle's
//! rights, and keeps programs out of the mixer and the window manager.
//!
//! Measured on Windows 11 (k32vm.c): a read that cannot be done whole copies
//! nothing. WriteProcessMemory also writes to code that is not writable (it is
//! made so meanwhile), but not to PAGE_READONLY or PAGE_NOACCESS, and leaves
//! the caller's count alone when it refuses.

use crate::error::{ERROR_INVALID_HANDLE, ERROR_INVALID_PARAMETER, SetLastError, fail};
use crate::nt;

pub const CURRENT_PROCESS: usize = usize::MAX;

const MEM_RELEASE: u32 = 0x8000;
const PAGE_NOACCESS: u32 = 0x01;
const PAGE_READONLY: u32 = 0x02;
const PAGE_EXECUTE: u32 = 0x10;
const PAGE_EXECUTE_READ: u32 = 0x20;
const PAGE_EXECUTE_READWRITE: u32 = 0x40;

const ERROR_ACCESS_DENIED: u32 = 5;
const ERROR_NOACCESS: u32 = 998;

#[unsafe(no_mangle)]
pub extern "system" fn VirtualAllocEx(process: usize, addr: usize, size: usize, kind: u32, protect: u32) -> usize {
    let (mut base, mut len) = (addr, size);
    // SAFETY: valid out pointers; the kernel checks the rest.
    let s = unsafe { nt::NtAllocateVirtualMemory(process, &mut base, 0, &mut len, kind, protect) };
    if s < 0 {
        fail(s);
        return 0;
    }
    base
}

#[unsafe(no_mangle)]
pub extern "system" fn VirtualFreeEx(process: usize, addr: usize, size: usize, kind: u32) -> i32 {
    // Only a whole reservation is released, and that is size 0.
    if kind & MEM_RELEASE != 0 && size != 0 {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let (mut base, mut len) = (addr, size);
    // SAFETY: as above.
    let s = unsafe { nt::NtFreeVirtualMemory(process, &mut base, &mut len, kind) };
    if s < 0 { fail(s) } else { 1 }
}

/// # Safety
/// The memory is the caller's to change; the kernel checks `old`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn VirtualProtectEx(process: usize, addr: usize, size: usize, protect: u32, old: *mut u32) -> i32 {
    let (mut base, mut len) = (addr, size);
    // SAFETY: valid pointers; the kernel checks the caller's `old`.
    let s = unsafe { nt::NtProtectVirtualMemory(process, &mut base, &mut len, protect, old) };
    if s < 0 { fail(s) } else { 1 }
}

/// MEMORY_BASIC_INFORMATION.
#[repr(C)]
#[derive(Default)]
pub struct MemoryBasicInformation {
    pub base: usize,
    pub allocation_base: usize,
    pub allocation_protect: u32,
    pub partition_id: u16,
    pub region_size: usize,
    pub state: u32,
    pub protect: u32,
    pub kind: u32,
}

/// Returns the size written (48), or 0 on failure.
///
/// # Safety
/// `out` has `length` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn VirtualQueryEx(process: usize, addr: usize, out: *mut MemoryBasicInformation, length: usize) -> usize {
    let mut written = 0usize;
    // SAFETY: the caller's buffer of `length` bytes.
    let s = unsafe { nt::NtQueryVirtualMemory(process, addr, 0, out.cast(), length, &mut written) };
    if s < 0 {
        fail(s);
        return 0;
    }
    written
}

/// # Safety
/// `buffer` has room for `size` bytes; `read` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReadProcessMemory(process: usize, base: usize, buffer: *mut u8, size: usize, read: *mut usize) -> i32 {
    let mut n = 0;
    // SAFETY: the kernel checks the addresses.
    let s = unsafe { nt::NtReadVirtualMemory(process, base, buffer, size, &mut n) };
    if !read.is_null() {
        // SAFETY: the caller's contract.
        unsafe { read.write(n) };
    }
    if s < 0 { fail(s) } else { 1 }
}

/// What a write that got nowhere ran into.
enum Obstacle {
    /// Nothing at `base`: what was to be written cannot be read.
    Source,
    /// Code that is not writable: it was written with `f`, whose status this is.
    Code(i32),
    /// Memory that cannot be written, or not changed, for this error.
    Closed(u32),
}

/// Finds out why nothing could be written at `base`, by opening the memory for
/// a moment; code is written to meanwhile.
fn obstacle(process: usize, base: usize, size: usize, f: impl FnOnce() -> i32) -> Obstacle {
    let (mut at, mut len, mut old, mut unused) = (base, size, 0, 0);
    // SAFETY: valid out pointers; the protection is put back below.
    let s = unsafe { nt::NtProtectVirtualMemory(process, &mut at, &mut len, PAGE_EXECUTE_READWRITE, &mut old) };
    if s < 0 {
        let e = opos_rtl::error::from_status(s);
        return Obstacle::Closed(if e == ERROR_ACCESS_DENIED { e } else { ERROR_NOACCESS });
    }
    let found = match old {
        PAGE_EXECUTE | PAGE_EXECUTE_READ => Obstacle::Code(f()),
        PAGE_NOACCESS | PAGE_READONLY => Obstacle::Closed(ERROR_NOACCESS),
        _ => Obstacle::Source,
    };
    // SAFETY: as above.
    unsafe {
        nt::NtProtectVirtualMemory(process, &mut at, &mut len, old, &mut unused);
        nt::NtFlushInstructionCache(process, base, size);
    }
    found
}

/// # Safety
/// `buffer` has `size` bytes; `written` is null or writable; the memory is the
/// caller's to change.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WriteProcessMemory(process: usize, base: usize, buffer: *const u8, size: usize, written: *mut usize) -> i32 {
    let mut n = 0;
    // SAFETY: the kernel checks the addresses.
    let mut write = || unsafe {
        let s = nt::NtWriteVirtualMemory(process, base, buffer, size, &mut n);
        (s, n)
    };
    let (mut s, done) = write();
    if s < 0 && done == 0 && opos_rtl::error::from_status(s) != ERROR_INVALID_HANDLE {
        match obstacle(process, base, size, || write().0) {
            Obstacle::Source => {}
            Obstacle::Code(again) => s = again,
            Obstacle::Closed(e) => {
                if e == ERROR_ACCESS_DENIED && !written.is_null() {
                    // SAFETY: the caller's contract.
                    unsafe { written.write(0) };
                }
                SetLastError(e);
                return 0;
            }
        }
    }
    if !written.is_null() {
        // SAFETY: the caller's contract.
        unsafe { written.write(n) };
    }
    if s < 0 { fail(s) } else { 1 }
}
