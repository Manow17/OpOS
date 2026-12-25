//! Volumes: what is told of one, its name `\\?\Volume{GUID}\`, and the
//! volume a path is on. The GUID is that of the partition.
//!
//! Every volume that programs can reach has a drive letter, and no other
//! folder leads to one: OpOS has no mount points.
//!
//! Measured on Windows 11 (k32vol.c):
//!
//! * GetVolumeInformation wants a root that ends in a separator
//!   (ERROR_INVALID_NAME); another folder is ERROR_DIR_NOT_ROOT. A buffer too
//!   short for the file system's name is ERROR_BAD_LENGTH, but
//!   ERROR_MORE_DATA below two units.
//! * GetVolumePathName keeps the drive letter as it was written, asks nobody
//!   whether the path is there (only the drive must be), and leaves out the
//!   last separator if just that does not fit.
//! * A volume's name takes 50 units with its NUL; less room is
//!   ERROR_FILENAME_EXCED_RANGE.

use crate::drives::GetLogicalDrives;
use crate::error::{ERROR_INVALID_HANDLE, ERROR_INVALID_PARAMETER, GetLastError, SetLastError, from_status, refuse};
use crate::file::{CloseHandle, ERROR_FILE_NOT_FOUND, ERROR_INVALID_NAME, ERROR_PATH_NOT_FOUND, INVALID_HANDLE_VALUE, SYNCHRONIZE, ansi_arg, basic_of, open, path_error, wide_z};
use crate::fileinfo::{class, query_volume, u32_at};
use crate::nls::to_ansi;
use crate::path::{full_path, is_blank, is_sep, upper};
use alloc::vec::Vec;
use opos_rtl::handle::{self, Object};

const ERROR_ACCESS_DENIED: u32 = 5;
const ERROR_NO_MORE_FILES: u32 = 18;
const ERROR_BAD_LENGTH: u32 = 24;
const ERROR_DIR_NOT_ROOT: u32 = 144;
const ERROR_FILENAME_EXCED_RANGE: u32 = 206;
const ERROR_MORE_DATA: u32 = 234;
const ERROR_NOT_A_REPARSE_POINT: u32 = 4390;

const FILE_READ_ATTRIBUTES: u32 = 0x80;

const BS: u16 = b'\\' as u16;
const COLON: u16 = b':' as u16;

/// The length of `Volume{GUID}`.
const GUID_NAME: usize = 44;
/// The length of a volume's name with its NUL.
const NAME_SIZE: u32 = 50;

/// The Win32 error of [`open`]'s failure.
pub(crate) fn error_of(status: i32) -> u32 {
    if status == -1 { GetLastError() } else { from_status(status) }
}

// ------------------------------------------------------------- roots ----

/// Whether a path starts with `\\?\` or `\\.\`.
pub(crate) fn is_raw(path: &[u16]) -> bool {
    path.len() >= 4 && is_sep(path[0]) && is_sep(path[1]) && (path[2] == u16::from(b'?') || path[2] == u16::from(b'.')) && is_sep(path[3])
}

/// Where the volume's name ends in a full path: behind `X:` or
/// `Volume{GUID}`. None for a device.
fn root_end(full: &[u16]) -> Option<usize> {
    let start = if is_raw(full) { 4 } else { 0 };
    let rest = &full[start..];
    if rest.len() >= 2 && rest[1] == COLON {
        return Some(start + 2);
    }
    let is_guid = rest.len() >= GUID_NAME && rest[GUID_NAME - 1] == u16::from(b'}') && rest.iter().zip(b"VOLUME{").all(|(&a, &b)| upper(a) == u16::from(b));
    (start != 0 && is_guid).then_some(start + GUID_NAME)
}

/// Where the root of a full path ends, with its separator. None if there is no
/// separator, or for a device.
pub(crate) fn root_len(full: &[u16]) -> Option<usize> {
    root_end(full).filter(|&e| full.get(e).is_some_and(|&c| is_sep(c))).map(|e| e + 1)
}

/// Why a path is no volume's root.
enum NotRoot {
    /// It is another folder.
    Folder,
    Error(u32),
}

/// Opens the root of a volume that `path` names.
fn open_root(path: &[u16]) -> Result<usize, NotRoot> {
    let full = full_path(path).map_err(|e| {
        path_error(e);
        NotRoot::Error(GetLastError())
    })?;
    let is_root = root_len(&full) == Some(full.len());
    let mut name = &full[..];
    while let ([rest @ .., last], false) = (name, is_root)
        && is_sep(*last)
    {
        name = rest;
    }
    // A folder (FILE_DIRECTORY_FILE), synchronously.
    match open(name, FILE_READ_ATTRIBUTES | SYNCHRONIZE, 0x7, 1, 0x21, 0, false) {
        Ok((h, _)) if is_root => Ok(h),
        Ok((h, _)) => {
            CloseHandle(h);
            Err(NotRoot::Folder)
        }
        Err(s) => Err(NotRoot::Error(error_of(s))),
    }
}

// ------------------------------------------------------- information ----

/// Where GetVolumeInformation's answers go; null for one that is not wanted.
struct Wanted<T> {
    label: *mut T,
    label_size: u32,
    serial: *mut u32,
    longest_name: *mut u32,
    flags: *mut u32,
    system: *mut T,
    system_size: u32,
}

/// The text of `length` bytes at `at`.
fn text(b: &[u8], at: usize, length: u32) -> Vec<u16> {
    b[at..].chunks_exact(2).take(length as usize / 2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect()
}

/// Copies `text` and a NUL.
///
/// # Safety
/// `out` has room for them.
unsafe fn put<T: Copy + Default>(text: &[T], out: *mut T) {
    // SAFETY: the caller's contract.
    unsafe {
        core::ptr::copy_nonoverlapping(text.as_ptr(), out, text.len());
        out.add(text.len()).write(T::default());
    }
}

/// Tells of the volume that `h` is on.
///
/// # Safety
/// The pointers in `to` are null or writable, the texts for their sizes.
unsafe fn information<T: Copy + Default>(h: usize, to: Wanted<T>, convert: impl Fn(&[u16]) -> Vec<T>) -> Result<(), u32> {
    /// Room for the longest label or name.
    const SIZE: usize = 18 + 2 * 256;
    if !to.label.is_null() || !to.serial.is_null() {
        let v = query_volume::<SIZE>(h, class::VOLUME).map_err(from_status)?;
        if !to.label.is_null() {
            let label = convert(&text(&v, 18, u32_at(&v, 12)));
            if label.len() >= to.label_size as usize {
                return Err(ERROR_MORE_DATA);
            }
            // SAFETY: it fits.
            unsafe { put(&label, to.label) };
        }
        if !to.serial.is_null() {
            // SAFETY: the caller's contract.
            unsafe { to.serial.write(u32_at(&v, 8)) };
        }
    }
    if to.longest_name.is_null() && to.flags.is_null() && to.system.is_null() {
        return Ok(());
    }
    let v = query_volume::<SIZE>(h, class::ATTRIBUTE).map_err(from_status)?;
    if !to.system.is_null() {
        let name = convert(&text(&v, 12, u32_at(&v, 8)));
        if name.len() >= to.system_size as usize {
            return Err(if to.system_size < 2 { ERROR_MORE_DATA } else { ERROR_BAD_LENGTH });
        }
        // SAFETY: it fits.
        unsafe { put(&name, to.system) };
    }
    for (out, at) in [(to.flags, 0), (to.longest_name, 4)] {
        if !out.is_null() {
            // SAFETY: the caller's contract.
            unsafe { out.write(u32_at(&v, at)) };
        }
    }
    Ok(())
}

/// [`information`] for the root `path`, None for the current directory's.
///
/// # Safety
/// As [`information`].
unsafe fn root_information<T: Copy + Default>(path: Option<&[u16]>, to: Wanted<T>, convert: impl Fn(&[u16]) -> Vec<T>) -> i32 {
    let path = path.unwrap_or(&[BS]);
    if is_blank(path) {
        return refuse(ERROR_PATH_NOT_FOUND);
    }
    if full_path(path).is_ok_and(|f| !f.last().is_some_and(|&c| is_sep(c))) {
        return refuse(ERROR_INVALID_NAME);
    }
    let h = match open_root(path) {
        Ok(h) => h,
        Err(NotRoot::Folder) => return refuse(ERROR_DIR_NOT_ROOT),
        Err(NotRoot::Error(e)) => return refuse(e),
    };
    // SAFETY: the caller's contract.
    let done = unsafe { information(h, to, convert) };
    CloseHandle(h);
    done.map_or_else(refuse, |()| 1)
}

/// # Safety
/// `root` is null or ends with a NUL; the others are null or writable, the
/// texts for their sizes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetVolumeInformationW(root: *const u16, label: *mut u16, label_size: u32, serial: *mut u32, longest_name: *mut u32, flags: *mut u32, system: *mut u16, system_size: u32) -> i32 {
    let path = (!root.is_null()).then(|| wide_z(root));
    // SAFETY: the caller's contract.
    unsafe { root_information(path, Wanted { label, label_size, serial, longest_name, flags, system, system_size }, <[u16]>::to_vec) }
}

/// # Safety
/// As [`GetVolumeInformationW`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetVolumeInformationA(root: *const u8, label: *mut u8, label_size: u32, serial: *mut u32, longest_name: *mut u32, flags: *mut u32, system: *mut u8, system_size: u32) -> i32 {
    let path = (!root.is_null()).then(|| ansi_arg(root));
    let path = path.as_ref().map(|p| wide_z(p.as_ptr()));
    // SAFETY: the caller's contract.
    unsafe { root_information(path, Wanted { label, label_size, serial, longest_name, flags, system, system_size }, to_ansi) }
}

/// # Safety
/// As [`GetVolumeInformationW`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetVolumeInformationByHandleW(file: usize, label: *mut u16, label_size: u32, serial: *mut u32, longest_name: *mut u32, flags: *mut u32, system: *mut u16, system_size: u32) -> i32 {
    // SAFETY: the caller's contract.
    let done = unsafe { information(file, Wanted { label, label_size, serial, longest_name, flags, system, system_size }, <[u16]>::to_vec) };
    done.map_or_else(refuse, |()| 1)
}

// ------------------------------------------------------------- names ----

/// The name of the volume that `h` is on.
fn name_of(h: usize) -> Result<Vec<u16>, u32> {
    /// The GUID's bytes in the order of its text, and where a hyphen follows.
    const ORDER: [usize; 16] = [3, 2, 1, 0, 5, 4, 7, 6, 8, 9, 10, 11, 12, 13, 14, 15];
    const HYPHEN_AFTER: [usize; 4] = [0, 4, 6, 9];
    let id = query_volume::<64>(h, class::OBJECT_ID).map_err(from_status)?;
    let mut name: Vec<u16> = "\\\\?\\Volume{".encode_utf16().collect();
    for at in ORDER {
        for digit in [id[at] >> 4, id[at] & 0xF] {
            name.push(u16::from(b"0123456789abcdef"[usize::from(digit)]));
        }
        if HYPHEN_AFTER.contains(&at) {
            name.push(u16::from(b'-'));
        }
    }
    name.extend([u16::from(b'}'), BS]);
    Ok(name)
}

/// Every volume: the letter of its drive, and its name.
fn volumes() -> Vec<(u16, Vec<u16>)> {
    let letters = GetLogicalDrives();
    let named = |i: u16| {
        let letter = u16::from(b'A') + i;
        let h = open_root(&[letter, COLON, BS]).ok()?;
        let name = name_of(h);
        CloseHandle(h);
        Some((letter, name.ok()?))
    };
    (0..26u16).filter(|i| letters & (1u32 << i) != 0).filter_map(named).collect()
}

/// The letter of the drive that file `h` is on, and the volume's name.
pub(crate) fn home_of(h: usize) -> Result<(u16, Vec<u16>), u32> {
    let name = name_of(h)?;
    let mut all = volumes();
    // The system's own files are on a volume that has no letter, but are
    // found on `C:`.
    let on = |letter: u8| all.iter().position(|(l, _)| *l == u16::from(letter));
    let at = all.iter().position(|(_, n)| *n == name).or_else(|| on(b'C')).ok_or(ERROR_FILE_NOT_FOUND)?;
    Ok(all.swap_remove(at))
}

/// The name of the volume whose root is `path`, which must end in `\`.
fn name_at(path: &[u16]) -> Result<Vec<u16>, u32> {
    if path.last() != Some(&BS) {
        return Err(ERROR_INVALID_NAME);
    }
    let h = open_root(path).map_err(|e| match e {
        NotRoot::Folder => ERROR_NOT_A_REPARSE_POINT,
        NotRoot::Error(ERROR_PATH_NOT_FOUND) => ERROR_FILE_NOT_FOUND,
        NotRoot::Error(e) => e,
    })?;
    let name = name_of(h);
    CloseHandle(h);
    name
}

/// Gives a volume's name to a buffer of `size` units, which is emptied if it
/// is too short or there is no name.
///
/// # Safety
/// `out` has `size` units, at least one.
unsafe fn give_name<T: Copy + Default>(name: Result<Vec<T>, u32>, out: *mut T, size: u32) -> i32 {
    match name {
        Ok(name) if size >= NAME_SIZE => {
            // SAFETY: it fits.
            unsafe { put(&name, out) };
            1
        }
        other => {
            // SAFETY: the caller's contract.
            unsafe { out.write(T::default()) };
            refuse(other.err().unwrap_or(ERROR_FILENAME_EXCED_RANGE))
        }
    }
}

/// # Safety
/// `path` is null or ends with a NUL; `out` is null or has `size` units.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetVolumeNameForVolumeMountPointW(path: *const u16, out: *mut u16, size: u32) -> i32 {
    if path.is_null() || out.is_null() || size == 0 {
        return refuse(ERROR_INVALID_PARAMETER);
    }
    // SAFETY: the caller's contract.
    unsafe { give_name(name_at(wide_z(path)), out, size) }
}

/// # Safety
/// As [`GetVolumeNameForVolumeMountPointW`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetVolumeNameForVolumeMountPointA(path: *const u8, out: *mut u8, size: u32) -> i32 {
    if path.is_null() || out.is_null() || size == 0 {
        return refuse(ERROR_INVALID_PARAMETER);
    }
    // SAFETY: the caller's contract.
    unsafe { give_name(name_at(wide_z(ansi_arg(path).as_ptr())).map(|n| to_ansi(&n)), out, size) }
}

/// The root of the volume that `path` is or would be on.
fn volume_path(path: &[u16]) -> Result<Vec<u16>, u32> {
    if is_blank(path) {
        return Err(ERROR_INVALID_NAME);
    }
    let has_drive = path.get(1) == Some(&COLON);
    let Ok(mut root) = full_path(path) else {
        return Err(if has_drive { ERROR_FILE_NOT_FOUND } else { ERROR_PATH_NOT_FOUND });
    };
    let end = root_end(&root);
    root.truncate(end.unwrap_or(root.len()));
    root.push(BS);
    if has_drive {
        root[0] = path[0];
    }
    // (A device has no root to be asked for.)
    if end.is_some() && basic_of(&root).is_err() { Err(ERROR_FILE_NOT_FOUND) } else { Ok(root) }
}

/// Gives a root, without its separator if only that does not fit.
///
/// # Safety
/// `out` has `size` units, at least one.
unsafe fn give_root<T: Copy + Default>(root: Result<Vec<T>, u32>, out: *mut T, size: u32) -> i32 {
    let root = root.and_then(|r| if r.len() > size as usize { Err(ERROR_FILENAME_EXCED_RANGE) } else { Ok(r) });
    match root {
        Ok(root) => {
            // SAFETY: as much as fits.
            unsafe { put(&root[..root.len().min(size as usize - 1)], out) };
            1
        }
        Err(e) => {
            // SAFETY: the caller's contract.
            unsafe { out.write(T::default()) };
            refuse(e)
        }
    }
}

/// # Safety
/// `path` is null or ends with a NUL; `out` is null or has `size` units.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetVolumePathNameW(path: *const u16, out: *mut u16, size: u32) -> i32 {
    if path.is_null() || out.is_null() || size == 0 {
        return refuse(ERROR_INVALID_PARAMETER);
    }
    // SAFETY: the caller's contract.
    unsafe { give_root(volume_path(wide_z(path)), out, size) }
}

/// # Safety
/// As [`GetVolumePathNameW`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetVolumePathNameA(path: *const u8, out: *mut u8, size: u32) -> i32 {
    if path.is_null() || out.is_null() || size == 0 {
        return refuse(ERROR_INVALID_PARAMETER);
    }
    // SAFETY: the caller's contract.
    unsafe { give_root(volume_path(wide_z(ansi_arg(path).as_ptr())).map(|r| to_ansi(&r)), out, size) }
}

/// The paths a volume is found under, each with a NUL, and another at the end:
/// its drive.
fn paths_of(name: &[u16]) -> Result<Vec<u16>, u32> {
    if name.is_empty() {
        return Err(ERROR_INVALID_NAME);
    }
    if !is_raw(name) || name[2] != u16::from(b'?') || root_end(name) != Some(4 + GUID_NAME) {
        return Err(ERROR_INVALID_PARAMETER);
    }
    if name.len() == 4 + GUID_NAME {
        return Err(ERROR_INVALID_NAME); // the separator is missing
    }
    let same = |other: &[u16]| other.len() == name.len() && other.iter().zip(name).all(|(&a, &b)| upper(a) == upper(b));
    let (letter, _) = volumes().into_iter().find(|(_, n)| same(n)).ok_or(ERROR_FILE_NOT_FOUND)?;
    Ok(Vec::from([letter, COLON, BS, 0, 0]))
}

/// # Safety
/// `out` is null or has `size` units; `needed` is null or writable.
unsafe fn give_paths<T: Copy>(paths: Result<Vec<T>, u32>, out: *mut T, size: u32, needed: *mut u32) -> i32 {
    let paths = match paths {
        Ok(paths) => paths,
        Err(e) => return refuse(e),
    };
    // SAFETY: the caller's contract.
    unsafe {
        if !needed.is_null() {
            needed.write(paths.len() as u32);
        }
        if out.is_null() || (size as usize) < paths.len() {
            return refuse(ERROR_MORE_DATA);
        }
        core::ptr::copy_nonoverlapping(paths.as_ptr(), out, paths.len());
    }
    1
}

/// # Safety
/// `name` is null or ends with a NUL; `out` is null or has `size` units;
/// `needed` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetVolumePathNamesForVolumeNameW(name: *const u16, out: *mut u16, size: u32, needed: *mut u32) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { give_paths(paths_of(wide_z(name)), out, size, needed) }
}

/// # Safety
/// As [`GetVolumePathNamesForVolumeNameW`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetVolumePathNamesForVolumeNameA(name: *const u8, out: *mut u8, size: u32, needed: *mut u32) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { give_paths(paths_of(wide_z(ansi_arg(name).as_ptr())).map(|p| to_ansi(&p)), out, size, needed) }
}

// ----------------------------------------------------------- listing ----

/// A list of the volumes that is being read.
struct Listing {
    names: Vec<Vec<u16>>,
    /// The one told next.
    next: usize,
}

impl Object for Listing {
    const MARK: u32 = u32::from_le_bytes(*b"Vols");
}

/// The first volume's name, and a handle for the others.
///
/// # Safety
/// `out` has `size` units.
unsafe fn first<T: Copy + Default>(out: *mut T, size: u32, convert: impl Fn(&[u16]) -> Vec<T>) -> usize {
    if out.is_null() || size < NAME_SIZE {
        SetLastError(ERROR_FILENAME_EXCED_RANGE);
        return INVALID_HANDLE_VALUE;
    }
    let names: Vec<Vec<u16>> = volumes().into_iter().map(|(_, name)| name).collect();
    let Some(name) = names.first() else {
        SetLastError(ERROR_NO_MORE_FILES);
        return INVALID_HANDLE_VALUE;
    };
    // SAFETY: it fits.
    unsafe { put(&convert(name), out) };
    handle::open(Listing { names, next: 1 })
}

/// # Safety
/// `out` has `size` units.
unsafe fn next<T: Copy + Default>(listing: usize, out: *mut T, size: u32, convert: impl Fn(&[u16]) -> Vec<T>) -> i32 {
    let Some(listing) = handle::get::<Listing>(listing) else { return refuse(ERROR_INVALID_HANDLE) };
    let Some(name) = listing.names.get(listing.next) else { return refuse(ERROR_NO_MORE_FILES) };
    if out.is_null() || size < NAME_SIZE {
        return refuse(ERROR_FILENAME_EXCED_RANGE);
    }
    // SAFETY: it fits.
    unsafe { put(&convert(name), out) };
    listing.next += 1;
    1
}

/// # Safety
/// `out` has `size` units.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindFirstVolumeW(out: *mut u16, size: u32) -> usize {
    // SAFETY: the caller's contract.
    unsafe { first(out, size, <[u16]>::to_vec) }
}

/// # Safety
/// `out` has `size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindFirstVolumeA(out: *mut u8, size: u32) -> usize {
    // SAFETY: the caller's contract.
    unsafe { first(out, size, to_ansi) }
}

/// # Safety
/// `out` has `size` units.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindNextVolumeW(listing: usize, out: *mut u16, size: u32) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { next(listing, out, size, <[u16]>::to_vec) }
}

/// # Safety
/// `out` has `size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindNextVolumeA(listing: usize, out: *mut u8, size: u32) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { next(listing, out, size, to_ansi) }
}

#[unsafe(no_mangle)]
pub extern "system" fn FindVolumeClose(listing: usize) -> i32 {
    if handle::close::<Listing>(listing) { 1 } else { refuse(ERROR_INVALID_HANDLE) }
}

/// Unmounts a volume from a folder. No folder is a mount point here, and a
/// drive's letter is not a program's to take: Windows refuses that too
/// without an administrator's rights.
///
/// # Safety
/// `path` is null or ends with a NUL.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DeleteVolumeMountPointW(path: *const u16) -> i32 {
    let ends = !path.is_null() && wide_z(path).last() == Some(&BS);
    refuse(if ends { ERROR_ACCESS_DENIED } else { ERROR_INVALID_NAME })
}

/// # Safety
/// As [`DeleteVolumeMountPointW`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DeleteVolumeMountPointA(path: *const u8) -> i32 {
    let path = (!path.is_null()).then(|| ansi_arg(path));
    // SAFETY: the converted path.
    unsafe { DeleteVolumeMountPointW(path.as_ref().map_or(core::ptr::null(), |p| p.as_ptr())) }
}
