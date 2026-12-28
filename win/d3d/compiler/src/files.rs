//! Blobs from files, and to them.

use crate::blob;
use alloc::ffi::CString;
use alloc::string::String;
use alloc::vec::Vec;
use core::ffi::c_void;
use opos_com::{E_FAIL, E_OUTOFMEMORY};
use opos_d3d_abi::BOOL;
use opos_d3d_abi::d3d9::D3DERR_INVALIDCALL;

const INVALID_HANDLE: usize = usize::MAX;
const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;
const FILE_SHARE_READ: u32 = 1;
const CREATE_NEW: u32 = 1;
const CREATE_ALWAYS: u32 = 2;
const OPEN_EXISTING: u32 = 3;
const FILE_ATTRIBUTE_NORMAL: u32 = 0x80;
/// No more is read or written with one call.
const STEP: usize = 1 << 30;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateFileW(name: *const u16, access: u32, share: u32, security: *const c_void, how: u32, flags: u32, template: usize) -> usize;
    fn GetFileSizeEx(file: usize, size: *mut i64) -> i32;
    fn ReadFile(file: usize, to: *mut u8, size: u32, done: *mut u32, overlapped: *mut c_void) -> i32;
    fn WriteFile(file: usize, from: *const u8, size: u32, done: *mut u32, overlapped: *mut c_void) -> i32;
    fn GetFullPathNameW(name: *const u16, size: u32, to: *mut u16, part: *mut *mut u16) -> u32;
    fn CloseHandle(handle: usize) -> i32;
    fn GetLastError() -> u32;
}

/// An open file.
struct File(usize);

impl Drop for File {
    fn drop(&mut self) {
        // SAFETY: a handle of ours.
        unsafe { CloseHandle(self.0) };
    }
}

/// What went wrong last, as an HRESULT.
fn last() -> i32 {
    // SAFETY: takes nothing.
    match unsafe { GetLastError() } {
        0 => E_FAIL,
        e => (0x8007_0000 | e & 0xffff) as i32,
    }
}

impl File {
    /// `name`: a text that ends in zero.
    unsafe fn open(name: *const u16, access: u32, how: u32) -> Result<File, i32> {
        if name.is_null() {
            return Err(D3DERR_INVALIDCALL);
        }
        // SAFETY: the caller's word.
        match unsafe { CreateFileW(name, access, FILE_SHARE_READ, core::ptr::null(), how, FILE_ATTRIBUTE_NORMAL, 0) } {
            INVALID_HANDLE => Err(last()),
            file => Ok(File(file)),
        }
    }
}

/// A whole file.
///
/// # Safety
/// `name` is null or a text that ends in zero.
pub(crate) unsafe fn read(name: *const u16) -> Result<Vec<u8>, i32> {
    // SAFETY: the caller's word.
    let file = unsafe { File::open(name, GENERIC_READ, OPEN_EXISTING) }?;
    let mut size = 0;
    // SAFETY: a file, and room for its size.
    if unsafe { GetFileSizeEx(file.0, &mut size) } == 0 {
        return Err(last());
    }
    let size = usize::try_from(size).map_err(|_| E_OUTOFMEMORY)?;
    let mut bytes: Vec<u8> = Vec::new();
    bytes.try_reserve_exact(size).map_err(|_| E_OUTOFMEMORY)?;
    bytes.resize(size, 0);
    let mut at = 0;
    while at < size {
        let (rest, mut done) = (&mut bytes[at..], 0);
        // SAFETY: a file, and room for as many bytes.
        if unsafe { ReadFile(file.0, rest.as_mut_ptr(), rest.len().min(STEP) as u32, &mut done, core::ptr::null_mut()) } == 0 {
            return Err(last());
        }
        if done == 0 {
            break; // it became shorter
        }
        at += done as usize;
    }
    bytes.truncate(at);
    Ok(bytes)
}

/// The same, of a name in UTF-8.
pub(crate) fn read_text(name: &str) -> Result<Vec<u8>, i32> {
    // SAFETY: a text with its zero.
    unsafe { read(wide(name).as_ptr()) }
}

fn wide(name: &str) -> Vec<u16> {
    name.encode_utf16().chain([0]).collect()
}

/// A name with its whole path, or as it is where there is none.
pub(crate) fn full(name: &str) -> String {
    const LONGEST: usize = 1 << 15;
    let (name16, mut path) = (wide(name), alloc::vec![0u16; LONGEST]);
    // SAFETY: a text with its zero, and room for as much as is said.
    let size = unsafe { GetFullPathNameW(name16.as_ptr(), LONGEST as u32, path.as_mut_ptr(), core::ptr::null_mut()) } as usize;
    path.get(..size).filter(|p| !p.is_empty()).map_or(name.into(), String::from_utf16_lossy)
}

/// A file's name in UTF-8.
///
/// # Safety
/// It ends in zero.
pub(crate) unsafe fn name(of: *const u16) -> CString {
    // SAFETY: the caller's word.
    let text: Vec<u16> = (0..).map(|n| unsafe { of.add(n).read_unaligned() }).take_while(|&c| c != 0).collect();
    CString::new(String::from_utf16_lossy(&text)).unwrap_or_default()
}

/// D3DReadFileToBlob.
///
/// # Safety
/// `name` is null or a text that ends in zero; `out` is null or can be written.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn D3DReadFileToBlob(name: *const u16, out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    crate::code(unsafe { blob::give(out, || read(name)) })
}

/// D3DWriteBlobToFile: over a file that exists only if the program says so.
///
/// # Safety
/// `from` is null or a blob, `name` null or a text that ends in zero.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn D3DWriteBlobToFile(from: *mut c_void, name: *const u16, over: BOOL) -> i32 {
    // SAFETY: the caller's word.
    crate::code(unsafe { blob::bytes(from).and_then(|bytes| write(bytes, name, over.is())) })
}

unsafe fn write(bytes: &[u8], name: *const u16, over: bool) -> Result<(), i32> {
    // SAFETY: the caller's word.
    let file = unsafe { File::open(name, GENERIC_WRITE, if over { CREATE_ALWAYS } else { CREATE_NEW }) }?;
    let mut rest = bytes;
    while !rest.is_empty() {
        let mut done = 0;
        // SAFETY: a file, and as many bytes.
        if unsafe { WriteFile(file.0, rest.as_ptr(), rest.len().min(STEP) as u32, &mut done, core::ptr::null_mut()) } == 0 {
            return Err(last());
        }
        rest = &rest[done as usize..];
    }
    Ok(())
}
