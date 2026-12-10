//! STATIC: text, icons and bitmaps, rectangles and frames, etched lines,
//! owner-drawn statics.
//!
//! Measured on Windows 11 (win/tests/c/ctlstatic.c):
//!
//! * WM_GETDLGCODE answers DLGC_STATIC; WM_NCHITTEST HTTRANSPARENT, or
//!   HTCLIENT with SS_NOTIFY. WM_SETFONT is kept by the text kinds only
//!   (images, rectangles, frames, etched lines: WM_GETFONT 0).
//! * From a dialog template, an image's resource number (0xFFFF and the
//!   number as the title) loads the image; the window text stays empty.
//! * SS_ICON and SS_BITMAP load the image the window text names from the
//!   window's module, and the window takes the image's size (not with
//!   SS_CENTERIMAGE; an image that does not load leaves the size alone).
//!   STM_SETICON and STM_SETIMAGE (of the control's kind) return the old
//!   image and size the window to the new one (0 by 0 for none);
//!   STM_GETICON and STM_GETIMAGE answer the image of the control's kind
//!   and null for others. WM_SETTEXT on them answers 0 and changes
//!   nothing.
//! * SS_SUNKEN, SS_ETCHEDHORZ and SS_ETCHEDVERT take WS_EX_STATICEDGE; an
//!   etched line is made 2 pixels thick (and 2 shorter).
//! * SS_NOTIFY: STN_CLICKED on WM_LBUTTONDOWN, STN_DBLCLK on
//!   WM_LBUTTONDBLCLK, STN_ENABLE and STN_DISABLE after WM_ENABLE.
//! * Each paint asks the parent WM_CTLCOLORSTATIC; an owner-drawn static
//!   then sends WM_DRAWITEM (ODT_STATIC, ODA_DRAWENTIRE, ODS_DISABLED). A
//!   new text and WM_ENABLE paint at once.

use super::draw::{self, Canvas};
use super::*;

const STM_SETICON: u32 = 0x0170;
const STM_GETICON: u32 = 0x0171;
const STM_SETIMAGE: u32 = 0x0172;
const STM_GETIMAGE: u32 = 0x0173;

const SS_LEFT: u32 = 0;
const SS_CENTER: u32 = 1;
const SS_RIGHT: u32 = 2;
const SS_ICON: u32 = 3;
const SS_BLACKRECT: u32 = 4;
const SS_GRAYRECT: u32 = 5;
const SS_WHITERECT: u32 = 6;
const SS_BLACKFRAME: u32 = 7;
const SS_GRAYFRAME: u32 = 8;
const SS_WHITEFRAME: u32 = 9;
const SS_SIMPLE: u32 = 0xB;
const SS_LEFTNOWORDWRAP: u32 = 0xC;
const SS_OWNERDRAW: u32 = 0xD;
const SS_BITMAP: u32 = 0xE;
const SS_ENHMETAFILE: u32 = 0xF;
const SS_ETCHEDHORZ: u32 = 0x10;
const SS_ETCHEDVERT: u32 = 0x11;
const SS_ETCHEDFRAME: u32 = 0x12;
const SS_TYPEMASK: u32 = 0x1F;
const SS_NOPREFIX: u32 = 0x80;
const SS_NOTIFY: u32 = 0x100;
const SS_CENTERIMAGE: u32 = 0x200;
const SS_REALSIZEIMAGE: u32 = 0x800;
const SS_SUNKEN: u32 = 0x1000;
const SS_EDITCONTROL: u32 = 0x2000;
const SS_ELLIPSISMASK: u32 = 0xC000;
const SS_ENDELLIPSIS: u32 = 0x4000;
const SS_PATHELLIPSIS: u32 = 0x8000;

const STN_CLICKED: u32 = 0;
const STN_DBLCLK: u32 = 1;
const STN_ENABLE: u32 = 2;
const STN_DISABLE: u32 = 3;

const IMAGE_BITMAP: usize = 0;
const IMAGE_ICON: usize = 1;
const IMAGE_CURSOR: usize = 2;
const IMAGE_ENHMETAFILE: usize = 3;

const WS_EX_STATICEDGE: u32 = 0x0002_0000;
const HTTRANSPARENT: isize = -1;
const HTCLIENT: isize = 1;
const ODT_STATIC: u32 = 5;
const ODA_DRAWENTIRE: u32 = 1;
const ODS_DISABLED: u32 = 4;

struct Static {
    font: usize,
    image: usize,
}

fn st(h: usize) -> Option<&'static mut Static> {
    state::<Static>(h)
}

fn kind(style: u32) -> u32 {
    style & SS_TYPEMASK
}

/// Whether `ty` (IMAGE_*) is the kind of image the control shows.
fn takes(style: u32, ty: usize) -> bool {
    match kind(style) {
        SS_ICON => ty == IMAGE_ICON || ty == IMAGE_CURSOR,
        SS_BITMAP => ty == IMAGE_BITMAP,
        SS_ENHMETAFILE => ty == IMAGE_ENHMETAFILE,
        _ => false,
    }
}

/// The size of an image of the control's kind.
fn image_size(style: u32, image: usize) -> Option<(i32, i32)> {
    if image == 0 {
        return Some((0, 0));
    }
    match kind(style) {
        SS_ICON => crate::icon::get(image).map(|i| (i.w, i.h)),
        SS_BITMAP => {
            let mut bm = [0i32; 8];
            // SAFETY: a BITMAP's room.
            let n = unsafe { draw::GetObjectW(image, 32, bm.as_mut_ptr() as *mut u8) };
            (n != 0).then_some((bm[1], bm[2].abs()))
        }
        _ => None,
    }
}

/// Sizes the window to its image (not with SS_CENTERIMAGE).
fn fit_image(h: usize) {
    let style = style(h);
    if style & SS_CENTERIMAGE != 0 {
        return;
    }
    let Some(s) = st(h) else { return };
    let Some((w, ht)) = image_size(style, s.image) else { return };
    // The frame (a static edge) goes round the image.
    let (fw, fh) = opos_winabi::frame::size(style, ex_style(h), false);
    use crate::window::{SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER};
    let (w, ht) = if w == 0 && ht == 0 { (0, 0) } else { (w + 2 * fw, ht + fw + fh) };
    crate::window::set_pos(h, 0, 0, 0, w, ht, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
}

/// The resource number a CREATESTRUCT's name gives, as a dialog template
/// passes one (0xFFFF and the number; 0xFF and it in an ANSI name).
///
/// # Safety
/// `lp` is null or a CREATESTRUCT whose name is null, an atom or a
/// terminated string of the kind `ansi` says.
unsafe fn ordinal_name(lp: isize, ansi: bool) -> Option<u16> {
    if lp == 0 {
        return None;
    }
    // SAFETY: as documented.
    unsafe {
        let name = (lp as *const crate::window::CreateStruct).read().name;
        if name < 0x10000 {
            return None;
        }
        if ansi {
            let p = name as *const u8;
            (p.read() == 0xFF).then(|| u16::from_le_bytes([p.add(1).read(), p.add(2).read()]))
        } else {
            let p = name as *const u16;
            (p.read_unaligned() == 0xFFFF).then(|| p.add(1).read_unaligned())
        }
    }
}

/// Loads the image the window's text names (SS_ICON, SS_BITMAP), or the
/// one a template's resource number names.
fn load_image(h: usize, ordinal: Option<u16>) {
    let style = style(h);
    let mut name = window_text(h);
    if name.is_empty() && ordinal.is_none() {
        return;
    }
    name.push(0);
    let key = ordinal.map_or(name.as_ptr(), |n| usize::from(n) as *const u16);
    let module = crate::window::GetWindowLongPtrW(h, -6);
    // (A failed load leaves the last error as it was.)
    // SAFETY: a plain call.
    let saved = unsafe { crate::sys::GetLastError() };
    // SAFETY: a terminated name, or a number.
    let image = unsafe {
        match kind(style) {
            SS_ICON => crate::icon::LoadIconW(module, key),
            SS_BITMAP => crate::icon::LoadBitmapW(module, key),
            _ => 0,
        }
    };
    crate::sys::set_error(saved);
    if image != 0 {
        if let Some(s) = st(h) {
            s.image = image;
        }
        fit_image(h);
    }
}

/// The static's procedure.
///
/// # Safety
/// The message's pointers are valid.
pub unsafe fn proc_(h: usize, msg: u32, wp: usize, lp: isize, ansi: bool) -> isize {
    if msg == WM_NCCREATE {
        if !attach(h, Static { font: 0, image: 0 }) {
            return 0;
        }
        let style = style(h);
        if style & SS_SUNKEN != 0 || matches!(kind(style), SS_ETCHEDHORZ | SS_ETCHEDVERT) {
            crate::window::set_ex_style_quietly(h, ex_style(h) | WS_EX_STATICEDGE);
        }
        // A resource number is not the window's text.
        // SAFETY: the message's CREATESTRUCT.
        if unsafe { ordinal_name(lp, ansi) }.is_some() {
            // SAFETY: as above; a copy without the name.
            let mut cs = unsafe { (lp as *const crate::window::CreateStruct).read() };
            cs.name = 0;
            // SAFETY: forwarded with the copy.
            return unsafe { crate::window::def_proc(h, msg, wp, &mut cs as *mut _ as isize, ansi) };
        }
        // SAFETY: forwarded.
        return unsafe { crate::window::def_proc(h, msg, wp, lp, ansi) };
    }
    let Some(s) = st(h) else {
        // SAFETY: forwarded.
        return unsafe { crate::window::def_proc(h, msg, wp, lp, ansi) };
    };
    let style = style(h);
    match msg {
        WM_CREATE => {
            match kind(style) {
                // SAFETY: the message's CREATESTRUCT.
                SS_ICON | SS_BITMAP => load_image(h, unsafe { ordinal_name(lp, ansi) }),
                SS_ETCHEDHORZ | SS_ETCHEDVERT => {
                    if let Some(i) = info(h) {
                        let (w, ht) = (i.window[2] - i.window[0], i.window[3] - i.window[1]);
                        let (w, ht) = if kind(style) == SS_ETCHEDHORZ { (w - 2, 2) } else { (2, ht - 2) };
                        use crate::window::{SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER};
                        crate::window::set_pos(h, 0, 0, 0, w, ht, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
                    }
                }
                _ => {}
            }
            0
        }
        WM_NCDESTROY => {
            detach::<Static>(h);
            // SAFETY: forwarded.
            unsafe { crate::window::def_proc(h, msg, wp, lp, ansi) }
        }
        WM_GETDLGCODE => DLGC_STATIC,
        WM_NCHITTEST => {
            if style & SS_NOTIFY != 0 {
                HTCLIENT
            } else {
                HTTRANSPARENT
            }
        }
        WM_ERASEBKGND => 1,
        0x0085 if matches!(kind(style), SS_ETCHEDHORZ | SS_ETCHEDVERT) => {
            // WM_NCPAINT: an etched line is all frame, and still asks its
            // parent for the colours (measured).
            // SAFETY: forwarded.
            let r = unsafe { crate::window::def_proc(h, msg, wp, lp, ansi) };
            let hdc = crate::paint::GetWindowDC(h);
            if hdc != 0 {
                ctlcolor(h, hdc, WM_CTLCOLORSTATIC);
                crate::paint::ReleaseDC(h, hdc);
            }
            r
        }
        WM_PAINT | WM_PRINTCLIENT => {
            if msg == WM_PRINTCLIENT {
                paint(h, wp);
            } else {
                let mut ps = [0u8; 72];
                // SAFETY: a PAINTSTRUCT's room.
                let hdc = unsafe { crate::paint::BeginPaint(h, ps.as_mut_ptr() as *mut _) };
                if hdc != 0 {
                    paint(h, hdc);
                }
                // SAFETY: the structure BeginPaint filled.
                unsafe { crate::paint::EndPaint(h, ps.as_ptr() as *const _) };
            }
            0
        }
        WM_SETTEXT => {
            if matches!(kind(style), SS_ICON | SS_BITMAP | SS_ENHMETAFILE) {
                return 0;
            }
            // SAFETY: forwarded.
            let r = unsafe { crate::window::def_proc(h, msg, wp, lp, ansi) };
            paint_now(h);
            r
        }
        WM_ENABLE => {
            paint_now(h);
            if style & SS_NOTIFY != 0 {
                notify(h, if wp != 0 { STN_ENABLE } else { STN_DISABLE });
            }
            0
        }
        WM_SETFONT => {
            // Images, rectangles, frames and etched lines keep no font
            // (measured: WM_GETFONT 0).
            if !matches!(kind(style), 3..=9 | 0xE..=0x12) {
                s.font = wp;
                if lp != 0 {
                    paint_now(h);
                }
            }
            0
        }
        WM_GETFONT => s.font as isize,
        WM_LBUTTONDOWN => {
            if style & SS_NOTIFY != 0 {
                notify(h, STN_CLICKED);
            }
            0
        }
        WM_LBUTTONDBLCLK => {
            if style & SS_NOTIFY != 0 {
                notify(h, STN_DBLCLK);
            }
            0
        }
        STM_GETICON => {
            if kind(style) == SS_ICON {
                s.image as isize
            } else {
                0
            }
        }
        STM_GETIMAGE => {
            if takes(style, wp) {
                s.image as isize
            } else {
                0
            }
        }
        STM_SETICON | STM_SETIMAGE => {
            let (ty, image) = if msg == STM_SETICON { (IMAGE_ICON, wp) } else { (wp, lp as usize) };
            if !takes(style, ty) {
                return 0;
            }
            let old = s.image;
            s.image = image;
            fit_image(h);
            invalidate(h, true);
            old as isize
        }
        // SAFETY: forwarded.
        _ => unsafe { crate::window::def_proc(h, msg, wp, lp, ansi) },
    }
}

fn paint_now(h: usize) {
    if !visible(h) {
        return;
    }
    let hdc = crate::paint::GetDC(h);
    if hdc != 0 {
        paint(h, hdc);
        crate::paint::ReleaseDC(h, hdc);
    }
}

#[repr(C)]
struct DrawItem {
    ctl_type: u32,
    ctl_id: u32,
    item_id: u32,
    action: u32,
    state: u32,
    hwnd: usize,
    hdc: usize,
    rect: [i32; 4],
    data: usize,
}

fn paint(h: usize, hdc: usize) {
    let Some(s) = st(h) else { return };
    let (font, image) = (s.font, s.image);
    let style = style(h);
    let (w, ht) = client_size(h);
    let disabled = style & WS_DISABLED != 0;
    if kind(style) == SS_OWNERDRAW {
        ctlcolor(h, hdc, WM_CTLCOLORSTATIC);
        let d = DrawItem {
            ctl_type: ODT_STATIC,
            ctl_id: id(h),
            item_id: 0,
            action: ODA_DRAWENTIRE,
            state: if disabled { ODS_DISABLED } else { 0 },
            hwnd: h,
            hdc,
            rect: [0, 0, w, ht],
            data: 0,
        };
        send(parent(h), WM_DRAWITEM, id(h) as usize, &d as *const DrawItem as isize);
        return;
    }
    if w <= 0 || ht <= 0 {
        return;
    }
    let Some(mut c) = Canvas::new(w, ht) else { return };
    let brush = ctlcolor(h, c.dc, WM_CTLCOLORSTATIC);
    c.brush([0, 0, w, ht], brush);
    let r = [0, 0, w, ht];
    let sys = |i: i32| draw::rgb(crate::paint::GetSysColor(i));
    match kind(style) {
        SS_ICON => {
            if image != 0 {
                let (iw, ih) = crate::icon::get(image).map_or((w, ht), |i| (i.w, i.h));
                let (x, y, dw, dh) = if style & SS_CENTERIMAGE != 0 || style & SS_REALSIZEIMAGE != 0 {
                    ((w - iw) / 2, (ht - ih) / 2, iw, ih)
                } else {
                    (0, 0, w, ht)
                };
                crate::icon::DrawIconEx(c.dc, x, y, image, dw, dh, 0, 0, 3);
            }
        }
        SS_BITMAP => {
            if let Some((bw, bh)) = image_size(style, image).filter(|_| image != 0) {
                let (x, y) = if style & SS_CENTERIMAGE != 0 { ((w - bw) / 2, (ht - bh) / 2) } else { (0, 0) };
                // SAFETY: a memory DC for the bitmap, freed after.
                unsafe {
                    let src = draw::CreateCompatibleDC(c.dc);
                    let old = draw::SelectObject(src, image);
                    draw::BitBlt(c.dc, x, y, bw, bh, src, 0, 0, draw::SRCCOPY);
                    draw::SelectObject(src, old);
                    draw::DeleteDC(src);
                }
            }
        }
        // COLOR_3DDKSHADOW, COLOR_3DSHADOW and COLOR_3DHILIGHT, as
        // Windows draws them.
        SS_BLACKRECT => c.fill(r, sys(21)),
        SS_GRAYRECT => c.fill(r, sys(16)),
        SS_WHITERECT => c.fill(r, sys(20)),
        SS_BLACKFRAME | SS_GRAYFRAME | SS_WHITEFRAME => {
            let col = sys(match kind(style) {
                SS_BLACKFRAME => 21,
                SS_GRAYFRAME => 16,
                _ => 20,
            });
            c.frame(r, col);
        }
        SS_ETCHEDHORZ | SS_ETCHEDVERT => {}
        SS_ETCHEDFRAME => {
            c.frame(r, sys(16));
            c.frame([1, 1, w, ht], sys(20));
            c.frame([0, 0, w - 1, ht - 1], sys(16));
        }
        SS_LEFT | SS_CENTER | SS_RIGHT | SS_SIMPLE | SS_LEFTNOWORDWRAP => {
            let text = window_text(h);
            let mut flags = draw::DT_EXPANDTABS;
            flags |= match kind(style) {
                SS_CENTER => draw::DT_CENTER | draw::DT_WORDBREAK,
                SS_RIGHT => draw::DT_RIGHT | draw::DT_WORDBREAK,
                SS_LEFT => draw::DT_WORDBREAK,
                _ => draw::DT_SINGLELINE,
            };
            if style & SS_NOPREFIX != 0 {
                flags |= draw::DT_NOPREFIX;
            }
            if style & SS_CENTERIMAGE != 0 {
                flags = (flags & !draw::DT_WORDBREAK) | draw::DT_SINGLELINE | draw::DT_VCENTER;
            }
            flags |= match style & SS_ELLIPSISMASK {
                SS_ENDELLIPSIS => draw::DT_END_ELLIPSIS,
                SS_PATHELLIPSIS => draw::DT_PATH_ELLIPSIS,
                0 => 0,
                _ => draw::DT_WORD_ELLIPSIS,
            };
            if style & SS_EDITCONTROL != 0 {
                flags |= draw::DT_EDITCONTROL;
            }
            // SAFETY: our canvas's DC.
            let color = if disabled { draw::cref(draw::DISABLED_TEXT) } else { unsafe { draw::GetTextColor(c.dc) } };
            c.text(draw::font_or_system(font), color, r, &text, flags);
        }
        _ => {}
    }
    c.blit(hdc, 0, 0);
}
