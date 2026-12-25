//! DOS paths and the current directory: `RtlGetFullPathName_U`,
//! `RtlDosPathNameToNtPathName_U`, `RtlSetCurrentDirectory_U` and friends.
//! What a path means is in `opos_rtl::path::dos`.
//!
//! Measured on Windows 11 (k32ntpath.c): sizes are in bytes; what does not
//! fit leaves an empty string, if there is room for that, and the size
//! needed with the NUL. A `NUL` in a folder is a device to
//! `RtlGetFullPathName_U`, but has no NT path.

use crate::ldr::{UnicodeString, current_dir};
use crate::nt::{NtClose, NtOpenFile};
use crate::strings::{MOST_UNITS, count, create, units};
use crate::teb;
use opos_rtl::path::dos;
use opos_winabi::params as PP;

const STATUS_SUCCESS: i32 = 0;
const STATUS_OBJECT_NAME_INVALID: i32 = 0xC000_0033u32 as i32;
const STATUS_OBJECT_PATH_NOT_FOUND: i32 = 0xC000_003Au32 as i32;
const STATUS_NOT_A_DIRECTORY: i32 = 0xC000_0103u32 as i32;
const STATUS_NAME_TOO_LONG: i32 = 0xC000_0106u32 as i32;

const BS: u16 = b'\\' as u16;

/// The text at `p`.
///
/// # Safety
/// `p` is null (an empty text) or ends with a NUL, and is not freed while the
/// text is used.
unsafe fn text<'a>(p: *const u16) -> &'a [u16] {
    if p.is_null() {
        return &[];
    }
    // SAFETY: the caller's contract.
    unsafe { core::slice::from_raw_parts(p, count(p)) }
}

/// Copies `text` and a NUL to `out` if `size` bytes are enough, else only the
/// NUL if there is room. Returns the length in bytes, or the size needed.
///
/// # Safety
/// `out` has room for `size` bytes.
unsafe fn give(text: &[u16], out: *mut u16, size: u32) -> u32 {
    let length = size_of_val(text) as u32;
    // SAFETY: the caller's contract; the sizes are compared.
    unsafe {
        if size < length + 2 {
            if size >= 2 {
                out.write(0);
            }
            return length + 2;
        }
        out.copy_from_nonoverlapping(text.as_ptr(), text.len());
        out.add(text.len()).write(0);
    }
    length
}

// --------------------------------------------------------------- forms ----

/// Which form a path has (`dos::Kind`).
///
/// # Safety
/// `path` ends with a NUL.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlDetermineDosPathNameType_U(path: *const u16) -> u32 {
    // SAFETY: the caller's contract.
    dos::kind(unsafe { text(path) }) as u32
}

/// Where in `path` the name of a DOS device stands (its offset in the upper
/// half, its length in the lower one, in bytes), 0 if there is none.
///
/// # Safety
/// `path` is null or ends with a NUL.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlIsDosDeviceName_U(path: *const u16) -> u32 {
    // SAFETY: the caller's contract.
    let name = dos::device(unsafe { text(path) });
    name.map_or(0, |name| ((name.start * 2) as u32) << 16 | (name.len() * 2) as u32)
}

// ---------------------------------------------------------- full paths ----

/// The full path of `path`, NUL-terminated in `out`: its length, 0 if there
/// is none, or the size needed; all in bytes.
///
/// # Safety
/// `path` is null or ends with a NUL; `out` has room for `size` bytes;
/// `file_part` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlGetFullPathName_U(path: *const u16, size: u32, out: *mut u16, file_part: *mut *mut u16) -> u32 {
    let mut length = 0;
    // SAFETY: the caller's contract.
    unsafe { RtlGetFullPathName_UEx(path, size, out, file_part, &mut length) };
    length
}

/// As [`RtlGetFullPathName_U`], with a status; the length goes to `length`.
///
/// # Safety
/// As [`RtlGetFullPathName_U`]; `length` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlGetFullPathName_UEx(path: *const u16, size: u32, out: *mut u16, file_part: *mut *mut u16, length: *mut u32) -> i32 {
    // SAFETY: the caller's contract.
    let path = unsafe { text(path) };
    let full = dos::full(path, &current_dir());
    let (status, written) = match full.len() {
        0 => (STATUS_OBJECT_NAME_INVALID, 0),
        n if n > MOST_UNITS => (STATUS_NAME_TOO_LONG, 0),
        // SAFETY: the caller's contract.
        _ => (STATUS_SUCCESS, unsafe { give(&full, out, size) }),
    };
    let fits = status == STATUS_SUCCESS && written < size;
    let part = dos::file_part(&full).filter(|_| fits && dos::device(path).is_none());
    // SAFETY: the caller's contract; the part is in what was written.
    unsafe {
        if !file_part.is_null() {
            file_part.write(part.map_or(core::ptr::null_mut(), |start| out.add(start)));
        }
        if !length.is_null() {
            length.write(written);
        }
    }
    status
}

// ------------------------------------------------------------ NT paths ----

/// RTL_RELATIVE_NAME_U: the path from the current directory, where that is
/// short enough to be shorter, and the directory's handle.
#[repr(C)]
pub struct RelativeName {
    name: UnicodeString,
    directory: usize,
    reference: usize,
}

/// The NT path of a DOS path, in a string of its own that
/// RtlFreeUnicodeString frees. OpOS keeps no handle of the current directory,
/// so `relative` never has a name: the whole path is to be used, as on
/// Windows for a path that is not relative.
///
/// # Safety
/// `path` is null or ends with a NUL; `out` is writable; the others are null
/// or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlDosPathNameToNtPathName_U_WithStatus(path: *const u16, out: *mut UnicodeString, file_part: *mut *mut u16, relative: *mut RelativeName) -> i32 {
    // SAFETY: the caller's contract.
    let Some((nt, last)) = dos::nt(unsafe { text(path) }, &current_dir()) else { return STATUS_OBJECT_NAME_INVALID };
    if nt.len() > MOST_UNITS {
        return STATUS_NAME_TOO_LONG;
    }
    // SAFETY: the caller's contract; the last name is in the new string.
    unsafe {
        let status = create(out, &nt, true);
        if status != STATUS_SUCCESS {
            return status;
        }
        if !file_part.is_null() {
            file_part.write(if last == 0 { core::ptr::null_mut() } else { (*out).buffer.add(nt.len() - last) });
        }
        if !relative.is_null() {
            let name = UnicodeString { length: 0, maximum: 0, buffer: core::ptr::null_mut() };
            relative.write(RelativeName { name, directory: 0, reference: 0 });
        }
    }
    STATUS_SUCCESS
}

/// # Safety
/// As [`RtlDosPathNameToNtPathName_U_WithStatus`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlDosPathNameToNtPathName_U(path: *const u16, out: *mut UnicodeString, file_part: *mut *mut u16, relative: *mut RelativeName) -> u8 {
    // SAFETY: the caller's contract.
    unsafe { (RtlDosPathNameToNtPathName_U_WithStatus(path, out, file_part, relative) >= 0).into() }
}

/// # Safety
/// As [`RtlDosPathNameToNtPathName_U_WithStatus`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlDosPathNameToRelativeNtPathName_U_WithStatus(path: *const u16, out: *mut UnicodeString, file_part: *mut *mut u16, relative: *mut RelativeName) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { RtlDosPathNameToNtPathName_U_WithStatus(path, out, file_part, relative) }
}

/// # Safety
/// As [`RtlDosPathNameToNtPathName_U_WithStatus`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlDosPathNameToRelativeNtPathName_U(path: *const u16, out: *mut UnicodeString, file_part: *mut *mut u16, relative: *mut RelativeName) -> u8 {
    // SAFETY: the caller's contract.
    unsafe { RtlDosPathNameToNtPathName_U(path, out, file_part, relative) }
}

/// Lets go of what a relative name refers to: nothing, here.
#[unsafe(no_mangle)]
pub extern "system" fn RtlReleaseRelativeName(_relative: *mut RelativeName) {}

// --------------------------------------------------- current directory ----

/// The current directory, without the separator at its end unless it is a
/// root: its length, or the size needed, in bytes.
///
/// # Safety
/// `out` has room for `size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlGetCurrentDirectory_U(size: u32, out: *mut u16) -> u32 {
    let mut dir = current_dir();
    if dir.len() > 3 {
        dir.pop();
    }
    // SAFETY: the caller's contract; without room nothing is written.
    unsafe { give(&dir, out, if (size as usize) < dir.len() * 2 + 2 { 0 } else { size }) }
}

/// Makes `path`, a folder that is there, the current directory.
///
/// # Safety
/// `path` is a string.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlSetCurrentDirectory_U(path: *const UnicodeString) -> i32 {
    // SAFETY: the caller's contract.
    let path = unsafe { units(path) };
    if dos::device(path).is_some() {
        return STATUS_NOT_A_DIRECTORY;
    }
    // There is no network file system.
    if dos::kind(path) == dos::Kind::Unc {
        return STATUS_OBJECT_PATH_NOT_FOUND;
    }
    let cwd = current_dir();
    let Some((nt, _)) = dos::nt(path, &cwd) else { return STATUS_OBJECT_NAME_INVALID };
    let mut full = dos::full(path, &cwd);
    if full.last() != Some(&BS) {
        full.push(BS);
    }
    if nt.len().max(full.len()) > MOST_UNITS {
        return STATUS_NAME_TOO_LONG;
    }
    let status = open_folder(&nt);
    if status < 0 {
        return status;
    }
    let length = size_of_val(&full[..]) as u16;
    full.push(0);
    let dir = UnicodeString { length, maximum: length + 2, buffer: full.leak().as_mut_ptr() };
    // SAFETY: the CURDIR in the process parameters (the old string is left
    // allocated: other threads may still be reading it).
    unsafe { teb::set(teb::process_parameters(), PP::CURRENT_DIRECTORY, dir) };
    STATUS_SUCCESS
}

/// Whether the folder `nt` can be opened, as a status.
fn open_folder(nt: &[u16]) -> i32 {
    const FILE_LIST_DIRECTORY: usize = 0x1;
    const SYNCHRONIZE: usize = 0x0010_0000;
    const SHARE_ALL: usize = 0x7;
    /// FILE_DIRECTORY_FILE and FILE_SYNCHRONOUS_IO_NONALERT.
    const OPTIONS: usize = 0x21;
    let length = size_of_val(nt) as u16;
    let name = UnicodeString { length, maximum: length, buffer: nt.as_ptr().cast_mut() };
    let attributes = crate::registry::Attributes::new(0, &name);
    let (mut folder, mut iosb) = (0usize, [0usize; 2]);
    // SAFETY: valid pointers; the handle is this function's.
    unsafe {
        let status = NtOpenFile(&raw mut folder as usize, FILE_LIST_DIRECTORY | SYNCHRONIZE, &raw const attributes as usize, &raw mut iosb as usize, SHARE_ALL, OPTIONS);
        if status >= 0 {
            NtClose(folder);
        }
        status
    }
}
