//! Where the known folders are: SHGetKnownFolderPath, SHGetFolderPath,
//! SHGetSpecialFolderPath and their relatives.
//!
//! OpOS has one user, `User`, whose folder is `C:\Users\User`. USERPROFILE,
//! APPDATA and LOCALAPPDATA say otherwise if the environment has them
//! (Windows looks at USERPROFILE only, for the two AppData folders).
//! Nothing makes these folders when OpOS is installed, so one that Windows
//! always has is made when it is first asked for (`known.rs`: `Usual`).
//!
//! Measured on Windows 11 (win/tests/c/shfolder.c):
//!
//! * a folder that is not there is HRESULT_FROM_WIN32 of what
//!   GetFileAttributes says, unless the flags have CREATE or DONT_VERIFY;
//!   an unknown KNOWNFOLDERID is HRESULT_FROM_WIN32(ERROR_FILE_NOT_FOUND),
//!   an unknown CSIDL E_INVALIDARG, one that is no folder of the disk
//!   E_FAIL;
//! * SHGetKnownFolderPath sets its pointer to null when it fails; the
//!   others leave the buffer alone, but SHGetFolderPathAndSubDir empties it;
//! * NOT_PARENT_RELATIVE without DEFAULT_PATH, and any of the high byte's
//!   flags, are E_INVALIDARG.

use crate::files;
use crate::idlist;
use crate::known::{Base, FOLDERS, Folder, Is};
use crate::sys::*;
use alloc::vec::Vec;
use core::ffi::c_void;
use opos_com::{E_FAIL, E_INVALIDARG, E_OUTOFMEMORY, Guid, S_OK};
use opos_shelltext::{from_ansi, narrow, put, put_ansi, to_ansi, utf16, wide};

const KF_FLAG_DEFAULT_PATH: u32 = 0x400;
const KF_FLAG_NOT_PARENT_RELATIVE: u32 = 0x200;
const KF_FLAG_DONT_VERIFY: u32 = 0x4000;
const KF_FLAG_CREATE: u32 = 0x8000;
const KF_FLAGS_UNKNOWN: u32 = 0xFF00_0000;

/// CSIDL_FLAG_*: the bits KF_FLAG_* have too.
const CSIDL_FLAGS: i32 = 0xFF00;

/// The token that stands for the user new users are copied from.
const DEFAULT_USER: usize = usize::MAX;

/// The system drive, `C:`.
fn drive() -> Vec<u16> {
    variable("SystemDrive").unwrap_or_else(|| utf16("C:"))
}

/// The folder of the user (or of [`DEFAULT_USER`]).
pub fn profile(token: usize) -> Vec<u16> {
    if token == DEFAULT_USER {
        return join(&drive(), &utf16(r"Users\Default"));
    }
    variable("USERPROFILE").unwrap_or_else(|| join(&drive(), &utf16(r"Users\User")))
}

fn base(b: Base, token: usize) -> Vec<u16> {
    let own = |name: &str, path: &str| {
        let set = if token == DEFAULT_USER { None } else { variable(name) };
        set.unwrap_or_else(|| join(&profile(token), &utf16(path)))
    };
    match b {
        Base::Drive => join(&drive(), &[]),
        Base::Profile => profile(token),
        Base::Roaming => own("APPDATA", r"AppData\Roaming"),
        Base::Local => own("LOCALAPPDATA", r"AppData\Local"),
        Base::ProgramData => join(&drive(), &utf16("ProgramData")),
        Base::Public => join(&drive(), &utf16(r"Users\Public")),
    }
}

/// The path of `f`, made or looked for as `flags` (KF_FLAG_*) say, or the
/// HRESULT.
fn locate(f: &Folder, flags: u32, token: usize) -> Result<Vec<u16>, i32> {
    if f.is == Is::Virtual {
        return Err(E_FAIL);
    }
    let start = base(f.base, token);
    let path = if f.path.is_empty() { start } else { join(&start, &utf16(f.path)) };
    if f.is != Is::Fixed {
        verify(&path, flags, f.is == Is::Usual && token != DEFAULT_USER)?;
    }
    Ok(path)
}

/// Makes `path` (if `flags` ask for it, or it is `usual`) and sees that it
/// is there (unless `flags` say not to).
fn verify(path: &[u16], flags: u32, usual: bool) -> Result<(), i32> {
    let create = flags & KF_FLAG_CREATE != 0;
    if flags & KF_FLAG_DONT_VERIFY != 0 && !create {
        return Ok(());
    }
    let missing = match attributes(path) {
        Ok(_) => return Ok(()),
        Err(e) => e,
    };
    if !create && !usual {
        return Err(hresult(missing));
    }
    match files::make_all(path) {
        0 => Ok(()),
        e => Err(hresult(e)),
    }
}

/// The folder a KNOWNFOLDERID names.
///
/// # Safety
/// `id` is null or a GUID.
unsafe fn by_id(id: *const Guid, flags: u32) -> Result<&'static Folder, i32> {
    if id.is_null() || flags & KF_FLAGS_UNKNOWN != 0 || flags & (KF_FLAG_NOT_PARENT_RELATIVE | KF_FLAG_DEFAULT_PATH) == KF_FLAG_NOT_PARENT_RELATIVE {
        return Err(E_INVALIDARG);
    }
    // SAFETY: the caller's GUID.
    let id = unsafe { *id };
    FOLDERS.iter().find(|f| f.id == id).ok_or(hresult(ERROR_FILE_NOT_FOUND))
}

/// The folder a CSIDL (with CSIDL_FLAG_*) names, and its flags.
fn by_number(csidl: i32) -> Result<(&'static Folder, u32), i32> {
    let number = u8::try_from(csidl & !CSIDL_FLAGS).map_err(|_| E_INVALIDARG)?;
    let f = FOLDERS.iter().find(|f| f.numbers.contains(&number)).ok_or(E_INVALIDARG)?;
    Ok((f, (csidl & CSIDL_FLAGS) as u32))
}

/// The path a CSIDL names, short enough for the buffers of MAX_PATH.
fn path_by_number(csidl: i32, token: usize) -> Result<Vec<u16>, i32> {
    let (f, flags) = by_number(csidl)?;
    let path = locate(f, flags, token)?;
    if path.len() >= MAX_PATH { Err(hresult(ERROR_FILENAME_EXCED_RANGE)) } else { Ok(path) }
}

/// The path of the desktop's folder.
pub fn desktop() -> Result<Vec<u16>, i32> {
    path_by_number(0, 0)
}

// ------------------------------------------------------- known folders ----

/// SHGetKnownFolderPath: the path is task memory (CoTaskMemFree).
///
/// # Safety
/// `id` is null or a GUID; `out` is null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetKnownFolderPath(id: *const Guid, flags: u32, token: usize, out: *mut *mut u16) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's pointers; the block takes the path and its NUL.
    unsafe {
        out.write(core::ptr::null_mut());
        let path = match by_id(id, flags).and_then(|f| locate(f, flags, token)) {
            Ok(path) => path,
            Err(e) => return e,
        };
        let block = opos_com::alloc(2 * (path.len() + 1)).cast::<u16>();
        if block.is_null() {
            return E_OUTOFMEMORY;
        }
        put(block, &path);
        out.write(block);
    }
    S_OK
}

/// SHGetKnownFolderIDList: the folder as an item list (ILFree).
///
/// # Safety
/// `id` is null or a GUID; `out` is null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetKnownFolderIDList(id: *const Guid, flags: u32, token: usize, out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's pointers.
    unsafe {
        out.write(core::ptr::null_mut());
        match by_id(id, flags).and_then(|f| list_of(f, flags, token)) {
            Ok(list) => {
                out.write(list);
                S_OK
            }
            Err(e) => e,
        }
    }
}

/// `f` as an item list.
fn list_of(f: &Folder, flags: u32, token: usize) -> Result<*mut c_void, i32> {
    if f.is == Is::Virtual {
        return idlist::of_virtual(&f.id);
    }
    idlist::of_path(&locate(f, flags, token)?)
}

// --------------------------------------------------------------- CSIDL ----

/// SHGetFolderPathW.
///
/// # Safety
/// `out` is null or takes MAX_PATH units.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetFolderPathW(_owner: usize, csidl: i32, token: usize, _which: u32, out: *mut u16) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    match path_by_number(csidl, token) {
        Ok(path) => {
            // SAFETY: the path is shorter than MAX_PATH.
            unsafe { put(out, &path) };
            S_OK
        }
        Err(e) => e,
    }
}

/// SHGetFolderPathA.
///
/// # Safety
/// `out` is null or takes MAX_PATH bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetFolderPathA(_owner: usize, csidl: i32, token: usize, _which: u32, out: *mut u8) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    match path_by_number(csidl, token) {
        Ok(path) => {
            // SAFETY: a byte for each unit, fewer than MAX_PATH.
            unsafe { put_ansi(out, &to_ansi(&path)) };
            S_OK
        }
        Err(e) => e,
    }
}

/// `sub` below the folder `csidl` names; both are made or looked for as the
/// CSIDL's flags say.
fn with_sub(csidl: i32, token: usize, sub: &[u16]) -> Result<Vec<u16>, i32> {
    let folder = path_by_number(csidl, token)?;
    if sub.is_empty() {
        return Ok(folder);
    }
    let start = sub.iter().position(|&c| c != BACKSLASH).unwrap_or(sub.len());
    let path = join(&folder, &sub[start..]);
    if path.len() >= MAX_PATH {
        return Err(hresult(ERROR_FILENAME_EXCED_RANGE));
    }
    verify(&path, (csidl & CSIDL_FLAGS) as u32, false)?;
    Ok(path)
}

/// SHGetFolderPathAndSubDirW.
///
/// # Safety
/// `sub` is null or a NUL-terminated string; `out` is null or takes MAX_PATH
/// units.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetFolderPathAndSubDirW(_owner: usize, csidl: i32, token: usize, _which: u32, sub: *const u16, out: *mut u16) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's pointers; the path is shorter than MAX_PATH.
    unsafe {
        let (path, result) = match with_sub(csidl, token, wide(sub)) {
            Ok(path) => (path, S_OK),
            Err(e) => (Vec::new(), e),
        };
        put(out, &path);
        result
    }
}

/// SHGetFolderPathAndSubDirA.
///
/// # Safety
/// `sub` is null or a NUL-terminated string; `out` is null or takes MAX_PATH
/// bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetFolderPathAndSubDirA(_owner: usize, csidl: i32, token: usize, _which: u32, sub: *const u8, out: *mut u8) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's pointers; the path is shorter than MAX_PATH.
    unsafe {
        let (path, result) = match with_sub(csidl, token, &from_ansi(narrow(sub))) {
            Ok(path) => (path, S_OK),
            Err(e) => (Vec::new(), e),
        };
        put_ansi(out, &to_ansi(&path));
        result
    }
}

/// SHGetSpecialFolderPathW: SHGetFolderPath with CREATE as an argument and
/// TRUE or FALSE for an answer.
///
/// # Safety
/// `out` is null or takes MAX_PATH units.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetSpecialFolderPathW(owner: usize, out: *mut u16, csidl: i32, create: i32) -> i32 {
    let flags = if create != 0 { KF_FLAG_CREATE as i32 } else { 0 };
    // SAFETY: the caller's word is the same.
    i32::from(unsafe { SHGetFolderPathW(owner, csidl | flags, 0, 0, out) } == S_OK)
}

/// SHGetSpecialFolderPathA.
///
/// # Safety
/// `out` is null or takes MAX_PATH bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetSpecialFolderPathA(owner: usize, out: *mut u8, csidl: i32, create: i32) -> i32 {
    let flags = if create != 0 { KF_FLAG_CREATE as i32 } else { 0 };
    // SAFETY: the caller's word is the same.
    i32::from(unsafe { SHGetFolderPathA(owner, csidl | flags, 0, 0, out) } == S_OK)
}

/// SHGetFolderLocation: the folder as an item list (ILFree).
///
/// # Safety
/// `out` is null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetFolderLocation(_owner: usize, csidl: i32, token: usize, _reserved: u32, out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    let list = match csidl & !CSIDL_FLAGS {
        // CSIDL_DESKTOP is the root of all lists, not the desktop's folder.
        0 => idlist::empty(),
        _ => by_number(csidl).and_then(|(f, flags)| list_of(f, flags, token)),
    };
    // SAFETY: the caller's pointer.
    unsafe { out.write(list.unwrap_or(core::ptr::null_mut())) };
    list.err().unwrap_or(S_OK)
}

/// SHGetSpecialFolderLocation.
///
/// # Safety
/// `out` is null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetSpecialFolderLocation(owner: usize, csidl: i32, out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word is the same.
    unsafe { SHGetFolderLocation(owner, csidl, 0, 0, out) }
}
