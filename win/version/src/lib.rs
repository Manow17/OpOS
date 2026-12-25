//! OpOS's version.dll: version resources. GetFileVersionInfoSize and
//! GetFileVersionInfo read a file's RT_VERSION resource (number 1) through
//! LoadLibraryEx's data-file loads and FindResource; VerQueryValue finds a
//! value in the copy. The layout of the copy and the rules of the lookup
//! are in `opos_rtl::verinfo`.
//!
//! Errors are those Windows gives: a file that is not there keeps
//! ERROR_FILE_NOT_FOUND (or _PATH_NOT_FOUND); a file that is no image has
//! no resource data (ERROR_RESOURCE_DATA_NOT_FOUND); an image without a
//! version resource gives ERROR_RESOURCE_TYPE_NOT_FOUND, as does a value
//! VerQueryValue does not find. Success sets the last error to 0. The Ex
//! forms take any flags: there are no .mui files to choose from.
//!
//! The system's own files have no such resource; [`system`] makes one.

#![no_std]

extern crate alloc;

mod system;

use alloc::vec::Vec;
use core::arch::asm;
use opos_dllmem as _;
use opos_dllrt as _;
use opos_rtl::verinfo::{self, FillError};
use opos_winabi::{peb as P, teb as T};

const ERROR_FILE_NOT_FOUND: u32 = 2;
const ERROR_PATH_NOT_FOUND: u32 = 3;
const ERROR_INVALID_DATA: u32 = 13;
const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
const ERROR_RESOURCE_DATA_NOT_FOUND: u32 = 1812;
const ERROR_RESOURCE_TYPE_NOT_FOUND: u32 = 1813;
const LOAD_LIBRARY_AS_DATAFILE: u32 = 0x2;
const RT_VERSION: usize = 16;
const VS_VERSION_INFO: usize = 1;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn LoadLibraryExW(name: *const u16, file: usize, flags: u32) -> usize;
    fn FreeLibrary(module: usize) -> i32;
    fn FindResourceW(module: usize, name: usize, ty: usize) -> usize;
    fn LoadResource(module: usize, entry: usize) -> usize;
    fn SizeofResource(module: usize, entry: usize) -> u32;
    fn CloseHandle(h: usize) -> i32;
    fn SearchPathW(dirs: *const u16, name: *const u16, extension: *const u16, size: u32, out: *mut u16, part: *mut *mut u16) -> u32;
    fn GetLastError() -> u32;
    fn SetLastError(e: u32);
}

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn RtlAllocateHeap(heap: usize, flags: u32, size: usize) -> *mut u8;
    fn RtlFreeHeap(heap: usize, flags: u32, p: *mut u8) -> u8;
}

fn process_heap() -> usize {
    let teb: *const u8;
    // SAFETY: GS points at the TEB in user mode; the PEB pointer and the
    // process heap are fields there.
    unsafe {
        asm!("mov {}, gs:[0x30]", out(reg) teb, options(nostack, readonly, preserves_flags));
        let peb = (teb.add(T::PEB) as *const *const u8).read();
        (peb.add(P::PROCESS_HEAP) as *const usize).read()
    }
}

/// The heap that version.dll's own Rust code allocates from (the process
/// heap).
struct ProcessHeap;

// SAFETY: blocks come from the process heap, which is thread-safe; at most
// 16-byte alignment is requested by this crate.
unsafe impl core::alloc::GlobalAlloc for ProcessHeap {
    unsafe fn alloc(&self, l: core::alloc::Layout) -> *mut u8 {
        // SAFETY: plain heap calls.
        unsafe { RtlAllocateHeap(process_heap(), 0, l.size()) }
    }
    unsafe fn dealloc(&self, p: *mut u8, _l: core::alloc::Layout) {
        // SAFETY: a block from `alloc`.
        unsafe { RtlFreeHeap(process_heap(), 0, p) };
    }
}

#[global_allocator]
static ALLOC: ProcessHeap = ProcessHeap;

opos_dllmem::no_unwinding!();

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, _reason: u32, _reserved: usize) -> i32 {
    1
}

fn fail<T: Default>(e: u32) -> T {
    // SAFETY: a plain call.
    unsafe { SetLastError(e) };
    T::default()
}

fn wide_z(p: *const u16) -> &'static [u16] {
    let mut n = 0;
    // SAFETY: the caller's NUL-terminated string.
    while unsafe { p.add(n).read() } != 0 {
        n += 1;
    }
    // SAFETY: `n` units.
    unsafe { core::slice::from_raw_parts(p, n) }
}

/// An ANSI string as UTF-16, NUL-terminated.
fn widen(p: *const u8) -> Vec<u16> {
    let mut n = 0;
    // SAFETY: the caller's NUL-terminated string.
    while unsafe { p.add(n).read() } != 0 {
        n += 1;
    }
    let mut w = Vec::with_capacity(n + 1);
    // SAFETY: `n` bytes.
    let _ = opos_rtl::nls::decode(opos_rtl::nls::ANSI, unsafe { core::slice::from_raw_parts(p, n) }, 0, |u| w.push(u));
    w.push(0);
    w
}

/// Runs `f` on the version resource of file `name` (NUL-terminated);
/// Err(error) if there is none.
fn with_resource<R>(name: *const u16, f: impl FnOnce(&[u8]) -> R) -> Result<R, u32> {
    if name.is_null() {
        return Err(ERROR_INVALID_PARAMETER);
    }
    if wide_z(name).is_empty() {
        return Err(ERROR_RESOURCE_DATA_NOT_FOUND);
    }
    // SAFETY: a NUL-terminated name; a data-file load runs nothing.
    let module = unsafe { LoadLibraryExW(name, 0, LOAD_LIBRARY_AS_DATAFILE) };
    if module == 0 {
        // SAFETY: a plain call.
        let e = unsafe { GetLastError() };
        return Err(if e == ERROR_FILE_NOT_FOUND || e == ERROR_PATH_NOT_FOUND { e } else { ERROR_RESOURCE_DATA_NOT_FOUND });
    }
    // SAFETY: plain calls on the module just loaded.
    let r = unsafe {
        let entry = FindResourceW(module, VS_VERSION_INFO, RT_VERSION);
        let data = if entry == 0 { 0 } else { LoadResource(module, entry) };
        if data == 0 {
            system::resource(name).map(|made| f(&made)).ok_or(ERROR_RESOURCE_TYPE_NOT_FOUND)
        } else {
            let size = SizeofResource(module, entry) as usize;
            Ok(f(core::slice::from_raw_parts(data as *const u8, size)))
        }
    };
    // SAFETY: the handle from LoadLibraryExW.
    unsafe { FreeLibrary(module) };
    r
}

fn size_w(name: *const u16, handle: *mut u32) -> u32 {
    if !handle.is_null() {
        // SAFETY: the caller's out pointer.
        unsafe { handle.write(0) };
    }
    match with_resource(name, verinfo::info_len) {
        Ok(len) if len >= 6 => {
            // SAFETY: a plain call.
            unsafe { SetLastError(0) };
            verinfo::info_size(len as u32)
        }
        Ok(_) => fail(ERROR_INVALID_DATA),
        Err(e) => fail(e),
    }
}

/// GetFileVersionInfoSizeW(file, out handle): the buffer size
/// GetFileVersionInfo needs (twice the version information and 4 bytes);
/// the handle is always 0.
#[unsafe(no_mangle)]
pub extern "system" fn GetFileVersionInfoSizeW(name: *const u16, handle: *mut u32) -> u32 {
    size_w(name, handle)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetFileVersionInfoSizeA(name: *const u8, handle: *mut u32) -> u32 {
    if name.is_null() {
        return size_w(core::ptr::null(), handle);
    }
    size_w(widen(name).as_ptr(), handle)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetFileVersionInfoSizeExW(_flags: u32, name: *const u16, handle: *mut u32) -> u32 {
    size_w(name, handle)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetFileVersionInfoSizeExA(_flags: u32, name: *const u8, handle: *mut u32) -> u32 {
    GetFileVersionInfoSizeA(name, handle)
}

fn info_w(name: *const u16, len: u32, data: *mut u8, plain: bool) -> i32 {
    if data.is_null() {
        return fail(ERROR_INVALID_PARAMETER);
    }
    // SAFETY: the caller's buffer of `len` bytes.
    let out = unsafe { core::slice::from_raw_parts_mut(data, len as usize) };
    match with_resource(name, |res| verinfo::fill(res, out, plain)) {
        Ok(Ok(())) => {
            // SAFETY: a plain call.
            unsafe { SetLastError(0) };
            1
        }
        Ok(Err(FillError::TooSmall)) => fail(ERROR_INSUFFICIENT_BUFFER),
        Ok(Err(FillError::Truncated)) => fail(ERROR_INVALID_DATA),
        Err(e) => fail(e),
    }
}

/// GetFileVersionInfoW(file, handle (unused), size, buffer): the version
/// information, laid out for VerQueryValue.
#[unsafe(no_mangle)]
pub extern "system" fn GetFileVersionInfoW(name: *const u16, _handle: u32, len: u32, data: *mut u8) -> i32 {
    info_w(name, len, data, true)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetFileVersionInfoA(name: *const u8, _handle: u32, len: u32, data: *mut u8) -> i32 {
    if name.is_null() {
        return info_w(core::ptr::null(), len, data, true);
    }
    info_w(widen(name).as_ptr(), len, data, true)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetFileVersionInfoExW(_flags: u32, name: *const u16, _handle: u32, len: u32, data: *mut u8) -> i32 {
    info_w(name, len, data, false)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetFileVersionInfoExA(_flags: u32, name: *const u8, _handle: u32, len: u32, data: *mut u8) -> i32 {
    if name.is_null() {
        return info_w(core::ptr::null(), len, data, false);
    }
    info_w(widen(name).as_ptr(), len, data, false)
}

/// The node `path` names in the version information at `block`.
fn query(block: *const u8, path: &[u16]) -> Option<(verinfo::Node, usize)> {
    // SAFETY: a buffer from GetFileVersionInfo starts with its root's length.
    let root_len = usize::from(unsafe { (block as *const u16).read_unaligned() });
    // SAFETY: the root's bytes are the caller's.
    let b = unsafe { core::slice::from_raw_parts(block, root_len) };
    verinfo::query(b, path).map(|n| (n, root_len))
}

/// VerQueryValueW(block, path, out value, out length): a value of the
/// version information GetFileVersionInfo gave: `\` (VS_FIXEDFILEINFO),
/// `\VarFileInfo\Translation`, `\StringFileInfo\<language><code page>\<name>`
/// or any other node. The length is in units for text, bytes otherwise.
///
/// # Safety
/// `block` is from GetFileVersionInfo; `path` is NUL-terminated (or
/// NULL: the root); `value` and `len` are writable (`len` may be NULL).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn VerQueryValueW(block: *const u8, path: *const u16, value: *mut *const u8, len: *mut u32) -> i32 {
    if block.is_null() || value.is_null() {
        return fail(ERROR_INVALID_PARAMETER);
    }
    let p = if path.is_null() { &[][..] } else { wide_z(path) };
    let found = query(block, p);
    // SAFETY: the caller's out pointers.
    unsafe {
        match found {
            Some((n, _)) => {
                value.write(block.add(n.value_at()));
                if !len.is_null() {
                    len.write(u32::from(n.value_len));
                }
                SetLastError(0);
                1
            }
            None => {
                if !len.is_null() {
                    len.write(0);
                }
                fail(ERROR_RESOURCE_TYPE_NOT_FOUND)
            }
        }
    }
}

/// VerQueryValueA: as VerQueryValueW, but a text value is converted to the
/// ANSI code page and kept behind the version information, where the
/// pointer goes; the length is then in bytes. In a buffer from
/// GetFileVersionInfo (the signature follows the information) the copy
/// goes to the second half (its offset plus the information's length plus
/// 4); in one without the signature, nearer, as Windows puts it (see
/// `opos_rtl::verinfo::ansi_place`).
///
/// # Safety
/// As [`VerQueryValueW`], with an ANSI path.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn VerQueryValueA(block: *mut u8, path: *const u8, value: *mut *const u8, len: *mut u32) -> i32 {
    if block.is_null() || value.is_null() {
        return fail(ERROR_INVALID_PARAMETER);
    }
    let wide = if path.is_null() { alloc::vec![0] } else { widen(path) };
    let Some((n, root_len)) = query(block, &wide[..wide.len() - 1]) else {
        if !len.is_null() {
            // SAFETY: the caller's out pointer.
            unsafe { len.write(0) };
        }
        return fail(ERROR_RESOURCE_TYPE_NOT_FOUND);
    };
    let (at, count) = if n.text && n.value_len > 0 {
        // SAFETY: the 4 bytes behind the information, read as Windows reads
        // them.
        let signed = unsafe { core::slice::from_raw_parts(block.add(root_len), 4) } == verinfo::SIGNATURE;
        let (dst_at, room) = verinfo::ansi_place(root_len, signed, n.value_at());
        // SAFETY: the value's units are in the buffer; the ANSI copy goes
        // to the room behind the information.
        let (src, dst) = unsafe {
            (
                core::slice::from_raw_parts(block.add(n.value_at()) as *const u16, usize::from(n.value_len)),
                core::slice::from_raw_parts_mut(block.add(dst_at), room),
            )
        };
        let mut k = 0;
        let _ = opos_rtl::nls::encode(opos_rtl::nls::ANSI, src, 0, None, |b| {
            if k < dst.len() {
                dst[k] = b;
                k += 1;
            }
        });
        // Terminated in the last place, as Windows does.
        if k > 0 {
            dst[k - 1] = 0;
        }
        (dst_at, k as u32)
    } else {
        (n.value_at(), u32::from(n.value_len))
    };
    // SAFETY: the caller's out pointers.
    unsafe {
        value.write(block.add(at));
        if !len.is_null() {
            len.write(count);
        }
        SetLastError(0);
    }
    1
}
