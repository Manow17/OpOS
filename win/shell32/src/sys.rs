//! What shell32 calls: kernel32, user32, and helpers for errors, paths and
//! the environment.

use alloc::vec::Vec;
use opos_shelltext::{utf16, zero_ended};
use opos_winabi::find::FindDataW;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn GetLastError() -> u32;
    pub fn SetLastError(e: u32);
    pub fn CloseHandle(h: usize) -> i32;
    pub fn CreateDirectoryW(name: *const u16, security: usize) -> i32;
    pub fn RemoveDirectoryW(name: *const u16) -> i32;
    pub fn DeleteFileW(name: *const u16) -> i32;
    pub fn CopyFileW(from: *const u16, to: *const u16, fail_if_exists: i32) -> i32;
    pub fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
    pub fn GetFileAttributesW(name: *const u16) -> u32;
    pub fn SetFileAttributesW(name: *const u16, attributes: u32) -> i32;
    pub fn GetFullPathNameW(name: *const u16, size: u32, buffer: *mut u16, part: *mut *mut u16) -> u32;
    pub fn FindFirstFileW(name: *const u16, data: *mut FindDataW) -> usize;
    pub fn FindNextFileW(h: usize, data: *mut FindDataW) -> i32;
    pub fn FindClose(h: usize) -> i32;
    pub fn CreateFileW(name: *const u16, access: u32, share: u32, security: usize, disposition: u32, flags: u32, template: usize) -> usize;
    pub fn ReadFile(h: usize, buffer: *mut u8, size: u32, read: *mut u32, overlapped: usize) -> i32;
    pub fn SetFilePointer(h: usize, distance: i32, high: *mut i32, from: u32) -> u32;
    pub fn CreateProcessW(app: *const u16, line: *mut u16, pa: usize, ta: usize, inherit: i32, flags: u32, env: usize, dir: *const u16, si: *const StartupInfo, pi: *mut ProcessInformation) -> i32;
    pub fn GetModuleFileNameW(module: usize, buffer: *mut u16, size: u32) -> u32;
    pub fn GetEnvironmentVariableW(name: *const u16, buffer: *mut u16, size: u32) -> u32;
    pub fn ExpandEnvironmentStringsW(from: *const u16, to: *mut u16, size: u32) -> u32;
    pub fn LocalAlloc(flags: u32, size: usize) -> *mut u8;
    pub fn GlobalLock(h: usize) -> *mut u8;
    pub fn GlobalUnlock(h: usize) -> i32;
    pub fn GlobalFree(h: usize) -> usize;
    pub fn GetModuleHandleW(name: *const u16) -> usize;
    pub fn LoadLibraryExW(name: *const u16, file: usize, flags: u32) -> usize;
    pub fn FreeLibrary(module: usize) -> i32;
    pub fn GetProcAddress(module: usize, name: *const u8) -> usize;
    pub fn EnumResourceNamesW(module: usize, ty: usize, f: unsafe extern "system" fn(usize, usize, *const u16, isize) -> i32, param: isize) -> i32;
}

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn GetWindowLongPtrW(h: usize, index: i32) -> isize;
    pub fn SetWindowLongPtrW(h: usize, index: i32, value: isize) -> isize;
    pub fn MessageBoxW(owner: usize, text: *const u16, caption: *const u16, kind: u32) -> i32;
    pub fn GetForegroundWindow() -> usize;
    pub fn GetDesktopWindow() -> usize;
    pub fn GetWindowRect(h: usize, r: *mut [i32; 4]) -> i32;
    pub fn GetSystemMetrics(which: i32) -> i32;
    pub fn LoadIconW(module: usize, name: *const u16) -> usize;
    pub fn LoadImageW(module: usize, name: *const u16, ty: u32, cx: i32, cy: i32, flags: u32) -> usize;
    pub fn CopyIcon(icon: usize) -> usize;
    pub fn DestroyIcon(icon: usize) -> i32;
}

/// STARTUPINFOW.
#[repr(C)]
#[derive(Default)]
pub struct StartupInfo {
    pub size: u32,
    pub reserved: usize,
    pub desktop: usize,
    pub title: usize,
    /// Place, size, console size and colours: not used here.
    pub place: [u32; 7],
    pub flags: u32,
    pub show: u16,
    pub reserved2_size: u16,
    pub reserved2: usize,
    pub std: [usize; 3],
}
const _: () = assert!(size_of::<StartupInfo>() == 104);

/// PROCESS_INFORMATION.
#[repr(C)]
#[derive(Default)]
pub struct ProcessInformation {
    pub process: usize,
    pub thread: usize,
    pub process_id: u32,
    pub thread_id: u32,
}

pub const ERROR_FILE_NOT_FOUND: u32 = 2;
pub const ERROR_PATH_NOT_FOUND: u32 = 3;
pub const ERROR_ACCESS_DENIED: u32 = 5;
pub const ERROR_NOT_SUPPORTED: u32 = 50;
pub const ERROR_INVALID_PARAMETER: u32 = 87;
pub const ERROR_INVALID_NAME: u32 = 123;
pub const ERROR_BAD_PATHNAME: u32 = 161;
pub const ERROR_ALREADY_EXISTS: u32 = 183;
pub const ERROR_FILENAME_EXCED_RANGE: u32 = 206;
pub const ERROR_DIRECTORY: u32 = 267;
pub const ERROR_NO_ASSOCIATION: u32 = 1155;
pub const ERROR_CANCELLED: u32 = 1223;

pub const FILE_ATTRIBUTE_READONLY: u32 = 0x1;
pub const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
pub const FILE_ATTRIBUTE_NORMAL: u32 = 0x80;
pub const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;

pub const INVALID_HANDLE_VALUE: usize = usize::MAX;

/// The longest path the shell's old functions write, with its NUL.
pub const MAX_PATH: usize = 260;

pub const BACKSLASH: u16 = b'\\' as u16;
pub const SLASH: u16 = b'/' as u16;
pub const COLON: u16 = b':' as u16;
pub const DOT: u16 = b'.' as u16;

/// HRESULT_FROM_WIN32.
pub const fn hresult(e: u32) -> i32 {
    (0x8007_0000 | e) as i32
}

/// The calling thread's last error.
pub fn last_error() -> u32 {
    // SAFETY: a plain call.
    unsafe { GetLastError() }
}

pub fn set_error(e: u32) {
    // SAFETY: a plain call.
    unsafe { SetLastError(e) };
}

/// The attributes of the file or folder `path`, or why there are none.
pub fn attributes(path: &[u16]) -> Result<u32, u32> {
    let z = zero_ended(path);
    // SAFETY: a NUL-terminated string.
    let a = unsafe { GetFileAttributesW(z.as_ptr()) };
    if a == u32::MAX { Err(last_error()) } else { Ok(a) }
}

pub fn is_folder(path: &[u16]) -> bool {
    attributes(path).is_ok_and(|a| a & FILE_ATTRIBUTE_DIRECTORY != 0)
}

pub fn is_file(path: &[u16]) -> bool {
    attributes(path).is_ok_and(|a| a & FILE_ATTRIBUTE_DIRECTORY == 0)
}

/// The value of environment variable `name`, if it has one.
pub fn variable(name: &str) -> Option<Vec<u16>> {
    let name = zero_ended(&utf16(name));
    let mut buffer = alloc::vec![0u16; 256];
    loop {
        // SAFETY: a NUL-terminated name and a buffer of the size given.
        let n = unsafe { GetEnvironmentVariableW(name.as_ptr(), buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
        if n == 0 {
            return None;
        }
        if n < buffer.len() {
            buffer.truncate(n);
            return Some(buffer);
        }
        buffer.resize(n + 1, 0);
    }
}

/// `path` made whole from the current folder: `.` and `..` resolved, `/` as
/// a backslash. None if it is not a path.
pub fn full_path(path: &[u16]) -> Option<Vec<u16>> {
    let z = zero_ended(path);
    let mut buffer = alloc::vec![0u16; MAX_PATH];
    loop {
        // SAFETY: a NUL-terminated name and a buffer of the size given.
        let n = unsafe { GetFullPathNameW(z.as_ptr(), buffer.len() as u32, buffer.as_mut_ptr(), core::ptr::null_mut()) } as usize;
        if n == 0 {
            return None;
        }
        if n < buffer.len() {
            buffer.truncate(n);
            return Some(buffer);
        }
        buffer.resize(n + 1, 0);
    }
}

/// `name` in folder `dir`.
pub fn join(dir: &[u16], name: &[u16]) -> Vec<u16> {
    let mut p = dir.to_vec();
    if p.last().is_some_and(|&c| c != BACKSLASH) {
        p.push(BACKSLASH);
    }
    p.extend_from_slice(name);
    p
}

/// `path` without the backslashes at its end, but `C:\` keeps its own.
pub fn trim(path: &[u16]) -> &[u16] {
    let mut p = path;
    while let [rest @ .., BACKSLASH] = p {
        if rest.is_empty() || rest.last() == Some(&COLON) {
            break;
        }
        p = rest;
    }
    p
}

/// The folder `path` is in (`C:\` for `C:\a`), and its own name. None for a
/// path without a backslash and for a root.
pub fn split(path: &[u16]) -> Option<(&[u16], &[u16])> {
    let p = trim(path);
    let i = p.iter().rposition(|&c| c == BACKSLASH)?;
    if i + 1 == p.len() {
        return None;
    }
    let dir = if i > 0 && p[i - 1] == COLON { &p[..=i] } else { &p[..i] };
    Some((dir, &p[i + 1..]))
}

/// The files and folders whose names match `pattern` (a path whose last part
/// may have wildcards): name and attributes, `.` and `..` left out.
pub fn matches(pattern: &[u16]) -> Vec<(Vec<u16>, u32)> {
    let z = zero_ended(pattern);
    let mut found = Vec::new();
    // SAFETY: integers, all valid as zero.
    let mut data: FindDataW = unsafe { core::mem::zeroed() };
    // SAFETY: a NUL-terminated name and a WIN32_FIND_DATAW.
    let h = unsafe { FindFirstFileW(z.as_ptr(), &mut data) };
    if h == INVALID_HANDLE_VALUE {
        return found;
    }
    loop {
        let n = data.name.iter().position(|&c| c == 0).unwrap_or(data.name.len());
        let name = &data.name[..n];
        if name != [DOT] && name != [DOT, DOT] {
            found.push((name.to_vec(), data.attributes));
        }
        // SAFETY: an open search and a WIN32_FIND_DATAW.
        if unsafe { FindNextFileW(h, &mut data) } == 0 {
            break;
        }
    }
    // SAFETY: the search opened here.
    unsafe { FindClose(h) };
    found
}
