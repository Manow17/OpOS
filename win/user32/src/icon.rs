//! Icons and bitmaps from resources: LoadIcon, LoadImage, LoadBitmap,
//! CreateIconIndirect, CopyImage, DestroyIcon, GetIconInfo, DrawIconEx and
//! DrawIcon.
//!
//! An icon is kept by user32 as its pixels and its mask (an icon handle
//! numbers it in a table). Measured on Windows 11 (win/tests/c/
//! ctlstatic.c): LoadIcon picks the image of SM_CXICON (32) from the
//! resource's group and gives the same handle each time; LoadImage takes
//! any size (0: the size of the group's first image, LR_DEFAULTSIZE the
//! system's); GetIconInfo makes a 32-bit colour bitmap and a 1-bit mask,
//! the hotspot in the middle; DrawIconEx with DI_NORMAL ANDs the mask and
//! XORs the image, DI_MASK and DI_IMAGE copy one of them; LoadBitmap makes
//! a bitmap of the screen's format (32 bits), LR_CREATEDIBSECTION a DIB
//! section of the resource's own depth.

use crate::sys::*;
use alloc::vec;
use alloc::vec::Vec;

const RT_BITMAP: usize = 2;
const RT_ICON: usize = 3;
const RT_GROUP_ICON: usize = 14;
const IMAGE_BITMAP: u32 = 0;
const IMAGE_ICON: u32 = 1;
const IMAGE_CURSOR: u32 = 2;
const LR_DEFAULTSIZE: u32 = 0x40;
const LR_CREATEDIBSECTION: u32 = 0x2000;
const LR_SHARED: u32 = 0x8000;
const LR_COPYDELETEORG: u32 = 0x8;
const DI_MASK: u32 = 1;
const DI_IMAGE: u32 = 2;
const DI_DEFAULTSIZE: u32 = 8;
const ERROR_RESOURCE_TYPE_NOT_FOUND: u32 = 1813;
const ERROR_RESOURCE_NAME_NOT_FOUND: u32 = 1814;
const ERROR_INVALID_CURSOR_HANDLE: u32 = 1402;
const CX_ICON: i32 = 32;

const SRCCOPY: u32 = 0x00CC_0020;
const SRCAND: u32 = 0x0088_00C6;
const SRCINVERT: u32 = 0x0066_0046;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn FindResourceExW(module: usize, ty: usize, name: usize, lang: u16) -> usize;
    fn LoadResource(module: usize, entry: usize) -> usize;
    fn SizeofResource(module: usize, entry: usize) -> u32;
}

#[repr(C)]
struct BitmapInfoHeader {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    bits: u16,
    compression: u32,
    image_size: u32,
    xppm: i32,
    yppm: i32,
    used: u32,
    important: u32,
}

#[link(name = "gdi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateCompatibleDC(hdc: usize) -> usize;
    fn CreateDIBSection(hdc: usize, bi: *const u8, usage: u32, bits: *mut *mut u8, section: usize, offset: u32) -> usize;
    fn CreateBitmap(w: i32, h: i32, planes: u32, bpp: u32, bits: *const u8) -> usize;
    fn CreateDIBitmap(hdc: usize, header: *const u8, init: u32, bits: *const u8, bi: *const u8, usage: u32) -> usize;
    fn GetDIBits(hdc: usize, bmp: usize, start: u32, lines: u32, bits: *mut u8, bi: *mut u8, usage: u32) -> i32;
    fn SelectObject(hdc: usize, h: usize) -> usize;
    fn DeleteDC(hdc: usize) -> i32;
    fn DeleteObject(h: usize) -> i32;
    fn StretchBlt(dst: usize, x: i32, y: i32, cx: i32, cy: i32, src: usize, sx: i32, sy: i32, sw: i32, sh: i32, rop: u32) -> i32;
    fn GetObjectW(h: usize, n: i32, out: *mut u8) -> i32;
    fn GdiFlush() -> i32;
    fn CreateCompatibleBitmap(hdc: usize, w: i32, h: i32) -> usize;
}

/// An icon (or cursor) user32 keeps.
#[derive(Clone)]
pub struct Icon {
    pub w: i32,
    pub h: i32,
    hot: (i32, i32),
    is_icon: bool,
    /// 0x00RRGGBB, top-down.
    pub color: Vec<u32>,
    /// 1 where the icon is transparent, top-down.
    pub mask: Vec<u8>,
    /// Shared (LoadIcon, LR_SHARED): DestroyIcon leaves it.
    shared: bool,
    /// Where a shared icon came from: (module, resource name or number,
    /// size).
    key: Option<(usize, Vec<u16>, i32, i32)>,
}

static ICONS: Lock<Vec<Option<Icon>>> = Lock::new(Vec::new());
const HANDLE_BASE: usize = 0x0001_0000;
const HANDLE_TAG: usize = 0x0A00_0000;

fn handle_of(i: usize) -> usize {
    HANDLE_TAG | (HANDLE_BASE + i * 4)
}

fn index_of(h: usize) -> Option<usize> {
    if h & 0xFF00_0000 != HANDLE_TAG || h & 0x00FF_FFFF < HANDLE_BASE || h & 3 != 0 {
        return None;
    }
    Some(((h & 0x00FF_FFFF) - HANDLE_BASE) / 4)
}

fn add(icon: Icon) -> usize {
    ICONS.with(|t| {
        let i = match t.iter().position(Option::is_none) {
            Some(i) => i,
            None => {
                t.push(None);
                t.len() - 1
            }
        };
        t[i] = Some(icon);
        handle_of(i)
    })
}

/// A copy of icon `h`.
pub fn get(h: usize) -> Option<Icon> {
    let i = index_of(h)?;
    ICONS.with(|t| t.get(i).cloned().flatten())
}

// ----------------------------------------------------------- resources ----

/// A resource's bytes (in the module), or the last error.
fn resource(module: usize, ty: usize, name: usize) -> Option<&'static [u8]> {
    // SAFETY: plain calls; the name is a number or the caller's string.
    let entry = unsafe { FindResourceExW(module, ty, name, 0) };
    if entry == 0 {
        return None;
    }
    // SAFETY: as above.
    let (data, size) = unsafe { (LoadResource(module, entry), SizeofResource(module, entry)) };
    if data == 0 {
        return None;
    }
    // SAFETY: the resource's data, `size` bytes in the module.
    Some(unsafe { core::slice::from_raw_parts(data as *const u8, size as usize) })
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    b.get(at..at + 2).map_or(0, |s| u16::from_le_bytes([s[0], s[1]]))
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    b.get(at..at + 4).map_or(0, |s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn i32_at(b: &[u8], at: usize) -> i32 {
    u32_at(b, at) as i32
}

/// Decodes a DIB (BITMAPINFOHEADER, palette, bits) of `h` rows into
/// top-down 0x00RRGGBB pixels; returns (width, height, pixels, the bits'
/// end, has alpha).
fn decode_dib(b: &[u8], rows: i32) -> Option<(i32, i32, Vec<u32>, usize, bool)> {
    let hs = u32_at(b, 0) as usize;
    let w = i32_at(b, 4);
    let bpp = u16_at(b, 14);
    let compression = u32_at(b, 16);
    if hs < 40 || w <= 0 || rows <= 0 || compression != 0 && compression != 3 {
        return None;
    }
    let mut used = u32_at(b, 32) as usize;
    if used == 0 && bpp <= 8 {
        used = 1 << bpp;
    }
    let pal_at = hs + if compression == 3 { 12 } else { 0 };
    let palette: Vec<u32> = if bpp <= 8 { (0..used.min(256)).map(|i| u32_at(b, pal_at + i * 4) & 0xFF_FFFF).collect() } else { Vec::new() };
    // A colour table comes before the bits at any depth (biClrUsed of a
    // 16, 24 or 32-bit image: a table the pixels do not use).
    let bits_at = pal_at.checked_add(used.checked_mul(4)?)?;
    let stride = ((w as usize * bpp as usize + 31) / 32) * 4;
    let top_down = i32_at(b, 8) < 0;
    let mut px = vec![0u32; (w * rows) as usize];
    let mut alpha = false;
    for y in 0..rows as usize {
        let src_row = if top_down { y } else { rows as usize - 1 - y };
        let row = b.get(bits_at + src_row * stride..bits_at + (src_row + 1) * stride)?;
        for x in 0..w as usize {
            let v = match bpp {
                1 => palette.get(((row[x / 8] >> (7 - x % 8)) & 1) as usize).copied().unwrap_or(0),
                4 => palette.get(((row[x / 2] >> if x % 2 == 0 { 4 } else { 0 }) & 15) as usize).copied().unwrap_or(0),
                8 => palette.get(row[x] as usize).copied().unwrap_or(0),
                16 => {
                    let p = u16::from_le_bytes([row[x * 2], row[x * 2 + 1]]) as u32;
                    let (r, g, bl) = ((p >> 10) & 31, (p >> 5) & 31, p & 31);
                    ((r * 255 / 31) << 16) | ((g * 255 / 31) << 8) | (bl * 255 / 31)
                }
                24 => u32::from(row[x * 3]) | (u32::from(row[x * 3 + 1]) << 8) | (u32::from(row[x * 3 + 2]) << 16),
                32 => {
                    let p = u32_at(row, x * 4);
                    if p >> 24 != 0 {
                        alpha = true;
                    }
                    p
                }
                _ => return None,
            };
            px[y * w as usize + x] = v;
        }
    }
    Some((w, rows, px, bits_at + stride * rows as usize, alpha))
}

/// An icon from an RT_ICON resource's data.
fn icon_from_dib(b: &[u8]) -> Option<Icon> {
    let h2 = i32_at(b, 8).abs();
    let h = h2 / 2;
    let (w, h, mut color, end, alpha) = decode_dib(b, h)?;
    // The AND mask follows, 1 bit a pixel, bottom-up.
    let stride = ((w as usize + 31) / 32) * 4;
    let mut mask = vec![0u8; (w * h) as usize];
    for y in 0..h as usize {
        let src_row = h as usize - 1 - y;
        if let Some(row) = b.get(end + src_row * stride..end + (src_row + 1) * stride) {
            for x in 0..w as usize {
                mask[y * w as usize + x] = (row[x / 8] >> (7 - x % 8)) & 1;
            }
        }
    }
    if alpha {
        // An image with alpha: transparent where alpha is low; colours
        // premultiplied against black (what XOR then puts on the mask's
        // cleared pixels).
        for (c, m) in color.iter_mut().zip(mask.iter_mut()) {
            let a = *c >> 24;
            if a < 128 {
                *m = 1;
                *c = 0;
            } else {
                *m = 0;
                *c &= 0xFF_FFFF;
            }
        }
    }
    Some(Icon { w, h, hot: (w / 2, h / 2), is_icon: true, color, mask, shared: false, key: None })
}

/// The id of the image of group `g` that suits `cx x cy` best.
fn pick(g: &[u8], cx: i32, cy: i32) -> Option<(u16, i32, i32)> {
    let n = u16_at(g, 4) as usize;
    let mut best: Option<(i64, u16, i32, i32)> = None;
    for i in 0..n {
        let e = 6 + i * 14;
        let w = if g.get(e).copied()? == 0 { 256 } else { i32::from(g[e]) };
        let h = if g[e + 1] == 0 { 256 } else { i32::from(g[e + 1]) };
        let bpp = i64::from(u16_at(g, e + 6));
        let id = u16_at(g, e + 12);
        let (want_w, want_h) = if cx == 0 && cy == 0 { (w, h) } else { (cx, cy) };
        // Closest in size (a larger image preferred), then the deepest.
        let d = i64::from((w - want_w).abs() + (h - want_h).abs()) * 2 + i64::from(w < want_w);
        let score = d * 1000 - bpp;
        if best.is_none_or(|b| score < b.0) {
            best = Some((score, id, w, h));
        }
        if cx == 0 && cy == 0 {
            break;
        }
    }
    best.map(|b| (b.1, b.2, b.3))
}

/// The resource name: (the units without the NUL, as a key; the units
/// with it, for FindResource). A number has none.
unsafe fn name_key(name: usize, ansi: bool) -> (Vec<u16>, Vec<u16>) {
    if name < 0x10000 {
        return (Vec::new(), Vec::new());
    }
    // SAFETY: the caller's string.
    let w = unsafe { if ansi { to_wide(bytes_z(name as *const u8)) } else { wide_z(name as *const u16).to_vec() } };
    let mut z = w.clone();
    z.push(0);
    (w, z)
}

/// What FindResource takes for a name: the number, or the terminated
/// units.
fn name_ptr(name: usize, z: &[u16]) -> usize {
    if z.is_empty() { name } else { z.as_ptr() as usize }
}

fn scale_icon(src: &Icon, w: i32, h: i32) -> Icon {
    if src.w == w && src.h == h {
        let mut c = src.clone();
        c.shared = false;
        c.key = None;
        return c;
    }
    let mut color = vec![0u32; (w * h) as usize];
    let mut mask = vec![1u8; (w * h) as usize];
    for y in 0..h {
        for x in 0..w {
            let sx = x * src.w / w;
            let sy = y * src.h / h;
            color[(y * w + x) as usize] = src.color[(sy * src.w + sx) as usize];
            mask[(y * w + x) as usize] = src.mask[(sy * src.w + sx) as usize];
        }
    }
    Icon { w, h, hot: (src.hot.0 * w / src.w.max(1), src.hot.1 * h / src.h.max(1)), is_icon: src.is_icon, color, mask, shared: false, key: None }
}

/// Whether the pixel (x, y) of an `n`-pixel system icon is on its symbol:
/// a cross (IDI_HAND), an "i" (IDI_ASTERISK), a "!" (IDI_EXCLAMATION) or
/// a "?" (IDI_QUESTION), drawn on a 32-unit grid in eighths of a unit.
fn on_symbol(id: usize, n: i32, x: i32, y: i32) -> bool {
    let (gx, gy) = (i64::from((2 * x + 1) * 128 / n), i64::from((2 * y + 1) * 128 / n));
    let disc = |cx: i64, cy: i64, r: i64| (gx - cx).pow(2) + (gy - cy).pow(2) <= r * r;
    let rect = |x0: i64, y0: i64, x1: i64, y1: i64| gx >= x0 && gx < x1 && gy >= y0 && gy < y1;
    // Within `half` of the segment (ax, ay)-(bx, by).
    let seg = |ax: i64, ay: i64, bx: i64, by: i64, half: i64| {
        let (vx, vy, wx, wy) = (bx - ax, by - ay, gx - ax, gy - ay);
        let len = vx * vx + vy * vy;
        let t = (wx * vx + wy * vy).clamp(0, len);
        let (px, py) = (ax * len + t * vx, ay * len + t * vy);
        (gx * len - px).pow(2) + (gy * len - py).pow(2) <= (half * len).pow(2)
    };
    match id {
        32513 => seg(92, 92, 164, 164, 14) || seg(164, 92, 92, 164, 14),
        32516 | 32518 => disc(128, 76, 18) || rect(114, 104, 142, 196),
        32515 => rect(114, 56, 142, 156) || disc(128, 190, 18),
        32514 => {
            let d2 = (gx - 128).pow(2) + (gy - 92).pow(2);
            let ring = d2 >= 26 * 26 && d2 <= 52 * 52 && (gy <= 92 || (gx >= 128 && gy <= 116));
            ring || seg(158, 112, 128, 136, 13) || rect(115, 130, 141, 160) || disc(128, 190, 18)
        }
        _ => false,
    }
}

/// A generic icon for LoadIcon(NULL, IDI_*): a rounded square in the
/// theme's accent (the application's); red, blue or yellow circles with
/// their symbols.
fn system_icon(id: usize, size: i32) -> Option<Icon> {
    let color = match id {
        32512 | 32517 => opos_winabi::theme::ACCENT & 0xFF_FFFF,
        32513 => 0xD13438,
        32514 | 32516 => 0x2F6FD6,
        32515 => 0xE8B21A,
        32518 => 0x2F6FD6,
        _ => return None,
    };
    let n = size;
    let mut px = vec![0u32; (n * n) as usize];
    let mut mask = vec![1u8; (n * n) as usize];
    let r = n / 2 - 1;
    for y in 0..n {
        for x in 0..n {
            let (dx, dy) = (x * 2 + 1 - n, y * 2 + 1 - n);
            let inside = if matches!(id, 32512 | 32517) {
                let k = n / 5;
                let (ax, ay) = ((dx.abs() - (n - 2 - 2 * k)).max(0), (dy.abs() - (n - 2 - 2 * k)).max(0));
                ax * ax + ay * ay <= 4 * k * k
            } else {
                dx * dx + dy * dy <= 4 * r * r
            };
            if inside {
                let ink = if id == 32515 { 0x1B1F26 } else { 0xFFFFFF };
                px[(y * n + x) as usize] = if on_symbol(id, n, x, y) { ink } else { color };
                mask[(y * n + x) as usize] = 0;
            }
        }
    }
    Some(Icon { w: n, h: n, hot: (n / 2, n / 2), is_icon: true, color: px, mask, shared: true, key: Some((0, Vec::new(), id as i32, n)) })
}

fn find_shared(module: usize, key: &[u16], id: usize, w: i32, h: i32) -> Option<usize> {
    ICONS.with(|t| {
        t.iter().position(|e| {
            e.as_ref().is_some_and(|i| i.shared && i.key.as_ref().is_some_and(|k| k.0 == module && (if key.is_empty() { k.1.is_empty() && k.2 == id as i32 } else { k.1 == key }) && i.w == w && i.h == h))
        })
    })
    .map(handle_of)
}

/// Loads icon `name` of `module` at `cx x cy` (0, 0: the group's first
/// image's size).
unsafe fn load_icon(module: usize, name: usize, cx: i32, cy: i32, shared: bool, ansi: bool) -> usize {
    if module == 0 {
        let size = if cx == 0 { CX_ICON } else { cx };
        if let Some(h) = find_shared(0, &[], name, size, size) {
            return h;
        }
        return system_icon(name, size).map_or(0, add);
    }
    // SAFETY: the caller's name.
    let (key, z) = unsafe { name_key(name, ansi) };
    let n = name_ptr(name, &z);
    let Some(g) = resource(module, RT_GROUP_ICON, n) else {
        // (Measured: ERROR_RESOURCE_TYPE_NOT_FOUND for a missing name.)
        set_error(ERROR_RESOURCE_TYPE_NOT_FOUND);
        return 0;
    };
    let Some((id, w, h)) = pick(g, cx, cy) else { return 0 };
    let (tw, th) = if cx == 0 && cy == 0 { (w, h) } else { (cx, cy) };
    if shared {
        if let Some(h) = find_shared(module, &key, name, tw, th) {
            return h;
        }
    }
    let Some(data) = resource(module, RT_ICON, usize::from(id)) else {
        set_error(ERROR_RESOURCE_NAME_NOT_FOUND);
        return 0;
    };
    let Some(icon) = icon_from_dib(data) else { return 0 };
    let mut icon = scale_icon(&icon, tw, th);
    if shared {
        icon.shared = true;
        icon.key = Some((module, key, name as i32, tw));
    }
    add(icon)
}

/// Bitmap resource `name` of `module`: a bitmap of the screen's format,
/// or (LR_CREATEDIBSECTION) a DIB section of the resource's depth.
unsafe fn load_bitmap(module: usize, name: usize, flags: u32, ansi: bool) -> usize {
    // SAFETY: the caller's name.
    let (_, z) = unsafe { name_key(name, ansi) };
    let Some(b) = resource(module, RT_BITMAP, name_ptr(name, &z)) else {
        set_error(if module == 0 { ERROR_RESOURCE_TYPE_NOT_FOUND } else { ERROR_RESOURCE_NAME_NOT_FOUND });
        return 0;
    };
    let hs = u32_at(b, 0) as usize;
    let bpp = u16_at(b, 14);
    let compression = u32_at(b, 16);
    let mut used = u32_at(b, 32) as usize;
    if used == 0 && bpp <= 8 {
        used = 1 << bpp;
    }
    // A colour table comes before the bits at any depth.
    let bits_at = (hs + if compression == 3 { 12 } else { 0 }).saturating_add(used.saturating_mul(4));
    let Some(bits) = b.get(bits_at..) else { return 0 };
    // SAFETY: the resource's header and bits.
    unsafe {
        if flags & LR_CREATEDIBSECTION != 0 {
            let mut p: *mut u8 = core::ptr::null_mut();
            let h = CreateDIBSection(0, b.as_ptr(), 0, &mut p, 0, 0);
            if h != 0 && !p.is_null() {
                let w = i32_at(b, 4) as usize;
                let rows = i32_at(b, 8).unsigned_abs() as usize;
                let stride = ((w * bpp as usize + 31) / 32) * 4;
                let n = (stride * rows).min(bits.len());
                core::ptr::copy_nonoverlapping(bits.as_ptr(), p, n);
            }
            h
        } else {
            let screen = crate::paint::GetDC(0);
            let h = CreateDIBitmap(screen, b.as_ptr(), 4, bits.as_ptr(), b.as_ptr(), 0);
            crate::paint::ReleaseDC(0, screen);
            h
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadIconW(module: usize, name: *const u16) -> usize {
    // SAFETY: forwarded.
    unsafe { load_icon(module, name as usize, CX_ICON, CX_ICON, true, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadIconA(module: usize, name: *const u8) -> usize {
    // SAFETY: forwarded.
    unsafe { load_icon(module, name as usize, CX_ICON, CX_ICON, true, true) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadBitmapW(module: usize, name: *const u16) -> usize {
    // SAFETY: forwarded.
    unsafe { load_bitmap(module, name as usize, 0, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadBitmapA(module: usize, name: *const u8) -> usize {
    // SAFETY: forwarded.
    unsafe { load_bitmap(module, name as usize, 0, true) }
}

unsafe fn load_image(module: usize, name: usize, ty: u32, cx: i32, cy: i32, flags: u32, ansi: bool) -> usize {
    match ty {
        IMAGE_BITMAP => unsafe { load_bitmap(module, name, flags, ansi) },
        IMAGE_ICON => {
            let (cx, cy) = if flags & LR_DEFAULTSIZE != 0 { (if cx == 0 { CX_ICON } else { cx }, if cy == 0 { CX_ICON } else { cy }) } else { (cx, cy) };
            // SAFETY: forwarded.
            unsafe { load_icon(module, name, cx, cy, flags & LR_SHARED != 0, ansi) }
        }
        IMAGE_CURSOR => crate::input::LoadCursorW(module, name),
        _ => {
            set_error(ERROR_INVALID_PARAMETER);
            0
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadImageW(module: usize, name: *const u16, ty: u32, cx: i32, cy: i32, flags: u32) -> usize {
    // SAFETY: forwarded.
    unsafe { load_image(module, name as usize, ty, cx, cy, flags, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadImageA(module: usize, name: *const u8, ty: u32, cx: i32, cy: i32, flags: u32) -> usize {
    // SAFETY: forwarded.
    unsafe { load_image(module, name as usize, ty, cx, cy, flags, true) }
}

#[unsafe(no_mangle)]
pub extern "system" fn DestroyIcon(h: usize) -> i32 {
    let Some(i) = index_of(h) else {
        set_error(ERROR_INVALID_CURSOR_HANDLE);
        return 0;
    };
    ICONS.with(|t| match t.get_mut(i) {
        Some(e @ Some(_)) => {
            if !e.as_ref().unwrap().shared {
                *e = None;
            }
            1
        }
        _ => {
            set_error(ERROR_INVALID_CURSOR_HANDLE);
            0
        }
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn CopyIcon(h: usize) -> usize {
    get(h).map_or(0, |i| add(scale_icon(&i, i.w, i.h)))
}

#[unsafe(no_mangle)]
pub extern "system" fn CopyImage(h: usize, ty: u32, cx: i32, cy: i32, flags: u32) -> usize {
    match ty {
        IMAGE_ICON | IMAGE_CURSOR => {
            let Some(i) = get(h) else { return 0 };
            let (w, ht) = (if cx == 0 { i.w } else { cx }, if cy == 0 { i.h } else { cy });
            let n = add(scale_icon(&i, w, ht));
            if flags & LR_COPYDELETEORG != 0 {
                DestroyIcon(h);
            }
            n
        }
        IMAGE_BITMAP => {
            // A copy through a DIB of the same size and depth.
            let mut bm = [0u8; 32];
            // SAFETY: a BITMAP's room.
            if unsafe { GetObjectW(h, 32, bm.as_mut_ptr()) } == 0 {
                return 0;
            }
            let (w, ht) = (i32_at(&bm, 4), i32_at(&bm, 8));
            let (w2, h2) = (if cx == 0 { w } else { cx }, if cy == 0 { ht } else { cy });
            // SAFETY: memory DCs for the copy.
            unsafe {
                let screen = crate::paint::GetDC(0);
                let dst = CreateCompatibleBitmap(screen, w2, h2);
                let (a, b) = (CreateCompatibleDC(0), CreateCompatibleDC(0));
                let (oa, ob) = (SelectObject(a, h), SelectObject(b, dst));
                StretchBlt(b, 0, 0, w2, h2, a, 0, 0, w, ht, SRCCOPY);
                SelectObject(a, oa);
                SelectObject(b, ob);
                DeleteDC(a);
                DeleteDC(b);
                crate::paint::ReleaseDC(0, screen);
                if flags & LR_COPYDELETEORG != 0 {
                    DeleteObject(h);
                }
                dst
            }
        }
        _ => 0,
    }
}

/// ICONINFO.
#[repr(C)]
pub struct IconInfo {
    is_icon: i32,
    x_hotspot: u32,
    y_hotspot: u32,
    mask: usize,
    color: usize,
}

/// # Safety
/// `out` points at an ICONINFO.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetIconInfo(h: usize, out: *mut IconInfo) -> i32 {
    let Some(i) = get(h) else {
        set_error(ERROR_INVALID_CURSOR_HANDLE);
        return 0;
    };
    if out.is_null() {
        return 0;
    }
    let mono_stride = (((i.w + 15) / 16) * 2) as usize;
    let mut m = vec![0u8; mono_stride * i.h as usize];
    for y in 0..i.h as usize {
        for x in 0..i.w as usize {
            if i.mask[y * i.w as usize + x] != 0 {
                m[y * mono_stride + x / 8] |= 0x80 >> (x % 8);
            }
        }
    }
    // SAFETY: the pixel arrays hold w x h values.
    unsafe {
        let mask = CreateBitmap(i.w, i.h, 1, 1, m.as_ptr());
        let color = CreateBitmap(i.w, i.h, 1, 32, i.color.as_ptr() as *const u8);
        out.write(IconInfo { is_icon: i32::from(i.is_icon), x_hotspot: i.hot.0 as u32, y_hotspot: i.hot.1 as u32, mask, color });
    }
    1
}

/// # Safety
/// `info` points at an ICONINFO.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateIconIndirect(info: *const IconInfo) -> usize {
    if info.is_null() {
        return 0;
    }
    // SAFETY: the caller's structure.
    let ii = unsafe { info.read() };
    let read = |bmp: usize| -> Option<(i32, i32, Vec<u32>)> {
        let mut bm = [0u8; 32];
        // SAFETY: a BITMAP's room; a 32-bit DIB of the bitmap's size.
        unsafe {
            if GetObjectW(bmp, 32, bm.as_mut_ptr()) == 0 {
                return None;
            }
            let (w, h) = (i32_at(&bm, 4), i32_at(&bm, 8));
            let mut px = vec![0u32; (w * h) as usize];
            let bi = BitmapInfoHeader { size: 40, width: w, height: -h, planes: 1, bits: 32, compression: 0, image_size: 0, xppm: 0, yppm: 0, used: 0, important: 0 };
            let mut bic = [0u8; 40 + 8];
            core::ptr::copy_nonoverlapping(&bi as *const BitmapInfoHeader as *const u8, bic.as_mut_ptr(), 40);
            let dc = CreateCompatibleDC(0);
            GetDIBits(dc, bmp, 0, h as u32, px.as_mut_ptr() as *mut u8, bic.as_mut_ptr(), 0);
            DeleteDC(dc);
            Some((w, h, px))
        }
    };
    let Some((mw, mh, mpx)) = read(ii.mask) else { return 0 };
    let (w, h, color, mask) = if ii.color != 0 {
        let Some((w, h, c)) = read(ii.color) else { return 0 };
        let mask = (0..(w * h) as usize).map(|k| u8::from(mpx.get(k).is_some_and(|&p| p & 0xFF_FFFF != 0))).collect();
        (w, h, c.iter().map(|p| p & 0xFF_FFFF).collect(), mask)
    } else {
        // A monochrome icon: the mask above the image.
        let h = mh / 2;
        let mask = (0..(mw * h) as usize).map(|k| u8::from(mpx[k] & 0xFF_FFFF != 0)).collect();
        let color = (0..(mw * h) as usize).map(|k| mpx[k + (mw * h) as usize] & 0xFF_FFFF).collect();
        (mw, h, color, mask)
    };
    let hot = if ii.is_icon != 0 { (w / 2, h / 2) } else { (ii.x_hotspot as i32, ii.y_hotspot as i32) };
    add(Icon { w, h, hot, is_icon: ii.is_icon != 0, color, mask, shared: false, key: None })
}

/// A 32-bit DIB section in a memory DC holding `px` (`w x h`).
unsafe fn dib_dc(w: i32, h: i32, px: impl Fn(usize) -> u32) -> (usize, usize, usize) {
    let bi = BitmapInfoHeader { size: 40, width: w, height: -h, planes: 1, bits: 32, compression: 0, image_size: 0, xppm: 0, yppm: 0, used: 0, important: 0 };
    let mut p: *mut u8 = core::ptr::null_mut();
    // SAFETY: plain calls; the section holds w x h pixels.
    unsafe {
        let dc = CreateCompatibleDC(0);
        let bmp = CreateDIBSection(dc, &bi as *const BitmapInfoHeader as *const u8, 0, &mut p, 0, 0);
        if !p.is_null() {
            let s = core::slice::from_raw_parts_mut(p as *mut u32, (w * h) as usize);
            for (k, v) in s.iter_mut().enumerate() {
                *v = px(k);
            }
        }
        let old = SelectObject(dc, bmp);
        (dc, bmp, old)
    }
}

unsafe fn free_dc(t: (usize, usize, usize)) {
    // SAFETY: what `dib_dc` made.
    unsafe {
        SelectObject(t.0, t.2);
        DeleteObject(t.1);
        DeleteDC(t.0);
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn DrawIconEx(hdc: usize, x: i32, y: i32, icon: usize, cx: i32, cy: i32, _step: u32, _brush: usize, flags: u32) -> i32 {
    let Some(i) = get(icon) else {
        set_error(ERROR_INVALID_CURSOR_HANDLE);
        return 0;
    };
    let w = if cx != 0 { cx } else if flags & DI_DEFAULTSIZE != 0 { CX_ICON } else { i.w };
    let h = if cy != 0 { cy } else if flags & DI_DEFAULTSIZE != 0 { CX_ICON } else { i.h };
    let what = if flags & 3 == 0 { 3 } else { flags & 3 };
    // SAFETY: memory DCs made and freed here; the caller's DC.
    unsafe {
        GdiFlush();
        if what & DI_MASK != 0 {
            let m = dib_dc(i.w, i.h, |k| if i.mask[k] != 0 { 0xFF_FFFF } else { 0 });
            StretchBlt(hdc, x, y, w, h, m.0, 0, 0, i.w, i.h, if what & DI_IMAGE != 0 { SRCAND } else { SRCCOPY });
            free_dc(m);
        }
        if what & DI_IMAGE != 0 {
            let c = dib_dc(i.w, i.h, |k| i.color[k]);
            StretchBlt(hdc, x, y, w, h, c.0, 0, 0, i.w, i.h, if what & DI_MASK != 0 { SRCINVERT } else { SRCCOPY });
            free_dc(c);
        }
    }
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn DrawIcon(hdc: usize, x: i32, y: i32, icon: usize) -> i32 {
    DrawIconEx(hdc, x, y, icon, 0, 0, 0, 0, 3 | DI_DEFAULTSIZE)
}

/// CreateIcon: an icon from monochrome or colour bits.
///
/// # Safety
/// The bit arrays hold the sizes the arguments give.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateIcon(_module: usize, w: i32, h: i32, planes: u8, bpp: u8, and: *const u8, xor: *const u8) -> usize {
    if w <= 0 || h <= 0 || and.is_null() || xor.is_null() {
        return 0;
    }
    let mstride = (((w + 15) / 16) * 2) as usize;
    let depth = u32::from(planes) * u32::from(bpp);
    let cstride = (((w as u32 * depth + 15) / 16) * 2) as usize;
    let mut color = vec![0u32; (w * h) as usize];
    let mut mask = vec![0u8; (w * h) as usize];
    for y in 0..h as usize {
        for x in 0..w as usize {
            // SAFETY: inside the caller's arrays.
            unsafe {
                mask[y * w as usize + x] = (and.add(y * mstride + x / 8).read() >> (7 - x % 8)) & 1;
                color[y * w as usize + x] = match depth {
                    1 => {
                        if (xor.add(y * cstride + x / 8).read() >> (7 - x % 8)) & 1 != 0 {
                            0xFF_FFFF
                        } else {
                            0
                        }
                    }
                    32 => (xor.add(y * cstride + x * 4) as *const u32).read_unaligned() & 0xFF_FFFF,
                    24 => {
                        let p = xor.add(y * cstride + x * 3);
                        u32::from(p.read()) | (u32::from(p.add(1).read()) << 8) | (u32::from(p.add(2).read()) << 16)
                    }
                    _ => 0,
                };
            }
        }
    }
    add(Icon { w, h, hot: (w / 2, h / 2), is_icon: true, color, mask, shared: false, key: None })
}
