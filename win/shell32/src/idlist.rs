//! Item lists (PIDLs): the shell's names for things, IL* and what turns
//! them into paths and back.
//!
//! A list is a row of items, each beginning with its own size in two bytes,
//! and ends with a size of 0; the list with no items is the desktop. What is
//! in an item is its maker's business. Here a drive's root (`C:\`) is an
//! item, so is each name below it ([`NAME`]: the kind, a 0, the UTF-16
//! units), and so is a folder that is not on a disk ([`VIRTUAL`]: the kind,
//! a sort number, its GUID), of the size Windows gives it.
//!
//! Measured (win/tests/c/shidlist.c): null lists have size 0 and no next,
//! last or copy; a list is its own parent unless an immediate one is asked
//! for; a path's backslash at the end does not count; SHParseDisplayName
//! wants a file that is there (an empty name is the desktop), answers only
//! the attributes asked for, and takes no relative path.

use crate::sys::*;
use alloc::vec::Vec;
use core::ffi::c_void;
use opos_com::{E_FAIL, E_INVALIDARG, E_OUTOFMEMORY, Guid, S_OK, alloc as task_alloc, free as task_free};
use opos_rtl::nls;
use opos_shelltext::{from_ansi, narrow, put, put_ansi, to_ansi, wide};

/// The kinds of items: the byte after the size.
const NAME: u8 = 0x31;
const VIRTUAL: u8 = 0x1F;
/// What is before a name in its item: size, kind, a 0.
const NAME_HEAD: usize = 4;

/// SFGAO_*: what every file can do (be copied, moved, linked, renamed,
/// deleted, has properties, is a file of the disk).
const SFGAO_ANY: u32 = 0x4000_0177;
const SFGAO_READONLY: u32 = 0x0004_0000;
/// A file is a stream; a folder holds files and maybe folders.
const SFGAO_FILE: u32 = 0x0040_0000;
const SFGAO_FOLDER: u32 = 0xB080_0008;

const SIGDN_NORMALDISPLAY: u32 = 0;
const SIGDN_FILESYSPATH: u32 = 0x8005_8000;

type List = *const u8;

/// The size of the item at `p`: 0 at the end.
///
/// # Safety
/// `p` points to an item or an end.
unsafe fn size_at(p: List) -> usize {
    // SAFETY: the caller's word; items have any alignment.
    usize::from(unsafe { p.cast::<u16>().read_unaligned() })
}

/// The items of `list`, one after the other.
///
/// # Safety
/// `list` is a list that lives as long as `'a`.
unsafe fn items<'a>(list: List) -> Vec<&'a [u8]> {
    let mut all = Vec::new();
    let mut p = list;
    // SAFETY: the caller's word: each size leads to the next item.
    unsafe {
        loop {
            let n = size_at(p);
            if n < 2 {
                return all;
            }
            all.push(core::slice::from_raw_parts(p, n));
            p = p.add(n);
        }
    }
}

/// `items` and an end, in task memory.
fn list<'a>(items: impl Iterator<Item = &'a [u8]>) -> Result<*mut c_void, i32> {
    let mut bytes: Vec<u8> = items.flatten().copied().collect();
    bytes.extend([0, 0]);
    let block = task_alloc(bytes.len());
    if block.is_null() {
        return Err(E_OUTOFMEMORY);
    }
    // SAFETY: the block has the bytes' length.
    unsafe { block.cast::<u8>().copy_from_nonoverlapping(bytes.as_ptr(), bytes.len()) };
    Ok(block)
}

fn name_item(name: &[u16]) -> Vec<u8> {
    let size = (NAME_HEAD + 2 * name.len()) as u16;
    let [low, high] = size.to_le_bytes();
    let mut item = alloc::vec![low, high, NAME, 0];
    item.extend(name.iter().flat_map(|c| c.to_le_bytes()));
    item
}

/// The name in an item; None if it is none of a file.
fn name_of(item: &[u8]) -> Option<Vec<u16>> {
    (item.len() >= NAME_HEAD && item[2] == NAME).then(|| item[NAME_HEAD..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect())
}

/// The desktop.
pub fn empty() -> Result<*mut c_void, i32> {
    list(core::iter::empty())
}

/// The folder `id`, which is on no disk.
pub fn of_virtual(id: &Guid) -> Result<*mut c_void, i32> {
    let mut item = alloc::vec![20, 0, VIRTUAL, 0];
    item.extend(id.a.to_le_bytes());
    item.extend(id.b.to_le_bytes());
    item.extend(id.c.to_le_bytes());
    item.extend(id.d);
    list(core::iter::once(&item[..]))
}

/// The list for the whole path `path` (`C:\a\b` or `\\server\share\a`),
/// whether it is there or not.
pub fn of_path(path: &[u16]) -> Result<*mut c_void, i32> {
    let path = trim(path);
    let start = match path {
        [_, COLON, BACKSLASH, ..] => 3,
        [_, COLON] => 2,
        [BACKSLASH, BACKSLASH, ..] => {
            // The server and the share are one item.
            let mut ends = path.iter().enumerate().skip(2).filter(|(_, c)| **c == BACKSLASH);
            ends.nth(1).map_or(path.len(), |(i, _)| i)
        }
        _ => return Err(hresult(ERROR_FILE_NOT_FOUND)),
    };
    let root = join(&path[..start], &[]);
    let mut all = alloc::vec![name_item(&root)];
    all.extend(path[start..].split(|&c| c == BACKSLASH).filter(|n| !n.is_empty()).map(name_item));
    list(all.iter().map(|i| &i[..]))
}

/// The path of `list`: the desktop's folder for the empty one, None for
/// what is on no disk.
///
/// # Safety
/// `p` is null or a list.
pub unsafe fn path_of(p: *const c_void) -> Option<Vec<u16>> {
    if p.is_null() {
        return None;
    }
    // SAFETY: the caller's list.
    let items = unsafe { items(p.cast()) };
    let mut names = items.iter().map(|i| name_of(i));
    let Some(root) = names.next() else { return crate::folders::desktop().ok() };
    names.try_fold(root?, |path, name| Some(join(&path, &name?)))
}

/// The SFGAO_* of a file with these FILE_ATTRIBUTE_*.
pub fn shell_attributes(a: u32) -> u32 {
    let kind = if a & FILE_ATTRIBUTE_DIRECTORY != 0 { SFGAO_FOLDER } else { SFGAO_FILE };
    SFGAO_ANY | kind | if a & FILE_ATTRIBUTE_READONLY != 0 { SFGAO_READONLY } else { 0 }
}

/// The list of a file that is there, and its attributes; an empty name is
/// the desktop.
fn parse(name: &[u16]) -> Result<(*mut c_void, u32), i32> {
    if name.is_empty() {
        return Ok((empty()?, shell_attributes(FILE_ATTRIBUTE_DIRECTORY)));
    }
    if !matches!(name, [_, COLON, BACKSLASH, ..] | [BACKSLASH, BACKSLASH, ..]) {
        let bad = name.iter().any(|c| [b'<', b'>', b'|', b'"', b'*', b'?'].map(u16::from).contains(c));
        return Err(if bad { E_INVALIDARG } else { hresult(ERROR_FILE_NOT_FOUND) });
    }
    let path = full_path(name).ok_or(E_INVALIDARG)?;
    let a = attributes(&path).map_err(|_| hresult(ERROR_FILE_NOT_FOUND))?;
    Ok((of_path(&path)?, shell_attributes(a)))
}

/// SHParseDisplayName.
///
/// # Safety
/// `name` is null or a NUL-terminated string; `out` is null or takes a
/// pointer; `attributes` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHParseDisplayName(name: *const u16, _bind: *mut c_void, out: *mut *mut c_void, asked: u32, attributes: *mut u32) -> i32 {
    if out.is_null() || name.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's pointers.
    unsafe {
        out.write(core::ptr::null_mut());
        match parse(wide(name)) {
            Ok((list, a)) => {
                out.write(list);
                if !attributes.is_null() {
                    attributes.write(a & asked);
                }
                S_OK
            }
            Err(e) => {
                if !attributes.is_null() {
                    attributes.write(0);
                }
                e
            }
        }
    }
}

/// SHSimpleIDListFromPath: a list for a path that need not be there.
///
/// # Safety
/// `path` is null or a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHSimpleIDListFromPath(path: *const u16) -> *mut c_void {
    // SAFETY: the caller's string.
    of_path(unsafe { wide(path) }).unwrap_or(core::ptr::null_mut())
}

/// ILCreateFromPathW: null if the file is not there.
///
/// # Safety
/// `path` is null or a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ILCreateFromPathW(path: *const u16) -> *mut c_void {
    // SAFETY: the caller's string.
    parse(unsafe { wide(path) }).map_or(core::ptr::null_mut(), |p| p.0)
}

/// ILCreateFromPathA.
///
/// # Safety
/// `path` is null or a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ILCreateFromPathA(path: *const u8) -> *mut c_void {
    // SAFETY: the caller's string.
    parse(&from_ansi(unsafe { narrow(path) })).map_or(core::ptr::null_mut(), |p| p.0)
}

/// SHGetPathFromIDListW: FALSE and an empty path for what is on no disk.
///
/// # Safety
/// `p` is null or a list; `out` is null or takes MAX_PATH units.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetPathFromIDListW(p: *const c_void, out: *mut u16) -> i32 {
    if out.is_null() {
        return 0;
    }
    // SAFETY: the caller's pointers; the path is shorter than MAX_PATH.
    unsafe {
        let path = path_of(p).filter(|path| path.len() < MAX_PATH);
        put(out, path.as_deref().unwrap_or(&[]));
        i32::from(path.is_some())
    }
}

/// SHGetPathFromIDListA.
///
/// # Safety
/// `p` is null or a list; `out` is null or takes MAX_PATH bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetPathFromIDListA(p: *const c_void, out: *mut u8) -> i32 {
    if out.is_null() {
        return 0;
    }
    // SAFETY: the caller's pointers; the path is shorter than MAX_PATH.
    unsafe {
        let path = path_of(p).filter(|path| path.len() < MAX_PATH);
        put_ansi(out, &to_ansi(path.as_deref().unwrap_or(&[])));
        i32::from(path.is_some())
    }
}

/// SHGetNameFromIDList: the path, or the last name alone; other kinds of
/// names (addresses, editable ones) are E_INVALIDARG.
///
/// # Safety
/// `p` is null or a list; `out` is null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetNameFromIDList(p: *const c_void, kind: u32, out: *mut *mut u16) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's pointers; the block takes the name and its NUL.
    unsafe {
        out.write(core::ptr::null_mut());
        if p.is_null() || !matches!(kind, SIGDN_NORMALDISPLAY | SIGDN_FILESYSPATH) {
            return E_INVALIDARG;
        }
        let Some(path) = path_of(p) else { return E_FAIL };
        let name = match split(&path) {
            Some((_, name)) if kind == SIGDN_NORMALDISPLAY => name,
            _ => &path[..],
        };
        let block = task_alloc(2 * (name.len() + 1)).cast::<u16>();
        if block.is_null() {
            return E_OUTOFMEMORY;
        }
        put(block, name);
        out.write(block);
    }
    S_OK
}

// ------------------------------------------------------------ the lists ---

/// ILFree: task memory, null allowed.
///
/// # Safety
/// `p` is null or a list of this DLL's or of CoTaskMemAlloc's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ILFree(p: *mut c_void) {
    // SAFETY: the caller's word.
    unsafe { task_free(p) };
}

/// ILGetSize: with the end's two bytes.
///
/// # Safety
/// `p` is null or a list.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ILGetSize(p: *const c_void) -> u32 {
    if p.is_null() {
        return 0;
    }
    // SAFETY: the caller's list.
    let bytes: usize = unsafe { items(p.cast()) }.iter().map(|i| i.len()).sum();
    bytes as u32 + 2
}

/// ILGetNext: the list after the first item; null at the end.
///
/// # Safety
/// `p` is null or a list.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ILGetNext(p: *const c_void) -> *const c_void {
    if p.is_null() {
        return p;
    }
    // SAFETY: the caller's list.
    unsafe {
        match size_at(p.cast()) {
            0 => core::ptr::null(),
            n => p.byte_add(n),
        }
    }
}

/// ILFindLastID: the last item, in the list itself.
///
/// # Safety
/// `p` is null or a list.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ILFindLastID(p: *const c_void) -> *const c_void {
    if p.is_null() {
        return p;
    }
    // SAFETY: the caller's list.
    unsafe { items(p.cast()) }.last().map_or(p, |i| i.as_ptr().cast())
}

/// ILRemoveLastID: FALSE if there was no item.
///
/// # Safety
/// `p` is null or a list that may be changed.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ILRemoveLastID(p: *mut c_void) -> i32 {
    // SAFETY: the caller's list; the last item has two bytes at least.
    unsafe {
        if p.is_null() || size_at(p.cast()) == 0 {
            return 0;
        }
        ILFindLastID(p).cast_mut().cast::<u16>().write_unaligned(0);
    }
    1
}

/// ILClone: null for null.
///
/// # Safety
/// `p` is null or a list.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ILClone(p: *const c_void) -> *mut c_void {
    if p.is_null() {
        return core::ptr::null_mut();
    }
    // SAFETY: the caller's list.
    list(unsafe { items(p.cast()) }.into_iter()).unwrap_or(core::ptr::null_mut())
}

/// ILCloneFirst: a list of the first item alone.
///
/// # Safety
/// `p` is null or a list.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ILCloneFirst(p: *const c_void) -> *mut c_void {
    if p.is_null() {
        return core::ptr::null_mut();
    }
    // SAFETY: the caller's list.
    list(unsafe { items(p.cast()) }.into_iter().take(1)).unwrap_or(core::ptr::null_mut())
}

/// ILCombine: the items of both; null counts as no list.
///
/// # Safety
/// `a` and `b` are null or lists.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ILCombine(a: *const c_void, b: *const c_void) -> *mut c_void {
    if a.is_null() && b.is_null() {
        return core::ptr::null_mut();
    }
    let of = |p: *const c_void| {
        // SAFETY: the caller's list.
        if p.is_null() { Vec::new() } else { unsafe { items(p.cast()) } }
    };
    list(of(a).into_iter().chain(of(b))).unwrap_or(core::ptr::null_mut())
}

/// Whether two items are the same: names without regard to case.
fn same_item(a: &[u8], b: &[u8]) -> bool {
    match (name_of(a), name_of(b)) {
        (Some(x), Some(y)) => x.iter().map(|&c| nls::upper(c)).eq(y.iter().map(|&c| nls::upper(c))),
        _ => a == b,
    }
}

/// The part of `child` below `parent`; null if it is not below it.
///
/// # Safety
/// Both are null or lists.
unsafe fn below(parent: *const c_void, child: *const c_void) -> *const c_void {
    if parent.is_null() || child.is_null() {
        return core::ptr::null();
    }
    // SAFETY: the caller's lists; the offset is that of an item or the end.
    unsafe {
        let (a, b) = (items(parent.cast()), items(child.cast()));
        if a.len() > b.len() || !a.iter().zip(&b).all(|(x, y)| same_item(x, y)) {
            return core::ptr::null();
        }
        child.byte_add(b[..a.len()].iter().map(|i| i.len()).sum())
    }
}

/// ILIsEqual.
///
/// # Safety
/// `a` and `b` are null or lists.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ILIsEqual(a: *const c_void, b: *const c_void) -> i32 {
    // SAFETY: the caller's lists.
    unsafe {
        let rest = below(a, b);
        i32::from(!rest.is_null() && size_at(rest.cast()) == 0)
    }
}

/// ILIsParent: with `immediate`, only if `b` is directly in `a`.
///
/// # Safety
/// `a` and `b` are null or lists.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ILIsParent(a: *const c_void, b: *const c_void, immediate: i32) -> i32 {
    // SAFETY: the caller's lists.
    unsafe {
        let rest = below(a, b);
        i32::from(!rest.is_null() && (immediate == 0 || items(rest.cast()).len() == 1))
    }
}

/// ILFindChild: the part of `child` below `parent`, in `child` itself.
///
/// # Safety
/// Both are null or lists.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ILFindChild(parent: *const c_void, child: *const c_void) -> *const c_void {
    // SAFETY: the caller's lists.
    unsafe { below(parent, child) }
}
