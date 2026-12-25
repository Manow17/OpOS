//! Drives: the letters there are, what a letter stands for, and the space on
//! a disk.
//!
//! Measured on Windows 11 (k32vol.c): GetDiskFreeSpace takes any folder, NULL
//! for the current one; a file is ERROR_DIRECTORY, a folder that is missing
//! ERROR_FILE_NOT_FOUND, but ERROR_PATH_NOT_FOUND for GetDiskFreeSpaceEx, and
//! a device, or a volume without the separator behind it,
//! ERROR_INVALID_FUNCTION.

use crate::error::{ERROR_INVALID_HANDLE, ERROR_INVALID_PARAMETER, GetLastError, SetLastError, from_status, refuse};
use crate::file::{CloseHandle, ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, SYNCHRONIZE, ansi_arg, basic_of, open, wide_z};
use crate::fileinfo::{class, query_volume};
use crate::path::{current_dir, full_path, is_blank, is_sep, upper};
use crate::procinfo::u64_at;
use crate::volume::{error_of, is_raw, root_len};
use alloc::vec::Vec;

const ERROR_INVALID_FUNCTION: u32 = 1;
const ERROR_ACCESS_DENIED: u32 = 5;
const ERROR_INSUFFICIENT_BUFFER: u32 = 122;

const FILE_LIST_DIRECTORY: u32 = 0x1;

const BS: u16 = b'\\' as u16;
const COLON: u16 = b':' as u16;

// ----------------------------------------------------------- letters ----

/// GetLogicalDrives: a bit per drive letter whose root opens (A is bit
/// 0). OpOS has no mount manager to ask, so each letter's root is tried;
/// the last error is left as it was.
#[unsafe(no_mangle)]
pub extern "system" fn GetLogicalDrives() -> u32 {
    let saved = GetLastError();
    let mut mask = 0;
    for i in 0..26u16 {
        if basic_of(&[u16::from(b'A') + i, COLON, BS]).is_ok() {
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
            v.extend_from_slice(&[u16::from(b'A') + i, COLON, BS, 0]);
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
    let mut path = if root.is_null() {
        // The separator alone is the root of the current directory's drive.
        Vec::from([BS])
    } else {
        wide_z(root).to_vec()
    };
    if path.len() == 2 && path[1] == COLON {
        path.push(BS);
    }
    // The full path must end in a separator (`X:\.` does, `.` does not).
    let full = match full_path(&path) {
        Ok(f) if f.last().is_some_and(|&c| is_sep(c)) => f,
        _ => {
            SetLastError(saved);
            return 1;
        }
    };
    let is_root = root_len(&full) == Some(full.len());
    // A file answers too (`file.txt\`): open it without the separator.
    let mut open = &full[..];
    if !is_root {
        while open.len() > 1 && open.last().is_some_and(|&c| is_sep(c)) {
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

// ----------------------------------------------------------- devices ----

/// The devices without a drive letter that have a name.
const DEVICES: [(&str, &str); 3] = [("CON", "\\Device\\ConDrv\\Console"), ("NUL", "\\Device\\Null"), ("PIPE", "\\Device\\NamedPipe")];

/// What a device's name stands for: for a drive the name that image paths
/// have too, `\Device\HarddiskVolumeN`.
pub(crate) fn target_of(name: &[u16]) -> Result<Vec<u16>, u32> {
    if is_blank(name) || name.contains(&BS) {
        return Err(ERROR_INVALID_HANDLE);
    }
    if let &[letter, COLON] = name {
        let number = u32::from(upper(letter)).wrapping_sub(u32::from(b'A'));
        if number >= 26 || GetLogicalDrives() & (1u32 << number) == 0 {
            return Err(ERROR_FILE_NOT_FOUND);
        }
        let mut target: Vec<u16> = "\\Device\\HarddiskVolume".encode_utf16().collect();
        let n = number as u16 + 1;
        target.extend((n >= 10).then_some(u16::from(b'0') + n / 10));
        target.push(u16::from(b'0') + n % 10);
        return Ok(target);
    }
    let same = |known: &str| known.len() == name.len() && known.bytes().zip(name).all(|(a, &b)| u16::from(a) == upper(b));
    DEVICES.iter().find(|(known, _)| same(known)).map(|(_, target)| target.encode_utf16().collect()).ok_or(ERROR_FILE_NOT_FOUND)
}

/// The target of `name`, or every name, each with a NUL, and another at the
/// end.
fn devices(name: Option<&[u16]>) -> Result<Vec<u16>, u32> {
    let mut list = Vec::new();
    if let Some(name) = name {
        list = target_of(name)?;
        list.push(0);
    } else {
        let letters = GetLogicalDrives();
        for i in (0..26u16).filter(|i| letters & (1u32 << i) != 0) {
            list.extend([u16::from(b'A') + i, COLON, 0]);
        }
        for (name, _) in DEVICES {
            list.extend(name.encode_utf16());
            list.push(0);
        }
    }
    list.push(0);
    Ok(list)
}

/// Gives a list, and returns its length.
///
/// # Safety
/// `out` has `size` units.
unsafe fn give_list<T: Copy>(list: Result<Vec<T>, u32>, out: *mut T, size: u32) -> u32 {
    match list {
        Ok(list) if list.len() <= size as usize => {
            // SAFETY: it fits.
            unsafe { core::ptr::copy_nonoverlapping(list.as_ptr(), out, list.len()) };
            list.len() as u32
        }
        other => {
            SetLastError(other.err().unwrap_or(ERROR_INSUFFICIENT_BUFFER));
            0
        }
    }
}

/// # Safety
/// `name` is null or ends with a NUL; `out` has `size` units.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn QueryDosDeviceW(name: *const u16, out: *mut u16, size: u32) -> u32 {
    // SAFETY: the caller's contract.
    unsafe { give_list(devices((!name.is_null()).then(|| wide_z(name))), out, size) }
}

/// # Safety
/// As [`QueryDosDeviceW`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn QueryDosDeviceA(name: *const u8, out: *mut u8, size: u32) -> u32 {
    let name = (!name.is_null()).then(|| ansi_arg(name));
    let list = devices(name.as_ref().map(|n| wide_z(n.as_ptr())));
    // SAFETY: the caller's contract.
    unsafe { give_list(list.map(|l| crate::nls::to_ansi(&l)), out, size) }
}

/// Gives a device a name. Programs cannot here (ERROR_ACCESS_DENIED), and so
/// there is none to take away: Windows says so only if a target is given.
///
/// # Safety
/// The strings are null or end with a NUL.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DefineDosDeviceW(flags: u32, name: *const u16, target: *const u16) -> i32 {
    const DDD_REMOVE_DEFINITION: u32 = 2;
    /// RAW_TARGET_PATH, REMOVE_DEFINITION, EXACT_MATCH_ON_REMOVE,
    /// NO_BROADCAST_SYSTEM, LUID_BROADCAST_DRIVE.
    const DDD_FLAGS: u32 = 0x1F;
    let remove = flags & DDD_REMOVE_DEFINITION != 0;
    if flags & !DDD_FLAGS != 0 || name.is_null() || target.is_null() && !remove {
        return refuse(ERROR_INVALID_PARAMETER);
    }
    if !remove || target_of(wide_z(name)).is_ok() {
        return refuse(ERROR_ACCESS_DENIED);
    }
    if target.is_null() { 1 } else { refuse(ERROR_FILE_NOT_FOUND) }
}

/// # Safety
/// As [`DefineDosDeviceW`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DefineDosDeviceA(flags: u32, name: *const u8, target: *const u8) -> i32 {
    let wide = |s: *const u8| (!s.is_null()).then(|| ansi_arg(s));
    let (name, target) = (wide(name), wide(target));
    let at = |s: &Option<Vec<u16>>| s.as_ref().map_or(core::ptr::null(), |s| s.as_ptr());
    // SAFETY: the converted strings.
    unsafe { DefineDosDeviceW(flags, at(&name), at(&target)) }
}

// ------------------------------------------------------------- space ----

/// A class of the volume that folder `path` is on, None for the current one.
fn volume_of_folder<const N: usize>(path: Option<&[u16]>, class: u32) -> Result<[u8; N], u32> {
    let current = path.is_none().then(current_dir);
    let path = path.or(current.as_deref()).unwrap_or_default();
    if is_blank(path) {
        return Err(ERROR_PATH_NOT_FOUND);
    }
    if full_path(path).is_ok_and(|f| is_raw(&f) && root_len(&f).is_none()) {
        return Err(ERROR_INVALID_FUNCTION);
    }
    // A folder (FILE_DIRECTORY_FILE), synchronously.
    let (h, _) = open(path, FILE_LIST_DIRECTORY | SYNCHRONIZE, 0x7, 1, 0x21, 0, false).map_err(error_of)?;
    let answer = query_volume::<N>(h, class).map_err(from_status);
    CloseHandle(h);
    answer
}

/// # Safety
/// The pointers are null or writable.
unsafe fn free_space(path: Option<&[u16]>, sectors: *mut u32, bytes: *mut u32, free: *mut u32, total: *mut u32) -> i32 {
    // FILE_FS_SIZE_INFORMATION: all clusters, the free ones, sectors of each,
    // bytes of a sector. More clusters than fit are told as the most.
    let b = match volume_of_folder::<24>(path, class::SIZE) {
        Ok(b) => b,
        Err(e) => return refuse(e),
    };
    let cut = |at| u32::try_from(u64_at(&b, at)).unwrap_or(u32::MAX);
    let geometry = u64_at(&b, 16);
    for (out, value) in [(sectors, geometry as u32), (bytes, (geometry >> 32) as u32), (free, cut(8)), (total, cut(0))] {
        if !out.is_null() {
            // SAFETY: the caller's contract.
            unsafe { out.write(value) };
        }
    }
    1
}

/// # Safety
/// `path` is null or ends with a NUL; the others are null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDiskFreeSpaceW(path: *const u16, sectors: *mut u32, bytes: *mut u32, free: *mut u32, total: *mut u32) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { free_space((!path.is_null()).then(|| wide_z(path)), sectors, bytes, free, total) }
}

/// # Safety
/// As [`GetDiskFreeSpaceW`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDiskFreeSpaceA(path: *const u8, sectors: *mut u32, bytes: *mut u32, free: *mut u32, total: *mut u32) -> i32 {
    let path = (!path.is_null()).then(|| ansi_arg(path));
    // SAFETY: the caller's contract.
    unsafe { free_space(path.as_ref().map(|p| wide_z(p.as_ptr())), sectors, bytes, free, total) }
}

/// # Safety
/// The pointers are null or writable.
unsafe fn free_bytes(path: Option<&[u16]>, available: *mut u64, total: *mut u64, free: *mut u64) -> i32 {
    // FILE_FS_FULL_SIZE_INFORMATION: all clusters, those free for the caller,
    // the free ones, sectors of each, bytes of a sector.
    let b = match volume_of_folder::<32>(path, class::FULL_SIZE) {
        Ok(b) => b,
        Err(ERROR_FILE_NOT_FOUND) => return refuse(ERROR_PATH_NOT_FOUND),
        Err(e) => return refuse(e),
    };
    let geometry = u64_at(&b, 24);
    let cluster = (geometry & 0xFFFF_FFFF) * (geometry >> 32);
    for (out, at) in [(available, 8), (total, 0), (free, 16)] {
        if !out.is_null() {
            // SAFETY: the caller's contract.
            unsafe { out.write_unaligned(u64_at(&b, at) * cluster) };
        }
    }
    1
}

/// # Safety
/// As [`GetDiskFreeSpaceW`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDiskFreeSpaceExW(path: *const u16, available: *mut u64, total: *mut u64, free: *mut u64) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { free_bytes((!path.is_null()).then(|| wide_z(path)), available, total, free) }
}

/// # Safety
/// As [`GetDiskFreeSpaceW`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDiskFreeSpaceExA(path: *const u8, available: *mut u64, total: *mut u64, free: *mut u64) -> i32 {
    let path = (!path.is_null()).then(|| ansi_arg(path));
    // SAFETY: the caller's contract.
    unsafe { free_bytes(path.as_ref().map(|p| wide_z(p.as_ptr())), available, total, free) }
}
