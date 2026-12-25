//! Whether memory can be used: `IsBadReadPtr` and its kin. Microsoft
//! advises against them, and old programs call them.
//!
//! Windows tries the memory, which also uses up a guard page; here the kernel
//! is asked, and a guard page is left as it is. Measured on Windows 11: no
//! bytes are never bad, a string is good if it ends, or is as long as asked
//! for, before memory that cannot be read.

use crate::remote::{CURRENT_PROCESS, MemoryBasicInformation, VirtualQueryEx};

const MEM_COMMIT: u32 = 0x1000;
const PAGE_NOACCESS: u32 = 0x01;
const PAGE_READONLY: u32 = 0x02;
const PAGE_EXECUTE: u32 = 0x10;
const PAGE_EXECUTE_READ: u32 = 0x20;
const PAGE_ACCESS: u32 = 0xFF;
const PAGE_GUARD: u32 = 0x100;

/// Where the memory at `address` that can be read (or written) ends;
/// `address` itself if it cannot.
fn usable_to(address: usize, write: bool) -> usize {
    let mut m = MemoryBasicInformation::default();
    // SAFETY: `m` is a whole MEMORY_BASIC_INFORMATION.
    let known = unsafe { VirtualQueryEx(CURRENT_PROCESS, address, &mut m, size_of::<MemoryBasicInformation>()) } != 0;
    let bad = match m.protect & PAGE_ACCESS {
        PAGE_NOACCESS | PAGE_EXECUTE => true,
        PAGE_READONLY | PAGE_EXECUTE_READ => write,
        _ => false,
    };
    if !known || m.state != MEM_COMMIT || m.protect & PAGE_GUARD != 0 || bad { address } else { m.base + m.region_size }
}

fn is_bad(address: usize, size: usize, write: bool) -> i32 {
    let Some(end) = address.checked_add(size) else { return 1 };
    let mut at = address;
    while at < end {
        let to = usable_to(at, write);
        if to <= at {
            return 1;
        }
        at = to;
    }
    0
}

/// Whether a string of `size`-byte units has no end within its memory;
/// `is_end` reads the unit at an address.
fn is_bad_string(address: usize, most: usize, size: usize, is_end: impl Fn(usize) -> bool) -> i32 {
    let (mut at, mut end) = (address, address);
    for _ in 0..most {
        while at.wrapping_add(size) > end {
            let to = usable_to(end, false);
            if to <= end {
                return 1;
            }
            end = to;
        }
        if is_end(at) {
            return 0;
        }
        at += size;
    }
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn IsBadReadPtr(address: usize, size: usize) -> i32 {
    is_bad(address, size, false)
}

#[unsafe(no_mangle)]
pub extern "system" fn IsBadHugeReadPtr(address: usize, size: usize) -> i32 {
    is_bad(address, size, false)
}

#[unsafe(no_mangle)]
pub extern "system" fn IsBadWritePtr(address: usize, size: usize) -> i32 {
    is_bad(address, size, true)
}

#[unsafe(no_mangle)]
pub extern "system" fn IsBadHugeWritePtr(address: usize, size: usize) -> i32 {
    is_bad(address, size, true)
}

/// Only whether the code can be read, as Windows documents.
#[unsafe(no_mangle)]
pub extern "system" fn IsBadCodePtr(address: usize) -> i32 {
    is_bad(address, 1, false)
}

#[unsafe(no_mangle)]
pub extern "system" fn IsBadStringPtrA(string: usize, most: usize) -> i32 {
    // SAFETY: only called for memory that can be read.
    is_bad_string(string, most, 1, |at| unsafe { (at as *const u8).read_volatile() } == 0)
}

#[unsafe(no_mangle)]
pub extern "system" fn IsBadStringPtrW(string: usize, most: usize) -> i32 {
    // SAFETY: as above.
    is_bad_string(string, most, 2, |at| unsafe { (at as *const u16).read_unaligned() } == 0)
}
