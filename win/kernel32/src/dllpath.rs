//! Where LoadLibraryEx looks for a DLL, and the data-file loads.
//!
//! The search comes from LoadLibraryEx's flags, SetDefaultDllDirectories,
//! AddDllDirectory and SetDllDirectory, as Windows documents them. When
//! none of these applies the loader's own default is used (the program's
//! directory, the system DLLs, the current directory, PATH); otherwise the
//! directories are handed to `LdrLoadDll` as a DllPath (separated by `;`,
//! the system directory standing for the system DLLs), which the loader
//! also uses for the DLL's own imports.
//!
//! LOAD_LIBRARY_AS_DATAFILE (and _EXCLUSIVE) reads the file into read-only
//! memory (handle = base | 1) if it is a PE image of any kind (else
//! ERROR_BAD_EXE_FORMAT); LOAD_LIBRARY_AS_IMAGE_RESOURCE maps it as an
//! image (handle = base | 2). Neither runs anything or enters the module
//! list. A module already loaded as such is returned instead, with a
//! reference, as on Windows.

use crate::error::{ERROR_INVALID_PARAMETER, SetLastError};
use crate::nt::{self, UnicodeString};
use alloc::vec::Vec;
use core::cell::UnsafeCell;

pub const DONT_RESOLVE_DLL_REFERENCES: u32 = 0x1;
pub const LOAD_LIBRARY_AS_DATAFILE: u32 = 0x2;
pub const LOAD_WITH_ALTERED_SEARCH_PATH: u32 = 0x8;
pub const LOAD_LIBRARY_AS_IMAGE_RESOURCE: u32 = 0x20;
pub const LOAD_LIBRARY_AS_DATAFILE_EXCLUSIVE: u32 = 0x40;
const SEARCH_DLL_LOAD_DIR: u32 = 0x100;
const SEARCH_APPLICATION_DIR: u32 = 0x200;
const SEARCH_USER_DIRS: u32 = 0x400;
const SEARCH_SYSTEM32: u32 = 0x800;
const SEARCH_DEFAULT_DIRS: u32 = 0x1000;
const SEARCH_SYSTEM32_NO_FORWARDER: u32 = 0x4000;
const SEARCH_FLAGS: u32 = SEARCH_DLL_LOAD_DIR | SEARCH_APPLICATION_DIR | SEARCH_USER_DIRS | SEARCH_SYSTEM32 | SEARCH_DEFAULT_DIRS | SEARCH_SYSTEM32_NO_FORWARDER;
/// Every flag LoadLibraryEx knows (the others are refused).
pub const VALID_FLAGS: u32 = 0xFFFB;
pub const DATA_FLAGS: u32 = LOAD_LIBRARY_AS_DATAFILE | LOAD_LIBRARY_AS_DATAFILE_EXCLUSIVE | LOAD_LIBRARY_AS_IMAGE_RESOURCE;
/// Where ntdll's loader takes the system DLLs from.
pub const SYSTEM_DIR: &str = "C:\\Windows\\System32";
/// The Windows directory (the system folder's parent).
pub const WINDOWS_DIR: &str = "C:\\Windows";
const ERROR_FILE_NOT_FOUND: u32 = 2;

const BS: u16 = b'\\' as u16;
const SLASH: u16 = b'/' as u16;

struct State {
    lock: [usize; 5],
    /// AddDllDirectory: (cookie, directory).
    user: Vec<(usize, Vec<u16>)>,
    next_cookie: usize,
    /// SetDllDirectory (Some(empty): set to "").
    dll_dir: Option<Vec<u16>>,
    /// SetDefaultDllDirectories (0: not set).
    default_flags: u32,
}

struct Shared(UnsafeCell<State>);
// SAFETY: guarded by the critical section in `lock`.
unsafe impl Sync for Shared {}

static STATE: Shared = Shared(UnsafeCell::new(State { lock: [usize::MAX, u32::MAX as usize, 0, 0, 0], user: Vec::new(), next_cookie: 0, dll_dir: None, default_flags: 0 }));

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    // SAFETY: the critical section serialises access; its initial words
    // are those of an initialised RTL_CRITICAL_SECTION.
    unsafe {
        let s = &mut *STATE.0.get();
        let cs = s.lock.as_mut_ptr() as usize;
        nt::RtlEnterCriticalSection(cs);
        let r = f(s);
        nt::RtlLeaveCriticalSection(cs);
        r
    }
}

fn utf16(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn is_sep(c: u16) -> bool {
    c == BS || c == SLASH
}

/// A fully qualified path: `X:\...` or `\\...`.
pub fn is_absolute(p: &[u16]) -> bool {
    (p.len() >= 3 && p[1] == u16::from(b':') && is_sep(p[2])) || (p.len() >= 2 && is_sep(p[0]) && is_sep(p[1]))
}

/// The directory part of an absolute path (no trailing backslash).
fn dir_of(p: &[u16]) -> Vec<u16> {
    let full = crate::path::full_path(p).unwrap_or_else(|_| p.to_vec());
    let end = full.iter().rposition(|&c| is_sep(c)).unwrap_or(0);
    full[..end].to_vec()
}

/// This program's folder.
pub fn program_dir() -> Vec<u16> {
    let p = crate::process::module_path(0).unwrap_or(&[]);
    let end = p.iter().rposition(|&c| is_sep(c)).unwrap_or(0);
    p[..end].to_vec()
}

/// The directories on PATH (the last error is left as it was).
pub fn path_dirs() -> Vec<Vec<u16>> {
    let saved = crate::error::GetLastError();
    let dirs = read_path();
    SetLastError(saved);
    dirs
}

fn read_path() -> Vec<Vec<u16>> {
    let name = utf16("PATH\0");
    let n = crate::env::GetEnvironmentVariableW(name.as_ptr(), core::ptr::null_mut(), 0);
    if n == 0 {
        return Vec::new();
    }
    let mut v = alloc::vec![0u16; n as usize];
    let got = crate::env::GetEnvironmentVariableW(name.as_ptr(), v.as_mut_ptr(), n) as usize;
    v.truncate(got.min(v.len()));
    v.split(|&c| c == u16::from(b';')).filter(|d| !d.is_empty()).map(|d| d.to_vec()).collect()
}

/// The DllPath for loading `name` with `flags` (already checked): None for
/// the loader's default search.
pub fn search_path(name: &[u16], flags: u32) -> Option<Vec<u16>> {
    let (user, dll_dir, default_flags) = with(|s| (s.user.iter().map(|(_, d)| d.clone()).collect::<Vec<_>>(), s.dll_dir.clone(), s.default_flags));
    let mut search = flags & SEARCH_FLAGS;
    if search == 0 && flags & LOAD_WITH_ALTERED_SEARCH_PATH == 0 {
        search = default_flags;
    }
    let system = utf16(SYSTEM_DIR);
    let mut dirs: Vec<Vec<u16>> = Vec::new();
    if search != 0 {
        if search & SEARCH_DLL_LOAD_DIR != 0 && is_absolute(name) {
            dirs.push(dir_of(name));
        }
        if search & (SEARCH_APPLICATION_DIR | SEARCH_DEFAULT_DIRS) != 0 {
            dirs.push(program_dir());
        }
        if search & (SEARCH_USER_DIRS | SEARCH_DEFAULT_DIRS) != 0 {
            dirs.extend(user);
            dirs.extend(dll_dir.filter(|d| !d.is_empty()));
        }
        if search & (SEARCH_SYSTEM32 | SEARCH_DEFAULT_DIRS | SEARCH_SYSTEM32_NO_FORWARDER) != 0 {
            dirs.push(system);
        }
    } else {
        let altered = flags & LOAD_WITH_ALTERED_SEARCH_PATH != 0 && is_absolute(name);
        if !altered && dll_dir.is_none() {
            return None;
        }
        // The standard order, with the DLL's own directory first instead
        // of the program's (altered), and the DLL directory instead of the
        // current directory (SetDllDirectory).
        dirs.push(if altered { dir_of(name) } else { program_dir() });
        if let Some(d) = &dll_dir {
            if !d.is_empty() {
                dirs.push(d.clone());
            }
        }
        dirs.push(system);
        if dll_dir.is_none() {
            dirs.push(crate::path::current_dir());
        }
        dirs.extend(path_dirs());
    }
    let mut out = Vec::new();
    for d in dirs {
        if !out.is_empty() {
            out.push(u16::from(b';'));
        }
        out.extend(d);
    }
    // An empty list must still mean "only these places".
    if out.is_empty() {
        out.push(u16::from(b';'));
    }
    out.push(0);
    Some(out)
}

/// The base of a data-file handle and how it was made, or None for a
/// module handle.
fn data_handle(h: usize) -> Option<(usize, usize)> {
    let kind = h & 3;
    (kind != 0).then_some((h & !3, kind))
}

/// LoadLibraryEx with one of DATA_FLAGS.
pub fn load_data_file(name: &[u16], flags: u32, path: Option<&[u16]>) -> usize {
    let us = UnicodeString::new(name);
    let mut h = 0usize;
    // A DLL already loaded as a module: that module, with a reference.
    // SAFETY: valid pointers (flags 0 adds a reference).
    if unsafe { nt::LdrGetDllHandleEx(0, core::ptr::null(), core::ptr::null(), &us, &mut h) } >= 0 {
        return h;
    }
    let mut buf = alloc::vec![0u16; 1024];
    let p = path.map_or(core::ptr::null(), |p| p.as_ptr());
    // SAFETY: valid pointers and buffer size.
    if unsafe { nt::OpLdrFindDllFile(p, &us, buf.as_mut_ptr(), buf.len() as u32) } < 0 {
        SetLastError(ERROR_FILE_NOT_FOUND);
        return 0;
    }
    // GENERIC_READ; share reading (and nothing for the exclusive kind);
    // OPEN_EXISTING.
    let share = if flags & LOAD_LIBRARY_AS_DATAFILE_EXCLUSIVE != 0 { 0 } else { 1 };
    // SAFETY: a NUL-terminated path.
    let file = unsafe { crate::file::CreateFileW(buf.as_ptr(), 0x8000_0000, share, core::ptr::null(), 3, 0, 0) };
    if file == usize::MAX {
        return 0;
    }
    let r = if flags & LOAD_LIBRARY_AS_IMAGE_RESOURCE != 0 { map_image(file) } else { read_file(file) };
    crate::file::CloseHandle(file);
    match r {
        Ok(h) => {
            SetLastError(0);
            h
        }
        Err(s) => crate::error::fail(s) as usize,
    }
}

/// The file mapped as an image (nothing of it runs): base | 2.
fn map_image(file: usize) -> Result<usize, i32> {
    let mut section = 0usize;
    // SAFETY: valid pointers. SECTION_MAP_READ | QUERY, PAGE_READONLY,
    // SEC_IMAGE.
    let s = unsafe { nt::NtCreateSection(&mut section, 0x0005, core::ptr::null(), core::ptr::null(), 0x02, 0x0100_0000, file) };
    if s < 0 {
        return Err(s);
    }
    let mut base = 0usize;
    let mut size = 0usize;
    // SAFETY: valid pointers; our own process. ViewShare, PAGE_READONLY.
    let s = unsafe { nt::NtMapViewOfSection(section, usize::MAX, &mut base, 0, 0, core::ptr::null(), &mut size, 1, 0, 0x02) };
    // SAFETY: our own handle (the view keeps what it needs).
    unsafe { nt::NtClose(section) };
    if s < 0 { Err(s) } else { Ok(base | 2) }
}

/// The file's bytes in read-only memory: base | 1. As a view of the file
/// on Windows, the memory ends with the page the file ends in (the rest of
/// the reservation is never committed), so that ntdll's resource lookups,
/// which read nothing past the module's memory, stop where Windows's do.
fn read_file(file: usize) -> Result<usize, i32> {
    let mut len = 0i64;
    // SAFETY: valid pointer.
    if unsafe { crate::file::GetFileSizeEx(file, &mut len) } == 0 || len <= 0 || len > (1 << 30) {
        return Err(0xC000_007Bu32 as i32); // STATUS_INVALID_IMAGE_FORMAT
    }
    let mut base = 0usize;
    let mut size = len as usize;
    // SAFETY: valid pointers. MEM_RESERVE, PAGE_READWRITE.
    let s = unsafe { nt::NtAllocateVirtualMemory(usize::MAX, &mut base, 0, &mut size, 0x2000, 0x04) };
    if s < 0 {
        return Err(s);
    }
    let mut size = len as usize;
    // SAFETY: valid pointers; our own reservation. MEM_COMMIT,
    // PAGE_READWRITE.
    let s = unsafe { nt::NtAllocateVirtualMemory(usize::MAX, &mut base, 0, &mut size, 0x1000, 0x04) };
    if s < 0 {
        free_data(base, 1);
        return Err(s);
    }
    let mut done = 0usize;
    while done < len as usize {
        let chunk = (len as usize - done).min(1 << 20) as u32;
        let mut got = 0u32;
        // SAFETY: inside the allocation.
        let ok = unsafe { crate::io::ReadFile(file, (base + done) as *mut u8, chunk, &mut got, core::ptr::null_mut()) };
        if ok == 0 || got == 0 {
            break;
        }
        done += got as usize;
    }
    let mut at = base;
    let mut sz = size;
    let mut old = 0u32;
    // SAFETY: our own allocation; PAGE_READONLY.
    unsafe { nt::NtProtectVirtualMemory(usize::MAX, &mut at, &mut sz, 0x02, &mut old) };
    if done < len as usize {
        free_data(base, 1);
        return Err(0xC000_0011u32 as i32); // STATUS_END_OF_FILE
    }
    // Only an image (of any kind: a 32-bit DLL's resources are read too).
    // SAFETY: the file's bytes, in our allocation.
    if opos_rtl::pe::parse_data_headers(unsafe { core::slice::from_raw_parts(base as *const u8, done) }).is_err() {
        free_data(base, 1);
        return Err(0xC000_007Bu32 as i32); // STATUS_INVALID_IMAGE_FORMAT
    }
    Ok(base | 1)
}

fn free_data(base: usize, kind: usize) {
    if kind == 2 {
        // SAFETY: a view we mapped.
        unsafe { nt::NtUnmapViewOfSection(usize::MAX, base) };
    } else {
        let mut b = base;
        let mut size = 0usize;
        // SAFETY: memory we allocated. MEM_RELEASE.
        unsafe { nt::NtFreeVirtualMemory(usize::MAX, &mut b, &mut size, 0x8000) };
    }
}

/// FreeLibrary of a data-file handle: true if `h` was one.
pub fn free_data_file(h: usize) -> bool {
    match data_handle(h) {
        Some((base, kind)) => {
            free_data(base, kind);
            true
        }
        None => false,
    }
}

// ------------------------------------------------- DLL directories ----

#[unsafe(no_mangle)]
pub extern "system" fn AddDllDirectory(dir: *const u16) -> usize {
    if dir.is_null() {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let d = crate::file::wide_z(dir);
    if !is_absolute(d) {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let full = crate::path::full_path(d).unwrap_or_else(|_| d.to_vec());
    with(|s| {
        s.next_cookie += 1;
        let cookie = s.next_cookie * 16;
        s.user.push((cookie, full));
        cookie
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn RemoveDllDirectory(cookie: usize) -> i32 {
    let found = with(|s| {
        let before = s.user.len();
        s.user.retain(|(c, _)| *c != cookie);
        s.user.len() != before
    });
    if !found {
        SetLastError(ERROR_INVALID_PARAMETER);
    }
    i32::from(found)
}

#[unsafe(no_mangle)]
pub extern "system" fn SetDefaultDllDirectories(flags: u32) -> i32 {
    const ALLOWED: u32 = SEARCH_APPLICATION_DIR | SEARCH_USER_DIRS | SEARCH_SYSTEM32 | SEARCH_DEFAULT_DIRS;
    if flags == 0 || flags & !ALLOWED != 0 {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    }
    with(|s| s.default_flags = flags);
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn SetDllDirectoryW(dir: *const u16) -> i32 {
    let d = if dir.is_null() { None } else { Some(crate::file::wide_z(dir).to_vec()) };
    with(|s| s.dll_dir = d);
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn SetDllDirectoryA(dir: *const u8) -> i32 {
    if dir.is_null() {
        return SetDllDirectoryW(core::ptr::null());
    }
    let mut n = 0;
    // SAFETY: the caller's NUL-terminated string.
    while unsafe { dir.add(n).read() } != 0 {
        n += 1;
    }
    // SAFETY: `n` bytes.
    let mut w = crate::nls::from_ansi(unsafe { core::slice::from_raw_parts(dir, n) });
    w.push(0);
    SetDllDirectoryW(w.as_ptr())
}

/// GetDllDirectoryW: the length on success, the size needed (with the NUL)
/// if `len` is too small.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDllDirectoryW(len: u32, buf: *mut u16) -> u32 {
    let d = with(|s| s.dll_dir.clone()).unwrap_or_default();
    if (len as usize) <= d.len() {
        return d.len() as u32 + 1;
    }
    // SAFETY: the caller's buffer of `len` units.
    unsafe {
        core::ptr::copy_nonoverlapping(d.as_ptr(), buf, d.len());
        buf.add(d.len()).write(0);
    }
    d.len() as u32
}

/// GetDllDirectoryA. On success Windows returns one less than the length
/// it copied; OpOS does the same.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDllDirectoryA(len: u32, buf: *mut u8) -> u32 {
    let d = crate::nls::to_ansi(&with(|s| s.dll_dir.clone()).unwrap_or_default());
    if (len as usize) <= d.len() {
        return d.len() as u32 + 1;
    }
    // SAFETY: the caller's buffer of `len` bytes.
    unsafe {
        core::ptr::copy_nonoverlapping(d.as_ptr(), buf, d.len());
        buf.add(d.len()).write(0);
    }
    (d.len() as u32).saturating_sub(1)
}
