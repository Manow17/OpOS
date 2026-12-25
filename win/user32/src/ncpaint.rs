//! What DefWindowProc draws of a window outside its client area.
//!
//! A top-level window's frame and caption are the compositor's
//! (desktop/compositor/src/theme.rs): it shows the window's surface only
//! inside the frame (from the frame's inner edge and the client area,
//! whichever reaches further out). So of a top-level window only what lies
//! between the frame and the client area is drawn on its surface: the room
//! WM_NCCALCSIZE left there in the button-face colour, and a client edge
//! (WS_EX_CLIENTEDGE) as a sunken 3-D edge. A child window's frame is drawn
//! here, and so is a top-level one's that is printed ([`crate::print`]): a
//! border without a caption is a one-pixel outline in the window-frame
//! colour (a control's), the rest of the frame is the theme's frame colour,
//! and a caption is the theme's caption bar with the window's text (no
//! caption buttons are drawn, though they are hit-tested), in the apps' mode
//! (light or dark) as the compositor draws top-level windows' frames.

use crate::paint::*;
use crate::sys::*;
use crate::window;
use opos_gdi::region::Op;
use opos_gdi::{Rect, Rgn};
use opos_winabi::frame;
use opos_winabi::user as abi;

const WS_CAPTION: u32 = 0x00C0_0000;
const WS_EX_CLIENTEDGE: u32 = 0x200;
const COLOR_BTNFACE: u32 = 15;
const COLOR_BTNSHADOW: u32 = 16;
const COLOR_BTNHIGHLIGHT: u32 = 20;
const COLOR_3DDKSHADOW: u32 = 21;
const COLOR_3DLIGHT: u32 = 22;
const COLOR_WINDOWFRAME: u32 = 6;
const DT_SINGLELINE: u32 = 0x20;
const DT_VCENTER: u32 = 0x4;
const DT_NOPREFIX: u32 = 0x800;
const TRANSPARENT: i32 = 1;

#[link(name = "gdi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn SetTextColor(hdc: usize, color: u32) -> u32;
    fn SetBkMode(hdc: usize, mode: i32) -> i32;
}

/// A theme colour (premultiplied-free `0xAARRGGBB`) over an opaque one,
/// as a COLORREF.
fn colorref(argb: u32, under: u32) -> u32 {
    let a = argb >> 24;
    let ch = |i: u32| (((argb >> i) & 0xFF) * a + ((under >> i) & 0xFF) * (255 - a) + 127) / 255;
    ch(16) | (ch(8) << 8) | (ch(0) << 16)
}

/// Whether `hwnd` is a child window whose frame DefWindowProc draws in
/// the theme's colours (a caption, or a border wider than a control's):
/// what a change of the light or dark mode draws again.
pub fn theme_framed(hwnd: usize) -> bool {
    let Some(i) = query(hwnd) else { return false };
    let (b, _) = frame::size(i.style, i.ex_style, window::legacy());
    i.style & window::WS_CHILD != 0 && (i.style & WS_CAPTION == WS_CAPTION || b > 1)
}

/// The client area, and what lies inside the frame, from the window's
/// corner.
fn inside(i: &abi::WindowInfo) -> (Rect, Rect) {
    let (w, c) = (i.window, i.client);
    let client = Rect::new(c[0] - w[0], c[1] - w[1], c[2] - w[0], c[3] - w[1]);
    let (b, top) = frame::size(i.style, i.ex_style, window::legacy());
    let inner = Rect::new(b.min(client.left), top.min(client.top), (w[2] - w[0] - b).max(client.right), (w[3] - w[1] - b).max(client.bottom));
    (client, inner)
}

/// DefWindowProc's WM_NCPAINT (`rgn` is 1, all, or a region in screen
/// coordinates).
pub fn def_nc_paint(hwnd: usize, rgn: usize) {
    let Some(i) = query(hwnd) else { return };
    let child = i.style & window::WS_CHILD != 0;
    let (client, inner) = inside(&i);
    if i.client == i.window || (!child && inner == client) {
        return;
    }
    let clip = if rgn > 1 { region_of(rgn) } else { None };
    let hdc = match &clip {
        Some(r) => get_dc(hwnd, Some(r), DCX_WINDOW | DCX_CACHE | DCX_INTERSECTRGN | DCX_SYSTEM),
        None => get_dc(hwnd, None, DCX_WINDOW | DCX_CACHE | DCX_SYSTEM),
    };
    if hdc == 0 {
        return;
    }
    draw(hwnd, hdc, &i, child);
    release_dc(hwnd, hdc);
}

/// Draws all of the window's frame at a DC's origin.
pub fn print_frame(hwnd: usize, hdc: usize) {
    if let Some(i) = query(hwnd).filter(|i| i.client != i.window) {
        draw(hwnd, hdc, &i, true);
    }
}

/// Draws the window outside its client area into a DC that starts at its
/// corner: the frame too (`whole`), or only what is inside it.
fn draw(hwnd: usize, hdc: usize, i: &abi::WindowInfo, whole: bool) {
    let t = abi::apps_palette(crate::shell::desktop());
    let (style, ex) = (i.style, i.ex_style);
    let (ww, wh) = (i.window[2] - i.window[0], i.window[3] - i.window[1]);
    let (client, inner) = inside(i);
    let (b, _) = frame::size(style, ex, window::legacy());
    let fill = |r: &Rect, brush: usize| {
        if r.right > r.left && r.bottom > r.top {
            // SAFETY: a valid RECT.
            unsafe { OpGdiFillRect(hdc, r, brush, PATCOPY) };
        }
    };
    let fill_color = |r: &Rect, color: u32| {
        // SAFETY: a plain call.
        let brush = unsafe { CreateSolidBrush(color) };
        fill(r, brush);
        // SAFETY: the brush made above.
        unsafe { DeleteObject(brush) };
    };
    let all = Rgn::rect(Rect::new(0, 0, ww, wh));
    let caption = style & WS_CAPTION == WS_CAPTION;
    if whole && (b > 0 || caption) {
        let active = frame_active(hwnd);
        let frame_c = colorref(if active { t.frame_active } else { t.frame_inactive } | 0xFF00_0000, 0);
        let outer = Rgn::combine(&all, &Rgn::rect(inner), Op::Diff);
        if b == 1 && !caption {
            // A control's border.
            for r in outer.rects() {
                fill(&r, sys_brush(COLOR_WINDOWFRAME));
            }
        } else {
            for r in outer.rects() {
                fill_color(&r, frame_c);
            }
            let rim = colorref(if active { t.border_active } else { t.border_inactive }, frame_c.swap_bytes() >> 8);
            for r in [Rect::new(0, 0, ww, 1), Rect::new(0, wh - 1, ww, wh), Rect::new(0, 0, 1, wh), Rect::new(ww - 1, 0, ww, wh)] {
                fill_color(&r, rim);
            }
        }
        if caption && inner.top > b {
            let bar = Rect::new(b, b, ww - b, inner.top);
            let under = frame_c.swap_bytes() >> 8;
            fill_color(&bar, colorref(if active { t.caption_active } else { t.caption_inactive }, under));
            let mut text = [0u16; 256];
            let mut len = 0usize;
            // SAFETY: a buffer of 256 units and an out length.
            unsafe { NtUserWindowText(hwnd, 0, text.as_mut_ptr() as usize, text.len(), (&raw mut len) as usize) };
            let mut tr = Rect::new(bar.left + 8, bar.top, bar.right - 8, bar.bottom);
            // SAFETY: our DC; the text and rectangle are valid.
            unsafe {
                SetTextColor(hdc, colorref(if active { t.text_active } else { t.text_inactive }, 0));
                SetBkMode(hdc, TRANSPARENT);
                crate::text::DrawTextW(hdc, text.as_ptr(), len.min(256) as i32, (&raw mut tr).cast(), DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX);
            }
        }
    }
    // Between the frame and the client area.
    let between = Rgn::combine(&Rgn::rect(inner), &Rgn::rect(client), Op::Diff);
    for r in between.rects() {
        fill(&r, sys_brush(COLOR_BTNFACE));
    }
    if ex & WS_EX_CLIENTEDGE != 0 {
        // Around the client area and its scroll bars (what is inside the
        // frame, of which the edge is the innermost part).
        let e = Rect::new(inner.left - frame::CX_EDGE, inner.top - frame::CX_EDGE, inner.right + frame::CX_EDGE, inner.bottom + frame::CX_EDGE);
        let edge = |r: Rect, tl: u32, br: u32| {
            fill(&Rect::new(r.left, r.top, r.right - 1, r.top + 1), sys_brush(tl));
            fill(&Rect::new(r.left, r.top, r.left + 1, r.bottom - 1), sys_brush(tl));
            fill(&Rect::new(r.left, r.bottom - 1, r.right, r.bottom), sys_brush(br));
            fill(&Rect::new(r.right - 1, r.top, r.right, r.bottom), sys_brush(br));
        };
        edge(e, COLOR_BTNSHADOW, COLOR_BTNHIGHLIGHT);
        edge(Rect::new(e.left + 1, e.top + 1, e.right - 1, e.bottom - 1), COLOR_3DDKSHADOW, COLOR_3DLIGHT);
    }
    crate::controls::scrollbar::nc_paint(hwnd, hdc);
    if style & window::WS_CHILD == 0 {
        crate::menu::bar::paint(hwnd, hdc);
    }
}
