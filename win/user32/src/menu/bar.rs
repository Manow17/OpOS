//! Window menus: the menu bar (GetMenu, SetMenu, DrawMenuBar,
//! GetMenuBarInfo, GetMenuItemRect, MenuItemFromPoint), how it is laid
//! out in the non-client area and drawn, and the system menu
//! (GetSystemMenu).
//!
//! A top-level window's menu is its id (GWLP_ID). DefWindowProc's
//! WM_NCCALCSIZE lays the bar out, sending WM_MEASUREITEM for owner-drawn
//! items not measured yet, and takes it off the top of the client area;
//! its WM_NCPAINT draws it (WM_DRAWITEM for owner-drawn items, with the
//! window DC and window coordinates). Measured on Windows 11
//! (win/tests/c/menudata.c), at 96 DPI:
//!
//! * The bar starts below the caption at the client area's left and is
//!   as wide as the inside of the frame; its rows are 19 pixels high and
//!   a line of 1 pixel follows it (SM_CYMENU is 20); a bar with no items
//!   takes no room at all.
//! * An item is its content's width + 14 wide (an owner-drawn one, the
//!   width WM_MEASUREITEM gave; its height is ignored). An item goes to
//!   the next row when it does not start a row and would end past the
//!   bar's width less 7; MF_RIGHTJUSTIFY puts it and the items after it
//!   against the right end of their row.
//! * SetMenu and DrawMenuBar change the frame (SetWindowPos with
//!   SWP_FRAMECHANGED): WM_NCCALCSIZE (with WM_MEASUREITEM), WM_NCPAINT
//!   (WM_DRAWITEM, state ODS_NOACCEL, and ODS_INACTIVE while the window
//!   is not active), WM_ERASEBKGND. DestroyWindow destroys the window's
//!   menu. SetMenu of a child window fails (ERROR_CHILD_WINDOW_MENU), as
//!   GetMenu of one gives its id.
//! * The system menu is the window's own copy of Restore, Move, Size,
//!   Minimize, Maximize, a separator and Close (without the last two for
//!   a class with CS_NOCLOSE), all enabled until it is shown, when the
//!   window's state decides; GetSystemMenu(TRUE) destroys the copy.
//!
//! OpOS draws the bar and its items with its own light theme (the
//! controls' colours): a flat bar, items highlighted with rounded
//! rectangles.

use super::*;
use crate::controls::draw::{self, Canvas};
use crate::window::{self, send};
use alloc::vec;

pub const WM_MEASUREITEM: u32 = 0x002C;
pub const WM_DRAWITEM: u32 = 0x002B;
const ODT_MENU: u32 = 1;
pub const ODA_DRAWENTIRE: u32 = 1;
pub const ODA_SELECT: u32 = 2;
pub const ODS_SELECTED: u32 = 0x1;
pub const ODS_GRAYED: u32 = 0x2;
pub const ODS_DISABLED: u32 = 0x4;
pub const ODS_CHECKED: u32 = 0x8;
pub const ODS_INACTIVE: u32 = 0x80;
pub const ODS_NOACCEL: u32 = 0x100;

const ERROR_CHILD_WINDOW_MENU: u32 = 1436;
const WS_SYSMENU: u32 = 0x0008_0000;
const WS_EX_CLIENTEDGE: u32 = 0x200;

/// A bar's row, and the line under the bar.
pub const ROW: i32 = 19;
/// What an item adds to its content's width.
pub const PAD: i32 = 14;

// ----------------------------------------------------------- fonts ----

#[link(name = "gdi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateFontIndirectW(lf: *const crate::dialog::LogFont) -> usize;
}

static FONTS: [core::sync::atomic::AtomicUsize; 2] = [const { core::sync::atomic::AtomicUsize::new(0) }; 2];

/// The menu font (the non-client font, Segoe UI at 9 points), or its bold
/// form (default items).
pub fn font(bold: bool) -> usize {
    use core::sync::atomic::Ordering;
    let slot = &FONTS[usize::from(bold)];
    let f = slot.load(Ordering::Acquire);
    if f != 0 {
        return f;
    }
    let mut lf = [0u8; 92];
    lf[0..4].copy_from_slice(&(-12i32).to_le_bytes());
    lf[16..20].copy_from_slice(&(if bold { 700i32 } else { 400 }).to_le_bytes());
    lf[23] = 1;
    for (i, c) in "Segoe UI".encode_utf16().enumerate() {
        lf[28 + 2 * i..30 + 2 * i].copy_from_slice(&c.to_le_bytes());
    }
    // SAFETY: a valid LOGFONTW.
    let f = unsafe { CreateFontIndirectW(lf.as_ptr().cast()) };
    match slot.compare_exchange(0, f, Ordering::AcqRel, Ordering::Acquire) {
        Ok(_) => f,
        Err(other) => {
            // SAFETY: the font made above, unused.
            unsafe { crate::paint::DeleteObject(f) };
            other
        }
    }
}

/// `s` without its '&' prefixes ("&&" is one '&').
pub fn strip(s: &[u16]) -> Vec<u16> {
    let mut v = Vec::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        if s[i] == u16::from(b'&') && i + 1 < s.len() {
            i += 1;
        }
        v.push(s[i]);
        i += 1;
    }
    v
}

/// The width of a label as it is drawn (prefixes dropped).
pub fn text_width(m: &draw::Measure, s: &[u16]) -> i32 {
    if s.is_empty() { 0 } else { m.width(&strip(s)) }
}

// ------------------------------------------------- owner-drawn items ----

/// MEASUREITEMSTRUCT.
#[repr(C)]
#[derive(Default)]
struct MeasureItem {
    ty: u32,
    ctl: u32,
    id: u32,
    width: u32,
    height: u32,
    data: usize,
}

/// DRAWITEMSTRUCT.
#[repr(C)]
struct DrawItem {
    ty: u32,
    ctl: u32,
    id: u32,
    action: u32,
    state: u32,
    item: usize,
    hdc: usize,
    rect: [i32; 4],
    data: usize,
}

/// Sends WM_MEASUREITEM for an owner-drawn item: (width, height).
pub fn measure(owner: usize, it: &Item) -> (i32, i32) {
    let mut mi = MeasureItem { ty: ODT_MENU, id: it.id, height: 16, data: it.data, ..Default::default() };
    send(owner, WM_MEASUREITEM, 0, &mut mi as *mut _ as isize, false);
    (mi.width as i32, mi.height as i32)
}

/// Sends WM_DRAWITEM for an owner-drawn item of menu `menu`.
pub fn draw_item(owner: usize, menu: usize, it: &Item, hdc: usize, rect: [i32; 4], action: u32, state: u32) {
    let mut di = DrawItem { ty: ODT_MENU, ctl: 0, id: it.id, action, state, item: menu, hdc, rect, data: it.data };
    send(owner, WM_DRAWITEM, 0, &mut di as *mut _ as isize, false);
}

/// The ODS_* state of an item.
pub fn od_state(it: &Item) -> u32 {
    let mut s = ODS_NOACCEL;
    if it.state & MF_HILITE != 0 {
        s |= ODS_SELECTED;
    }
    if it.state & MF_GRAYED != 0 {
        s |= ODS_GRAYED;
    }
    if it.state & MF_DISABLED != 0 {
        s |= ODS_DISABLED;
    }
    if it.state & MF_CHECKED != 0 {
        s |= ODS_CHECKED;
    }
    s
}

// ------------------------------------------------------------ bars ----

/// The window's menu bar: the menu, if the window is a top-level one
/// with one.
pub fn bar_of(hwnd: usize) -> Option<usize> {
    let i = query(hwnd)?;
    if i.style & window::WS_CHILD != 0 {
        return None;
    }
    let m = i.id as usize;
    (m != 0 && valid(m)).then_some(m)
}

/// The bar's place in a window of these styles: (left, top) inside the
/// window rectangle (the frame without a client edge).
fn origin(style: u32, ex: u32) -> (i32, i32) {
    window::frame(style, ex & !WS_EX_CLIENTEDGE)
}

/// Lays out `menu` as the bar of `hwnd`, `width` pixels wide with its
/// top-left at `(x, y)` of the window: its height (rows of 19, or 0
/// without items). Owner-drawn items not measured yet are measured.
pub fn layout(hwnd: usize, menu: usize, x: i32, y: i32, width: i32) -> i32 {
    let Some(mut items) = items(menu) else { return 0 };
    for it in items.iter_mut() {
        if it.ty & MFT_OWNERDRAW != 0 && it.measured.is_none() {
            it.measured = Some(measure(hwnd, it));
        }
    }
    let m = draw::Measure::new(font(false));
    let mb = draw::Measure::new(font(true));
    let widths: Vec<i32> = items
        .iter()
        .map(|it| {
            if let Some((w, _)) = it.measured.filter(|_| it.ty & MFT_OWNERDRAW != 0) {
                w + PAD
            } else if it.ty & MFT_BITMAP != 0 || (it.bmp != 0 && it.text.as_ref().is_none_or(|t| t.is_empty())) {
                window::CX_MENUSIZE + 7
            } else if it.separator() {
                6
            } else {
                let (l, _) = it.label();
                text_width(if it.state & MFS_DEFAULT != 0 { &mb } else { &m }, l) + PAD
            }
        })
        .collect();
    let (mut cx, mut row) = (0, 0);
    let mut row_start = 0;
    let mut rows: Vec<(usize, usize)> = Vec::new();
    for (i, it) in items.iter_mut().enumerate() {
        let w = widths[i];
        let breaks = it.ty & (MF_MENUBREAK | MF_MENUBARBREAK) != 0;
        if cx > 0 && (breaks || cx + w > width - 7) {
            rows.push((row_start, i));
            row_start = i;
            row += 1;
            cx = 0;
        }
        it.rect = [x + cx, y + row * ROW, x + cx + w, y + (row + 1) * ROW];
        cx += w;
    }
    if !items.is_empty() {
        rows.push((row_start, items.len()));
    }
    // Right-justified items and those after them, against the right end.
    for &(a, b) in &rows {
        if let Some(j) = (a..b).find(|&k| items[k].ty & MF_RIGHTJUSTIFY != 0) {
            let end = items[b - 1].rect[2];
            let shift = (x + width - end).max(0);
            for it in &mut items[j..b] {
                it.rect[0] += shift;
                it.rect[2] += shift;
            }
        }
    }
    let height = if items.is_empty() { 0 } else { (row + 1) * ROW };
    with(|t| {
        if let Some(mm) = t.get_mut(menu) {
            for (dst, src) in mm.items.iter_mut().zip(&items) {
                dst.rect = src.rect;
                dst.measured = src.measured;
            }
            mm.size = (width, height);
            mm.laid = true;
            mm.hwnd = hwnd;
        }
    });
    height
}

/// DefWindowProc's WM_NCCALCSIZE for a window with a menu bar: `r` is the
/// proposed window rectangle, `c` the client area worked out without the
/// bar, which loses the bar's height and its line.
pub fn nc_calc(hwnd: usize, r: [i32; 4], c: &mut [i32; 4]) {
    let Some(menu) = bar_of(hwnd) else { return };
    let Some(i) = query(hwnd) else { return };
    if i.style & crate::minmax::WS_MINIMIZE != 0 {
        return;
    }
    let (b, top) = origin(i.style, i.ex_style);
    let width = (r[2] - r[0]) - 2 * b;
    let h = layout(hwnd, menu, b, top, width);
    if h > 0 {
        c[1] = (c[1] + h + 1).min(c[3]);
    }
}

/// The bar's rectangle in window coordinates (None without a bar; an
/// empty one for a bar without items).
pub fn bar_rect(hwnd: usize) -> Option<[i32; 4]> {
    let menu = bar_of(hwnd)?;
    let i = query(hwnd)?;
    let (b, top) = origin(i.style, i.ex_style);
    let (w, h) = with(|t| t.get(menu).map(|m| m.size))?;
    Some(if h == 0 { [0; 4] } else { [b, top, b + w, top + h] })
}

pub const BAR_BG: u32 = draw::FACE;
pub const BAR_LINE: u32 = 0xE3E6EB;
pub const HOT: u32 = 0xE6EAF0;
pub const OPEN: u32 = 0xD9DFE8;

/// Whether the menu shows keyboard cues (underlined mnemonics): while it
/// is used from the keyboard.
pub static CUES: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// Draws the bar of `hwnd` into `hdc` (a window DC): DefWindowProc's
/// WM_NCPAINT, and the menu loop when the selection moves.
pub fn paint(hwnd: usize, hdc: usize) {
    let Some(menu) = bar_of(hwnd) else { return };
    let Some(i) = query(hwnd) else { return };
    if i.style & crate::minmax::WS_MINIMIZE != 0 {
        return;
    }
    let Some(r) = bar_rect(hwnd) else { return };
    if r[2] <= r[0] {
        return;
    }
    let Some(items) = items(menu) else { return };
    let (w, h) = (r[2] - r[0], r[3] - r[1] + 1);
    let Some(mut cv) = Canvas::new(w, h) else { return };
    cv.fill([0, 0, w, h - 1], BAR_BG);
    cv.fill([0, h - 1, w, h], BAR_LINE);
    let open = super::track::open_bar_item(menu);
    let cues = CUES.load(core::sync::atomic::Ordering::Relaxed);
    for (k, it) in items.iter().enumerate() {
        if it.ty & MFT_OWNERDRAW != 0 || it.separator() {
            continue;
        }
        let ir = [it.rect[0] - r[0], it.rect[1] - r[1], it.rect[2] - r[0], it.rect[3] - r[1]];
        if it.state & MF_HILITE != 0 {
            let c = if open == Some(k) { OPEN } else { HOT };
            cv.round([ir[0] + 1, ir[1] + 2, ir[2] - 1, ir[3] - 1], 4, c);
        }
        if it.bmp != 0 && it.text.as_ref().is_none_or(|t| t.is_empty()) {
            super::track::draw_glyph(&mut cv, it.bmp, [ir[0], ir[1], ir[2], ir[3]], if it.disabled() { draw::DISABLED_TEXT } else { draw::TEXT });
            continue;
        }
        let (l, _) = it.label();
        let color = if it.disabled() { draw::DISABLED_TEXT } else { draw::TEXT };
        let f = font(it.state & MFS_DEFAULT != 0);
        let flags = draw::DT_SINGLELINE | draw::DT_VCENTER | draw::DT_CENTER | if cues { 0 } else { draw::DT_HIDEPREFIX };
        cv.text(f, draw::cref(color), [ir[0], ir[1], ir[2], ir[3]], l, flags);
    }
    cv.blit(hdc, r[0], r[1]);
    let active = crate::focus::active() == hwnd;
    for it in &items {
        if it.ty & MFT_OWNERDRAW != 0 {
            let s = od_state(it) | if active { 0 } else { ODS_INACTIVE };
            draw_item(hwnd, menu, it, hdc, it.rect, ODA_DRAWENTIRE, s);
        }
    }
}

/// Draws the bar of `hwnd` again now.
pub fn redraw(hwnd: usize) {
    if bar_of(hwnd).is_none() || !window::visible(hwnd) {
        return;
    }
    let hdc = crate::paint::get_dc(hwnd, None, crate::paint::DCX_WINDOW | crate::paint::DCX_CACHE);
    if hdc != 0 {
        paint(hwnd, hdc);
        crate::paint::release_dc(hwnd, hdc);
    }
}

/// Whether screen point (x, y) is on the bar of `hwnd` (HTMENU).
pub fn hit(hwnd: usize, x: i32, y: i32) -> bool {
    let Some(r) = bar_rect(hwnd) else { return false };
    let Some(i) = query(hwnd) else { return false };
    let (x, y) = (x - i.window[0], y - i.window[1]);
    r[2] > r[0] && x >= r[0] && x < r[2] && y >= r[1] && y < r[3] + 1
}

/// The bar item at screen point (x, y).
pub fn item_at(hwnd: usize, x: i32, y: i32) -> Option<usize> {
    let menu = bar_of(hwnd)?;
    let i = query(hwnd)?;
    let (x, y) = (x - i.window[0], y - i.window[1]);
    with(|t| t.get(menu).and_then(|m| m.items.iter().position(|it| x >= it.rect[0] && x < it.rect[2] && y >= it.rect[1] && y < it.rect[3])))
}

/// Sends what changing the frame sends (SetMenu, DrawMenuBar).
fn frame_changed(hwnd: usize) {
    use window::{SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER};
    window::set_pos(hwnd, 0, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER);
}

#[unsafe(no_mangle)]
pub extern "system" fn GetMenu(hwnd: usize) -> usize {
    query(hwnd).map_or(0, |i| i.id as usize)
}

#[unsafe(no_mangle)]
pub extern "system" fn SetMenu(hwnd: usize, menu: usize) -> i32 {
    let Some(i) = query(hwnd) else { return 0 };
    if i.style & window::WS_CHILD != 0 {
        set_error(ERROR_CHILD_WINDOW_MENU);
        return 0;
    }
    if menu != 0 && !valid(menu) {
        set_error(ERROR_INVALID_MENU_HANDLE);
        return 0;
    }
    window::SetWindowLongPtrW(hwnd, opos_winabi::user::GWLP_MENU, menu as isize);
    if menu != 0 {
        with(|t| {
            if let Some(m) = t.get_mut(menu) {
                m.hwnd = hwnd;
            }
        });
    }
    frame_changed(hwnd);
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn DrawMenuBar(hwnd: usize) -> i32 {
    if query(hwnd).is_none() {
        return 0;
    }
    frame_changed(hwnd);
    1
}

/// MENUBARINFO.
#[repr(C)]
pub struct MenuBarInfo {
    size: u32,
    bar: [i32; 4],
    menu: usize,
    window: usize,
    focus: u32,
}

const OBJID_SYSMENU: i32 = -1;
const OBJID_MENU: i32 = -3;
const OBJID_CLIENT: i32 = -4;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetMenuBarInfo(hwnd: usize, object: i32, item: i32, out: *mut MenuBarInfo) -> i32 {
    // SAFETY: the caller's structure, if its size says so.
    if out.is_null() || unsafe { (*out).size } as usize != size_of::<MenuBarInfo>() {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let Some(wi) = query(hwnd) else { return 0 };
    let (menu, origin) = match object {
        OBJID_MENU => match bar_of(hwnd) {
            Some(m) => (m, [wi.window[0], wi.window[1]]),
            None => return 0,
        },
        OBJID_SYSMENU => match system_menu(hwnd, false) {
            Some(m) => (m, [0, 0]),
            None => return 0,
        },
        OBJID_CLIENT => match super::track::open_popup_of(hwnd) {
            Some((m, p)) => (m, p),
            None => return 0,
        },
        _ => return 0,
    };
    let Some((items, size)) = with(|t| t.get(menu).map(|m| (m.items.clone(), m.size))) else { return 0 };
    let rect = if item == 0 {
        if object == OBJID_MENU {
            match bar_rect(hwnd) {
                Some(r) if r[2] > r[0] => [r[0] + origin[0], r[1] + origin[1], r[2] + origin[0], r[3] + origin[1]],
                _ => [0; 4],
            }
        } else {
            [origin[0], origin[1], origin[0] + size.0, origin[1] + size.1]
        }
    } else {
        let Some(it) = items.get(item as usize - 1) else { return 0 };
        [it.rect[0] + origin[0], it.rect[1] + origin[1], it.rect[2] + origin[0], it.rect[3] + origin[1]]
    };
    let focus = u32::from(super::track::bar_focused(menu));
    // SAFETY: the caller's structure.
    unsafe {
        (*out).bar = rect;
        (*out).menu = menu;
        (*out).window = super::track::popup_window_of(menu);
        (*out).focus = focus | if item > 0 && items.get(item as usize - 1).is_some_and(|i| i.state & MF_HILITE != 0) { 2 } else { 0 };
    }
    1
}

/// An item's rectangle on the screen: in the bar of `hwnd`, or in the
/// popup window showing `menu`.
pub fn item_screen_rect(hwnd: usize, menu: usize, pos: usize) -> Option<[i32; 4]> {
    let (rect, shown) = with(|t| {
        let m = t.get(menu)?;
        Some((m.items.get(pos)?.rect, m.hwnd))
    })?;
    let origin = if bar_of(hwnd) == Some(menu) {
        let i = query(hwnd)?;
        [i.window[0], i.window[1]]
    } else {
        let p = super::track::popup_window_of(menu);
        if p == 0 || p != shown {
            return None;
        }
        let i = query(p)?;
        [i.window[0] + super::track::FRAME, i.window[1] + super::track::FRAME]
    };
    Some([rect[0] + origin[0], rect[1] + origin[1], rect[2] + origin[0], rect[3] + origin[1]])
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetMenuItemRect(hwnd: usize, menu: usize, pos: u32, out: *mut [i32; 4]) -> i32 {
    if out.is_null() {
        return 0;
    }
    match item_screen_rect(hwnd, menu, pos as usize) {
        Some(r) => {
            // SAFETY: the caller's RECT.
            unsafe { out.write_unaligned(r) };
            1
        }
        None => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn MenuItemFromPoint(hwnd: usize, menu: usize, pt: u64) -> i32 {
    let (x, y) = (pt as u32 as i32, (pt >> 32) as u32 as i32);
    let n = with(|t| t.get(menu).map_or(0, |m| m.items.len()));
    for k in 0..n {
        if let Some(r) = item_screen_rect(hwnd, menu, k) {
            if x >= r[0] && x < r[2] && y >= r[1] && y < r[3] {
                return k as i32;
            }
        }
    }
    -1
}

// ---------------------------------------------------- system menus ----

pub const SC_SIZE: u32 = 0xF000;
pub const SC_MOVE: u32 = 0xF010;
pub const SC_MINIMIZE: u32 = 0xF020;
pub const SC_MAXIMIZE: u32 = 0xF030;
pub const SC_CLOSE: u32 = 0xF060;
pub const SC_RESTORE: u32 = 0xF120;

/// The system menus made for windows: (window, menu).
static SYSTEM: Lock<Vec<(usize, usize)>> = Lock::new(Vec::new());

fn system_items(no_close: bool) -> Vec<Item> {
    let s = |t: &str| Some(t.encode_utf16().collect::<Vec<u16>>());
    let mut v = vec![
        Item { id: SC_RESTORE, text: s("&Restore"), bmp: 9, ..Default::default() },
        Item { id: SC_MOVE, text: s("&Move"), ..Default::default() },
        Item { id: SC_SIZE, text: s("&Size"), ..Default::default() },
        Item { id: SC_MINIMIZE, text: s("Mi&nimize"), bmp: 11, ..Default::default() },
        Item { id: SC_MAXIMIZE, text: s("Ma&ximize"), bmp: 10, ..Default::default() },
    ];
    if !no_close {
        v.push(Item { ty: MFT_SEPARATOR, state: MFS_GRAYED, ..Default::default() });
        v.push(Item { id: SC_CLOSE, text: s("&Close\tAlt+F4"), bmp: 8, ..Default::default() });
    }
    v
}

const CS_NOCLOSE: u32 = 0x200;

/// The window's system menu, made if `make` and there is none yet (None
/// for a window without WS_SYSMENU).
pub fn system_menu(hwnd: usize, make: bool) -> Option<usize> {
    let i = query(hwnd)?;
    if i.style & WS_SYSMENU == 0 {
        return None;
    }
    let have = SYSTEM.with(|v| v.iter().find(|e| e.0 == hwnd).map(|e| e.1));
    if let Some(m) = have.filter(|&m| valid(m)) {
        return Some(m);
    }
    if !make {
        return None;
    }
    let no_close = crate::class::GetClassLongW(hwnd, -26) & CS_NOCLOSE != 0;
    let m = with(|t| t.alloc(Menu { items: system_items(no_close), popup: true, system: true, ..Default::default() }));
    if m == 0 {
        return None;
    }
    SYSTEM.with(|v| {
        v.retain(|e| e.0 != hwnd);
        v.push((hwnd, m));
    });
    Some(m)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetSystemMenu(hwnd: usize, revert: i32) -> usize {
    if query(hwnd).is_none() {
        return 0;
    }
    if revert != 0 {
        let old = SYSTEM.with(|v| {
            let o = v.iter().find(|e| e.0 == hwnd).map(|e| e.1);
            v.retain(|e| e.0 != hwnd);
            o
        });
        if let Some(m) = old {
            with(|t| t.destroy(m, 0));
        }
        return 0;
    }
    system_menu(hwnd, true).unwrap_or(0)
}

/// Sets the system menu's states from the window's style and state (as
/// it is shown): what cannot be done is grayed; Close is the default.
pub fn system_states(hwnd: usize, menu: usize) {
    let Some(i) = query(hwnd) else { return };
    let max = i.style & crate::minmax::WS_MAXIMIZE != 0;
    let min = i.style & crate::minmax::WS_MINIMIZE != 0;
    let thick = i.style & 0x0004_0000 != 0;
    let set = |id: u32, on: bool| {
        with(|t| {
            if let Some(m) = t.get_mut(menu) {
                for it in m.items.iter_mut().filter(|it| it.id == id && it.sub == 0) {
                    it.state = (it.state & !MFS_GRAYED) | if on { 0 } else { MFS_GRAYED };
                }
            }
        })
    };
    set(SC_RESTORE, max || min);
    set(SC_MOVE, !max);
    set(SC_SIZE, !max && !min && thick);
    set(SC_MINIMIZE, !min && i.style & 0x0002_0000 != 0);
    set(SC_MAXIMIZE, !max && i.style & 0x0001_0000 != 0);
    with(|t| {
        if let Some(m) = t.get_mut(menu) {
            for it in m.items.iter_mut() {
                let d = if min { it.id == SC_RESTORE } else { it.id == SC_CLOSE };
                if d && it.sub == 0 {
                    it.state |= MFS_DEFAULT;
                } else {
                    it.state &= !MFS_DEFAULT;
                }
            }
        }
    });
}

/// A menu was destroyed: forget it as a system menu.
pub fn forget_menu(h: usize) {
    SYSTEM.with(|v| v.retain(|e| e.1 != h));
}

/// A window is going (DestroyWindow, before it is freed): its menu and
/// its system menu go with it.
pub fn window_destroyed(hwnd: usize) {
    if let Some(m) = bar_of(hwnd) {
        with(|t| t.destroy(m, 0));
    }
    let sys = SYSTEM.with(|v| {
        let o = v.iter().find(|e| e.0 == hwnd).map(|e| e.1);
        v.retain(|e| e.0 != hwnd);
        o
    });
    if let Some(m) = sys {
        with(|t| t.destroy(m, 0));
    }
}

/// For CreateWindowEx without a menu: the menu the window's class names
/// (its lpszMenuName, loaded from the class's module), made the window's
/// menu. 0 if the class names none.
pub fn class_menu(hwnd: usize) -> usize {
    let name = crate::class::GetClassLongPtrW(hwnd, -8); // GCLP_MENUNAME
    if name == 0 {
        return 0;
    }
    let instance = crate::class::GetClassLongPtrW(hwnd, -16); // GCLP_HMODULE
    // The name is as the class was registered: an A class's is ANSI.
    let ansi = window::IsWindowUnicode(hwnd) == 0;
    let m = load(instance, name, ansi);
    if m != 0 {
        window::SetWindowLongPtrW(hwnd, opos_winabi::user::GWLP_MENU, m as isize);
        with(|t| {
            if let Some(mm) = t.get_mut(m) {
                mm.hwnd = hwnd;
            }
        });
    }
    m
}
