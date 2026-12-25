//! The memory that answers come in: NetApiBuffer and its kin, on LocalAlloc.

use crate::{ERROR_INVALID_PARAMETER, ERROR_NOT_ENOUGH_MEMORY, NERR_SUCCESS};
use opos_shelltext::put;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn LocalAlloc(flags: u32, size: usize) -> *mut u8;
    fn LocalReAlloc(p: *mut u8, size: usize, flags: u32) -> *mut u8;
    fn LocalSize(p: *mut u8) -> usize;
    fn LocalFree(p: *mut u8) -> *mut u8;
}

const LMEM_MOVEABLE: u32 = 2;
const LMEM_ZEROINIT: u32 = 0x40;

/// Gives a structure with its strings behind it in one block. `make` is
/// told where each string will lie.
///
/// # Safety
/// `out` takes a pointer.
pub unsafe fn give<T, const N: usize>(out: *mut *mut u8, strings: [&[u16]; N], make: impl FnOnce([*const u16; N]) -> T) -> u32 {
    let units: usize = strings.iter().map(|s| s.len() + 1).sum();
    // SAFETY: a plain call.
    let block = unsafe { LocalAlloc(LMEM_ZEROINIT, size_of::<T>() + 2 * units) };
    if block.is_null() {
        return ERROR_NOT_ENOUGH_MEMORY;
    }
    // SAFETY: the block holds the structure and, after it, every string with
    // its NUL; LocalAlloc aligns to 16 bytes. The caller's place.
    unsafe {
        let mut next = block.cast::<T>().add(1).cast::<u16>();
        let places = strings.map(|s| {
            let at = next;
            put(at, s);
            next = at.add(s.len() + 1);
            at.cast_const()
        });
        block.cast::<T>().write(make(places));
        out.write(block);
    }
    NERR_SUCCESS
}

/// # Safety
/// `out` is null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NetApiBufferAllocate(size: u32, out: *mut *mut u8) -> u32 {
    if out.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    // SAFETY: a plain call; the caller's place.
    unsafe {
        let block = LocalAlloc(LMEM_ZEROINIT, size as usize);
        out.write(block);
        if block.is_null() { ERROR_NOT_ENOUGH_MEMORY } else { NERR_SUCCESS }
    }
}

/// # Safety
/// `p` is null or a block of this DLL, `out` null or a place for a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NetApiBufferReallocate(p: *mut u8, size: u32, out: *mut *mut u8) -> u32 {
    if p.is_null() {
        // SAFETY: the caller's word.
        return unsafe { NetApiBufferAllocate(size, out) };
    }
    if out.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    // SAFETY: the caller's block and place.
    unsafe {
        let block = LocalReAlloc(p, size as usize, LMEM_MOVEABLE | LMEM_ZEROINIT);
        if block.is_null() {
            return ERROR_NOT_ENOUGH_MEMORY;
        }
        out.write(block);
    }
    NERR_SUCCESS
}

/// # Safety
/// `p` is null or a block of this DLL, `size` null or a place for a number.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NetApiBufferSize(p: *mut u8, size: *mut u32) -> u32 {
    if p.is_null() || size.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    // SAFETY: the caller's block and place.
    unsafe { size.write(LocalSize(p) as u32) };
    NERR_SUCCESS
}

/// # Safety
/// `p` is null or a block of this DLL.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NetApiBufferFree(p: *mut u8) -> u32 {
    // SAFETY: the caller's word.
    unsafe { LocalFree(p) };
    NERR_SUCCESS
}

/// # Safety
/// `p` is null or a block that DsRoleGetPrimaryDomainInformation gave.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DsRoleFreeMemory(p: *mut u8) {
    // SAFETY: the caller's word.
    unsafe { LocalFree(p) };
}

/// # Safety
/// `p` is null: NetGetAadJoinInformation gives nothing else.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NetFreeAadJoinInformation(p: *mut u8) {
    // SAFETY: the caller's word.
    unsafe { LocalFree(p) };
}
