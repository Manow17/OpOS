//! K32GetMappedFileName: the file that memory of a process shows, as the
//! kernel names it (`\Device\HarddiskVolume1\…`).
//!
//! Measured on Windows 11 (k32map.c): a buffer too short takes what fits, its
//! length is returned and the last error is ERROR_INSUFFICIENT_BUFFER; the
//! NUL then takes the last unit's place, which counts.

use crate::error::{SetLastError, fail, refuse};
use crate::nls::to_ansi;
use crate::nt;
use crate::out::ERROR_INSUFFICIENT_BUFFER;
use alloc::vec::Vec;
use opos_winabi::sys::MEMORY_FILE_PATH;

/// A path has at most this many units (a UNICODE_STRING's length is 16 bits
/// of bytes).
const LONGEST: usize = 0x8000;
/// The UNICODE_STRING before the text.
const HEADER: usize = 16;

/// The name, or None with the last error set.
fn name_at(process: usize, address: usize) -> Option<Vec<u16>> {
    let mut b: Vec<u64> = alloc::vec![0; (HEADER + LONGEST * 2) / 8];
    let mut size = 0;
    // SAFETY: a buffer of that size; the kernel checks the handle.
    let s = unsafe { nt::NtQueryVirtualMemory(process, address, MEMORY_FILE_PATH as u32, b.as_mut_ptr().cast(), b.len() * 8, &mut size) };
    if s < 0 {
        fail(s);
        return None;
    }
    let bytes = (b[0] & 0xFFFF) as usize;
    let units = b[HEADER / 8..].iter().flat_map(|&four| [0, 16, 32, 48].map(|shift| (four >> shift) as u16));
    Some(units.take(bytes / 2).collect())
}

/// # Safety
/// `out` has `size` units.
unsafe fn give<T: Copy + Default>(name: &[T], out: *mut T, size: u32) -> u32 {
    let size = size as usize;
    if size == 0 {
        return refuse(ERROR_INSUFFICIENT_BUFFER) as u32;
    }
    let n = name.len().min(size - 1);
    // SAFETY: `n` units and the NUL fit.
    unsafe {
        core::ptr::copy_nonoverlapping(name.as_ptr(), out, n);
        out.add(n).write(T::default());
    }
    if n == name.len() {
        return n as u32;
    }
    SetLastError(ERROR_INSUFFICIENT_BUFFER);
    size as u32
}

/// # Safety
/// `out` has `size` units.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn K32GetMappedFileNameW(process: usize, address: usize, out: *mut u16, size: u32) -> u32 {
    // SAFETY: the caller's contract.
    name_at(process, address).map_or(0, |name| unsafe { give(&name, out, size) })
}

/// # Safety
/// `out` has `size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn K32GetMappedFileNameA(process: usize, address: usize, out: *mut u8, size: u32) -> u32 {
    // SAFETY: the caller's contract.
    name_at(process, address).map_or(0, |name| unsafe { give(&to_ansi(&name), out, size) })
}
