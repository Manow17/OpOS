//! File mappings: shared memory and files mapped into memory, on the NT
//! section services.
//!
//! `CreateFileMapping` with `INVALID_HANDLE_VALUE` makes a section of
//! memory (SEC_COMMIT unless SEC_RESERVE is asked for), with a file handle
//! one of the file's pages. Names live in `\BaseNamedObjects` with the
//! events and mutexes: an existing mapping of the name is opened (the last
//! error is then ERROR_ALREADY_EXISTS, and it keeps its size), a name used
//! by another kind of object fails with ERROR_INVALID_HANDLE. The handle
//! gets the access the protection needs, as on Windows, so a read-only
//! mapping cannot give a writable view.

use crate::error::{ERROR_INVALID_HANDLE, ERROR_INVALID_PARAMETER, SetLastError, fail};
use crate::file::{SecurityAttributes, ansi_arg, wide_z};
use crate::nt;
use crate::objects::{created, inherits, with_attributes};

const INVALID_HANDLE_VALUE: usize = usize::MAX;
const CURRENT_PROCESS: usize = usize::MAX;
const OBJ_OPENIF: u32 = 0x80;

const SECTION_QUERY: u32 = 0x1;
const SECTION_MAP_WRITE: u32 = 0x2;
const SECTION_MAP_READ: u32 = 0x4;
const SECTION_MAP_EXECUTE: u32 = 0x8;
const STANDARD_RIGHTS_REQUIRED: u32 = 0xF_0000;

const FILE_MAP_COPY: u32 = 0x1;
const FILE_MAP_WRITE: u32 = 0x2;
const FILE_MAP_READ: u32 = 0x4;
const FILE_MAP_EXECUTE: u32 = 0x20;
const FILE_MAP_LARGE_PAGES: u32 = 0x2000_0000;

const PAGE_NOACCESS: u32 = 0x01;
const PAGE_READONLY: u32 = 0x02;
const PAGE_READWRITE: u32 = 0x04;
const PAGE_WRITECOPY: u32 = 0x08;
const PAGE_EXECUTE: u32 = 0x10;
const PAGE_EXECUTE_READ: u32 = 0x20;
const PAGE_EXECUTE_READWRITE: u32 = 0x40;
const PAGE_EXECUTE_WRITECOPY: u32 = 0x80;

/// The SEC_* bits of CreateFileMapping's protection argument.
const SEC_MASK: u32 = 0xFFF0_0000;
const SEC_IMAGE: u32 = 0x0100_0000;
const SEC_RESERVE: u32 = 0x0400_0000;
const SEC_COMMIT: u32 = 0x0800_0000;
const MEM_LARGE_PAGES: u32 = 0x2000_0000;
const VIEW_SHARE: u32 = 1;

fn create(file: usize, sa: *const SecurityAttributes, protect: u32, high: u32, low: u32, name: &[u16]) -> usize {
    let page = protect & !SEC_MASK;
    let mut sec = protect & SEC_MASK;
    if sec & (SEC_COMMIT | SEC_RESERVE | SEC_IMAGE) == 0 {
        sec |= SEC_COMMIT;
    }
    // The access the mapping's protection lets views use.
    let mut access = STANDARD_RIGHTS_REQUIRED | SECTION_QUERY | SECTION_MAP_READ;
    if matches!(page, PAGE_READWRITE | PAGE_EXECUTE_READWRITE) {
        access |= SECTION_MAP_WRITE;
    }
    if matches!(page, PAGE_EXECUTE_READ | PAGE_EXECUTE_READWRITE | PAGE_EXECUTE_WRITECOPY) {
        access |= SECTION_MAP_EXECUTE;
    }
    let size = (u64::from(high) << 32 | u64::from(low)) as i64;
    let size_ptr = if size == 0 { core::ptr::null() } else { &raw const size };
    let file = if file == INVALID_HANDLE_VALUE { 0 } else { file };
    let mut h = 0;
    // SAFETY: valid out pointer, attributes and size.
    let s = with_attributes(name, inherits(sa), OBJ_OPENIF, |oa| unsafe { nt::NtCreateSection(&mut h, access, oa, size_ptr, page, sec, file) });
    created(s, h)
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateFileMappingW(file: usize, sa: *const SecurityAttributes, protect: u32, high: u32, low: u32, name: *const u16) -> usize {
    create(file, sa, protect, high, low, wide_z(name))
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateFileMappingA(file: usize, sa: *const SecurityAttributes, protect: u32, high: u32, low: u32, name: *const u8) -> usize {
    create(file, sa, protect, high, low, &ansi_arg(name))
}

/// The preferred NUMA node means nothing with one node.
#[unsafe(no_mangle)]
pub extern "system" fn CreateFileMappingNumaW(file: usize, sa: *const SecurityAttributes, protect: u32, high: u32, low: u32, name: *const u16, _node: u32) -> usize {
    create(file, sa, protect, high, low, wide_z(name))
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateFileMappingNumaA(file: usize, sa: *const SecurityAttributes, protect: u32, high: u32, low: u32, name: *const u8, _node: u32) -> usize {
    create(file, sa, protect, high, low, &ansi_arg(name))
}

fn open(access: u32, inherit: i32, name: &[u16]) -> usize {
    // An empty name is `\BaseNamedObjects` itself, which is not a section.
    if name.first().is_none_or(|&c| c == 0) {
        SetLastError(ERROR_INVALID_HANDLE);
        return 0;
    }
    // FILE_MAP_COPY alone (SECTION_QUERY) is a read: copy-on-write views
    // need SECTION_MAP_READ.
    let access = if access == FILE_MAP_COPY { SECTION_MAP_READ } else { access };
    let mut h = 0;
    // SAFETY: valid out pointer and attributes.
    let s = with_attributes(name, inherit != 0, 0, |oa| unsafe { nt::NtOpenSection(&mut h, access, oa) });
    if s < 0 {
        fail(s);
        return 0;
    }
    h
}

#[unsafe(no_mangle)]
pub extern "system" fn OpenFileMappingW(access: u32, inherit: i32, name: *const u16) -> usize {
    if name.is_null() {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    }
    open(access, inherit, wide_z(name))
}

#[unsafe(no_mangle)]
pub extern "system" fn OpenFileMappingA(access: u32, inherit: i32, name: *const u8) -> usize {
    if name.is_null() {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    }
    open(access, inherit, &ansi_arg(name))
}

/// MapViewOfFileEx, with Windows's rules for the access: exactly
/// FILE_MAP_COPY maps a copy-on-write view (FILE_MAP_COPY with other bits
/// does not), FILE_MAP_WRITE (also in FILE_MAP_ALL_ACCESS) a writable one,
/// FILE_MAP_READ a read-only one and none of them a view with no access;
/// FILE_MAP_EXECUTE makes it executable too (alone: PAGE_EXECUTE, which a
/// section without execute refuses).
#[unsafe(no_mangle)]
pub extern "system" fn MapViewOfFileEx(h: usize, access: u32, high: u32, low: u32, size: usize, at: usize) -> usize {
    let exec = access & FILE_MAP_EXECUTE != 0;
    let protect = if access == FILE_MAP_COPY {
        PAGE_WRITECOPY
    } else if access & FILE_MAP_WRITE != 0 {
        if exec { PAGE_EXECUTE_READWRITE } else { PAGE_READWRITE }
    } else if access & FILE_MAP_READ != 0 {
        if exec { PAGE_EXECUTE_READ } else { PAGE_READONLY }
    } else if exec {
        PAGE_EXECUTE
    } else {
        PAGE_NOACCESS
    };
    let offset = (u64::from(high) << 32 | u64::from(low)) as i64;
    let (mut base, mut len) = (at, size);
    let large = if access & FILE_MAP_LARGE_PAGES != 0 { MEM_LARGE_PAGES } else { 0 };
    // SAFETY: valid pointers; our own process.
    let s = unsafe { nt::NtMapViewOfSection(h, CURRENT_PROCESS, &mut base, 0, 0, &offset, &mut len, VIEW_SHARE, large, protect) };
    if s < 0 {
        fail(s);
        return 0;
    }
    base
}

#[unsafe(no_mangle)]
pub extern "system" fn MapViewOfFile(h: usize, access: u32, high: u32, low: u32, size: usize) -> usize {
    MapViewOfFileEx(h, access, high, low, size, 0)
}

#[unsafe(no_mangle)]
pub extern "system" fn MapViewOfFileExNuma(h: usize, access: u32, high: u32, low: u32, size: usize, at: usize, _node: u32) -> usize {
    MapViewOfFileEx(h, access, high, low, size, at)
}

#[unsafe(no_mangle)]
pub extern "system" fn UnmapViewOfFile(base: usize) -> i32 {
    // SAFETY: plain call; our own process.
    let s = unsafe { nt::NtUnmapViewOfSection(CURRENT_PROCESS, base) };
    if s < 0 { fail(s) } else { 1 }
}

#[unsafe(no_mangle)]
pub extern "system" fn UnmapViewOfFileEx(base: usize, _flags: u32) -> i32 {
    UnmapViewOfFile(base)
}

/// FlushViewOfFile: what the views of a file wrote in the range goes to
/// the file (a view of memory has nothing to write).
#[unsafe(no_mangle)]
pub extern "system" fn FlushViewOfFile(base: usize, len: usize) -> i32 {
    let (mut b, mut n) = (base, len);
    let mut iosb = [0usize; 2];
    // SAFETY: valid pointers; our own process.
    let s = unsafe { nt::NtFlushVirtualMemory(CURRENT_PROCESS, &mut b, &mut n, &mut iosb) };
    if s < 0 { fail(s) } else { 1 }
}
