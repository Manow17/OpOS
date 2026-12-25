//! What the shell shows of files: SHGetFileInfo, icons (ExtractIconEx,
//! SHGetStockIconInfo).
//!
//! The types' names are those of OpOS's File Manager. There is no list of
//! the system's icons, so SHGFI_SYSICONINDEX fails (Windows returns the
//! image list's handle), and of the stock icons only those that user32 draws
//! are there; the others, and places of icons in files, are E_NOTIMPL.
//!
//! Measured on Windows 11 (win/tests/c/shinfo.c): with
//! SHGFI_USEFILEATTRIBUTES the file need not be there and has no shell
//! attributes; without, a missing file is 0 with ERROR_FILE_NOT_FOUND and
//! empty strings; SHGFI_EXETYPE is the header's `PE` and, for programs with
//! windows, the version they want of the subsystem above it.

use crate::idlist;
use crate::sys::*;
use alloc::string::String;
use alloc::vec::Vec;
use core::ffi::c_void;
use opos_applib::assoc::{self, Opener};
use opos_com::{E_INVALIDARG, E_NOTIMPL, S_OK};
use opos_shelltext::{from_ansi, narrow, to_ansi, utf16, wide, zero_ended};

const SHGFI_SMALLICON: u32 = 0x1;
const SHGFI_PIDL: u32 = 0x8;
const SHGFI_USEFILEATTRIBUTES: u32 = 0x10;
const SHGFI_ICON: u32 = 0x100;
const SHGFI_DISPLAYNAME: u32 = 0x200;
const SHGFI_TYPENAME: u32 = 0x400;
const SHGFI_ATTRIBUTES: u32 = 0x800;
const SHGFI_ICONLOCATION: u32 = 0x1000;
const SHGFI_EXETYPE: u32 = 0x2000;
const SHGFI_SYSICONINDEX: u32 = 0x4000;
const SHGFI_ATTR_SPECIFIED: u32 = 0x2_0000;

const IDI_APPLICATION: usize = 32512;
const IMAGE_ICON: u32 = 1;
const LR_LOADFROMFILE: u32 = 0x10;
const RT_GROUP_ICON: usize = 14;
const LOAD_LIBRARY_AS_DATAFILE: u32 = 0x2;
const SM_CXICON: i32 = 11;
const SM_CXSMICON: i32 = 49;

const GENERIC_READ: u32 = 0x8000_0000;
const FILE_SHARE_ALL: u32 = 0x7;
const OPEN_EXISTING: u32 = 3;
const SUBSYSTEM_GUI: u16 = 2;

/// The longest type name, with its NUL.
const TYPE_NAME: usize = 80;

// --------------------------------------------------------------- icons ----

fn icon_size(small: bool) -> i32 {
    // SAFETY: a plain call.
    unsafe { GetSystemMetrics(if small { SM_CXSMICON } else { SM_CXICON }) }
}

/// A copy of one of user32's own icons (IDI_*), the caller's to destroy.
fn system_icon(id: usize) -> usize {
    // SAFETY: plain calls; a small number is a name.
    unsafe { CopyIcon(LoadIconW(0, id as *const u16)) }
}

/// What ExtractIconEx looks for as it goes through a file's icons.
struct Search {
    /// The number of the next icon.
    at: i32,
    /// The first wanted, or the name's number as a negative one.
    first: i32,
    count: u32,
    large: *mut usize,
    small: *mut usize,
    found: u32,
}

/// EnumResourceNames's callback: takes the icon if it is wanted.
///
/// # Safety
/// `param` is the [`Search`]; its arrays take `count` handles or are null.
unsafe extern "system" fn each_icon(module: usize, _kind: usize, name: *const u16, param: isize) -> i32 {
    // SAFETY: the caller's word; at most `count` icons are taken.
    unsafe {
        let s = &mut *(param as *mut Search);
        let wanted = if s.first < 0 { name.addr() == s.first.unsigned_abs() as usize || s.found > 0 } else { s.at >= s.first };
        s.at += 1;
        if wanted && s.found < s.count {
            for (list, small) in [(s.large, false), (s.small, true)] {
                if !list.is_null() {
                    let size = icon_size(small);
                    list.add(s.found as usize).write(LoadImageW(module, name, IMAGE_ICON, size, size, 0));
                }
            }
            s.found += 1;
        }
    }
    1
}

/// ExtractIconEx's work: the icons of `file` from number `first` on. With
/// no array, or -1, the count of the icons in it.
///
/// # Safety
/// `large` and `small` are null or take `count` handles.
unsafe fn extract(file: &[u16], first: i32, large: *mut usize, small: *mut usize, count: u32) -> u32 {
    let counting = first == -1 || large.is_null() && small.is_null();
    let path = zero_ended(file);
    // SAFETY: a NUL-terminated name; the callback gets the search it wants.
    unsafe {
        let module = LoadLibraryExW(path.as_ptr(), 0, LOAD_LIBRARY_AS_DATAFILE);
        if module == 0 {
            if counting {
                let icon = from_icon_file(&path, false);
                return u32::from(icon != 0 && DestroyIcon(icon) != 0);
            }
            if !is_file(file) {
                return u32::MAX;
            }
            return if first == 0 { icon_file(&path, large, small) } else { 0 };
        }
        let mut s = Search { at: 0, first, count: if counting { 0 } else { count }, large, small, found: 0 };
        EnumResourceNamesW(module, RT_GROUP_ICON, each_icon, (&raw mut s) as isize);
        FreeLibrary(module);
        match s.found {
            _ if counting => s.at as u32,
            1 if count == 1 && !large.is_null() && !small.is_null() => 2,
            found => found,
        }
    }
}

/// The icon in the `.ico` file `path` (NUL-terminated), 0 if it is none.
fn from_icon_file(path: &[u16], small: bool) -> usize {
    let size = icon_size(small);
    // SAFETY: a NUL-terminated name.
    unsafe { LoadImageW(0, path.as_ptr(), IMAGE_ICON, size, size, LR_LOADFROMFILE) }
}

/// The icon of an `.ico` file in the sizes asked for: 1, or 0 if it is none.
///
/// # Safety
/// `large` and `small` are null or take a handle.
unsafe fn icon_file(path: &[u16], large: *mut usize, small: *mut usize) -> u32 {
    let mut made = false;
    for (to, is_small) in [(large, false), (small, true)] {
        if !to.is_null() {
            let icon = from_icon_file(path, is_small);
            // SAFETY: the caller's word.
            unsafe { to.write(icon) };
            made |= icon != 0;
        }
    }
    u32::from(made)
}

/// ExtractIconExW: how many icons were found (one asked for in both sizes
/// counts as two), or how many the file has. A negative index is an icon's
/// name as a number.
///
/// # Safety
/// `file` is null or NUL-terminated; `large` and `small` are null or take
/// `count` handles.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ExtractIconExW(file: *const u16, index: i32, large: *mut usize, small: *mut usize, count: u32) -> u32 {
    // SAFETY: the caller's word.
    unsafe { extract(wide(file), index, large, small, count) }
}

/// ExtractIconExA.
///
/// # Safety
/// As ExtractIconExW.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ExtractIconExA(file: *const u8, index: i32, large: *mut usize, small: *mut usize, count: u32) -> u32 {
    // SAFETY: the caller's word.
    unsafe { extract(&from_ansi(narrow(file)), index, large, small, count) }
}

/// ExtractIcon's work: a large icon, or the count for index -1.
fn extract_one(file: &[u16], index: u32) -> usize {
    let mut icon = 0;
    // SAFETY: an array of one.
    let n = unsafe { extract(file, index as i32, &mut icon, core::ptr::null_mut(), 1) };
    if index == u32::MAX { n as usize } else { icon }
}

/// ExtractIconW: 0 if the file has no such icon.
///
/// # Safety
/// `file` is null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ExtractIconW(_instance: usize, file: *const u16, index: u32) -> usize {
    // SAFETY: the caller's word.
    extract_one(unsafe { wide(file) }, index)
}

/// ExtractIconA.
///
/// # Safety
/// `file` is null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ExtractIconA(_instance: usize, file: *const u8, index: u32) -> usize {
    // SAFETY: the caller's word.
    extract_one(&from_ansi(unsafe { narrow(file) }), index)
}

/// SHSTOCKICONINFO.
#[repr(C)]
pub struct StockIcon {
    size: u32,
    icon: usize,
    system_index: i32,
    index: i32,
    path: [u16; MAX_PATH],
}
const _: () = assert!(size_of::<StockIcon>() == 544);

const SIID_MAX: i32 = 181;
const SHGSI_ICON: u32 = 0x100;

/// SHGetStockIconInfo.
///
/// # Safety
/// `info` is null or a SHSTOCKICONINFO.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetStockIconInfo(id: i32, flags: u32, info: *mut StockIcon) -> i32 {
    // SAFETY: the caller's structure, its size checked first.
    unsafe {
        if info.is_null() || (*info).size as usize != size_of::<StockIcon>() {
            return E_INVALIDARG;
        }
        (*info).icon = 0;
        (*info).system_index = -1;
        (*info).index = -1;
        (*info).path[0] = 0;
        if !(0..SIID_MAX).contains(&id) {
            return E_INVALIDARG;
        }
        // The application, help, shield, warning, information and error.
        let own = match id {
            2 => IDI_APPLICATION,
            23 => 32514,
            77 => 32518,
            78 => 32515,
            79 => 32516,
            80 => 32513,
            _ => return E_NOTIMPL,
        };
        if flags & SHGSI_ICON == 0 {
            return E_NOTIMPL;
        }
        (*info).icon = system_icon(own);
    }
    S_OK
}

// ---------------------------------------------------------- file info ----

/// What SHGetFileInfo finds out; the caller's structure takes it in its own
/// kind of strings.
#[derive(Default)]
struct Facts {
    icon: usize,
    attributes: u32,
    name: Vec<u16>,
    kind: Vec<u16>,
}

/// SHGFI_EXETYPE: 0 for what is no program.
fn program_type(path: &[u16]) -> usize {
    let z = zero_ended(path);
    // SAFETY: a NUL-terminated name.
    let h = unsafe { CreateFileW(z.as_ptr(), GENERIC_READ, FILE_SHARE_ALL, 0, OPEN_EXISTING, 0, 0) };
    if h == INVALID_HANDLE_VALUE {
        return 0;
    }
    // The part of the PE header up to the subsystem, read from where the DOS
    // header says it is.
    let mut dos = [0u8; 64];
    let mut pe = [0u8; 94];
    let read = |at: u32, b: &mut [u8]| {
        let mut n = 0;
        // SAFETY: an open file and a buffer of that length.
        unsafe { SetFilePointer(h, at as i32, core::ptr::null_mut(), 0) != u32::MAX && ReadFile(h, b.as_mut_ptr(), b.len() as u32, &mut n, 0) != 0 && n as usize == b.len() }
    };
    let whole = read(0, &mut dos) && dos.starts_with(b"MZ") && read(u32::from_le_bytes([dos[60], dos[61], dos[62], dos[63]]), &mut pe) && pe.starts_with(b"PE\0\0");
    // SAFETY: the file opened here.
    unsafe { CloseHandle(h) };
    if !whole {
        return 0;
    }
    let word = |at: usize| u16::from_le_bytes([pe[at], pe[at + 1]]);
    // The subsystem's version and number in the optional header, which is
    // behind the signature and 20 bytes of file header.
    let (major, minor, subsystem) = (word(24 + 48), word(24 + 50), word(24 + 68));
    let version = if subsystem == SUBSYSTEM_GUI { usize::from(major) << 8 | usize::from(minor) } else { 0 };
    version << 16 | usize::from(u16::from_le_bytes(*b"PE"))
}

/// The type a file is shown as.
fn type_of(path: &[u16], attributes: u32) -> Vec<u16> {
    if attributes & FILE_ATTRIBUTE_DIRECTORY != 0 {
        return utf16(if split(path).is_none() && path.contains(&COLON) { "Local Disk" } else { "File folder" });
    }
    let name = split(path).map_or(path, |(_, name)| name);
    utf16(&assoc::type_name(&String::from_utf16_lossy(name)))
}

/// The icon of a file: a program's own first one, else the general one.
fn icon_of(path: &[u16], small: bool) -> usize {
    let mut icon = 0;
    if assoc::opener(&String::from_utf16_lossy(path)) == Opener::Run {
        let null = core::ptr::null_mut();
        let (large_to, small_to): (*mut usize, *mut usize) = if small { (null, &mut icon) } else { (&mut icon, null) };
        // SAFETY: arrays of one.
        unsafe { extract(path, 0, large_to, small_to, 1) };
    }
    if icon != 0 { icon } else { system_icon(IDI_APPLICATION) }
}

/// SHGetFileInfo's work: the return value and the facts asked for.
fn look(path: &[u16], given: u32, flags: u32, asked: u32) -> (usize, Facts) {
    let mut facts = Facts::default();
    let pretend = flags & SHGFI_USEFILEATTRIBUTES != 0;
    let a = if pretend {
        given
    } else {
        match attributes(path) {
            Ok(a) => a,
            Err(_) => {
                set_error(ERROR_FILE_NOT_FOUND);
                return (0, facts);
            }
        }
    };
    if flags & SHGFI_EXETYPE != 0 {
        return (program_type(path), facts);
    }
    if flags & (SHGFI_SYSICONINDEX | SHGFI_ICONLOCATION) != 0 {
        set_error(ERROR_NOT_SUPPORTED);
        return (0, facts);
    }
    if flags & SHGFI_DISPLAYNAME != 0 {
        facts.name = split(path).map_or(path, |(_, name)| name).to_vec();
    }
    if flags & SHGFI_TYPENAME != 0 {
        facts.kind = type_of(path, a);
    }
    if flags & SHGFI_ATTRIBUTES != 0 && !pretend {
        facts.attributes = idlist::shell_attributes(a) & asked;
    }
    if flags & SHGFI_ICON != 0 {
        facts.icon = icon_of(path, flags & SHGFI_SMALLICON != 0);
    }
    (1, facts)
}

/// SHFILEINFO, for both kinds of strings.
#[repr(C)]
pub struct FileInfo<C> {
    icon: usize,
    index: i32,
    attributes: u32,
    name: [C; MAX_PATH],
    kind: [C; TYPE_NAME],
}
const _: () = assert!(size_of::<FileInfo<u16>>() == 696 && size_of::<FileInfo<u8>>() == 360);

/// Copies as much of `from` as fits into `to`, and a NUL.
fn fill<C: Copy + From<u8>>(to: &mut [C], from: &[C]) {
    let n = from.len().min(to.len() - 1);
    to[..n].copy_from_slice(&from[..n]);
    to[n] = C::from(0);
}

/// SHGetFileInfo for either kind of strings.
///
/// # Safety
/// `info` is null or takes a structure of `size` bytes; `convert` makes the
/// caller's kind of strings.
unsafe fn file_info<C: Copy + From<u8>>(path: Option<Vec<u16>>, given: u32, info: *mut FileInfo<C>, size: u32, flags: u32, convert: impl Fn(&[u16]) -> Vec<C>) -> usize {
    let Some(path) = path else { return 0 };
    let info = if size as usize >= size_of::<FileInfo<C>>() { info } else { core::ptr::null_mut() };
    if info.is_null() && flags & SHGFI_EXETYPE == 0 {
        return 0;
    }
    // SAFETY: the caller's structure.
    unsafe {
        let asked = if flags & SHGFI_ATTR_SPECIFIED != 0 && !info.is_null() { (*info).attributes } else { u32::MAX };
        let (result, facts) = look(&path, given, flags, asked);
        if flags & SHGFI_EXETYPE == 0 {
            let to = &mut *info;
            to.icon = facts.icon;
            to.index = 0;
            to.attributes = facts.attributes;
            fill(&mut to.name, &convert(&facts.name));
            fill(&mut to.kind, &convert(&facts.kind));
        }
        result
    }
}

/// SHGetFileInfoW.
///
/// # Safety
/// `path` is null or NUL-terminated (with SHGFI_PIDL an item list); `info`
/// is null or takes `size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetFileInfoW(path: *const u16, attributes: u32, info: *mut FileInfo<u16>, size: u32, flags: u32) -> usize {
    // SAFETY: the caller's word.
    unsafe {
        let path = if flags & SHGFI_PIDL != 0 { idlist::path_of(path.cast::<c_void>()) } else { (!path.is_null()).then(|| wide(path).to_vec()) };
        file_info(path, attributes, info, size, flags, |s| s.to_vec())
    }
}

/// SHGetFileInfoA.
///
/// # Safety
/// As SHGetFileInfoW.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetFileInfoA(path: *const u8, attributes: u32, info: *mut FileInfo<u8>, size: u32, flags: u32) -> usize {
    // SAFETY: the caller's word.
    unsafe {
        let path = if flags & SHGFI_PIDL != 0 { idlist::path_of(path.cast::<c_void>()) } else { (!path.is_null()).then(|| from_ansi(narrow(path))) };
        file_info(path, attributes, info, size, flags, to_ansi)
    }
}
