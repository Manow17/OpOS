//! Icons, cursors and bitmaps that are not a program's resources: from the
//! bits of one (CreateIconFromResourceEx, LookupIconIdFromDirectoryEx) and
//! from files (LoadCursorFromFile, LoadImage with LR_LOADFROMFILE).
//!
//! Measured on Windows 11 (win/tests/c/curown.c): LoadCursorFromFile gives
//! the system's size, LoadImage the file's own; a file that is none of
//! these gives 0 with error 0; only versions 2 and 3 of the resource are
//! taken. Of an animated cursor (.ani) the first picture is shown.

use crate::cursor::CX_CURSOR;
use crate::icon::{self, Icon, Image};
use crate::sys::*;
use alloc::vec;
use alloc::vec::Vec;

const LR_DEFAULTSIZE: u32 = 0x40;
const GENERIC_READ: u32 = 0x8000_0000;
const FILE_SHARE_READ: u32 = 1;
const OPEN_EXISTING: u32 = 3;
/// No picture file is larger.
const MOST: u32 = 64 << 20;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateFileW(name: *const u16, access: u32, share: u32, security: usize, how: u32, flags: u32, template: usize) -> usize;
    fn GetFileSize(file: usize, high: *mut u32) -> u32;
    fn ReadFile(file: usize, to: *mut u8, n: u32, done: *mut u32, overlapped: usize) -> i32;
    fn CloseHandle(h: usize) -> i32;
}

/// The bytes of the file `path` (terminated); the last error says why not.
fn read(path: &[u16]) -> Option<Vec<u8>> {
    // SAFETY: a terminated path; the buffer's size.
    unsafe {
        let f = CreateFileW(path.as_ptr(), GENERIC_READ, FILE_SHARE_READ, 0, OPEN_EXISTING, 0, 0);
        if f == usize::MAX {
            return None;
        }
        let (mut high, mut done) = (0, 0);
        let n = GetFileSize(f, &mut high);
        let mut b = Vec::new();
        if high == 0 && n <= MOST {
            b = vec![0u8; n as usize];
            if ReadFile(f, b.as_mut_ptr(), n, &mut done, 0) == 0 {
                done = 0;
            }
            b.truncate(done as usize);
        }
        CloseHandle(f);
        set_error(0);
        Some(b)
    }
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    b.get(at..at + 2).map_or(0, |s| u16::from_le_bytes([s[0], s[1]]))
}

fn u32_at(b: &[u8], at: usize) -> usize {
    b.get(at..at + 4).map_or(0, |s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]) as usize)
}

/// The best picture for `cx x cy` of an .ico or .cur file's bytes.
fn from_directory(b: &[u8], cx: i32, cy: i32) -> Option<Icon> {
    let kind = u16_at(b, 2);
    if u16_at(b, 0) != 0 || !(1..=2).contains(&kind) {
        return None;
    }
    let cursor = kind == 2;
    let side = |b: u8| if b == 0 { 256 } else { i32::from(b) };
    let entries = b.get(6..)?.chunks_exact(16).take(usize::from(u16_at(b, 4)));
    let images = entries.enumerate().map(|(i, e)| Image { w: side(e[0]), h: side(e[1]), bpp: if cursor { 0 } else { u16_at(e, 6) }, id: i as u32 }).collect();
    let found = icon::by_fit(images, cx, cy).iter().find_map(|i| {
        let e = 6 + 16 * i.id as usize;
        let (n, at) = (u32_at(b, e + 8), u32_at(b, e + 12));
        let icon = icon::icon_from_dib(b.get(at..at.checked_add(n)?)?, false)?;
        // (A cursor's hot spot stands in the directory.)
        Some(if cursor { icon.with_hot((i32::from(u16_at(b, e + 4)), i32::from(u16_at(b, e + 6)))) } else { icon })
    })?;
    Some(icon::sized(&found, cx, cy))
}

/// The first .cur or .ico in an animated cursor (RIFF "ACON", its list
/// "fram" of "icon" chunks).
fn first_frame(b: &[u8]) -> Option<&[u8]> {
    if b.get(..4)? != b"RIFF" || b.get(8..12)? != b"ACON" {
        return None;
    }
    let mut at = 12;
    while let Some(tag) = b.get(at..at + 4) {
        let n = u32_at(b, at + 4);
        let data = b.get(at + 8..(at + 8).checked_add(n)?.min(b.len()))?;
        if tag == b"icon" {
            return Some(data);
        }
        // (Into the list of frames, past everything else.)
        at += if tag == b"LIST" && data.get(..4) == Some(b"fram") { 12 } else { 8 + n.checked_add(n & 1)? };
    }
    None
}

/// The icon or cursor in the file `path`.
pub fn load_icon(path: &[u16], cx: i32, cy: i32) -> Option<Icon> {
    let b = read(path)?;
    from_directory(first_frame(&b).unwrap_or(&b), cx, cy)
}

/// The bitmap in the file `path`.
pub fn load_bitmap(path: &[u16], flags: u32) -> usize {
    let Some(b) = read(path) else { return 0 };
    if b.get(..2) != Some(b"BM") {
        return 0;
    }
    match (b.get(14..), b.get(u32_at(&b, 10)..)) {
        (Some(dib), Some(bits)) if whole(dib, bits) => icon::bitmap(dib, Some(bits), flags),
        _ => 0,
    }
}

/// Whether a DIB's header is one we read, and its bits are all there.
fn whole(dib: &[u8], bits: &[u8]) -> bool {
    let (w, h) = (u32_at(dib, 4) as i64, (u32_at(dib, 8) as u32 as i32).unsigned_abs() as i64);
    let bpp = i64::from(u16_at(dib, 14));
    let need = ((w * bpp + 31) / 32 * 4).checked_mul(h);
    u32_at(dib, 0) >= 40 && dib.len() >= 40 && w > 0 && h > 0 && w <= 0x8000 && h <= 0x8000 && matches!(u32_at(dib, 16), 0 | 3) && need.is_some_and(|n| n <= bits.len() as i64)
}

/// # Safety
/// `path` is a terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadCursorFromFileW(path: *const u16) -> usize {
    if path.is_null() {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: the caller's string.
    let mut p = unsafe { wide_z(path).to_vec() };
    p.push(0);
    load_icon(&p, CX_CURSOR, CX_CURSOR).map_or(0, |i| icon::add(i.as_cursor()))
}

/// # Safety
/// `path` is a terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadCursorFromFileA(path: *const u8) -> usize {
    if path.is_null() {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: the caller's string.
    unsafe { LoadCursorFromFileW(to_wide_z(bytes_z(path)).as_ptr()) }
}

/// # Safety
/// `bits` holds `size` bytes: an RT_ICON or RT_CURSOR resource.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateIconFromResourceEx(bits: *const u8, size: u32, icon: i32, version: u32, cx: i32, cy: i32, flags: u32) -> usize {
    if bits.is_null() || !(0x20000..=0x30000).contains(&version) {
        return 0;
    }
    let side = |c: i32| if c == 0 && flags & LR_DEFAULTSIZE != 0 { CX_CURSOR } else { c };
    // SAFETY: the caller's bytes.
    let b = unsafe { core::slice::from_raw_parts(bits, size as usize) };
    icon::icon_from_dib(b, icon == 0).map_or(0, |i| icon::add(icon::sized(&i, side(cx), side(cy))))
}

/// # Safety
/// As for CreateIconFromResourceEx.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateIconFromResource(bits: *const u8, size: u32, icon: i32, version: u32) -> usize {
    // SAFETY: forwarded.
    unsafe { CreateIconFromResourceEx(bits, size, icon, version, 0, 0, LR_DEFAULTSIZE) }
}

/// The number of the image that suits best in an RT_GROUP_ICON or
/// RT_GROUP_CURSOR resource.
///
/// # Safety
/// `directory` holds such a resource, as long as its count says.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LookupIconIdFromDirectoryEx(directory: *const u8, icon: i32, cx: i32, cy: i32, flags: u32) -> i32 {
    if directory.is_null() {
        return 0;
    }
    // SAFETY: the caller's resource: a head of 6 bytes, then its entries.
    let g = unsafe {
        let n = (directory.add(4) as *const u16).read_unaligned();
        core::slice::from_raw_parts(directory, 6 + 14 * usize::from(n))
    };
    let side = |c: i32| if c == 0 && flags & LR_DEFAULTSIZE != 0 { CX_CURSOR } else { c };
    icon::by_fit(icon::images(g, icon == 0), side(cx), side(cy)).first().map_or(0, |i| i.id as i32)
}

/// # Safety
/// As for LookupIconIdFromDirectoryEx.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LookupIconIdFromDirectory(directory: *const u8, icon: i32) -> i32 {
    // SAFETY: forwarded.
    unsafe { LookupIconIdFromDirectoryEx(directory, icon, 0, 0, 0) }
}
