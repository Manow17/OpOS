//! What an open file tells of itself and what can be set through its
//! handle: `GetFileInformationByHandle`, `GetFileInformationByHandleEx` and
//! `SetFileInformationByHandle`, on the kernel's file information classes.
//!
//! Measured on Windows 11:
//!
//! * A buffer smaller than a class's structure is ERROR_BAD_LENGTH (a name
//!   that does not fit ERROR_MORE_DATA, with its length told), no buffer at
//!   all ERROR_NOACCESS, a class that is only for setting (or only for
//!   asking) ERROR_INVALID_PARAMETER. Success leaves the last error alone.
//! * A directory lists itself a buffer at a time, up to ERROR_NO_MORE_FILES;
//!   the classes with "Restart" begin again. A file cannot be listed.
//! * A new name is relative to the current directory, unless a directory's
//!   handle comes with it.
//! * A device is ERROR_INVALID_FUNCTION for GetFileInformationByHandle.
//!
//! The file systems have no named streams, no compression and no protocol
//! of another computer; asking for them is ERROR_INVALID_PARAMETER, as on a
//! volume without them. Entries of a listing have the file number 0, which
//! says that the file system gives none there.

use crate::error::{ERROR_INVALID_PARAMETER, fail, refuse};
use crate::file::{GetFileType, path_error, std_handle};
use crate::nt::{IoStatus, NtQueryDirectoryFile, NtQueryInformationFile, NtQueryVolumeInformationFile, NtSetInformationFile};
use crate::path::nt_path;
use alloc::vec;
use alloc::vec::Vec;

const ERROR_INVALID_FUNCTION: u32 = 1;
const ERROR_BAD_LENGTH: u32 = 24;
const ERROR_NOACCESS: u32 = 998;

const STATUS_BUFFER_OVERFLOW: i32 = 0x8000_0005u32 as i32;
const FILE_TYPE_CHAR: u32 = 2;
const FILE_TYPE_PIPE: u32 = 3;

/// The kernel's classes.
pub(crate) mod class {
    pub const FULL_DIRECTORY: u32 = 2;
    pub const BOTH_DIRECTORY: u32 = 3;
    pub const BASIC: u32 = 4;
    pub const STANDARD: u32 = 5;
    pub const INTERNAL: u32 = 6;
    pub const NAME: u32 = 9;
    pub const RENAME: u32 = 10;
    pub const DISPOSITION: u32 = 13;
    pub const ALIGNMENT: u32 = 17;
    pub const ALLOCATION: u32 = 19;
    pub const END_OF_FILE: u32 = 20;
    pub const ATTRIBUTE_TAG: u32 = 35;
    pub const DISPOSITION_EX: u32 = 64;
    pub const RENAME_EX: u32 = 65;
    /// Of volumes.
    pub const VOLUME: u32 = 1;
    pub const SIZE: u32 = 3;
    pub const ATTRIBUTE: u32 = 5;
    pub const FULL_SIZE: u32 = 7;
    pub const OBJECT_ID: u32 = 8;
}

/// A kernel class of `N` bytes.
pub(crate) fn query<const N: usize>(h: usize, class: u32) -> Result<[u8; N], i32> {
    let (mut b, mut iosb) = ([0; N], IoStatus::default());
    // SAFETY: our buffer of the size stated.
    let s = unsafe { NtQueryInformationFile(std_handle(h), &mut iosb, b.as_mut_ptr(), N as u32, class) };
    if s < 0 { Err(s) } else { Ok(b) }
}

/// The first `N` bytes of a class of the file's volume.
pub(crate) fn query_volume<const N: usize>(h: usize, class: u32) -> Result<[u8; N], i32> {
    let (mut b, mut iosb) = ([0; N], IoStatus::default());
    // SAFETY: our buffer of the size stated.
    let s = unsafe { NtQueryVolumeInformationFile(std_handle(h), &mut iosb, b.as_mut_ptr(), N as u32, class) };
    if s < 0 && s != STATUS_BUFFER_OVERFLOW { Err(s) } else { Ok(b) }
}

pub(crate) fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

/// The volume's serial number.
fn serial(h: usize) -> Result<u32, i32> {
    query_volume::<18>(h, class::VOLUME).map(|v| u32_at(&v, 8))
}

// ------------------------------------------- GetFileInformationByHandle ----

/// BY_HANDLE_FILE_INFORMATION: 64-bit numbers have the high half first.
#[repr(C)]
#[derive(Default)]
pub struct ByHandle {
    attributes: u32,
    created: [u32; 2],
    accessed: [u32; 2],
    written: [u32; 2],
    serial: u32,
    size: [u32; 2],
    links: u32,
    index: [u32; 2],
}

fn by_handle(h: usize) -> Result<ByHandle, i32> {
    let basic: [u8; 40] = query(h, class::BASIC)?;
    let time = |o: usize| [u32_at(&basic, o), u32_at(&basic, o + 4)];
    let mut info = ByHandle { attributes: u32_at(&basic, 32), created: time(0), accessed: time(8), written: time(16), links: 1, ..ByHandle::default() };
    // A pipe has no more than that.
    if GetFileType(h) != FILE_TYPE_PIPE {
        let standard: [u8; 24] = query(h, class::STANDARD)?;
        let index: [u8; 8] = query(h, class::INTERNAL)?;
        info.size = [u32_at(&standard, 12), u32_at(&standard, 8)];
        info.links = u32_at(&standard, 16);
        info.index = [u32_at(&index, 4), u32_at(&index, 0)];
        info.serial = serial(h)?;
    }
    Ok(info)
}

/// # Safety
/// `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFileInformationByHandle(h: usize, out: *mut ByHandle) -> i32 {
    if out.is_null() {
        return refuse(ERROR_NOACCESS);
    }
    match by_handle(h) {
        Ok(info) => {
            // SAFETY: checked above.
            unsafe { out.write_unaligned(info) };
            1
        }
        Err(_) if GetFileType(h) == FILE_TYPE_CHAR => refuse(ERROR_INVALID_FUNCTION),
        Err(s) => fail(s),
    }
}

// ----------------------------------------- GetFileInformationByHandleEx ----

/// A structure of a listing: the kernel's class, where the name is there and
/// in the program's structure, and by how much a listing can grow (a part of
/// this many gets one more).
struct Listing {
    class: u32,
    name: usize,
    out_name: usize,
    /// The program's structure with one character, which a buffer must hold.
    size: usize,
    grows: usize,
    restart: bool,
}

/// FILE_ID_BOTH_DIR_INFO, FILE_FULL_DIR_INFO, FILE_ID_EXTD_DIR_INFO. All
/// start alike.
fn listing(class: u32) -> Option<Listing> {
    let (kernel, name, out_name, size, grows) = match class {
        10 | 11 => (class::BOTH_DIRECTORY, 94, 104, 112, 6),
        14 | 15 => (class::FULL_DIRECTORY, 68, 68, 72, 0),
        19 | 20 => (class::FULL_DIRECTORY, 68, 88, 96, 3),
        _ => return None,
    };
    Some(Listing { class: kernel, name, out_name, size, grows, restart: matches!(class, 11 | 15 | 20) })
}

/// The entries `from` (up to `name` alike) with their names moved to
/// `out_name`; what is between is 0.
fn rebuild(from: &[u8], name: usize, out_name: usize) -> Vec<u8> {
    let (mut out, mut at) = (Vec::new(), 0);
    loop {
        let entry = &from[at..];
        let (next, length) = (u32_at(entry, 0) as usize, u32_at(entry, 60) as usize);
        let start = out.len();
        out.extend_from_slice(&entry[..name]);
        out.resize(start + out_name, 0);
        out.extend_from_slice(&entry[name..name + length]);
        if next == 0 {
            return out;
        }
        out.resize(out.len().next_multiple_of(8), 0);
        let offset = (out.len() - start) as u32;
        out[start..start + 4].copy_from_slice(&offset.to_le_bytes());
        at += next;
    }
}

fn list(h: usize, l: &Listing, size: usize) -> Result<Vec<u8>, i32> {
    // An entry grows by at most a part, so that the kernel's fit after it.
    let room = if l.grows == 0 { size } else { (size - size / (l.grows + 1)) & !7 };
    let (mut b, mut iosb) = (vec![0u8; room], IoStatus::default());
    // SAFETY: our buffer of the size stated; no event, routine or pattern.
    let s = unsafe { NtQueryDirectoryFile(h, 0, 0, 0, &mut iosb, b.as_mut_ptr(), room as u32, l.class, 0, core::ptr::null(), l.restart.into()) };
    if s < 0 {
        return Err(s);
    }
    b.truncate(iosb.information);
    Ok(if l.name == l.out_name { b } else { rebuild(&b, l.name, l.out_name) })
}

/// FILE_STORAGE_INFO: sectors as the volume has them, all aligned.
fn storage(h: usize) -> Result<Vec<u8>, i32> {
    /// STORAGE_INFO_FLAGS_ALIGNED_DEVICE and _PARTITION_ALIGNED_ON_DEVICE.
    const ALIGNED: u32 = 3;
    let sector = u32_at(&query_volume::<32>(h, class::FULL_SIZE)?, 28);
    Ok([sector, sector, sector, sector, ALIGNED, 0, 0].iter().flat_map(|v| v.to_le_bytes()).collect())
}

/// FILE_ID_INFO: the volume's serial number and the file's, 128 bits long.
fn identity(h: usize) -> Result<Vec<u8>, i32> {
    let mut b = u64::from(serial(h)?).to_le_bytes().to_vec();
    b.extend(query::<8>(h, class::INTERNAL)?);
    b.resize(24, 0);
    Ok(b)
}

/// The size of a class's structure, or None if it cannot be asked for.
fn size_to_ask(class: u32) -> Option<usize> {
    Some(match class {
        0 => 40,
        1 => 24,
        2 | 24 => 8,
        9 => 8,
        16 => 28,
        17 | 23 => 4,
        18 => 24,
        _ => listing(class)?.size,
    })
}

/// # Safety
/// `out` is null or has room for `size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFileInformationByHandleEx(h: usize, class: u32, out: *mut u8, size: u32) -> i32 {
    let Some(needed) = size_to_ask(class) else { return refuse(ERROR_INVALID_PARAMETER) };
    if (size as usize) < needed {
        return refuse(ERROR_BAD_LENGTH);
    }
    if out.is_null() {
        return refuse(ERROR_NOACCESS);
    }
    let answer = match class {
        0 => query::<40>(h, class::BASIC).map(Vec::from),
        1 => query::<24>(h, class::STANDARD).map(Vec::from),
        // The file's path below its volume, straight to the program.
        2 | 24 => {
            let mut iosb = IoStatus::default();
            // SAFETY: the caller's buffer.
            let s = unsafe { NtQueryInformationFile(h, &mut iosb, out, size, class::NAME) };
            return if s == 0 { 1 } else { fail(s) };
        }
        9 => query::<8>(h, class::ATTRIBUTE_TAG).map(Vec::from),
        16 => storage(h),
        17 => query::<4>(h, class::ALIGNMENT).map(Vec::from),
        18 => identity(h),
        // FILE_CASE_SENSITIVE_INFO: no directory is.
        23 => query::<24>(h, class::STANDARD).map(|_| vec![0; 4]),
        _ => match listing(class) {
            Some(l) => list(h, &l, size as usize),
            None => return refuse(ERROR_INVALID_PARAMETER),
        },
    };
    match answer {
        Ok(b) if b.len() <= size as usize => {
            // SAFETY: the caller's buffer, which is large enough.
            unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), out, b.len()) };
            1
        }
        Ok(_) => fail(STATUS_BUFFER_OVERFLOW),
        Err(s) => fail(s),
    }
}

// ------------------------------------------- SetFileInformationByHandle ----

/// Where FILE_RENAME_INFO has its directory, its name's length in bytes and
/// its name.
const RENAME_ROOT: usize = 8;
const RENAME_LENGTH: usize = 16;
const RENAME_NAME: usize = 20;

/// FILE_RENAME_INFO with the full path the kernel wants; None if there is no
/// such path (the error is left).
fn renaming(info: &[u8]) -> Option<Vec<u8>> {
    let length = u32_at(info, RENAME_LENGTH) as usize;
    let Some(name) = info[RENAME_NAME..].get(..length) else {
        refuse(ERROR_BAD_LENGTH);
        return None;
    };
    if info[RENAME_ROOT..RENAME_LENGTH] != [0; 8] {
        return Some(info[..RENAME_NAME + length].to_vec());
    }
    let name: Vec<u16> = name.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    let path = nt_path(&name).map_err(path_error).ok()?;
    let mut b = info[..RENAME_NAME].to_vec();
    b[RENAME_LENGTH..].copy_from_slice(&(2 * path.len() as u32).to_le_bytes());
    b.extend(path.iter().flat_map(|c| c.to_le_bytes()));
    Some(b)
}

/// # Safety
/// `info` is null or has `size` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetFileInformationByHandle(h: usize, class: u32, info: *const u8, size: u32) -> i32 {
    /// The kernel class for a hint that changes nothing.
    const NONE: u32 = 0;
    let (kernel, needed) = match class {
        0 => (class::BASIC, 40),
        3 => (class::RENAME, 24),
        4 => (class::DISPOSITION, 1),
        5 => (class::ALLOCATION, 8),
        6 => (class::END_OF_FILE, 8),
        // FileIoPriorityHintInfo: every request has the same priority.
        12 => (NONE, 4),
        21 => (class::DISPOSITION_EX, 4),
        22 => (class::RENAME_EX, 24),
        _ => return refuse(ERROR_INVALID_PARAMETER),
    };
    if (size as usize) < needed {
        return refuse(ERROR_BAD_LENGTH);
    }
    if info.is_null() {
        return refuse(ERROR_NOACCESS);
    }
    // SAFETY: the caller's buffer.
    let mut info = unsafe { core::slice::from_raw_parts(info, size as usize) };
    if kernel == NONE {
        return query::<24>(h, class::STANDARD).map_or_else(fail, |_| 1);
    }
    let renamed;
    if matches!(kernel, class::RENAME | class::RENAME_EX) {
        let Some(b) = renaming(info) else { return 0 };
        renamed = b;
        info = &renamed;
    }
    let mut iosb = IoStatus::default();
    // SAFETY: a buffer of the length stated.
    let s = unsafe { NtSetInformationFile(h, &mut iosb, info.as_ptr(), info.len() as u32, kernel) };
    if s < 0 { fail(s) } else { 1 }
}
