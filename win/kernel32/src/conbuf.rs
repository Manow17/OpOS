//! The console's screen buffer functions (the cursor, filling, reading and
//! writing cells and rectangles, scrolling, sizes and windows, more screen
//! buffers), its titles, and AllocConsole, AttachConsole and FreeConsole.
//!
//! The A functions convert characters in the console's output code page;
//! in an OEM code page (437, 850) bytes 0x01-0x1F and 0x7F are the glyphs
//! the console shows for them (☺, ☻, ..., ⌂), both ways, as on Windows.

use crate::console::{on_console, open_device, request, set_console_handle, with_console};
use crate::error::{ERROR_INVALID_PARAMETER, SetLastError, fail};
use alloc::vec::Vec;
use opos_winabi::console as C;

const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;
const INVALID_HANDLE_VALUE: usize = usize::MAX;
const CONSOLE_TEXTMODE_BUFFER: u32 = 1;
const STD_INPUT_HANDLE: u32 = -10i32 as u32;
const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;
const STD_ERROR_HANDLE: u32 = -12i32 as u32;
/// Values one request moves at most (the kernel takes 1 MiB).
const MAX_VALUES: usize = 256 * 1024;

/// A COORD passed by value.
fn coord(v: u32) -> C::Coord {
    C::Coord { x: v as u16 as i16, y: (v >> 16) as u16 as i16 }
}

fn pack(c: C::Coord) -> u32 {
    u32::from(c.x as u16) | u32::from(c.y as u16) << 16
}

fn bytes_of<T>(v: &T) -> &[u8] {
    // SAFETY: the ABI's plain repr(C) structs.
    unsafe { core::slice::from_raw_parts(v as *const T as *const u8, size_of::<T>()) }
}

fn from_bytes<T: Copy>(b: &[u8]) -> T {
    assert!(b.len() >= size_of::<T>());
    // SAFETY: enough bytes of a plain repr(C) struct.
    unsafe { (b.as_ptr() as *const T).read_unaligned() }
}

/// Stores `v` through an optional out pointer.
fn store(p: *mut u32, v: u32) {
    if !p.is_null() {
        // SAFETY: the caller's out pointer.
        unsafe { p.write(v) };
    }
}

// ------------------------------------------------- code page conversion ----

// The glyphs of bytes 0x00-0x1F and 0x7F in an OEM code page
// (MB_USEGLYPHCHARS), which the console shows for those characters too.
use opos_console::{OEM_GLYPHS as GLYPHS, OEM_HOUSE as HOUSE};

/// The console's output code page (437 if OpOS does not convert it).
fn output_cp() -> u32 {
    let cp = crate::console::GetConsoleOutputCP();
    if opos_rtl::nls::supported(cp) { cp } else { 437 }
}

fn oem(cp: u32) -> bool {
    matches!(cp, 437 | 850)
}

/// The character a byte of the A functions stands for.
fn to_wide(cp: u32, b: u8) -> u16 {
    match b {
        0x01..=0x1F if oem(cp) => GLYPHS[usize::from(b)],
        0x7F if oem(cp) => HOUSE,
        _ if cp == opos_rtl::nls::UTF8 => {
            if b < 0x80 {
                u16::from(b)
            } else {
                0xFFFD
            }
        }
        _ => opos_rtl::nls::sb_to_wide(cp, b),
    }
}

/// The byte the A functions give for a character.
fn to_byte(cp: u32, c: u16) -> u8 {
    if oem(cp) {
        if let Some(i) = GLYPHS.iter().skip(1).position(|&g| g == c) {
            return i as u8 + 1;
        }
        if c == HOUSE {
            return 0x7F;
        }
    }
    if cp == opos_rtl::nls::UTF8 {
        return if c < 0x80 { c as u8 } else { b'?' };
    }
    opos_rtl::nls::wide_to_sb(cp, c).unwrap_or(b'?')
}

/// A string of the A functions as characters.
fn string_to_wide(cp: u32, bytes: &[u8]) -> Vec<u16> {
    if cp == opos_rtl::nls::UTF8 {
        let mut w = Vec::with_capacity(bytes.len());
        let _ = opos_rtl::nls::decode(cp, bytes, 0, |u| w.push(u));
        w
    } else {
        bytes.iter().map(|&b| to_wide(cp, b)).collect()
    }
}

// ------------------------------------------------------------ cursor ----

#[unsafe(no_mangle)]
pub extern "system" fn SetConsoleCursorPosition(h: usize, at: u32) -> i32 {
    i32::from(on_console(h, C::SET_CURSOR_POSITION, bytes_of(&coord(at)), &mut []).is_some())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetConsoleCursorInfo(h: usize, info: *mut C::CursorInfo) -> i32 {
    let mut out = [0u8; size_of::<C::CursorInfo>()];
    if on_console(h, C::GET_CURSOR_INFO, &[], &mut out).is_none() {
        return 0;
    }
    // SAFETY: the caller's CONSOLE_CURSOR_INFO.
    unsafe { info.write_unaligned(from_bytes(&out)) };
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetConsoleCursorInfo(h: usize, info: *const C::CursorInfo) -> i32 {
    // SAFETY: the caller's CONSOLE_CURSOR_INFO.
    let info = unsafe { info.read_unaligned() };
    i32::from(on_console(h, C::SET_CURSOR_INFO, bytes_of(&info), &mut []).is_some())
}

// ------------------------------------------------------------ filling ----

fn fill(h: usize, code: u32, value: u16, n: u32, at: u32, written: *mut u32) -> i32 {
    let req = C::FillRequest { value, _pad: 0, length: n, start: coord(at) };
    let mut out = [0u8; 4];
    match on_console(h, code, bytes_of(&req), &mut out) {
        Some(_) => {
            store(written, u32::from_le_bytes(out));
            1
        }
        None => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn FillConsoleOutputCharacterW(h: usize, c: u16, n: u32, at: u32, written: *mut u32) -> i32 {
    fill(h, C::FILL_OUTPUT_CHARACTER, c, n, at, written)
}

#[unsafe(no_mangle)]
pub extern "system" fn FillConsoleOutputCharacterA(h: usize, c: u8, n: u32, at: u32, written: *mut u32) -> i32 {
    fill(h, C::FILL_OUTPUT_CHARACTER, to_wide(output_cp(), c), n, at, written)
}

#[unsafe(no_mangle)]
pub extern "system" fn FillConsoleOutputAttribute(h: usize, attr: u16, n: u32, at: u32, written: *mut u32) -> i32 {
    fill(h, C::FILL_OUTPUT_ATTRIBUTE, attr, n, at, written)
}

// ------------------------------------------- characters and attributes ----

fn write_cells(h: usize, attributes: bool, values: &[u16], at: u32, written: *mut u32) -> i32 {
    let values = &values[..values.len().min(MAX_VALUES)];
    let req = C::CellsRequest { attributes: u32::from(attributes), start: coord(at), length: values.len() as u32 };
    let mut data = Vec::with_capacity(size_of::<C::CellsRequest>() + values.len() * 2);
    data.extend_from_slice(bytes_of(&req));
    for v in values {
        data.extend_from_slice(&v.to_le_bytes());
    }
    let mut out = [0u8; 4];
    match on_console(h, C::WRITE_OUTPUT_CELLS, &data, &mut out) {
        Some(_) => {
            store(written, u32::from_le_bytes(out));
            1
        }
        None => 0,
    }
}

fn read_cells(h: usize, attributes: bool, n: u32, at: u32) -> Option<Vec<u16>> {
    let n = (n as usize).min(MAX_VALUES);
    let req = C::CellsRequest { attributes: u32::from(attributes), start: coord(at), length: n as u32 };
    let mut out = alloc::vec![0u8; n * 2];
    let got = on_console(h, C::READ_OUTPUT_CELLS, bytes_of(&req), &mut out)?;
    Some(out[..got].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WriteConsoleOutputCharacterW(h: usize, chars: *const u16, n: u32, at: u32, written: *mut u32) -> i32 {
    // SAFETY: the caller's `n` characters.
    let values = if n == 0 { &[][..] } else { unsafe { core::slice::from_raw_parts(chars, n as usize) } };
    write_cells(h, false, values, at, written)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WriteConsoleOutputCharacterA(h: usize, chars: *const u8, n: u32, at: u32, written: *mut u32) -> i32 {
    // SAFETY: the caller's `n` bytes.
    let bytes = if n == 0 { &[][..] } else { unsafe { core::slice::from_raw_parts(chars, n as usize) } };
    let mut count = 0u32;
    let ok = write_cells(h, false, &string_to_wide(output_cp(), bytes), at, &mut count);
    // Bytes written: all of them if every character went in (none when it
    // fails, as Windows says).
    store(written, if ok == 0 { 0 } else if count as usize >= bytes.len() { n } else { count });
    ok
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WriteConsoleOutputAttribute(h: usize, attrs: *const u16, n: u32, at: u32, written: *mut u32) -> i32 {
    // SAFETY: the caller's `n` attributes.
    let values = if n == 0 { &[][..] } else { unsafe { core::slice::from_raw_parts(attrs, n as usize) } };
    write_cells(h, true, values, at, written)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReadConsoleOutputCharacterW(h: usize, buf: *mut u16, n: u32, at: u32, read: *mut u32) -> i32 {
    let Some(v) = read_cells(h, false, n, at) else { return 0 };
    // SAFETY: the caller's buffer of `n` characters.
    unsafe { core::ptr::copy_nonoverlapping(v.as_ptr(), buf, v.len()) };
    store(read, v.len() as u32);
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReadConsoleOutputCharacterA(h: usize, buf: *mut u8, n: u32, at: u32, read: *mut u32) -> i32 {
    let Some(v) = read_cells(h, false, n, at) else { return 0 };
    let cp = output_cp();
    for (i, &c) in v.iter().enumerate() {
        // SAFETY: the caller's buffer of `n` bytes.
        unsafe { buf.add(i).write(to_byte(cp, c)) };
    }
    store(read, v.len() as u32);
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReadConsoleOutputAttribute(h: usize, buf: *mut u16, n: u32, at: u32, read: *mut u32) -> i32 {
    let Some(v) = read_cells(h, true, n, at) else { return 0 };
    // SAFETY: the caller's buffer of `n` attributes.
    unsafe { core::ptr::copy_nonoverlapping(v.as_ptr(), buf, v.len()) };
    store(read, v.len() as u32);
    1
}

// --------------------------------------------------------- rectangles ----

/// CHAR_INFO.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct CharInfo {
    pub ch: u16,
    pub attr: u16,
}

/// The part of the caller's array a region at `coord` covers: the region
/// cut to the array as Windows cuts it, columns and rows from `coord` on
/// (none if `coord` is outside the array or the cut leaves nothing).
fn array_part(size: C::Coord, at: C::Coord, region: C::SmallRect) -> (usize, usize) {
    if at.x < 0 || at.y < 0 || at.x >= size.x || at.y >= size.y {
        return (0, 0);
    }
    let r = opos_console::Rect::new(region.left, region.top, region.right, region.bottom);
    let c = opos_console::cut_region(r, (size.x, size.y), (at.x, at.y));
    let w = i32::from(c.right) - i32::from(c.left) + 1;
    let h = i32::from(c.bottom) - i32::from(c.top) + 1;
    // Windows refuses the rest; nothing outside the array is read.
    if w <= 0 || h <= 0 || w > i32::from(size.x - at.x) || h > i32::from(size.y - at.y) {
        return (0, 0);
    }
    (w as usize, h as usize)
}

/// WriteConsoleOutput; `convert` turns the A function's characters into
/// UTF-16.
fn write_output(h: usize, buf: *const CharInfo, size: u32, at: u32, region: *mut C::SmallRect, convert: Option<u32>) -> i32 {
    let (size, at) = (coord(size), coord(at));
    // SAFETY: the caller's region.
    let r = unsafe { region.read_unaligned() };
    let (w, rows) = array_part(size, at, r);
    if w * rows > MAX_VALUES {
        SetLastError(crate::error::ERROR_NOT_ENOUGH_MEMORY);
        return 0;
    }
    let req = C::OutputRegion { buffer_size: size, buffer_coord: at, region: r };
    let mut data = Vec::with_capacity(size_of::<C::OutputRegion>() + w * rows * 4);
    data.extend_from_slice(bytes_of(&req));
    for row in 0..rows {
        for col in 0..w {
            let i = (at.y as usize + row) * size.x as usize + at.x as usize + col;
            // SAFETY: inside the caller's array of size.x * size.y cells.
            let c = unsafe { buf.add(i).read_unaligned() };
            let ch = match convert {
                Some(cp) => to_wide(cp, c.ch as u8),
                None => c.ch,
            };
            data.extend_from_slice(&ch.to_le_bytes());
            data.extend_from_slice(&c.attr.to_le_bytes());
        }
    }
    let mut out = [0u8; size_of::<C::OutputReply>()];
    if on_console(h, C::WRITE_OUTPUT, &data, &mut out).is_none() {
        return 0;
    }
    let reply: C::OutputReply = from_bytes(&out);
    // SAFETY: the caller's region.
    unsafe { region.write_unaligned(reply.rect) };
    if reply.error != 0 {
        SetLastError(reply.error);
        return 0;
    }
    1
}

/// ReadConsoleOutput; `convert` turns characters into the A function's.
fn read_output(h: usize, buf: *mut CharInfo, size: u32, at: u32, region: *mut C::SmallRect, convert: Option<u32>) -> i32 {
    let (size, at) = (coord(size), coord(at));
    // SAFETY: the caller's region.
    let r = unsafe { region.read_unaligned() };
    let (w, rows) = array_part(size, at, r);
    if w * rows > MAX_VALUES {
        SetLastError(crate::error::ERROR_NOT_ENOUGH_MEMORY);
        return 0;
    }
    let req = C::OutputRegion { buffer_size: size, buffer_coord: at, region: r };
    let head = size_of::<C::OutputReply>();
    let mut out = alloc::vec![0u8; head + w * rows * 4];
    if on_console(h, C::READ_OUTPUT, bytes_of(&req), &mut out).is_none() {
        return 0;
    }
    let reply: C::OutputReply = from_bytes(&out);
    // SAFETY: the caller's region.
    unsafe { region.write_unaligned(reply.rect) };
    if reply.error != 0 {
        SetLastError(reply.error);
        return 0;
    }
    let (rw, rh) = ((reply.rect.right - reply.rect.left + 1) as usize, (reply.rect.bottom - reply.rect.top + 1) as usize);
    for row in 0..rh {
        for col in 0..rw {
            let k = head + (row * rw + col) * 4;
            let mut ch = u16::from_le_bytes([out[k], out[k + 1]]);
            if let Some(cp) = convert {
                ch = u16::from(to_byte(cp, ch));
            }
            let c = CharInfo { ch, attr: u16::from_le_bytes([out[k + 2], out[k + 3]]) };
            let i = (reply.at.y as usize + row) * size.x as usize + reply.at.x as usize + col;
            // SAFETY: inside the caller's array.
            unsafe { buf.add(i).write_unaligned(c) };
        }
    }
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WriteConsoleOutputW(h: usize, buf: *const CharInfo, size: u32, at: u32, region: *mut C::SmallRect) -> i32 {
    write_output(h, buf, size, at, region, None)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WriteConsoleOutputA(h: usize, buf: *const CharInfo, size: u32, at: u32, region: *mut C::SmallRect) -> i32 {
    write_output(h, buf, size, at, region, Some(output_cp()))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReadConsoleOutputW(h: usize, buf: *mut CharInfo, size: u32, at: u32, region: *mut C::SmallRect) -> i32 {
    read_output(h, buf, size, at, region, None)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReadConsoleOutputA(h: usize, buf: *mut CharInfo, size: u32, at: u32, region: *mut C::SmallRect) -> i32 {
    read_output(h, buf, size, at, region, Some(output_cp()))
}

fn scroll(h: usize, src: *const C::SmallRect, clip: *const C::SmallRect, dest: u32, fill: *const CharInfo, convert: Option<u32>) -> i32 {
    if src.is_null() || fill.is_null() {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: the caller's rectangles and fill cell.
    let (scroll, f) = unsafe { (src.read_unaligned(), fill.read_unaligned()) };
    let req = C::ScrollRequest {
        scroll,
        has_clip: u32::from(!clip.is_null()),
        // SAFETY: as above.
        clip: if clip.is_null() { C::SmallRect::default() } else { unsafe { clip.read_unaligned() } },
        destination: coord(dest),
        fill_char: match convert {
            Some(cp) => to_wide(cp, f.ch as u8),
            None => f.ch,
        },
        fill_attr: f.attr,
    };
    i32::from(on_console(h, C::SCROLL, bytes_of(&req), &mut []).is_some())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ScrollConsoleScreenBufferW(h: usize, src: *const C::SmallRect, clip: *const C::SmallRect, dest: u32, fill: *const CharInfo) -> i32 {
    scroll(h, src, clip, dest, fill, None)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ScrollConsoleScreenBufferA(h: usize, src: *const C::SmallRect, clip: *const C::SmallRect, dest: u32, fill: *const CharInfo) -> i32 {
    scroll(h, src, clip, dest, fill, Some(output_cp()))
}

// ------------------------------------------------- sizes and windows ----

#[unsafe(no_mangle)]
pub extern "system" fn SetConsoleScreenBufferSize(h: usize, size: u32) -> i32 {
    i32::from(on_console(h, C::SET_SCREEN_BUFFER_SIZE, bytes_of(&coord(size)), &mut []).is_some())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetConsoleWindowInfo(h: usize, absolute: i32, window: *const C::SmallRect) -> i32 {
    if window.is_null() {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: the caller's rectangle.
    let req = C::WindowRequest { absolute: u32::from(absolute != 0), window: unsafe { window.read_unaligned() } };
    i32::from(on_console(h, C::SET_WINDOW_INFO, bytes_of(&req), &mut []).is_some())
}

#[unsafe(no_mangle)]
pub extern "system" fn GetLargestConsoleWindowSize(h: usize) -> u32 {
    let mut out = [0u8; 4];
    match on_console(h, C::GET_LARGEST_WINDOW_SIZE, &[], &mut out) {
        Some(_) => pack(from_bytes(&out)),
        None => 0,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetConsoleScreenBufferInfoEx(h: usize, info: *mut C::ScreenBufferInfoEx) -> i32 {
    // SAFETY: the caller's structure (its first field says its size).
    if info.is_null() || unsafe { (info as *const u32).read_unaligned() } as usize != size_of::<C::ScreenBufferInfoEx>() {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let mut out = [0u8; size_of::<C::ScreenBufferInfoEx>()];
    if on_console(h, C::GET_SCREEN_BUFFER_INFO_EX, &[], &mut out).is_none() {
        return 0;
    }
    // SAFETY: the caller's CONSOLE_SCREEN_BUFFER_INFOEX.
    unsafe { info.write_unaligned(from_bytes(&out)) };
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetConsoleScreenBufferInfoEx(h: usize, info: *const C::ScreenBufferInfoEx) -> i32 {
    // SAFETY: the caller's structure (its first field says its size).
    if info.is_null() || unsafe { (info as *const u32).read_unaligned() } as usize != size_of::<C::ScreenBufferInfoEx>() {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: as above.
    let i = unsafe { info.read_unaligned() };
    i32::from(on_console(h, C::SET_SCREEN_BUFFER_INFO_EX, bytes_of(&i), &mut []).is_some())
}

// ---------------------------------------------------- screen buffers ----

/// SECURITY_ATTRIBUTES: bInheritHandle at offset 16.
fn inherits(sa: *const u8) -> bool {
    // SAFETY: the caller's SECURITY_ATTRIBUTES or NULL.
    !sa.is_null() && unsafe { (sa.add(16) as *const i32).read_unaligned() } != 0
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateConsoleScreenBuffer(access: u32, _share: u32, sa: *const u8, flags: u32, _data: usize) -> usize {
    if flags != CONSOLE_TEXTMODE_BUFFER {
        SetLastError(ERROR_INVALID_PARAMETER);
        return INVALID_HANDLE_VALUE;
    }
    match open_device(C::DEVICE_SCREEN_BUFFER, access, inherits(sa)) {
        Ok(h) => h,
        Err(s) => {
            fail(s);
            INVALID_HANDLE_VALUE
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn SetConsoleActiveScreenBuffer(h: usize) -> i32 {
    i32::from(on_console(h, C::SET_ACTIVE_SCREEN_BUFFER, &[], &mut []).is_some())
}

// ------------------------------------------------------------- titles ----

/// The console's title (or original title) and its length.
fn title(code: u32) -> Result<Vec<u16>, i32> {
    let mut out = alloc::vec![0u8; 4 + 2 * 65536];
    let n = with_console(|h| request(h, code, &[], &mut out))?;
    let len = u32::from_le_bytes([out[0], out[1], out[2], out[3]]) as usize;
    Ok(out[4..n].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take(len).collect())
}

/// GetConsoleTitleW: as much as fits with a NUL after it; the whole
/// title's length, 0 for a buffer of none.
fn title_w(code: u32, buf: *mut u16, size: u32) -> u32 {
    let t = match title(code) {
        Ok(t) => t,
        Err(s) => {
            fail(s);
            return 0;
        }
    };
    if size == 0 || buf.is_null() {
        return 0;
    }
    // As much as fits with a NUL after it; the whole title's length.
    let n = t.len().min(size as usize - 1);
    // SAFETY: the caller's buffer of `size` characters.
    unsafe {
        core::ptr::copy_nonoverlapping(t.as_ptr(), buf, n);
        buf.add(n).write(0);
    }
    t.len() as u32
}

/// GetConsoleTitleA: the whole title with a NUL, or nothing (an empty
/// string) and 0 if it does not fit.
fn title_a(code: u32, buf: *mut u8, size: u32) -> u32 {
    let t = match title(code) {
        Ok(t) => t,
        Err(s) => {
            fail(s);
            return 0;
        }
    };
    if size == 0 || buf.is_null() {
        return 0;
    }
    let cp = output_cp();
    let bytes: Vec<u8> = t.iter().map(|&c| to_byte(cp, c)).collect();
    if bytes.len() >= size as usize {
        // SAFETY: the caller's buffer of `size` bytes.
        unsafe { buf.write(0) };
        return 0;
    }
    // SAFETY: as above; the title and its NUL fit.
    unsafe {
        core::ptr::copy_nonoverlapping(bytes.as_ptr(), buf, bytes.len());
        buf.add(bytes.len()).write(0);
    }
    bytes.len() as u32
}

#[unsafe(no_mangle)]
pub extern "system" fn GetConsoleTitleW(buf: *mut u16, size: u32) -> u32 {
    title_w(C::GET_TITLE, buf, size)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetConsoleTitleA(buf: *mut u8, size: u32) -> u32 {
    title_a(C::GET_TITLE, buf, size)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetConsoleOriginalTitleW(buf: *mut u16, size: u32) -> u32 {
    title_w(C::GET_ORIGINAL_TITLE, buf, size)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetConsoleOriginalTitleA(buf: *mut u8, size: u32) -> u32 {
    title_a(C::GET_ORIGINAL_TITLE, buf, size)
}

fn set_title(t: &[u16]) -> i32 {
    // SAFETY: the title's units as bytes.
    let bytes = unsafe { core::slice::from_raw_parts(t.as_ptr() as *const u8, t.len() * 2) };
    match with_console(|h| request(h, C::SET_TITLE, bytes, &mut [])) {
        Ok(_) => 1,
        Err(s) => fail(s),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetConsoleTitleW(title: *const u16) -> i32 {
    set_title(crate::file::wide_z(title))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetConsoleTitleA(title: *const u8) -> i32 {
    if title.is_null() {
        return set_title(&[]);
    }
    // SAFETY: the caller's NUL-terminated string.
    let n = unsafe { (0..).take_while(|&i| title.add(i).read() != 0).count() };
    // SAFETY: as above.
    let bytes = unsafe { core::slice::from_raw_parts(title, n) };
    set_title(&string_to_wide(output_cp(), bytes))
}

// -------------------------------------------------- the console itself ----

#[unsafe(no_mangle)]
pub extern "system" fn GetConsoleWindow() -> usize {
    let mut out = [0u8; 8];
    match with_console(|h| request(h, C::GET_WINDOW, &[], &mut out)) {
        Ok(_) => u64::from_le_bytes(out) as usize,
        Err(_) => 0,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetConsoleProcessList(list: *mut u32, count: u32) -> u32 {
    if count == 0 || list.is_null() {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let mut out = alloc::vec![0u8; 4 + 4 * count.min(65536) as usize];
    let n = match with_console(|h| request(h, C::GET_PROCESS_LIST, &[], &mut out)) {
        Ok(n) => n,
        Err(s) => {
            fail(s);
            return 0;
        }
    };
    let total = u32::from_le_bytes([out[0], out[1], out[2], out[3]]);
    // Too small: only the number needed, as on Windows.
    if total <= count {
        for (i, c) in out[4..n].chunks_exact(4).enumerate() {
            // SAFETY: the caller's array of `count` ids.
            unsafe { list.add(i).write(u32::from_le_bytes([c[0], c[1], c[2], c[3]])) };
        }
    }
    total
}

/// Standard handles on the console just allocated or attached: input
/// `input`, output and error opened here (those not 0 already kept with
/// `keep`).
fn set_up_handles(input: usize, keep: bool) {
    set_console_handle(input);
    for which in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        if keep && crate::file::GetStdHandle(which) != 0 {
            continue;
        }
        let h = if which == STD_INPUT_HANDLE { input } else { open_device("\\??\\CONOUT$", GENERIC_READ | GENERIC_WRITE, false).unwrap_or(0) };
        crate::file::SetStdHandle(which, h);
    }
    crate::console::init();
}

#[unsafe(no_mangle)]
pub extern "system" fn AllocConsole() -> i32 {
    let input = match open_device(C::DEVICE_ALLOC, GENERIC_READ | GENERIC_WRITE, false) {
        Ok(h) => h,
        Err(s) => return fail(s),
    };
    set_up_handles(input, false);
    let mut out = [0u8; 8];
    if request(input, C::GET_CONSOLE_ID, &[], &mut out).is_ok() {
        crate::child::start_terminal(u64::from_le_bytes(out));
    }
    1
}

/// ATTACH_PARENT_PROCESS.
const ATTACH_PARENT_PROCESS: u32 = u32::MAX;

#[unsafe(no_mangle)]
pub extern "system" fn AttachConsole(pid: u32) -> i32 {
    let mut name: Vec<u16> = C::DEVICE_ATTACH.encode_utf16().collect();
    if pid == ATTACH_PARENT_PROCESS {
        name.extend("parent".encode_utf16());
    } else {
        crate::child::decimal(u64::from(pid), &mut name);
    }
    match open_device(&alloc::string::String::from_utf16_lossy(&name), GENERIC_READ | GENERIC_WRITE, false) {
        Ok(input) => {
            set_up_handles(input, true);
            1
        }
        Err(s) => fail(s),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn FreeConsole() -> i32 {
    match with_console(|h| request(h, C::FREE_CONSOLE, &[], &mut [])) {
        // The standard handles stay as they are (as on Windows).
        Ok(_) => {
            set_console_handle(0);
            1
        }
        // No console (STATUS_INVALID_HANDLE): nothing to free, and Windows
        // says yes (measured: `conattach`).
        Err(s) if s as u32 == 0xC000_0008 => {
            set_console_handle(0);
            1
        }
        Err(s) => fail(s),
    }
}
