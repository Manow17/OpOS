//! What propsys calls in other DLLs, its errors, strings for the caller.

use crate::value::PropVariant;
use core::ffi::c_void;
use opos_com::{E_OUTOFMEMORY, Guid, S_OK};
use opos_shelltext::put;

/// The value's type has no such conversion.
pub const TYPE_E_TYPEMISMATCH: i32 = 0x8002_8CA0_u32 as i32;
pub const TYPE_E_ELEMENTNOTFOUND: i32 = 0x8002_802B_u32 as i32;
pub const DISP_E_OVERFLOW: i32 = 0x8002_000A_u32 as i32;
/// HRESULTs of ERROR_ARITHMETIC_OVERFLOW and ERROR_INSUFFICIENT_BUFFER.
pub const E_ARITHMETIC_OVERFLOW: i32 = 0x8007_0216_u32 as i32;
pub const E_INSUFFICIENT_BUFFER: i32 = 0x8007_007A_u32 as i32;

pub const LOCALE_USER_DEFAULT: u32 = 0x400;

/// SYSTEMTIME: year, month, day of the week, day, hour, minute, second,
/// milliseconds.
pub type SystemTime = [u16; 8];

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn FileTimeToSystemTime(time: *const u64, to: *mut SystemTime) -> i32;
}

#[link(name = "ole32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn PropVariantCopy(to: *mut PropVariant, from: *const PropVariant) -> i32;
    pub fn PropVariantClear(v: *mut PropVariant) -> i32;
    pub fn StringFromGUID2(id: *const Guid, to: *mut u16, room: i32) -> i32;
    pub fn IIDFromString(text: *const u16, to: *mut Guid) -> i32;
    pub fn CoGetApartmentType(kind: *mut i32, qualifier: *mut i32) -> i32;
}

#[link(name = "oleaut32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn SysAllocStringLen(text: *const u16, units: u32) -> *mut u16;
    pub fn SysFreeString(text: *mut u16);
    pub fn VariantTimeToSystemTime(date: f64, to: *mut SystemTime) -> i32;
    pub fn VarI8FromR8(v: f64, to: *mut i64) -> i32;
    pub fn VarUI8FromR8(v: f64, to: *mut u64) -> i32;
    pub fn VarBstrFromR8(v: f64, locale: u32, flags: u32, to: *mut *mut u16) -> i32;
    pub fn VarR8FromStr(text: *const u16, locale: u32, flags: u32, to: *mut f64) -> i32;
    pub fn VarBoolFromStr(text: *const u16, locale: u32, flags: u32, to: *mut i16) -> i32;
    pub fn SafeArrayCreateVector(kind: u16, first: i32, count: u32) -> *mut c_void;
    pub fn SafeArrayAccessData(array: *mut c_void, to: *mut *mut u8) -> i32;
    pub fn SafeArrayUnaccessData(array: *mut c_void) -> i32;
}

/// An error, or nothing for a success.
pub fn check(status: i32) -> Result<(), i32> {
    if status < 0 { Err(status) } else { Ok(()) }
}

/// The result of a call to the program.
pub fn told(r: Result<(), i32>) -> i32 {
    r.err().unwrap_or(S_OK)
}

/// A copy of `bytes` in COM's task memory.
pub fn task_copy(bytes: &[u8]) -> Result<*mut c_void, i32> {
    let block = opos_com::alloc(bytes.len());
    if block.is_null() {
        return Err(E_OUTOFMEMORY);
    }
    // SAFETY: a new block of that size.
    unsafe { core::ptr::copy_nonoverlapping(bytes.as_ptr(), block.cast(), bytes.len()) };
    Ok(block)
}

/// A string with its NUL in COM's task memory.
pub fn task_string(text: &[u16]) -> Result<*mut u16, i32> {
    let block = opos_com::alloc(2 * (text.len() + 1)).cast::<u16>();
    if block.is_null() {
        return Err(E_OUTOFMEMORY);
    }
    // SAFETY: a new block for the text and its NUL.
    unsafe { put(block, text) };
    Ok(block)
}

/// A new BSTR.
pub fn bstr(text: &[u16]) -> Result<*mut u16, i32> {
    // SAFETY: the text's units.
    let new = unsafe { SysAllocStringLen(text.as_ptr(), text.len() as u32) };
    if new.is_null() { Err(E_OUTOFMEMORY) } else { Ok(new) }
}
