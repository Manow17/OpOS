//! The modules of a process, one's own or another: psapi's functions
//! (`K32EnumProcessModules` and kin; psapi.dll forwards to them) and the list
//! that Toolhelp's module snapshots are made of.
//!
//! The list is the loader's in that process, read through its memory, as
//! Windows does; it may change meanwhile, and then the read fails with
//! ERROR_PARTIAL_COPY.
//!
//! Measured on Windows 11 (k32snap.c): module NULL names the program;
//! GetModuleBaseName and GetModuleFileNameEx cut a name that does not fit,
//! return the buffer's size and leave the last error alone.

use crate::error::{ERROR_INVALID_HANDLE, ERROR_INVALID_PARAMETER, SetLastError, from_status};
use crate::nt::{self, UnicodeString};
use crate::out::ERROR_INSUFFICIENT_BUFFER;
use alloc::vec::Vec;

const ERROR_PARTIAL_COPY: u32 = 299;
const ERROR_NOACCESS: u32 = 998;

/// EnumProcessModulesEx's filter: only 32-bit modules, of which there are
/// none.
const LIST_MODULES_32BIT: u32 = 1;

/// More modules than any process has: a list that goes on is broken.
const MAX_MODULES: usize = 4096;

/// PEB_LDR_DATA.InLoadOrderModuleList.
const LOAD_ORDER_LIST: usize = 0x10;

pub struct Module {
    pub base: usize,
    pub entry: usize,
    pub size: u32,
    pub path: Vec<u16>,
    pub name: Vec<u16>,
}

/// The start of an LDR_DATA_TABLE_ENTRY.
#[repr(C)]
#[derive(Clone, Copy)]
struct LoaderEntry {
    next: usize,
    links: [usize; 5],
    base: usize,
    entry: usize,
    size: usize,
    path: UnicodeString,
    name: UnicodeString,
}

/// Fills `out` from `at` in the process.
///
/// # Safety
/// `T` takes any bytes.
unsafe fn read_into<T>(process: usize, at: usize, out: &mut [T]) -> Result<(), u32> {
    // SAFETY: a buffer of the size given; the kernel checks the address.
    let s = unsafe { nt::NtReadVirtualMemory(process, at, out.as_mut_ptr().cast(), size_of_val(out), core::ptr::null_mut()) };
    if s < 0 { Err(from_status(s)) } else { Ok(()) }
}

fn read_word(process: usize, at: usize) -> Result<usize, u32> {
    let mut v = [0usize];
    // SAFETY: an integer.
    unsafe { read_into(process, at, &mut v)? };
    Ok(v[0])
}

fn read_text(process: usize, s: &UnicodeString) -> Result<Vec<u16>, u32> {
    let mut v = alloc::vec![0u16; usize::from(s.length / 2)];
    // SAFETY: integers.
    unsafe { read_into(process, s.buffer as usize, &mut v)? };
    Ok(v)
}

/// The process's modules in the order they were loaded, the program first; or
/// the Win32 error.
pub fn of_process(process: usize) -> Result<Vec<Module>, u32> {
    let peb = crate::child::basic(process).ok_or_else(|| crate::error::GetLastError())?.peb;
    let loader = read_word(process, peb + opos_winabi::peb::LDR)?;
    if loader == 0 {
        return Err(ERROR_PARTIAL_COPY); // it has not got that far
    }
    let head = loader + LOAD_ORDER_LIST;
    let mut modules = Vec::new();
    let mut at = read_word(process, head)?;
    while at != head {
        if modules.len() == MAX_MODULES {
            return Err(ERROR_PARTIAL_COPY);
        }
        // SAFETY: integers and pointers, which are not followed here.
        let mut e: [LoaderEntry; 1] = unsafe { core::mem::zeroed() };
        // SAFETY: as above.
        unsafe { read_into(process, at, &mut e)? };
        let [e] = e;
        modules.push(Module { base: e.base, entry: e.entry, size: e.size as u32, path: read_text(process, &e.path)?, name: read_text(process, &e.name)? });
        at = e.next;
    }
    Ok(modules)
}

fn fail<T: Default>(e: u32) -> T {
    SetLastError(e);
    T::default()
}

/// The module at `base`, the program for 0.
fn module(process: usize, base: usize) -> Result<Module, u32> {
    let mut all = of_process(process)?.into_iter();
    all.find(|m| base == 0 || m.base == base).ok_or(ERROR_INVALID_HANDLE)
}

/// # Safety
/// `out` has `size` bytes; `needed` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn K32EnumProcessModules(process: usize, out: *mut usize, size: u32, needed: *mut u32) -> i32 {
    // SAFETY: forwarded.
    unsafe { K32EnumProcessModulesEx(process, out, size, needed, 0) }
}

/// Fills as many as fit, and always says what all need.
///
/// # Safety
/// As [`K32EnumProcessModules`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn K32EnumProcessModulesEx(process: usize, out: *mut usize, size: u32, needed: *mut u32, filter: u32) -> i32 {
    let modules = match of_process(process) {
        Ok(_) if filter == LIST_MODULES_32BIT => return fail(ERROR_PARTIAL_COPY),
        Ok(modules) => modules,
        Err(e) => return fail(e),
    };
    if needed.is_null() {
        return fail(ERROR_NOACCESS);
    }
    // SAFETY: the caller's contract.
    unsafe {
        for (i, m) in modules.iter().take(size as usize / size_of::<usize>()).enumerate() {
            out.add(i).write(m.base);
        }
        needed.write((modules.len() * size_of::<usize>()) as u32);
    }
    1
}

/// MODULEINFO.
#[repr(C)]
#[derive(Default)]
pub struct ModuleInfo {
    base: usize,
    size: u32,
    entry: usize,
}

/// # Safety
/// `out` has `size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn K32GetModuleInformation(process: usize, base: usize, out: *mut ModuleInfo, size: u32) -> i32 {
    if (size as usize) < size_of::<ModuleInfo>() {
        return fail(ERROR_INSUFFICIENT_BUFFER);
    }
    // Module NULL succeeds with nothing in the answer.
    let info = if base == 0 {
        ModuleInfo::default()
    } else {
        match module(process, base) {
            Ok(m) => ModuleInfo { base: m.base, size: m.size, entry: m.entry },
            Err(e) => return fail(e),
        }
    };
    // SAFETY: the caller's contract.
    unsafe { out.write(info) };
    1
}

/// Copies `text`, cut to fit, and a NUL; returns the units copied.
///
/// # Safety
/// `out` has `size` units, at least one.
unsafe fn cut<T: Copy + Default>(text: &[T], out: *mut T, size: u32) -> u32 {
    let n = text.len().min(size as usize - 1);
    // SAFETY: the caller's contract.
    unsafe {
        core::ptr::copy_nonoverlapping(text.as_ptr(), out, n);
        out.add(n).write(T::default());
    }
    n as u32
}

/// [`cut`], which returns the buffer's size for a name that did not fit.
///
/// # Safety
/// As [`cut`].
unsafe fn cut_or_size<T: Copy + Default>(text: &[T], out: *mut T, size: u32) -> u32 {
    // SAFETY: forwarded.
    let n = unsafe { cut(text, out, size) };
    if (n as usize) < text.len() { size } else { n }
}

/// # Safety
/// `out` has `size` units.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn K32GetModuleBaseNameW(process: usize, base: usize, out: *mut u16, size: u32) -> u32 {
    if size == 0 {
        return fail(ERROR_INVALID_PARAMETER);
    }
    match module(process, base) {
        // SAFETY: the caller's contract.
        Ok(m) => unsafe { cut_or_size(&m.name, out, size) },
        Err(e) => fail(e),
    }
}

/// # Safety
/// `out` has `size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn K32GetModuleBaseNameA(process: usize, base: usize, out: *mut u8, size: u32) -> u32 {
    if size == 0 {
        return fail(ERROR_INVALID_PARAMETER);
    }
    match module(process, base) {
        // SAFETY: the caller's contract.
        Ok(m) => unsafe { cut_or_size(&crate::nls::to_ansi(&m.name), out, size) },
        Err(e) => fail(e),
    }
}

/// The program's path needs no more than the right to ask about the process.
///
/// # Safety
/// `out` has `size` units.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn K32GetModuleFileNameExW(process: usize, base: usize, out: *mut u16, size: u32) -> u32 {
    // SAFETY: the caller's contract.
    unsafe { file_name(process, base, out, size, <[u16]>::to_vec) }
}

/// # Safety
/// `out` has `size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn K32GetModuleFileNameExA(process: usize, base: usize, out: *mut u8, size: u32) -> u32 {
    // SAFETY: the caller's contract.
    unsafe { file_name(process, base, out, size, crate::nls::to_ansi) }
}

/// # Safety
/// `out` has `size` units.
unsafe fn file_name<T: Copy + Default>(process: usize, base: usize, out: *mut T, size: u32, convert: impl Fn(&[u16]) -> Vec<T>) -> u32 {
    if size == 0 {
        return fail(ERROR_INSUFFICIENT_BUFFER);
    }
    if base == 0 {
        let Some(path) = crate::procinfo::image_name(process, false) else { return 0 };
        // SAFETY: the caller's contract.
        return unsafe { cut(&convert(&path), out, size) };
    }
    match module(process, base) {
        // SAFETY: the caller's contract.
        Ok(m) => unsafe { cut_or_size(&convert(&m.path), out, size) },
        Err(e) => fail(e),
    }
}
