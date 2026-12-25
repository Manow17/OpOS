//! DrawEdge and DrawState: the look of the time before themes, which
//! programs still draw their own controls with.
//!
//! Measured on Windows 11, pixel by pixel (win/tests/c/usredge.c). An edge
//! has an outer and an inner line, each with a colour for its left and top
//! side and one for the others, which win the corners. DrawState with
//! DSS_DISABLED, DSS_UNION or DSS_MONO first draws into a bitmap of two
//! colours; what is black there is drawn in one colour: with DSS_DISABLED
//! highlighted one pixel further right and down, then in shadow; with
//! DSS_UNION every second pixel; with DSS_MONO in the brush's.

use crate::controls::draw::PatBlt;
use crate::paint::{DeleteObject, FillRect, sys_brush};
use crate::sys::*;
use alloc::vec::Vec;

const COLOR_WINDOW: u32 = 5;
const COLOR_WINDOWFRAME: u32 = 6;
const COLOR_3DFACE: u32 = 15;
const COLOR_3DSHADOW: u32 = 16;
const COLOR_3DHIGHLIGHT: u32 = 20;
const COLOR_3DDKSHADOW: u32 = 21;
const COLOR_3DLIGHT: u32 = 22;

const BDR_RAISEDOUTER: u32 = 1;
const BDR_SUNKENOUTER: u32 = 2;
const BDR_RAISEDINNER: u32 = 4;
const BDR_SUNKENINNER: u32 = 8;

const BF_LEFT: u32 = 1;
const BF_TOP: u32 = 2;
const BF_RIGHT: u32 = 4;
const BF_BOTTOM: u32 = 8;
const BF_DIAGONAL: u32 = 0x10;
const BF_MIDDLE: u32 = 0x800;
const BF_SOFT: u32 = 0x1000;
const BF_ADJUST: u32 = 0x2000;
const BF_FLAT: u32 = 0x4000;
const BF_MONO: u32 = 0x8000;

const SRCCOPY: u32 = 0x00CC_0020;
/// The brush where the source is black, what was there where it is white.
const PAINT_BLACK: u32 = 0x00B8_074A;

#[link(name = "gdi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn BitBlt(dst: usize, x: i32, y: i32, w: i32, h: i32, src: usize, sx: i32, sy: i32, rop: u32) -> i32;
    fn CreateCompatibleDC(hdc: usize) -> usize;
    fn DeleteDC(hdc: usize) -> i32;
    fn CreateBitmap(w: i32, h: i32, planes: u32, bpp: u32, bits: *const u8) -> usize;
    fn GetObjectW(h: usize, size: i32, out: *mut u8) -> i32;
    fn GetTextExtentPoint32W(hdc: usize, s: *const u16, n: i32, out: *mut [i32; 2]) -> i32;
    fn SelectObject(hdc: usize, h: usize) -> usize;
    fn GetCurrentObject(hdc: usize, kind: u32) -> usize;
    fn GetStockObject(i: i32) -> usize;
    fn SetTextColor(hdc: usize, c: u32) -> u32;
    fn SetBkColor(hdc: usize, c: u32) -> u32;
    fn SetBkMode(hdc: usize, mode: i32) -> i32;
    fn CreateSolidBrush(c: u32) -> usize;
    fn CreatePatternBrush(bitmap: usize) -> usize;
    fn OffsetViewportOrgEx(hdc: usize, x: i32, y: i32, old: *mut [i32; 2]) -> i32;
    fn SetViewportOrgEx(hdc: usize, x: i32, y: i32, old: *mut [i32; 2]) -> i32;
}

/// One line of an edge: the colour on the left and the top, that on the
/// right and the bottom.
fn outer(edge: u32, flags: u32) -> Option<(u32, u32)> {
    let soft = flags & BF_SOFT != 0;
    let raised = match edge & (BDR_RAISEDOUTER | BDR_SUNKENOUTER) {
        BDR_RAISEDOUTER => true,
        BDR_SUNKENOUTER => false,
        _ => return None,
    };
    Some(match (flags, raised) {
        (f, _) if f & BF_MONO != 0 => (COLOR_WINDOWFRAME, COLOR_WINDOWFRAME),
        (f, _) if f & BF_FLAT != 0 => (COLOR_3DSHADOW, COLOR_3DSHADOW),
        (_, true) => (if soft { COLOR_3DHIGHLIGHT } else { COLOR_3DLIGHT }, COLOR_3DDKSHADOW),
        (_, false) => (if soft { COLOR_3DDKSHADOW } else { COLOR_3DSHADOW }, COLOR_3DHIGHLIGHT),
    })
}

fn inner(edge: u32, flags: u32) -> Option<(u32, u32)> {
    let soft = flags & BF_SOFT != 0;
    let raised = match edge & (BDR_RAISEDINNER | BDR_SUNKENINNER) {
        BDR_RAISEDINNER => true,
        BDR_SUNKENINNER => false,
        _ => return None,
    };
    Some(match (flags, raised) {
        (f, _) if f & BF_MONO != 0 => (COLOR_WINDOW, COLOR_WINDOW),
        (f, _) if f & BF_FLAT != 0 => (COLOR_3DFACE, COLOR_3DFACE),
        (_, true) => (if soft { COLOR_3DLIGHT } else { COLOR_3DHIGHLIGHT }, COLOR_3DSHADOW),
        (_, false) => (if soft { COLOR_3DSHADOW } else { COLOR_3DDKSHADOW }, COLOR_3DLIGHT),
    })
}

fn fill(hdc: usize, r: [i32; 4], colour: u32) {
    if r[0] < r[2] && r[1] < r[3] {
        // SAFETY: a valid rectangle.
        unsafe { FillRect(hdc, &r, sys_brush(colour)) };
    }
}

/// The sides of `r` that `flags` names; what is left of `r` inside them.
fn sides(hdc: usize, mut r: [i32; 4], (light, dark): (u32, u32), flags: u32) -> [i32; 4] {
    let [l, t, rt, b] = r;
    if flags & BF_LEFT != 0 {
        fill(hdc, [l, t, l + 1, b], light);
        r[0] += 1;
    }
    if flags & BF_TOP != 0 {
        fill(hdc, [l, t, rt, t + 1], light);
        r[1] += 1;
    }
    if flags & BF_RIGHT != 0 {
        fill(hdc, [rt - 1, t, rt, b], dark);
        r[2] -= 1;
    }
    if flags & BF_BOTTOM != 0 {
        fill(hdc, [l, b - 1, rt, b], dark);
        r[3] -= 1;
    }
    r
}

/// A diagonal from the left: up (BF_DIAGONAL_ENDTOPRIGHT, ENDBOTTOMLEFT) or
/// down; the second line is one pixel shorter, on the side the light is not.
fn diagonal(hdc: usize, r: [i32; 4], lines: [Option<(u32, u32)>; 2], flags: u32) {
    let light = flags & BF_TOP != 0;
    let up = light == (flags & BF_RIGHT != 0);
    let (mut x, mut y) = (r[0], if up { r[3] - 1 } else { r[1] });
    let step = if up { -1 } else { 1 };
    let mut n = (r[2] - r[0]).min(r[3] - r[1]);
    for (l, d) in lines.into_iter().flatten() {
        for k in 0..n {
            let (px, py) = (x + k, y + step * k);
            fill(hdc, [px, py, px + 1, py + 1], if light { l } else { d });
        }
        if light {
            x += 1;
        } else {
            y += step;
        }
        n -= 1;
    }
}

/// # Safety
/// `rect` points at a RECT.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DrawEdge(hdc: usize, rect: *mut [i32; 4], edge: u32, flags: u32) -> i32 {
    if rect.is_null() || flags == 0 {
        return 0;
    }
    // SAFETY: the caller's RECT.
    let mut r = unsafe { rect.read_unaligned() };
    let lines = [outer(edge, flags), inner(edge, flags)];
    if flags & BF_DIAGONAL != 0 {
        diagonal(hdc, r, lines, flags);
        return 1;
    }
    for line in lines.into_iter().flatten() {
        r = sides(hdc, r, line, flags);
    }
    if flags & BF_MIDDLE != 0 {
        fill(hdc, r, if flags & BF_MONO != 0 { COLOR_WINDOW } else { COLOR_3DFACE });
    }
    if flags & BF_ADJUST != 0 {
        // SAFETY: as above.
        unsafe { rect.write_unaligned(r) };
    }
    1
}

// ------------------------------------------------------- DrawState ----

const DST_COMPLEX: u32 = 0;
const DST_TEXT: u32 = 1;
const DST_PREFIXTEXT: u32 = 2;
const DST_ICON: u32 = 3;
const DST_BITMAP: u32 = 4;
const DSS_UNION: u32 = 0x10;
const DSS_DISABLED: u32 = 0x20;
const DSS_MONO: u32 = 0x80;
const DSS_HIDEPREFIX: u32 = 0x200;

type DrawProc = unsafe extern "system" fn(usize, isize, usize, i32, i32) -> i32;

/// What is drawn: DrawState's image, its strings as UTF-16.
enum Image {
    Own(DrawProc, isize, usize),
    Text(Vec<u16>, u32),
    Icon(usize),
    Bitmap(usize),
}

impl Image {
    /// Its own size; None if it has none.
    fn size(&self, hdc: usize) -> Option<[i32; 2]> {
        let mut size = [0; 2];
        // SAFETY: structures of the sizes given (BITMAP: type, width,
        // height ...; ICONINFO's bitmaps are ours to delete).
        unsafe {
            match self {
                Image::Own(..) => {}
                Image::Text(s, _) => {
                    if GetTextExtentPoint32W(hdc, s.as_ptr(), s.len() as i32, &mut size) == 0 {
                        return None;
                    }
                }
                Image::Icon(h) => {
                    let i = crate::icon::get(*h)?;
                    size = [i.w, i.h];
                }
                Image::Bitmap(h) => {
                    let mut b = [0i32; 8];
                    if GetObjectW(*h, 32, b.as_mut_ptr().cast()) == 0 {
                        return None;
                    }
                    size = [b[1], b[2]];
                }
            }
        }
        Some(size)
    }

    fn draw(&self, hdc: usize, x: i32, y: i32, [w, h]: [i32; 2]) -> bool {
        const DI_NORMAL: u32 = 3;
        // SAFETY: the caller's procedure and handles; our own DC.
        unsafe {
            match self {
                Image::Own(f, l, wp) => f(hdc, *l, *wp, w, h) != 0,
                Image::Text(s, format) => {
                    let mut r = crate::text::Rect { left: x, top: y, right: x + w, bottom: y + h };
                    s.is_empty() || crate::text::DrawTextW(hdc, s.as_ptr(), s.len() as i32, &mut r, *format) != 0
                }
                Image::Icon(i) => crate::icon::DrawIconEx(hdc, x, y, *i, w, h, 0, 0, DI_NORMAL) != 0,
                Image::Bitmap(b) => {
                    let from = CreateCompatibleDC(hdc);
                    let old = SelectObject(from, *b);
                    let done = BitBlt(hdc, x, y, w, h, from, 0, 0, SRCCOPY) != 0;
                    SelectObject(from, old);
                    DeleteDC(from);
                    done
                }
            }
        }
    }
}

/// DrawState's parameters after the image.
struct Place {
    x: i32,
    y: i32,
    size: [i32; 2],
    flags: u32,
}

fn draw_state(hdc: usize, brush: usize, image: &Image, p: &Place) -> bool {
    const OBJ_FONT: u32 = 6;
    const WHITE_BRUSH: i32 = 0;
    const TRANSPARENT: i32 = 1;
    let Some(own) = image.size(hdc) else { return false };
    let size = [if p.size[0] != 0 { p.size[0] } else { own[0] }, if p.size[1] != 0 { p.size[1] } else { own[1] }];
    let [w, h] = size;
    if p.flags & (DSS_UNION | DSS_DISABLED | DSS_MONO) == 0 {
        // (A procedure draws at 0, 0 of its DC wherever that is.)
        return match image {
            Image::Own(..) => at_origin(hdc, p, |d| image.draw(d, 0, 0, size)),
            // SAFETY: the caller's DC; its mode comes back.
            Image::Text(..) => unsafe {
                let mode = SetBkMode(hdc, TRANSPARENT);
                let done = image.draw(hdc, p.x, p.y, size);
                SetBkMode(hdc, mode);
                done
            },
            _ => image.draw(hdc, p.x, p.y, size),
        };
    }
    // SAFETY: plain calls on our own DC and bitmap and the caller's DC,
    // whose colours and brush come back.
    unsafe {
        let mono = CreateCompatibleDC(hdc);
        let bits = CreateBitmap(w, h, 1, 1, core::ptr::null());
        if mono == 0 || bits == 0 {
            DeleteDC(mono);
            DeleteObject(bits);
            return false;
        }
        let old = SelectObject(mono, bits);
        let font = SelectObject(mono, GetCurrentObject(hdc, OBJ_FONT));
        FillRect(mono, &[0, 0, w, h], GetStockObject(WHITE_BRUSH));
        SetBkMode(mono, TRANSPARENT);
        let done = image.draw(mono, 0, 0, size);
        if done {
            if p.flags & DSS_UNION != 0 {
                checker(mono, w, h);
            }
            let (text, back) = (SetTextColor(hdc, 0), SetBkColor(hdc, 0xFF_FFFF));
            let paint = |brush: usize, dx: i32| {
                let old = SelectObject(hdc, brush);
                BitBlt(hdc, p.x + dx, p.y + dx, w, h, mono, 0, 0, PAINT_BLACK);
                SelectObject(hdc, old);
            };
            if p.flags & DSS_DISABLED != 0 {
                paint(sys_brush(COLOR_3DHIGHLIGHT), 1);
                paint(sys_brush(COLOR_3DSHADOW), 0);
            } else if p.flags & DSS_MONO != 0 && brush != 0 {
                paint(brush, 0);
            } else {
                let own = CreateSolidBrush(text);
                paint(own, 0);
                DeleteObject(own);
            }
            SetTextColor(hdc, text);
            SetBkColor(hdc, back);
        }
        SelectObject(mono, font);
        SelectObject(mono, old);
        DeleteDC(mono);
        DeleteObject(bits);
        done
    }
}

/// Whitens every second pixel.
fn checker(mono: usize, w: i32, h: i32) {
    let rows: Vec<u8> = (0..8).flat_map(|y| [if y % 2 == 0 { 0x55 } else { 0xAA }, 0]).collect();
    // SAFETY: an 8 x 8 bitmap of ours, whose pixels are 0 where the brush
    // is black; the DC is the caller's own.
    unsafe {
        let bitmap = CreateBitmap(8, 8, 1, 1, rows.as_ptr());
        let brush = CreatePatternBrush(bitmap);
        let old = SelectObject(mono, brush);
        const PATTERN_OR: u32 = 0x00FA_0089;
        PatBlt(mono, 0, 0, w, h, PATTERN_OR);
        SelectObject(mono, old);
        DeleteObject(brush);
        DeleteObject(bitmap);
    }
}

/// Runs `f` with the DC's origin at the place.
fn at_origin(hdc: usize, p: &Place, f: impl FnOnce(usize) -> bool) -> bool {
    let mut old = [0i32; 2];
    // SAFETY: the caller's DC, whose origin comes back.
    unsafe {
        OffsetViewportOrgEx(hdc, p.x, p.y, &mut old);
        let done = f(hdc);
        SetViewportOrgEx(hdc, old[0], old[1], core::ptr::null_mut());
        done
    }
}

/// DrawState, for strings of the kind `ansi` says.
///
/// # Safety
/// `lp` and `wp` are what the image's kind in `flags` takes.
unsafe fn state(hdc: usize, brush: usize, f: Option<DrawProc>, lp: isize, wp: usize, p: &Place, ansi: bool) -> i32 {
    const DT_NOPREFIX: u32 = 0x800;
    const DT_SINGLELINE: u32 = 0x20;
    const DT_HIDEPREFIX: u32 = 0x10_0000;
    const DT_NOCLIP: u32 = 0x100;
    let image = match p.flags & 0xF {
        DST_COMPLEX => match f {
            Some(f) => Image::Own(f, lp, wp),
            None => return 0,
        },
        kind @ (DST_TEXT | DST_PREFIXTEXT) => {
            if lp == 0 {
                return 0;
            }
            // SAFETY: the caller's string: `wp` characters, or terminated.
            let s = unsafe {
                match (ansi, wp) {
                    (true, 0) => to_wide(bytes_z(lp as *const u8)),
                    (true, n) => to_wide(core::slice::from_raw_parts(lp as *const u8, n)),
                    (false, 0) => wide_z(lp as *const u16).to_vec(),
                    (false, n) => core::slice::from_raw_parts(lp as *const u16, n).to_vec(),
                }
            };
            let prefix = if kind == DST_TEXT {
                DT_NOPREFIX
            } else if p.flags & DSS_HIDEPREFIX != 0 {
                DT_HIDEPREFIX
            } else {
                0
            };
            Image::Text(s, DT_SINGLELINE | DT_NOCLIP | prefix)
        }
        DST_ICON => Image::Icon(lp as usize),
        DST_BITMAP => Image::Bitmap(lp as usize),
        _ => return 0,
    };
    i32::from(draw_state(hdc, brush, &image, p))
}

/// # Safety
/// `lp` and `wp` are what the image's kind in `flags` takes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DrawStateW(hdc: usize, brush: usize, f: Option<DrawProc>, lp: isize, wp: usize, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> i32 {
    // SAFETY: forwarded.
    unsafe { state(hdc, brush, f, lp, wp, &Place { x, y, size: [cx, cy], flags }, false) }
}

/// # Safety
/// `lp` and `wp` are what the image's kind in `flags` takes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DrawStateA(hdc: usize, brush: usize, f: Option<DrawProc>, lp: isize, wp: usize, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> i32 {
    // SAFETY: forwarded.
    unsafe { state(hdc, brush, f, lp, wp, &Place { x, y, size: [cx, cy], flags }, true) }
}
