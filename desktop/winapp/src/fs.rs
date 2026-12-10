//! Files and folders through kernel32: listing a folder, reading a file,
//! the drives, and what the File Manager does to files (making folders,
//! renaming, copying and deleting, whole trees included).
//!
//! Errors are Win32 error codes (GetLastError).

use crate::sys::*;
use alloc::string::String;
use alloc::vec::Vec;

/// A folder's entry, as FindFirstFile/FindNextFile give it.
#[derive(Clone, Debug)]
pub struct Found {
    pub name: String,
    pub dir: bool,
    pub size: u64,
    /// The last write time (FILETIME).
    pub modified: u64,
    pub attributes: u32,
}

fn last_error() -> u32 {
    // SAFETY: a plain call.
    unsafe { GetLastError() }
}

/// What is in folder `dir` (not `.` and `..`).
pub fn list(dir: &str) -> Result<Vec<Found>, u32> {
    let pattern = wide(&crate_join(dir, "*"));
    let mut data = FindDataW::ZERO;
    // SAFETY: a terminated pattern and a WIN32_FIND_DATAW.
    let h = unsafe { FindFirstFileW(pattern.as_ptr(), &mut data) };
    if h == INVALID_HANDLE {
        let e = last_error();
        // An empty folder has nothing to find.
        return if e == 2 || e == 18 { Ok(Vec::new()) } else { Err(e) };
    }
    let mut out = Vec::new();
    loop {
        let f = found(&data);
        if f.name != "." && f.name != ".." {
            out.push(f);
        }
        // SAFETY: our search handle and buffer.
        if unsafe { FindNextFileW(h, &mut data) } == 0 {
            break;
        }
    }
    // SAFETY: our search handle.
    unsafe { FindClose(h) };
    Ok(out)
}

fn found(d: &FindDataW) -> Found {
    Found {
        name: String::from_utf16_lossy(d.name()),
        dir: d.attributes & FILE_ATTRIBUTE_DIRECTORY != 0,
        size: d.size(),
        modified: d.write.get(),
        attributes: d.attributes,
    }
}

fn crate_join(dir: &str, name: &str) -> String {
    if dir.ends_with('\\') { alloc::format!("{dir}{name}") } else { alloc::format!("{dir}\\{name}") }
}

/// The attributes of `path`, if it exists.
pub fn attributes(path: &str) -> Option<u32> {
    let p = wide(path);
    // SAFETY: a terminated path.
    let a = unsafe { GetFileAttributesW(p.as_ptr()) };
    (a != INVALID_ATTRIBUTES).then_some(a)
}

pub fn exists(path: &str) -> bool {
    attributes(path).is_some()
}

pub fn is_dir(path: &str) -> bool {
    attributes(path).is_some_and(|a| a & FILE_ATTRIBUTE_DIRECTORY != 0)
}

/// The drives there are (`C:`...): GetLogicalDrives's letters.
pub fn drives() -> Vec<String> {
    // SAFETY: a plain call.
    let mask = unsafe { GetLogicalDrives() };
    (0..26u8).filter(|i| mask & (1 << i) != 0).map(|i| alloc::format!("{}:", char::from(b'A' + i))).collect()
}

/// The whole of file `path`, if it is at most `limit` bytes (else error
/// 8, ERROR_NOT_ENOUGH_MEMORY).
pub fn read(path: &str, limit: u64) -> Result<Vec<u8>, u32> {
    let p = wide(path);
    // SAFETY: a terminated path; the handle is closed below.
    let h = unsafe { CreateFileW(p.as_ptr(), GENERIC_READ, FILE_SHARE_READ, 0, OPEN_EXISTING, 0, 0) };
    if h == INVALID_HANDLE || h == 0 {
        return Err(last_error());
    }
    let mut size = 0i64;
    // SAFETY: our handle and an out size.
    let r = (|| {
        if unsafe { GetFileSizeEx(h, &mut size) } == 0 {
            return Err(last_error());
        }
        if size as u64 > limit {
            return Err(8);
        }
        let mut data = Vec::new();
        if data.try_reserve_exact(size as usize).is_err() {
            return Err(8);
        }
        let mut buf = alloc::vec![0u8; 64 * 1024];
        loop {
            let mut n = 0u32;
            // SAFETY: our handle and buffer.
            if unsafe { ReadFile(h, buf.as_mut_ptr(), buf.len() as u32, &mut n, 0) } == 0 {
                return Err(last_error());
            }
            if n == 0 {
                break;
            }
            data.extend_from_slice(&buf[..n as usize]);
            if data.len() as u64 > limit {
                return Err(8);
            }
        }
        Ok(data)
    })();
    // SAFETY: our handle.
    unsafe { CloseHandle(h) };
    r
}

/// Makes folder `path`.
pub fn make_dir(path: &str) -> Result<(), u32> {
    let p = wide(path);
    // SAFETY: a terminated path.
    if unsafe { CreateDirectoryW(p.as_ptr(), 0) } == 0 { Err(last_error()) } else { Ok(()) }
}

/// Renames (or moves within its drive) `from` to `to`, which must not
/// exist.
pub fn rename(from: &str, to: &str) -> Result<(), u32> {
    let (f, t) = (wide(from), wide(to));
    // SAFETY: terminated paths.
    if unsafe { MoveFileExW(f.as_ptr(), t.as_ptr(), 0) } == 0 { Err(last_error()) } else { Ok(()) }
}

/// Deletes file `path`, or folder `path` with everything in it.
pub fn remove(path: &str) -> Result<(), u32> {
    let p = wide(path);
    if is_dir(path) {
        for f in list(path)? {
            remove(&crate_join(path, &f.name))?;
        }
        // SAFETY: a terminated path.
        if unsafe { RemoveDirectoryW(p.as_ptr()) } == 0 {
            return Err(last_error());
        }
    } else {
        // SAFETY: a terminated path.
        if unsafe { DeleteFileW(p.as_ptr()) } == 0 {
            return Err(last_error());
        }
    }
    Ok(())
}

/// Copies file `from` to `to`, which must not exist.
pub fn copy_file(from: &str, to: &str) -> Result<(), u32> {
    let (f, t) = (wide(from), wide(to));
    // SAFETY: terminated paths; both handles are closed below.
    unsafe {
        let src = CreateFileW(f.as_ptr(), GENERIC_READ, FILE_SHARE_READ, 0, OPEN_EXISTING, 0, 0);
        if src == INVALID_HANDLE || src == 0 {
            return Err(last_error());
        }
        let dst = CreateFileW(t.as_ptr(), GENERIC_WRITE, 0, 0, CREATE_NEW, 0, 0);
        if dst == INVALID_HANDLE || dst == 0 {
            let e = last_error();
            CloseHandle(src);
            return Err(e);
        }
        let mut buf = alloc::vec![0u8; 64 * 1024];
        let r = loop {
            let mut n = 0u32;
            if ReadFile(src, buf.as_mut_ptr(), buf.len() as u32, &mut n, 0) == 0 {
                break Err(last_error());
            }
            if n == 0 {
                break Ok(());
            }
            let mut w = 0u32;
            if WriteFile(dst, buf.as_ptr(), n, &mut w, 0) == 0 || w != n {
                break Err(last_error());
            }
        };
        CloseHandle(src);
        CloseHandle(dst);
        if r.is_err() {
            DeleteFileW(t.as_ptr());
        }
        r
    }
}

/// Copies file or folder `from` (with everything in it) to `to`, which
/// must not exist; the number of files copied.
pub fn copy(from: &str, to: &str) -> Result<u32, u32> {
    if is_dir(from) {
        make_dir(to)?;
        let mut n = 0;
        for f in list(from)? {
            n += copy(&crate_join(from, &f.name), &crate_join(to, &f.name))?;
        }
        Ok(n)
    } else {
        copy_file(from, to).map(|()| 1)
    }
}

/// What a Win32 error code means, in a few words.
pub fn error_text(e: u32) -> String {
    let s = match e {
        2 => "The file cannot be found.",
        3 => "The path cannot be found.",
        5 => "Access is denied.",
        8 => "There is not enough memory.",
        15 => "The drive cannot be found.",
        17 => "It cannot be moved to another drive.",
        32 => "Another program is using it.",
        80 | 183 => "There is already a file or folder with that name.",
        112 => "There is not enough space on the disk.",
        123 => "The name is not valid.",
        145 => "The folder is not empty.",
        206 => "The name or path is too long.",
        _ => "",
    };
    if s.is_empty() { alloc::format!("Error {e}.") } else { alloc::format!("{s} (Error {e}.)") }
}
