//! Standard handles and file I/O on handles.

use crate::error::{GetLastError, SetLastError, fail};
use crate::nt::{IoStatus, NtClose, params};
use opos_winabi::params as PP;

const STD_INPUT_HANDLE: u32 = -10i32 as u32;
const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;
const STD_ERROR_HANDLE: u32 = -12i32 as u32;
const INVALID_HANDLE_VALUE: usize = usize::MAX;

fn std_slot(which: u32) -> Option<usize> {
    match which {
        STD_INPUT_HANDLE => Some(PP::STANDARD_INPUT),
        STD_OUTPUT_HANDLE => Some(PP::STANDARD_OUTPUT),
        STD_ERROR_HANDLE => Some(PP::STANDARD_ERROR),
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetStdHandle(which: u32) -> usize {
    match std_slot(which) {
        // SAFETY: a field of the process parameters.
        Some(off) => unsafe { (params().add(off) as *const usize).read() },
        None => {
            SetLastError(crate::error::ERROR_INVALID_HANDLE);
            INVALID_HANDLE_VALUE
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn SetStdHandle(which: u32, handle: usize) -> i32 {
    match std_slot(which) {
        Some(off) => {
            // SAFETY: a field of the process parameters.
            unsafe { (params().add(off) as *mut usize).write(handle) };
            1
        }
        None => {
            SetLastError(crate::error::ERROR_INVALID_HANDLE);
            0
        }
    }
}

/// The handle a STD_*_HANDLE number (-10, -11, -12) stands for, as the
/// functions Windows lets take one see it: CloseHandle, DuplicateHandle,
/// Get/SetHandleInformation, ReadFile, WriteFile, FlushFileBuffers,
/// GetFileType and the waits (not, for example, GetFileSize). Any other
/// value is returned as it is.
pub fn std_handle(h: usize) -> usize {
    let low = h as u32;
    let number = (0xFFFF_FFF4..=0xFFFF_FFF6).contains(&low) && (h >> 32 == 0 || h >> 32 == 0xFFFF_FFFF);
    if number { GetStdHandle(low) } else { h }
}

#[unsafe(no_mangle)]
pub extern "system" fn CloseHandle(h: usize) -> i32 {
    // SAFETY: closing a handle is always safe to ask for.
    let s = unsafe { NtClose(std_handle(h)) };
    if s < 0 { fail(s) } else { 1 }
}

// ------------------------------------------------------------ opening ----

use crate::nt::{NtCreateFile, NtFlushBuffersFile, NtQueryDirectoryFile, NtQueryInformationFile, NtQueryVolumeInformationFile, NtSetInformationFile, ObjectAttributes, UnicodeString};
use crate::path::{PathError, nt_path};
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU32, Ordering};

const GENERIC_WRITE: u32 = 0x4000_0000;
const GENERIC_ALL: u32 = 0x1000_0000;
const SYNCHRONIZE: u32 = 0x0010_0000;
const FILE_READ_ATTRIBUTES: u32 = 0x80;
const DELETE: u32 = 0x0001_0000;

const FILE_FLAG_WRITE_THROUGH: u32 = 0x8000_0000;
const FILE_FLAG_OVERLAPPED: u32 = 0x4000_0000;
const FILE_FLAG_NO_BUFFERING: u32 = 0x2000_0000;
const FILE_FLAG_RANDOM_ACCESS: u32 = 0x1000_0000;
const FILE_FLAG_SEQUENTIAL_SCAN: u32 = 0x0800_0000;
const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;
const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;

const ERROR_FILE_EXISTS: u32 = 80;
const ERROR_BUFFER_OVERFLOW: u32 = 111;
const ERROR_DIRECTORY: u32 = 267;
const MAX_PATH: usize = 260;
const ERROR_ALREADY_EXISTS: u32 = 183;
const ERROR_INVALID_NAME: u32 = 123;
const ERROR_PATH_NOT_FOUND: u32 = 3;

pub fn wide_z(p: *const u16) -> &'static [u16] {
    if p.is_null() {
        return &[];
    }
    let mut n = 0;
    // SAFETY: the caller's NUL-terminated string.
    while unsafe { p.add(n).read() } != 0 {
        n += 1;
    }
    // SAFETY: `n` units.
    unsafe { core::slice::from_raw_parts(p, n) }
}

/// An ANSI argument as UTF-16 (NUL-terminated).
pub fn ansi_arg(p: *const u8) -> Vec<u16> {
    if p.is_null() {
        // An empty name (callers pass the pointer on as a wide string).
        return alloc::vec![0];
    }
    let mut n = 0;
    // SAFETY: the caller's NUL-terminated string.
    while unsafe { p.add(n).read() } != 0 {
        n += 1;
    }
    // SAFETY: `n` bytes.
    let mut w = crate::nls::from_ansi(unsafe { core::slice::from_raw_parts(p, n) });
    w.push(0);
    w
}

fn path_error(e: PathError) {
    SetLastError(match e {
        PathError::InvalidName => ERROR_INVALID_NAME,
        PathError::NotFound => ERROR_PATH_NOT_FOUND,
    });
}

/// Opens `path` with NtCreateFile; returns (handle, IO_STATUS information).
pub fn open(path: &[u16], access: u32, share: u32, disposition: u32, options: u32, attributes: u32, inherit: bool) -> Result<(usize, usize), i32> {
    let mut nt = match nt_path(path) {
        Ok(p) => p,
        Err(e) => {
            path_error(e);
            return Err(-1);
        }
    };
    let us = UnicodeString { length: (nt.len() * 2) as u16, maximum: (nt.len() * 2) as u16, buffer: nt.as_mut_ptr() };
    let oa = ObjectAttributes::new(&us, inherit);
    let mut h = 0usize;
    let mut iosb = IoStatus::default();
    // SAFETY: valid pointers.
    let s = unsafe { NtCreateFile(&mut h, access, &oa, &mut iosb, core::ptr::null(), attributes, share, disposition, options, 0, 0) };
    if s < 0 { Err(s) } else { Ok((h, iosb.information)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateFileW(name: *const u16, access: u32, share: u32, sa: *const SecurityAttributes, creation: u32, flags: u32, template: usize) -> usize {
    let _ = template;
    let name = wide_z(name);
    // Win32 dispositions to NT ones.
    let disposition = match creation {
        1 => 2, // CREATE_NEW -> FILE_CREATE
        2 => 5, // CREATE_ALWAYS -> FILE_OVERWRITE_IF
        3 => 1, // OPEN_EXISTING -> FILE_OPEN
        4 => 3, // OPEN_ALWAYS -> FILE_OPEN_IF
        5 => 4, // TRUNCATE_EXISTING -> FILE_OVERWRITE
        _ => {
            SetLastError(crate::error::ERROR_INVALID_PARAMETER);
            return INVALID_HANDLE_VALUE;
        }
    };
    if creation == 5 && access & (GENERIC_WRITE | GENERIC_ALL | 0x2) == 0 {
        SetLastError(crate::error::ERROR_INVALID_PARAMETER);
        return INVALID_HANDLE_VALUE;
    }
    let mut options = 0u32;
    if flags & FILE_FLAG_OVERLAPPED == 0 {
        options |= 0x20; // FILE_SYNCHRONOUS_IO_NONALERT
    }
    if flags & FILE_FLAG_BACKUP_SEMANTICS == 0 {
        options |= 0x40; // FILE_NON_DIRECTORY_FILE
    }
    if flags & FILE_FLAG_WRITE_THROUGH != 0 {
        options |= 0x2;
    }
    if flags & FILE_FLAG_NO_BUFFERING != 0 {
        options |= 0x8;
    }
    if flags & FILE_FLAG_RANDOM_ACCESS != 0 {
        options |= 0x800;
    }
    if flags & FILE_FLAG_SEQUENTIAL_SCAN != 0 {
        options |= 0x4;
    }
    let mut access = access | SYNCHRONIZE | FILE_READ_ATTRIBUTES;
    if flags & FILE_FLAG_DELETE_ON_CLOSE != 0 {
        options |= 0x1000;
        access |= DELETE;
    }
    // SAFETY: the caller's SECURITY_ATTRIBUTES or NULL.
    let inherit = !sa.is_null() && unsafe { (*sa).inherit } != 0;
    let attributes = flags & 0xFFFF & !0x8000_0000;
    match open(name, access, share, disposition, options, attributes, inherit) {
        Ok((h, info)) => {
            // OPEN_ALWAYS and CREATE_ALWAYS report an existing file.
            let existed = matches!(creation, 2 | 4) && info != 2; // FILE_CREATED = 2
            SetLastError(if existed { ERROR_ALREADY_EXISTS } else { 0 });
            h
        }
        Err(-1) => INVALID_HANDLE_VALUE,
        Err(s) => {
            // CREATE_NEW on an existing file is ERROR_FILE_EXISTS.
            if s as u32 == 0xC000_0035 {
                SetLastError(ERROR_FILE_EXISTS);
            } else if let Some(e) = (s as u32 == 0xC000_0033).then(|| trailing_error(name, creation)).flatten() {
                SetLastError(e);
            } else {
                fail(s);
            }
            INVALID_HANDLE_VALUE
        }
    }
}

/// What CreateFile answers for a name ending in `\` that the kernel
/// refused (STATUS_OBJECT_NAME_INVALID), as measured on Windows: a file
/// there is ERROR_DIRECTORY whatever the disposition, a folder
/// ERROR_PATH_NOT_FOUND (it is opened only with
/// FILE_FLAG_BACKUP_SEMANTICS); nothing there is ERROR_FILE_NOT_FOUND
/// for OPEN_EXISTING and TRUNCATE_EXISTING and ERROR_DIRECTORY for the
/// dispositions that create, and a missing folder on the way
/// ERROR_PATH_NOT_FOUND. None for other names.
fn trailing_error(name: &[u16], creation: u32) -> Option<u32> {
    let sep = |c: &u16| *c == u16::from(b'\\') || *c == u16::from(b'/');
    if !name.last().is_some_and(sep) {
        return None;
    }
    let mut stripped = name;
    while stripped.last().is_some_and(sep) {
        stripped = &stripped[..stripped.len() - 1];
    }
    if stripped.is_empty() || stripped.last() == Some(&u16::from(b':')) {
        return None;
    }
    let saved = GetLastError();
    let r = basic_of(stripped);
    SetLastError(saved);
    Some(match r {
        Ok(b) if u32::from_le_bytes(b[32..36].try_into().unwrap()) & 0x10 != 0 => ERROR_PATH_NOT_FOUND,
        Ok(_) => ERROR_DIRECTORY,
        Err(s) if s != -1 && crate::error::from_status(s) == ERROR_FILE_NOT_FOUND => {
            if matches!(creation, 3 | 5) { ERROR_FILE_NOT_FOUND } else { ERROR_DIRECTORY }
        }
        Err(_) => ERROR_PATH_NOT_FOUND,
    })
}

/// SECURITY_ATTRIBUTES.
#[repr(C)]
pub struct SecurityAttributes {
    pub length: u32,
    pub descriptor: usize,
    pub inherit: i32,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateFileA(name: *const u8, access: u32, share: u32, sa: *const SecurityAttributes, creation: u32, flags: u32, template: usize) -> usize {
    let w = ansi_arg(name);
    // SAFETY: forwarded.
    unsafe { CreateFileW(w.as_ptr(), access, share, sa, creation, flags, template) }
}

// ----------------------------------------------------- size, position ----

/// FileStandardInformation: (allocation, end of file, links, delete
/// pending, directory).
fn standard(h: usize) -> Result<(u64, u64, bool), i32> {
    let mut b = [0u8; 24];
    let mut iosb = IoStatus::default();
    // SAFETY: valid buffer. FileStandardInformation = 5.
    let s = unsafe { NtQueryInformationFile(h, &mut iosb, b.as_mut_ptr(), 24, 5) };
    if s < 0 {
        return Err(s);
    }
    let r = |o: usize| u64::from_le_bytes(b[o..o + 8].try_into().unwrap());
    Ok((r(0), r(8), b[21] != 0))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFileSizeEx(h: usize, size: *mut i64) -> i32 {
    match standard(h) {
        Ok((_, end, _)) => {
            // SAFETY: the caller's out pointer.
            unsafe { size.write_unaligned(end as i64) };
            1
        }
        Err(s) => fail(s),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFileSize(h: usize, high: *mut u32) -> u32 {
    match standard(h) {
        Ok((_, end, _)) => {
            if !high.is_null() {
                // SAFETY: the caller's out pointer.
                unsafe { high.write((end >> 32) as u32) };
            }
            SetLastError(0);
            end as u32
        }
        Err(s) => {
            fail(s);
            u32::MAX
        }
    }
}

fn position(h: usize) -> Result<u64, i32> {
    let mut b = [0u8; 8];
    let mut iosb = IoStatus::default();
    // SAFETY: valid buffer. FilePositionInformation = 14.
    let s = unsafe { NtQueryInformationFile(h, &mut iosb, b.as_mut_ptr(), 8, 14) };
    if s < 0 { Err(s) } else { Ok(u64::from_le_bytes(b)) }
}

fn set_position(h: usize, p: u64) -> Result<(), i32> {
    let b = p.to_le_bytes();
    let mut iosb = IoStatus::default();
    // SAFETY: valid buffer.
    let s = unsafe { NtSetInformationFile(h, &mut iosb, b.as_ptr(), 8, 14) };
    if s < 0 { Err(s) } else { Ok(()) }
}

const ERROR_NEGATIVE_SEEK: u32 = 131;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetFilePointerEx(h: usize, distance: i64, new: *mut i64, method: u32) -> i32 {
    let base = match method {
        0 => 0i128,
        1 => match position(h) {
            Ok(p) => i128::from(p),
            Err(s) => return fail(s),
        },
        2 => match standard(h) {
            Ok((_, end, _)) => i128::from(end),
            Err(s) => return fail(s),
        },
        _ => {
            SetLastError(crate::error::ERROR_INVALID_PARAMETER);
            return 0;
        }
    };
    let target = base + i128::from(distance);
    if target < 0 {
        SetLastError(ERROR_NEGATIVE_SEEK);
        return 0;
    }
    if target > i128::from(i64::MAX) {
        SetLastError(crate::error::ERROR_INVALID_PARAMETER);
        return 0;
    }
    if let Err(s) = set_position(h, target as u64) {
        return fail(s);
    }
    if !new.is_null() {
        // SAFETY: the caller's out pointer.
        unsafe { new.write_unaligned(target as i64) };
    }
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetFilePointer(h: usize, low: i32, high: *mut i32, method: u32) -> u32 {
    let distance = if high.is_null() {
        i64::from(low)
    } else {
        // SAFETY: the caller's in/out high part.
        (i64::from(unsafe { high.read() }) << 32) | i64::from(low as u32)
    };
    // Without a high part the new position must fit in 32 bits less one
    // (0xFFFFFFFF is the error value): checked before moving, as Windows
    // does, so a refused move leaves the position as it was.
    if high.is_null() && (0..=2).contains(&method) {
        let base = match method {
            0 => Ok(0i64),
            1 => position(h).map(|p| p as i64),
            _ => {
                let mut size = 0i64;
                // SAFETY: valid pointer.
                if unsafe { GetFileSizeEx(h, &mut size) } == 0 { Err(-1) } else { Ok(size) }
            }
        };
        match base {
            Ok(b) if b.checked_add(distance).is_some_and(|t| t > i64::from(u32::MAX - 1)) => {
                SetLastError(crate::error::ERROR_INVALID_PARAMETER);
                return u32::MAX;
            }
            Ok(_) => {}
            Err(-1) => return u32::MAX,
            Err(s) => {
                fail(s);
                return u32::MAX;
            }
        }
    }
    let mut new = 0i64;
    // SAFETY: forwarded.
    if unsafe { SetFilePointerEx(h, distance, &mut new, method) } == 0 {
        return u32::MAX;
    }
    if !high.is_null() {
        // SAFETY: as above.
        unsafe { high.write((new >> 32) as i32) };
        // A low part that reads as the error value: NO_ERROR says it is not.
        if new as u32 == u32::MAX {
            SetLastError(0);
        }
    }
    new as u32
}

#[unsafe(no_mangle)]
pub extern "system" fn SetEndOfFile(h: usize) -> i32 {
    let p = match position(h) {
        Ok(p) => p,
        Err(s) => return fail(s),
    };
    let b = p.to_le_bytes();
    let mut iosb = IoStatus::default();
    // SAFETY: valid buffer. FileEndOfFileInformation = 20.
    let s = unsafe { NtSetInformationFile(h, &mut iosb, b.as_ptr(), 8, 20) };
    if s < 0 { fail(s) } else { 1 }
}

#[unsafe(no_mangle)]
pub extern "system" fn FlushFileBuffers(h: usize) -> i32 {
    let mut iosb = IoStatus::default();
    // SAFETY: plain call.
    let s = unsafe { NtFlushBuffersFile(std_handle(h), &mut iosb) };
    if s < 0 { fail(s) } else { 1 }
}

const FILE_TYPE_UNKNOWN: u32 = 0;
const FILE_TYPE_DISK: u32 = 1;
const FILE_TYPE_CHAR: u32 = 2;
const FILE_TYPE_PIPE: u32 = 3;

#[unsafe(no_mangle)]
pub extern "system" fn GetFileType(h: usize) -> u32 {
    let mut b = [0u8; 8];
    let mut iosb = IoStatus::default();
    // SAFETY: valid buffer. FileFsDeviceInformation = 4.
    let s = unsafe { NtQueryVolumeInformationFile(std_handle(h), &mut iosb, b.as_mut_ptr(), 8, 4) };
    if s < 0 {
        fail(s);
        return FILE_TYPE_UNKNOWN;
    }
    // The last error changes only to tell an unknown type from a failure.
    let t = match u32::from_le_bytes(b[..4].try_into().unwrap()) {
        // Disk, CD-ROM, file systems, virtual disk, DFS.
        0x02 | 0x03 | 0x07 | 0x08 | 0x09 | 0x24 => FILE_TYPE_DISK,
        // Named pipe.
        0x11 => FILE_TYPE_PIPE,
        // Console, null, serial, keyboard, mouse, printer...
        0x50 | 0x15 | 0x1B | 0x0B | 0x0F | 0x18 | 0x20 => FILE_TYPE_CHAR,
        _ => FILE_TYPE_UNKNOWN,
    };
    if t == FILE_TYPE_UNKNOWN {
        SetLastError(0);
    }
    t
}

// ----------------------------------------------------- paths, folders ----

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFullPathNameW(name: *const u16, size: u32, buf: *mut u16, file_part: *mut *mut u16) -> u32 {
    let full = match crate::path::full_path(wide_z(name)) {
        Ok(p) => p,
        Err(e) => {
            path_error(e);
            return 0;
        }
    };
    if (size as usize) <= full.len() {
        return full.len() as u32 + 1;
    }
    // SAFETY: the caller's buffer of `size` units.
    unsafe {
        core::ptr::copy_nonoverlapping(full.as_ptr(), buf, full.len());
        buf.add(full.len()).write(0);
        if !file_part.is_null() {
            let fp = full.iter().rposition(|&c| c == u16::from(b'\\')).map(|i| i + 1);
            file_part.write(match fp {
                Some(i) if i < full.len() => buf.add(i),
                _ => core::ptr::null_mut(),
            });
        }
    }
    full.len() as u32
}

/// GetFullPathNameA: GetFullPathNameW's result in the ANSI code page;
/// sizes count bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFullPathNameA(name: *const u8, size: u32, buf: *mut u8, file_part: *mut *mut u8) -> u32 {
    if name.is_null() {
        SetLastError(crate::error::ERROR_INVALID_PARAMETER);
        return 0;
    }
    let w = ansi_arg(name);
    let full = match crate::path::full_path(wide_z(w.as_ptr())) {
        Ok(p) => p,
        Err(e) => {
            path_error(e);
            return 0;
        }
    };
    let a = crate::nls::to_ansi(&full);
    if (size as usize) <= a.len() || buf.is_null() {
        return a.len() as u32 + 1;
    }
    // SAFETY: the caller's buffer of `size` bytes.
    unsafe {
        core::ptr::copy_nonoverlapping(a.as_ptr(), buf, a.len());
        buf.add(a.len()).write(0);
        if !file_part.is_null() {
            let fp = a.iter().rposition(|&c| c == b'\\').map(|i| i + 1);
            file_part.write(match fp {
                Some(i) if i < a.len() => buf.add(i),
                _ => core::ptr::null_mut(),
            });
        }
    }
    a.len() as u32
}

/// The temporary folder: the first of TMP, TEMP and USERPROFILE that is
/// set, else the Windows directory, as a full path; and whether it needs
/// the backslash GetTempPath adds at the end. None when that variable is
/// empty or not a path (measured: GetTempPathW then returns 1 and writes
/// nothing).
fn temp_dir() -> Option<(Vec<u16>, bool)> {
    let var = ["TMP", "TEMP", "USERPROFILE"].iter().find_map(|n| crate::env::get(&n.encode_utf16().collect::<Vec<u16>>()));
    let dir = var.unwrap_or_else(|| crate::dllpath::WINDOWS_DIR.encode_utf16().collect());
    let full = crate::path::full_path(&dir).ok()?;
    let bare = full.last() != Some(&u16::from(b'\\'));
    Some((full, bare))
}

/// GetTempPathW, as measured on Windows 11 (`temppath.c`): the caller's
/// buffer is cleared first; the path goes there if it fits with its NUL
/// (else the size needed, with the NUL and the backslash to come), then the
/// backslash if that fits too (else the size needed, the path left there
/// without it).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTempPathW(size: u32, buf: *mut u16) -> u32 {
    let Some((path, bare)) = temp_dir() else { return 1 };
    let size = if buf.is_null() { 0 } else { size as usize };
    // SAFETY: the caller's buffer of `size` units.
    let out: &mut [u16] = if size == 0 { &mut [] } else { unsafe { core::slice::from_raw_parts_mut(buf, size) } };
    out.fill(0);
    let n = path.len();
    if n >= size {
        return (n + 1 + usize::from(bare)) as u32;
    }
    out[..n].copy_from_slice(&path);
    if !bare {
        return n as u32;
    }
    if n + 1 >= size {
        return n as u32 + 2;
    }
    out[n] = u16::from(b'\\');
    n as u32 + 1
}

/// GetTempPathA: GetTempPathW's path in the ANSI code page; sizes count
/// bytes, and a buffer too small is left alone (measured).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTempPathA(size: u32, buf: *mut u8) -> u32 {
    let Some((mut path, bare)) = temp_dir() else { return 1 };
    if bare {
        path.push(u16::from(b'\\'));
    }
    let a = crate::nls::to_ansi(&path);
    if buf.is_null() || (size as usize) <= a.len() {
        return a.len() as u32 + 1;
    }
    // SAFETY: the caller's buffer of `size` bytes.
    unsafe {
        core::ptr::copy_nonoverlapping(a.as_ptr(), buf, a.len());
        buf.add(a.len()).write(0);
    }
    a.len() as u32
}

/// GetTempFileNameW, as measured on Windows 11 (`tempfile.c`): the folder,
/// at most three characters of the prefix, the number's low 16 bits in hex
/// without leading zeros, and ".tmp". A number of the caller's only makes
/// the name; with 0 the first number from the tick count on (plus one for
/// each earlier call) whose file is new is taken, and the file is made.
/// Returns the number, 0 on failure. The buffer (of MAX_PATH units) is
/// where the folder is checked and the names are tried, so a failure
/// leaves the last one there; the last error stays unless something fails.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTempFileNameW(dir: *const u16, prefix: *const u16, unique: u32, out: *mut u16) -> u32 {
    const SLASH: u16 = b'\\' as u16;
    /// The longest folder a name fits behind: MAX_PATH less the
    /// backslash, the name's eleven characters and the NUL.
    const LONGEST: usize = 247;
    const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
    const CREATE_NEW: u32 = 1;
    /// Calls that made a file, so that two in one tick differ at once.
    static CALLS: AtomicU32 = AtomicU32::new(0);

    let (dir, prefix) = (wide_z(dir), wide_z(prefix));
    let dir = dir.strip_suffix(&[SLASH]).unwrap_or(dir);
    if dir.len() > LONGEST {
        SetLastError(ERROR_BUFFER_OVERFLOW);
        return 0;
    }
    let n = dir.len();
    let put = |at: usize, text: &[u16]| {
        // SAFETY: the caller's buffer of MAX_PATH units; the folder and a
        // name (3 + 4 + 4 units), with a backslash and the NUL, fit.
        unsafe {
            core::ptr::copy_nonoverlapping(text.as_ptr(), out.add(at), text.len());
            out.add(at + text.len()).write(0);
        }
    };
    put(0, dir);
    let mut attributes = GetFileAttributesW(out);
    if attributes == u32::MAX {
        // A root needs its backslash.
        put(n, &[SLASH]);
        attributes = GetFileAttributesW(out);
        put(n, &[]);
    }
    if attributes == u32::MAX || attributes & FILE_ATTRIBUTE_DIRECTORY == 0 {
        SetLastError(ERROR_DIRECTORY);
        return 0;
    }
    put(n, &[SLASH]);
    let stem = &prefix[..prefix.len().min(3)];
    put(n + 1, stem);
    let name = |number: u16| {
        let digits = (16 - number.leading_zeros()).div_ceil(4) as usize;
        let mut end = [0, 0, 0, 0, b'.', b't', b'm', b'p'].map(u16::from);
        for (i, digit) in end[..4].iter_mut().enumerate() {
            *digit = u16::from(b"0123456789ABCDEF"[usize::from(number >> (12 - 4 * i) & 0xF)]);
        }
        put(n + 1 + stem.len(), &end[4 - digits..]);
    };
    if unique as u16 != 0 {
        name(unique as u16);
        return u32::from(unique as u16);
    }
    let first = crate::system::GetTickCount().wrapping_add(CALLS.fetch_add(1, Ordering::Relaxed)) as u16;
    for number in (0..=u16::MAX).map(|i| first.wrapping_add(i)).filter(|&number| number != 0) {
        name(number);
        // SAFETY: the zero-terminated name just made.
        let file = unsafe { CreateFileW(out, GENERIC_WRITE, 0, core::ptr::null(), CREATE_NEW, 0, 0) };
        if file != INVALID_HANDLE_VALUE {
            // SAFETY: the handle just opened.
            unsafe { NtClose(file) };
            return u32::from(number);
        }
        if GetLastError() != ERROR_FILE_EXISTS {
            break;
        }
    }
    0
}

/// GetTempFileNameA: GetTempFileNameW in the ANSI code page; the buffer is
/// left alone on failure (measured).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTempFileNameA(dir: *const u8, prefix: *const u8, unique: u32, out: *mut u8) -> u32 {
    let (dir, prefix) = (ansi_arg(dir), ansi_arg(prefix));
    let mut name = [0u16; MAX_PATH];
    // SAFETY: zero-terminated strings and a buffer of MAX_PATH units.
    let number = unsafe { GetTempFileNameW(dir.as_ptr(), prefix.as_ptr(), unique, name.as_mut_ptr()) };
    if number != 0 {
        let a = crate::nls::to_ansi(wide_z(name.as_ptr()));
        // SAFETY: the caller's buffer of MAX_PATH bytes.
        unsafe {
            core::ptr::copy_nonoverlapping(a.as_ptr(), out, a.len());
            out.add(a.len()).write(0);
        }
    }
    number
}

#[unsafe(no_mangle)]
pub extern "system" fn GetCurrentDirectoryW(size: u32, buf: *mut u16) -> u32 {
    let mut d = crate::path::current_dir();
    // Without the trailing backslash, unless it is a root.
    if d.len() > 3 {
        d.pop();
    }
    if (size as usize) <= d.len() || buf.is_null() {
        return d.len() as u32 + 1;
    }
    // SAFETY: the caller's buffer of `size` units.
    unsafe {
        core::ptr::copy_nonoverlapping(d.as_ptr(), buf, d.len());
        buf.add(d.len()).write(0);
    }
    d.len() as u32
}

#[unsafe(no_mangle)]
pub extern "system" fn GetCurrentDirectoryA(size: u32, buf: *mut u8) -> u32 {
    let mut d = crate::path::current_dir();
    if d.len() > 3 {
        d.pop();
    }
    let a = crate::nls::to_ansi(&d);
    if (size as usize) <= a.len() || buf.is_null() {
        return a.len() as u32 + 1;
    }
    // SAFETY: the caller's buffer of `size` bytes.
    unsafe {
        core::ptr::copy_nonoverlapping(a.as_ptr(), buf, a.len());
        buf.add(a.len()).write(0);
    }
    a.len() as u32
}

#[unsafe(no_mangle)]
pub extern "system" fn SetCurrentDirectoryW(name: *const u16) -> i32 {
    let mut full = match crate::path::full_path(wide_z(name)) {
        Ok(p) => p,
        Err(e) => {
            path_error(e);
            return 0;
        }
    };
    // It must be an existing directory.
    match open(&full, SYNCHRONIZE | 0x1, 0x7, 1, 0x20 | 0x1, 0, false) {
        Ok((h, _)) => {
            CloseHandle(h);
        }
        Err(-1) => return 0,
        Err(s) => return fail(s),
    }
    if full.last() != Some(&u16::from(b'\\')) {
        full.push(u16::from(b'\\'));
    }
    full.push(0);
    let len = full.len() - 1;
    let buf = full.leak().as_mut_ptr();
    // SAFETY: the CURDIR in the process parameters (the old string is left
    // allocated: other threads may still be reading it).
    unsafe {
        let us = params().add(PP::CURRENT_DIRECTORY) as *mut UnicodeString;
        us.write(UnicodeString { length: (len * 2) as u16, maximum: (len * 2 + 2) as u16, buffer: buf });
    }
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn SetCurrentDirectoryA(name: *const u8) -> i32 {
    if name.is_null() {
        SetLastError(crate::error::ERROR_INVALID_PARAMETER);
        return 0;
    }
    let w = ansi_arg(name);
    SetCurrentDirectoryW(w.as_ptr())
}

/// FileBasicInformation of a path: (attributes, times), without keeping it
/// open.
fn basic_of(path: &[u16]) -> Result<[u8; 40], i32> {
    let (h, _) = open(path, FILE_READ_ATTRIBUTES | SYNCHRONIZE, 0x7, 1, 0x20, 0, false)?;
    let mut b = [0u8; 40];
    let mut iosb = IoStatus::default();
    // SAFETY: valid buffer. FileBasicInformation = 4.
    let s = unsafe { NtQueryInformationFile(h, &mut iosb, b.as_mut_ptr(), 40, 4) };
    CloseHandle(h);
    if s < 0 { Err(s) } else { Ok(b) }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetFileAttributesW(name: *const u16) -> u32 {
    match basic_of(wide_z(name)) {
        Ok(b) => u32::from_le_bytes(b[32..36].try_into().unwrap()),
        Err(-1) => u32::MAX,
        Err(s) => {
            fail(s);
            u32::MAX
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetFileAttributesA(name: *const u8) -> u32 {
    let w = ansi_arg(name);
    GetFileAttributesW(w.as_ptr())
}

/// GetLogicalDrives: a bit per drive letter whose root opens (A is bit
/// 0). OpOS has no mount manager to ask, so each letter's root is tried;
/// the last error is left as it was.
#[unsafe(no_mangle)]
pub extern "system" fn GetLogicalDrives() -> u32 {
    let saved = GetLastError();
    let mut mask = 0;
    for i in 0..26u16 {
        if basic_of(&[u16::from(b'A') + i, u16::from(b':'), u16::from(b'\\')]).is_ok() {
            mask |= 1 << i;
        }
    }
    SetLastError(saved);
    mask
}

/// GetLogicalDriveStringsW: "A:\", "C:\"... each ended by a NUL and the
/// list by another. Returns the characters written without the last NUL,
/// or the size needed (with it) when `len` is too small.
#[unsafe(no_mangle)]
pub extern "system" fn GetLogicalDriveStringsW(len: u32, buf: *mut u16) -> u32 {
    let mask = GetLogicalDrives();
    let mut v: Vec<u16> = Vec::new();
    for i in 0..26u16 {
        if mask & (1 << i) != 0 {
            v.extend_from_slice(&[u16::from(b'A') + i, u16::from(b':'), u16::from(b'\\'), 0]);
        }
    }
    if v.len() as u32 + 1 > len || buf.is_null() {
        return v.len() as u32 + 1;
    }
    v.push(0);
    // SAFETY: the caller's buffer holds `len` characters, more than `v`.
    unsafe { core::ptr::copy_nonoverlapping(v.as_ptr(), buf, v.len()) };
    v.len() as u32 - 1
}

#[unsafe(no_mangle)]
pub extern "system" fn GetLogicalDriveStringsA(len: u32, buf: *mut u8) -> u32 {
    let mut w = [0u16; 26 * 4 + 1];
    let n = GetLogicalDriveStringsW(w.len() as u32, w.as_mut_ptr());
    if n + 1 > len || buf.is_null() {
        return n + 1;
    }
    for (i, c) in w[..n as usize + 1].iter().enumerate() {
        // SAFETY: as above; drive strings are ASCII.
        unsafe { buf.add(i).write(*c as u8) };
    }
    n
}

/// GetDriveTypeW, with Windows's rules (measured): NULL is the current
/// directory's drive and `X:` the drive's root; otherwise the full path
/// must end in a separator, and any folder or file that opens then answers
/// for its drive (DRIVE_FIXED, 3: OpOS does not tell removable disks from
/// the others here), DRIVE_NO_ROOT_DIR (1) otherwise. For a folder that
/// is not a root, Windows looks for a mount point there and leaves its
/// last error (ERROR_NOT_A_REPARSE_POINT, 4390) behind.
#[unsafe(no_mangle)]
pub extern "system" fn GetDriveTypeW(root: *const u16) -> u32 {
    const ERROR_NOT_A_REPARSE_POINT: u32 = 4390;
    const DIRECTORY: u32 = 0x10;
    let saved = GetLastError();
    let mut path: Vec<u16> = if root.is_null() {
        let mut cur = [0u16; 260];
        if GetCurrentDirectoryW(260, cur.as_mut_ptr()) < 2 || cur[1] != u16::from(b':') {
            return 1;
        }
        alloc::vec![cur[0], cur[1], u16::from(b'\\')]
    } else {
        wide_z(root).to_vec()
    };
    let sep = |c: u16| c == u16::from(b'\\') || c == u16::from(b'/');
    if path.len() == 2 && path[1] == u16::from(b':') {
        path.push(u16::from(b'\\'));
    }
    // The full path must end in a separator (`X:\.` does, `.` does not).
    let full = match crate::path::full_path(&path) {
        Ok(f) if f.last().is_some_and(|&c| sep(c)) => f,
        _ => {
            SetLastError(saved);
            return 1;
        }
    };
    // \\?\X:\ and \\.\X:\ are roots too.
    let bare = if full.len() >= 4 && sep(full[0]) && sep(full[1]) && sep(full[3]) { &full[4..] } else { &full[..] };
    let is_root = bare.len() == 3 && bare[1] == u16::from(b':') && sep(bare[2]);
    // A file answers too (`file.txt\`): open it without the separator.
    let mut open = &full[..];
    if !is_root {
        while open.len() > 1 && open.last().is_some_and(|&c| sep(c)) {
            open = &open[..open.len() - 1];
        }
    }
    match basic_of(open) {
        Ok(b) => {
            let attributes = u32::from_le_bytes(b[32..36].try_into().unwrap());
            SetLastError(if !is_root && attributes & DIRECTORY != 0 { ERROR_NOT_A_REPARSE_POINT } else { saved });
            3
        }
        Err(_) => {
            SetLastError(saved);
            1
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetDriveTypeA(root: *const u8) -> u32 {
    if root.is_null() {
        return GetDriveTypeW(core::ptr::null());
    }
    let w = ansi_arg(root);
    GetDriveTypeW(w.as_ptr())
}

/// SetFileAttributesW: FileBasicInformation with only the attributes set
/// (0 becomes FILE_ATTRIBUTE_NORMAL, which clears them), as on Windows.
#[unsafe(no_mangle)]
pub extern "system" fn SetFileAttributesW(name: *const u16, attributes: u32) -> i32 {
    const FILE_WRITE_ATTRIBUTES: u32 = 0x100;
    if name.is_null() {
        SetLastError(ERROR_PATH_NOT_FOUND);
        return 0;
    }
    // Share everything; FILE_OPEN; synchronous, for backup intent (a
    // directory opens too).
    let h = match open(wide_z(name), FILE_WRITE_ATTRIBUTES | SYNCHRONIZE, 0x7, 1, 0x20 | 0x4000, 0, false) {
        Ok((h, _)) => h,
        Err(-1) => return 0,
        Err(s) => return fail(s),
    };
    let mut b = [0u8; 40];
    let a = if attributes == 0 { 0x80 } else { attributes };
    b[32..36].copy_from_slice(&a.to_le_bytes());
    let mut iosb = IoStatus::default();
    // SAFETY: valid buffer. FileBasicInformation = 4 (zero times: as they are).
    let s = unsafe { NtSetInformationFile(h, &mut iosb, b.as_ptr(), 40, 4) };
    CloseHandle(h);
    if s < 0 { fail(s) } else { 1 }
}

#[unsafe(no_mangle)]
pub extern "system" fn SetFileAttributesA(name: *const u8, attributes: u32) -> i32 {
    if name.is_null() {
        return SetFileAttributesW(core::ptr::null(), attributes);
    }
    let w = ansi_arg(name);
    SetFileAttributesW(w.as_ptr(), attributes)
}

/// WIN32_FILE_ATTRIBUTE_DATA (36 bytes, FILETIMEs as two DWORDs).
#[repr(C)]
pub struct FileAttributeData {
    attributes: u32,
    created: [u32; 2],
    accessed: [u32; 2],
    written: [u32; 2],
    size_high: u32,
    size_low: u32,
}

/// GetFileAttributesExW: through NtQueryFullAttributesFile, as on Windows.
/// Only GetFileExInfoStandard (0) is a valid level.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFileAttributesExW(name: *const u16, level: u32, info: *mut FileAttributeData) -> i32 {
    if level != 0 || info.is_null() {
        SetLastError(crate::error::ERROR_INVALID_PARAMETER);
        return 0;
    }
    if name.is_null() || wide_z(name).is_empty() {
        SetLastError(ERROR_PATH_NOT_FOUND);
        return 0;
    }
    let mut nt = match nt_path(wide_z(name)) {
        Ok(p) => p,
        Err(e) => {
            path_error(e);
            return 0;
        }
    };
    let us = UnicodeString { length: (nt.len() * 2) as u16, maximum: (nt.len() * 2) as u16, buffer: nt.as_mut_ptr() };
    let oa = ObjectAttributes::new(&us, false);
    let mut b = [0u8; 56];
    // SAFETY: valid pointers.
    let s = unsafe { crate::nt::NtQueryFullAttributesFile(&oa, b.as_mut_ptr()) };
    if s < 0 {
        return fail(s);
    }
    let u32_at = |o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap());
    // FILE_NETWORK_OPEN_INFORMATION: creation, access, write, change times,
    // allocation size, end of file, attributes.
    let d = FileAttributeData {
        attributes: u32_at(48),
        created: [u32_at(0), u32_at(4)],
        accessed: [u32_at(8), u32_at(12)],
        written: [u32_at(16), u32_at(20)],
        size_high: u32_at(44),
        size_low: u32_at(40),
    };
    // SAFETY: the caller's block.
    unsafe { info.write_unaligned(d) };
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFileAttributesExA(name: *const u8, level: u32, info: *mut FileAttributeData) -> i32 {
    if name.is_null() {
        // SAFETY: forwarded.
        return unsafe { GetFileAttributesExW(core::ptr::null(), level, info) };
    }
    let w = ansi_arg(name);
    // SAFETY: forwarded with our string.
    unsafe { GetFileAttributesExW(w.as_ptr(), level, info) }
}

#[unsafe(no_mangle)]
pub extern "system" fn DeleteFileW(name: *const u16) -> i32 {
    // Open for delete and mark it; it goes when the handle closes.
    match open(wide_z(name), DELETE | SYNCHRONIZE, 0x7, 1, 0x20 | 0x40 | 0x1000, 0, false) {
        Ok((h, _)) => {
            CloseHandle(h);
            1
        }
        Err(-1) => 0,
        Err(s) => fail(s),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn DeleteFileA(name: *const u8) -> i32 {
    let w = ansi_arg(name);
    DeleteFileW(w.as_ptr())
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateDirectoryW(name: *const u16, _sa: usize) -> i32 {
    // FILE_LIST_DIRECTORY | SYNCHRONIZE, FILE_CREATE, FILE_DIRECTORY_FILE.
    match open(wide_z(name), 0x1 | SYNCHRONIZE, 0x3, 2, 0x20 | 0x1, 0x10, false) {
        Ok((h, _)) => {
            CloseHandle(h);
            1
        }
        Err(-1) => 0,
        Err(s) => fail(s),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateDirectoryA(name: *const u8, sa: usize) -> i32 {
    let w = ansi_arg(name);
    CreateDirectoryW(w.as_ptr(), sa)
}

#[unsafe(no_mangle)]
pub extern "system" fn RemoveDirectoryW(name: *const u16) -> i32 {
    match open(wide_z(name), DELETE | SYNCHRONIZE, 0x7, 1, 0x20 | 0x1 | 0x1000, 0, false) {
        Ok((h, _)) => {
            CloseHandle(h);
            1
        }
        Err(-1) => 0,
        Err(s) => fail(s),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn RemoveDirectoryA(name: *const u8) -> i32 {
    let w = ansi_arg(name);
    RemoveDirectoryW(w.as_ptr())
}

// ---------------------------------------------------- directory search ----

// FILETIME (two 32-bit halves, so 4-byte aligned: a u64 field would move
// everything after it) and WIN32_FIND_DATAW are opos_winabi's, which
// comdlg32 and the programs read.
use opos_winabi::find::{FileTime, FindDataW};

const _: () = assert!(size_of::<FindDataW>() == 592 && size_of::<FindDataA>() == 320);

/// WIN32_FIND_DATAA (320 bytes).
#[repr(C)]
pub struct FindDataA {
    attributes: u32,
    creation: FileTime,
    access: FileTime,
    write: FileTime,
    size_high: u32,
    size_low: u32,
    reserved0: u32,
    reserved1: u32,
    name: [u8; 260],
    alternate: [u8; 14],
}

/// An open search: the directory, the pattern and a batch of entries.
struct Search {
    dir: usize,
    pattern: Vec<u16>,
    buf: Vec<u8>,
    /// Offset of the next entry in `buf`, or None when the batch is used up.
    next: Option<usize>,
    first: bool,
}

const ERROR_NO_MORE_FILES: u32 = 18;
const ERROR_FILE_NOT_FOUND: u32 = 2;

/// Fills `buf` with the next batch of entries; false at the end.
fn refill(s: &mut Search) -> Result<bool, i32> {
    let mut iosb = IoStatus::default();
    let pat = UnicodeString { length: (s.pattern.len() * 2) as u16, maximum: (s.pattern.len() * 2) as u16, buffer: s.pattern.as_ptr() };
    // SAFETY: valid buffers. FileDirectoryInformation = 1.
    let st = unsafe { NtQueryDirectoryFile(s.dir, 0, 0, 0, &mut iosb, s.buf.as_mut_ptr(), s.buf.len() as u32, 1, 0, if s.first { &pat } else { core::ptr::null() }, u8::from(s.first)) };
    s.first = false;
    if st as u32 == 0x8000_0006 || st as u32 == 0xC000_000F {
        return Ok(false);
    }
    if st < 0 {
        return Err(st);
    }
    s.next = Some(0);
    Ok(true)
}

/// The next entry as (attributes, times, size, name).
fn next_entry(s: &mut Search) -> Result<Option<(u32, [u64; 3], u64, Vec<u16>)>, i32> {
    loop {
        let Some(at) = s.next else {
            if !refill(s)? {
                return Ok(None);
            }
            continue;
        };
        let b = &s.buf[at..];
        let r32 = |o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap());
        let r64 = |o: usize| u64::from_le_bytes(b[o..o + 8].try_into().unwrap());
        let next = r32(0) as usize;
        let len = r32(60) as usize;
        let name: Vec<u16> = b[64..64 + len].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        let entry = (r32(56), [r64(8), r64(16), r64(24)], r64(40), name);
        s.next = if next == 0 { None } else { Some(at + next) };
        return Ok(Some(entry));
    }
}

fn fill_w(d: *mut FindDataW, e: (u32, [u64; 3], u64, Vec<u16>)) {
    let mut name = [0u16; 260];
    let n = e.3.len().min(259);
    name[..n].copy_from_slice(&e.3[..n]);
    // SAFETY: the caller's WIN32_FIND_DATAW.
    unsafe {
        d.write(FindDataW {
            attributes: e.0,
            creation: FileTime::of(e.1[0]),
            access: FileTime::of(e.1[1]),
            write: FileTime::of(e.1[2]),
            size_high: (e.2 >> 32) as u32,
            size_low: e.2 as u32,
            reserved0: 0,
            reserved1: 0,
            name,
            alternate: [0; 14],
        });
    }
}

/// A DOS pattern as FindFirstFile hands it to the file system, the way
/// Windows rewrites it: "*.*" is "*"; otherwise `?` becomes DOS_QM (`>`),
/// a `.` before `?` or `*` DOS_DOT (`"`), and a `*` before a `.` DOS_STAR
/// (`<`). Trailing dots and spaces go (as in any path), and when there was
/// a dot a final `*` becomes DOS_STAR ("*." finds names without one).
fn nt_pattern(p: &[u16]) -> Vec<u16> {
    const STAR: u16 = b'*' as u16;
    const QM: u16 = b'?' as u16;
    const DOT: u16 = b'.' as u16;
    const DOS_STAR: u16 = b'<' as u16;
    const DOS_QM: u16 = b'>' as u16;
    const DOS_DOT: u16 = b'"' as u16;
    if p == [STAR, DOT, STAR] {
        return Vec::from([STAR]);
    }
    let ends_in_dot = p.last() == Some(&DOT);
    let mut v = p.to_vec();
    while v.last().is_some_and(|&c| c == DOT || c == u16::from(b' ')) {
        v.pop();
    }
    for i in 0..v.len() {
        if i > 0 && v[i] == DOT && v[i - 1] == STAR {
            v[i - 1] = DOS_STAR;
        }
        if v[i] == QM || v[i] == STAR {
            if v[i] == QM {
                v[i] = DOS_QM;
            }
            if i > 0 && v[i - 1] == DOT {
                v[i - 1] = DOS_DOT;
            }
        }
    }
    if ends_in_dot && v.last() == Some(&STAR) {
        *v.last_mut().unwrap() = DOS_STAR;
    }
    v
}

/// Starts a search for `spec` (a directory and a pattern with * and ?).
fn find_first(spec: &[u16]) -> Result<(Box<Search>, (u32, [u64; 3], u64, Vec<u16>)), ()> {
    if crate::path::is_blank(spec) {
        SetLastError(ERROR_PATH_NOT_FOUND);
        return Err(());
    }
    let split = spec.iter().rposition(|&c| c == u16::from(b'\\') || c == u16::from(b'/') || c == u16::from(b':'));
    let (dir, pattern): (Vec<u16>, Vec<u16>) = match split {
        Some(i) => (spec[..=i].to_vec(), nt_pattern(&spec[i + 1..])),
        None => (Vec::from([u16::from(b'.')]), nt_pattern(spec)),
    };
    if pattern.is_empty() {
        SetLastError(ERROR_FILE_NOT_FOUND);
        return Err(());
    }
    // FILE_LIST_DIRECTORY | SYNCHRONIZE; share all; FILE_OPEN; a directory.
    let dir_handle = match open(&dir, 0x1 | SYNCHRONIZE, 0x7, 1, 0x20 | 0x1 | 0x4000, 0, false) {
        Ok((h, _)) => h,
        Err(-1) => return Err(()),
        Err(s) => {
            // A folder that is missing, or a file, is not a missing file.
            SetLastError(match crate::error::from_status(s) {
                ERROR_FILE_NOT_FOUND => ERROR_PATH_NOT_FOUND,
                ERROR_INVALID_NAME if trailing_error(&dir, 3) == Some(ERROR_DIRECTORY) => ERROR_DIRECTORY,
                e => e,
            });
            return Err(());
        }
    };
    let mut s = Box::new(Search { dir: dir_handle, pattern, buf: alloc::vec![0u8; 16 * 1024], next: None, first: true });
    match next_entry(&mut s) {
        Ok(Some(e)) => Ok((s, e)),
        Ok(None) => {
            CloseHandle(s.dir);
            SetLastError(ERROR_FILE_NOT_FOUND);
            Err(())
        }
        Err(st) => {
            CloseHandle(s.dir);
            fail(st);
            Err(())
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindFirstFileExW(name: *const u16, _level: u32, data: *mut FindDataW, _op: u32, _filter: usize, _flags: u32) -> usize {
    match find_first(wide_z(name)) {
        Ok((s, e)) => {
            fill_w(data, e);
            Box::into_raw(s) as usize
        }
        Err(()) => INVALID_HANDLE_VALUE,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindFirstFileW(name: *const u16, data: *mut FindDataW) -> usize {
    // SAFETY: forwarded.
    unsafe { FindFirstFileExW(name, 0, data, 0, 0, 0) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindNextFileW(h: usize, data: *mut FindDataW) -> i32 {
    if h == 0 || h == INVALID_HANDLE_VALUE {
        SetLastError(crate::error::ERROR_INVALID_HANDLE);
        return 0;
    }
    // SAFETY: a search handle from FindFirstFile.
    let s = unsafe { &mut *(h as *mut Search) };
    match next_entry(s) {
        Ok(Some(e)) => {
            fill_w(data, e);
            1
        }
        Ok(None) => {
            SetLastError(ERROR_NO_MORE_FILES);
            0
        }
        Err(st) => fail(st),
    }
}

fn fill_a(d: *mut FindDataA, w: &FindDataW) {
    let n = w.name.iter().position(|&c| c == 0).unwrap_or(260);
    let a = crate::nls::to_ansi(&w.name[..n]);
    let mut name = [0u8; 260];
    let k = a.len().min(259);
    name[..k].copy_from_slice(&a[..k]);
    // SAFETY: the caller's WIN32_FIND_DATAA.
    unsafe {
        d.write(FindDataA {
            attributes: w.attributes,
            creation: w.creation,
            access: w.access,
            write: w.write,
            size_high: w.size_high,
            size_low: w.size_low,
            reserved0: 0,
            reserved1: 0,
            name,
            alternate: [0; 14],
        });
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindFirstFileA(name: *const u8, data: *mut FindDataA) -> usize {
    let w = ansi_arg(name);
    let mut fd = core::mem::MaybeUninit::<FindDataW>::uninit();
    // SAFETY: forwarded into our own buffer.
    let h = unsafe { FindFirstFileExW(w.as_ptr(), 0, fd.as_mut_ptr(), 0, 0, 0) };
    if h != INVALID_HANDLE_VALUE {
        // SAFETY: filled by the call.
        fill_a(data, unsafe { fd.assume_init_ref() });
    }
    h
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindFirstFileExA(name: *const u8, _level: u32, data: *mut FindDataA, _op: u32, _filter: usize, _flags: u32) -> usize {
    // SAFETY: forwarded.
    unsafe { FindFirstFileA(name, data) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindNextFileA(h: usize, data: *mut FindDataA) -> i32 {
    let mut fd = core::mem::MaybeUninit::<FindDataW>::uninit();
    // SAFETY: forwarded into our own buffer.
    let r = unsafe { FindNextFileW(h, fd.as_mut_ptr()) };
    if r != 0 {
        // SAFETY: filled by the call.
        fill_a(data, unsafe { fd.assume_init_ref() });
    }
    r
}

#[unsafe(no_mangle)]
pub extern "system" fn FindClose(h: usize) -> i32 {
    if h == 0 || h == INVALID_HANDLE_VALUE {
        SetLastError(crate::error::ERROR_INVALID_HANDLE);
        return 0;
    }
    // SAFETY: a search handle from FindFirstFile, given back once.
    let s = unsafe { Box::from_raw(h as *mut Search) };
    CloseHandle(s.dir);
    1
}

const MOVEFILE_REPLACE_EXISTING: u32 = 0x1;
const MOVEFILE_COPY_ALLOWED: u32 = 0x2;
const MOVEFILE_DELAY_UNTIL_REBOOT: u32 = 0x4;
const MOVEFILE_WRITE_THROUGH: u32 = 0x8;

/// Renames or moves a file or directory within a volume; with
/// MOVEFILE_COPY_ALLOWED a file goes to another volume by a copy (with
/// its attributes and write time, the progress routine called as by
/// CopyFileEx) and the source is then deleted, as on Windows. A folder
/// does not (ERROR_NOT_SAME_DEVICE). Moves at the next boot are not
/// supported (ERROR_INVALID_PARAMETER); with no destination (and no
/// MOVEFILE_DELAY_UNTIL_REBOOT) Windows answers ERROR_PATH_NOT_FOUND.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MoveFileWithProgressW(from: *const u16, to: *const u16, progress: crate::copy::ProgressRoutine, data: usize, flags: u32) -> i32 {
    if flags & !(MOVEFILE_REPLACE_EXISTING | MOVEFILE_COPY_ALLOWED | MOVEFILE_WRITE_THROUGH) != 0 {
        let _ = MOVEFILE_DELAY_UNTIL_REBOOT;
        SetLastError(crate::error::ERROR_INVALID_PARAMETER);
        return 0;
    }
    if to.is_null() {
        SetLastError(ERROR_PATH_NOT_FOUND);
        return 0;
    }
    let target = match nt_path(wide_z(to)) {
        Ok(p) => p,
        Err(e) => {
            path_error(e);
            return 0;
        }
    };
    // DELETE | SYNCHRONIZE; share everything; FILE_OPEN; synchronous,
    // for backup (directories too), the link itself.
    let h = match open(wide_z(from), DELETE | SYNCHRONIZE, 0x7, 1, 0x20 | 0x4000 | 0x20_0000, 0, false) {
        Ok((h, _)) => h,
        Err(-1) => return 0,
        Err(s) => return fail(s),
    };
    // FILE_RENAME_INFORMATION: ReplaceIfExists, RootDirectory,
    // FileNameLength, FileName.
    let mut info = alloc::vec![0u8; 20 + target.len() * 2];
    info[0] = u8::from(flags & MOVEFILE_REPLACE_EXISTING != 0);
    info[16..20].copy_from_slice(&((target.len() * 2) as u32).to_le_bytes());
    for (i, c) in target.iter().enumerate() {
        info[20 + 2 * i..22 + 2 * i].copy_from_slice(&c.to_le_bytes());
    }
    let mut iosb = IoStatus::default();
    // SAFETY: valid buffers.
    let s = unsafe { NtSetInformationFile(h, &mut iosb, info.as_ptr(), info.len() as u32, 10) };
    if s >= 0 && flags & MOVEFILE_WRITE_THROUGH != 0 {
        // SAFETY: as above.
        unsafe { NtFlushBuffersFile(h, &mut iosb) };
    }
    // STATUS_NOT_SAME_DEVICE: a file may go by a copy.
    if s as u32 == 0xC000_00D4 && flags & MOVEFILE_COPY_ALLOWED != 0 && !matches!(standard(h), Ok((_, _, true))) {
        CloseHandle(h);
        // SAFETY: the caller's names and routine.
        return unsafe { crate::copy::move_by_copy(from, to, progress, data, flags & MOVEFILE_REPLACE_EXISTING != 0) };
    }
    CloseHandle(h);
    if s < 0 { fail(s) } else { 1 }
}

#[unsafe(no_mangle)]
pub extern "system" fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32 {
    // SAFETY: no routine.
    unsafe { MoveFileWithProgressW(from, to, None, 0, flags) }
}

#[unsafe(no_mangle)]
pub extern "system" fn MoveFileW(from: *const u16, to: *const u16) -> i32 {
    MoveFileExW(from, to, MOVEFILE_COPY_ALLOWED)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MoveFileWithProgressA(from: *const u8, to: *const u8, progress: crate::copy::ProgressRoutine, data: usize, flags: u32) -> i32 {
    let (f, t) = (ansi_arg(from), ansi_arg(to));
    // SAFETY: forwarded with our strings.
    unsafe { MoveFileWithProgressW(f.as_ptr(), if to.is_null() { core::ptr::null() } else { t.as_ptr() }, progress, data, flags) }
}

#[unsafe(no_mangle)]
pub extern "system" fn MoveFileExA(from: *const u8, to: *const u8, flags: u32) -> i32 {
    // SAFETY: no routine.
    unsafe { MoveFileWithProgressA(from, to, None, 0, flags) }
}

#[unsafe(no_mangle)]
pub extern "system" fn MoveFileA(from: *const u8, to: *const u8) -> i32 {
    MoveFileExA(from, to, MOVEFILE_COPY_ALLOWED)
}
