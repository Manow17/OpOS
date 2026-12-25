//! `PathCch*`: paths in buffers of a known size (`opos_rtl::pathcch` has the
//! rules). Windows has them in kernelbase; programs find them through an API
//! set.
//!
//! Measured on Windows 11 (k32pathcch.c): S_FALSE for what was so already; a
//! path that does not fit is not written at all, but an extension is cut off.
//! A null path is an error here; Windows stops the program.

use crate::file::wide_z;
use crate::global::LocalAlloc;
use alloc::vec::Vec;
use opos_rtl::pathcch::{self, Error, MAX_LONG, MAX_PATH};

const S_OK: i32 = 0;
const S_FALSE: i32 = 1;
const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;
const E_OUTOFMEMORY: i32 = 0x8007_000E_u32 as i32;
const E_INSUFFICIENT_BUFFER: i32 = 0x8007_007A_u32 as i32;
const E_FILENAME_TOO_LONG: i32 = 0x8007_00CE_u32 as i32;

/// No program says that it takes long paths as they are, so far.
const LONG_AWARE: bool = false;

fn answer(changed: bool) -> i32 {
    if changed { S_OK } else { S_FALSE }
}

/// A path that is changed where it stands.
struct Place {
    at: *mut u16,
    len: usize,
    room: usize,
}

impl Place {
    /// The path at `at`, if it ends within `room` units.
    ///
    /// # Safety
    /// `at` is null or has room for `room` units.
    unsafe fn find(at: *mut u16, room: usize) -> Option<Place> {
        if at.is_null() || room == 0 {
            return None;
        }
        // SAFETY: the caller's word: every unit up to `room` is there.
        let len = (0..room).find(|&i| unsafe { at.add(i).read() } == 0)?;
        Some(Place { at, len, room })
    }

    fn text(&self) -> &[u16] {
        // SAFETY: `find` read these units.
        unsafe { core::slice::from_raw_parts(self.at, self.len) }
    }

    /// Ends the path at `len`, which is within it; whether that changed it.
    fn cut(&mut self, len: usize) -> bool {
        let changed = len < self.len;
        if changed {
            // SAFETY: before the NUL that `find` saw.
            unsafe { self.at.add(len).write(0) };
            self.len = len;
        }
        changed
    }

    /// Writes `more` behind the path, as much as fits; whether all did.
    fn push(&mut self, more: &[u16]) -> bool {
        let n = more.len().min(self.room - 1 - self.len);
        // SAFETY: with the NUL still within the room.
        unsafe {
            self.at.add(self.len).copy_from_nonoverlapping(more.as_ptr(), n);
            self.at.add(self.len + n).write(0);
        }
        self.len += n;
        n == more.len()
    }
}

/// Writes a whole path or none.
///
/// # Safety
/// `out` has room for `room` units.
unsafe fn give(made: Result<Vec<u16>, Error>, out: *mut u16, room: usize) -> i32 {
    if out.is_null() || room == 0 {
        return E_INVALIDARG;
    }
    let error = match made {
        _ if room > MAX_LONG => E_INVALIDARG,
        Err(Error::Invalid) => E_INVALIDARG,
        Err(Error::TooLong) => E_FILENAME_TOO_LONG,
        Ok(path) if path.len() >= room => E_INSUFFICIENT_BUFFER,
        Ok(path) => {
            // SAFETY: it fits with its NUL.
            unsafe {
                out.copy_from_nonoverlapping(path.as_ptr(), path.len());
                out.add(path.len()).write(0);
            }
            return S_OK;
        }
    };
    // SAFETY: there is room for one.
    unsafe { out.write(0) };
    error
}

/// A path of the program's, None if it is null.
fn read<'a>(p: *const u16) -> Option<&'a [u16]> {
    (!p.is_null()).then(|| wide_z(p))
}

/// # Safety
/// `path` is null or has room for `room` units; `end` and `left` are null or
/// take the answer. (All that change a path in place.)
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathCchAddBackslashEx(path: *mut u16, room: usize, end: *mut *mut u16, left: *mut usize) -> i32 {
    // SAFETY: the caller's word, here and below.
    let Some(mut p) = (unsafe { Place::find(path, room) }) else { return if path.is_null() { E_INVALIDARG } else { E_INSUFFICIENT_BUFFER } };
    let wanted = !p.text().is_empty() && p.text().last() != Some(&(b'\\' as u16));
    if wanted && p.len + 1 >= p.room {
        return E_INSUFFICIENT_BUFFER;
    }
    if wanted {
        p.push(&[b'\\' as u16]);
    }
    // SAFETY: as above.
    unsafe { tell_end(&p, end, left) };
    answer(wanted)
}

/// # Safety
/// `end` and `left` are null or take the answer.
unsafe fn tell_end(p: &Place, end: *mut *mut u16, left: *mut usize) {
    // SAFETY: the caller's word; the end is within the path's room.
    unsafe {
        if !end.is_null() {
            end.write(p.at.add(p.len));
        }
        if !left.is_null() {
            left.write(p.room - p.len);
        }
    }
}

/// # Safety
/// As [`PathCchAddBackslashEx`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathCchAddBackslash(path: *mut u16, room: usize) -> i32 {
    // SAFETY: the caller's word.
    unsafe { PathCchAddBackslashEx(path, room, core::ptr::null_mut(), core::ptr::null_mut()) }
}

/// # Safety
/// As [`PathCchAddBackslashEx`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathCchRemoveBackslashEx(path: *mut u16, room: usize, end: *mut *mut u16, left: *mut usize) -> i32 {
    // SAFETY: the caller's word, here and below.
    let Some(mut p) = (unsafe { Place::find(path, room) }) else { return E_INVALIDARG };
    let len = pathcch::without_backslash(p.text());
    let changed = p.cut(len);
    // SAFETY: as above.
    unsafe { tell_end(&p, end, left) };
    answer(changed)
}

/// # Safety
/// As [`PathCchAddBackslashEx`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathCchRemoveBackslash(path: *mut u16, room: usize) -> i32 {
    // SAFETY: the caller's word.
    unsafe { PathCchRemoveBackslashEx(path, room, core::ptr::null_mut(), core::ptr::null_mut()) }
}

/// Shortens a path to what `len` finds.
///
/// # Safety
/// As [`PathCchAddBackslashEx`].
unsafe fn shorten(path: *mut u16, room: usize, len: impl FnOnce(&[u16]) -> usize) -> i32 {
    if room > MAX_LONG {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's word.
    let Some(mut p) = (unsafe { Place::find(path, room) }) else { return E_INVALIDARG };
    let len = len(p.text());
    answer(p.cut(len))
}

/// # Safety
/// As [`PathCchAddBackslashEx`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathCchRemoveExtension(path: *mut u16, room: usize) -> i32 {
    // SAFETY: the caller's word.
    unsafe { shorten(path, room, pathcch::extension) }
}

/// # Safety
/// As [`PathCchAddBackslashEx`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathCchRemoveFileSpec(path: *mut u16, room: usize) -> i32 {
    // SAFETY: the caller's word.
    unsafe { shorten(path, room, pathcch::without_file) }
}

/// # Safety
/// As [`PathCchAddBackslashEx`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathCchStripToRoot(path: *mut u16, room: usize) -> i32 {
    let mut root = None;
    // SAFETY: the caller's word.
    let done = unsafe {
        shorten(path, room, |p| {
            root = pathcch::to_root(p);
            root.unwrap_or(0)
        })
    };
    if root.is_none() { E_INVALIDARG } else { done }
}

/// # Safety
/// As [`PathCchAddBackslashEx`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathCchStripPrefix(path: *mut u16, room: usize) -> i32 {
    let Some(text) = read(path).filter(|_| (1..=MAX_LONG).contains(&room)) else { return E_INVALIDARG };
    let bare = pathcch::without_prefix(text);
    // Measured: the room counts for the prefix (`\\?\` or `\\?\UNC\`) and for
    // what is written, not for the path as it is.
    let prefix = match &bare {
        Some(bare) if bare.starts_with(&[b'\\' as u16; 2]) => 8,
        None if !text.starts_with(&[b'\\', b'\\', b'?', b'\\'].map(u16::from)) => 0,
        _ => 4,
    };
    if room < prefix {
        return E_INVALIDARG;
    }
    let Some(bare) = bare else { return S_FALSE };
    // (A path that is longer than its room goes on behind it.)
    let mut p = Place { at: path, len: 0, room };
    if p.push(&bare) { S_OK } else { E_INSUFFICIENT_BUFFER }
}

/// Puts `ext` behind a path; it may come without its dot.
///
/// # Safety
/// `path` as for [`PathCchAddBackslashEx`], `ext` null or NUL-terminated.
unsafe fn extend(path: *mut u16, room: usize, ext: *const u16, replace: bool) -> i32 {
    // SAFETY: the caller's word.
    let place = unsafe { Place::find(path, room) };
    let (Some(mut p), Some(ext)) = (place.filter(|_| room <= MAX_LONG), read(ext)) else { return E_INVALIDARG };
    if !pathcch::is_extension(ext) {
        return E_INVALIDARG;
    }
    let at = pathcch::extension(p.text());
    if at < p.len && !replace {
        return S_FALSE;
    }
    p.cut(at);
    let name = ext.strip_prefix(&[b'.' as u16]).unwrap_or(ext);
    if name.is_empty() || p.push(&[&[b'.' as u16], name].concat()) { S_OK } else { E_INSUFFICIENT_BUFFER }
}

/// # Safety
/// `path` as for [`PathCchAddBackslashEx`], `ext` null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathCchAddExtension(path: *mut u16, room: usize, ext: *const u16) -> i32 {
    // SAFETY: the caller's word.
    unsafe { extend(path, room, ext, false) }
}

/// # Safety
/// As [`PathCchAddExtension`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathCchRenameExtension(path: *mut u16, room: usize, ext: *const u16) -> i32 {
    // SAFETY: the caller's word.
    unsafe { extend(path, room, ext, true) }
}

/// # Safety
/// `path` is null or has `room` units, `ext` takes the answer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathCchFindExtension(path: *const u16, room: usize, ext: *mut *const u16) -> i32 {
    // SAFETY: the caller's word; it is only read.
    let place = unsafe { Place::find(path.cast_mut(), room) };
    let Some(p) = place.filter(|_| room <= MAX_LONG && !ext.is_null()) else { return E_INVALIDARG };
    // SAFETY: within the path; the caller's word.
    unsafe { ext.write(path.add(pathcch::extension(p.text()))) };
    S_OK
}

/// # Safety
/// `path` is null or NUL-terminated, `end` null or takes the answer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathCchSkipRoot(path: *const u16, end: *mut *const u16) -> i32 {
    let Some(at) = read(path).and_then(pathcch::skip_root).filter(|_| !end.is_null()) else { return E_INVALIDARG };
    // SAFETY: within the path; the caller's word.
    unsafe { end.write(path.add(at)) };
    S_OK
}

/// # Safety
/// `path` is null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathCchIsRoot(path: *const u16) -> i32 {
    i32::from(read(path).is_some_and(pathcch::is_root))
}

/// # Safety
/// `path` is null or NUL-terminated, `server` null or takes the answer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathIsUNCEx(path: *const u16, server: *mut *const u16) -> i32 {
    let at = read(path).and_then(pathcch::unc);
    if !server.is_null() {
        // SAFETY: within the path; the caller's word.
        unsafe { server.write(at.map_or(core::ptr::null(), |at| path.add(at))) };
    }
    i32::from(at.is_some())
}

/// # Safety
/// `out` has room for `room` units, `path` is null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathCchCanonicalizeEx(out: *mut u16, room: usize, path: *const u16, flags: u32) -> i32 {
    let made = read(path).ok_or(Error::Invalid).and_then(|p| pathcch::canonical(p, flags, LONG_AWARE));
    // SAFETY: the caller's word.
    unsafe { give(made, out, room) }
}

/// # Safety
/// As [`PathCchCanonicalizeEx`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathCchCanonicalize(out: *mut u16, room: usize, path: *const u16) -> i32 {
    // SAFETY: the caller's word.
    unsafe { PathCchCanonicalizeEx(out, room, path, 0) }
}

/// # Safety
/// `out` has room for `room` units, `base` and `more` are null or
/// NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathCchCombineEx(out: *mut u16, room: usize, base: *const u16, more: *const u16, flags: u32) -> i32 {
    let made = pathcch::combined(read(base), read(more), flags, LONG_AWARE);
    // SAFETY: the caller's word.
    unsafe { give(made, out, room) }
}

/// # Safety
/// As [`PathCchCombineEx`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathCchCombine(out: *mut u16, room: usize, base: *const u16, more: *const u16) -> i32 {
    // SAFETY: the caller's word.
    unsafe { PathCchCombineEx(out, room, base, more, 0) }
}

/// # Safety
/// `path` has room for `room` units, `more` is null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathCchAppendEx(path: *mut u16, room: usize, more: *const u16, flags: u32) -> i32 {
    let Some(base) = read(path) else { return E_INVALIDARG };
    let made = pathcch::appended(base, read(more).unwrap_or_default(), flags, LONG_AWARE);
    // SAFETY: the caller's word; `made` is a copy.
    unsafe { give(made, path, room) }
}

/// # Safety
/// As [`PathCchAppendEx`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathCchAppend(path: *mut u16, room: usize, more: *const u16) -> i32 {
    // SAFETY: the caller's word.
    unsafe { PathCchAppendEx(path, room, more, 0) }
}

/// Hands out a path in memory that the program gives back with LocalFree.
///
/// # Safety
/// `out` is null or takes the answer.
unsafe fn allocated(made: Result<Vec<u16>, Error>, out: *mut *mut u16) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    let room = made.as_ref().map_or(1, |p| p.len() + 1).max(MAX_PATH);
    let memory = if made.is_ok() { LocalAlloc(0, room * 2) as *mut u16 } else { core::ptr::null_mut() };
    // SAFETY: the caller's word; the memory has the room.
    unsafe {
        out.write(memory);
        match made {
            Err(Error::Invalid) => E_INVALIDARG,
            Err(Error::TooLong) => E_FILENAME_TOO_LONG,
            Ok(_) if memory.is_null() => E_OUTOFMEMORY,
            made => give(made, memory, room),
        }
    }
}

/// # Safety
/// `path` is null or NUL-terminated, `out` null or takes the answer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathAllocCanonicalize(path: *const u16, flags: u32, out: *mut *mut u16) -> i32 {
    let made = read(path).ok_or(Error::Invalid).and_then(|p| pathcch::canonical(p, flags, LONG_AWARE));
    // SAFETY: the caller's word.
    unsafe { allocated(made, out) }
}

/// # Safety
/// `base` and `more` are null or NUL-terminated, `out` null or takes the
/// answer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathAllocCombine(base: *const u16, more: *const u16, flags: u32, out: *mut *mut u16) -> i32 {
    // SAFETY: the caller's word.
    unsafe { allocated(pathcch::combined(read(base), read(more), flags, LONG_AWARE), out) }
}
