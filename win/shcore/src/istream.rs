//! IStream_Read and its relatives: calls of any IStream that take and give
//! whole amounts.

use crate::stream::{Stat, StreamTable};
use crate::sys::give;
use core::ffi::c_void;
use core::ptr::null_mut;
use opos_com::{E_FAIL, Face, S_OK};

const STATFLAG_NONAME: u32 = 1;

/// The table of stream `s`.
///
/// # Safety
/// `s` is an IStream.
unsafe fn table<'a>(s: *mut c_void) -> &'a StreamTable {
    // SAFETY: every interface pointer points to a pointer to its table.
    unsafe { (*s.cast::<Face<StreamTable>>()).table }
}

/// IStream_Read: E_FAIL if there are fewer bytes than asked for.
///
/// # Safety
/// `s` is an IStream; `to` takes `n` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn IStream_Read(s: *mut c_void, to: *mut c_void, n: u32) -> i32 {
    let mut got = 0;
    // SAFETY: the caller's word.
    let r = unsafe { (table(s).read)(s, to, n, &mut got) };
    if r >= 0 && got != n { E_FAIL } else { r.min(S_OK) }
}

/// IStream_Write: E_FAIL if not all bytes were written.
///
/// # Safety
/// `s` is an IStream; `from` has `n` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn IStream_Write(s: *mut c_void, from: *const c_void, n: u32) -> i32 {
    let mut put = 0;
    // SAFETY: the caller's word.
    let r = unsafe { (table(s).write)(s, from, n, &mut put) };
    if r >= 0 && put != n { E_FAIL } else { r.min(S_OK) }
}

/// IStream_Reset: back to the start.
///
/// # Safety
/// `s` is an IStream.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn IStream_Reset(s: *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    unsafe { (table(s).seek)(s, 0, 0, null_mut()) }
}

/// IStream_Size.
///
/// # Safety
/// `s` is an IStream; `size` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn IStream_Size(s: *mut c_void, size: *mut u64) -> i32 {
    let mut stat = Stat::default();
    // SAFETY: the caller's word.
    unsafe {
        let r = (table(s).stat)(s, &mut stat, STATFLAG_NONAME);
        give(size, stat.size);
        r
    }
}

/// IStream_Copy: E_FAIL if fewer than `n` bytes went over.
///
/// # Safety
/// `from` and `to` are IStreams.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn IStream_Copy(from: *mut c_void, to: *mut c_void, n: u32) -> i32 {
    let mut put = 0;
    // SAFETY: the caller's word.
    let r = unsafe { (table(from).copy_to)(from, to, u64::from(n), null_mut(), &mut put) };
    if r >= 0 && put != u64::from(n) { E_FAIL } else { r }
}
