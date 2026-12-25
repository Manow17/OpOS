//! Open menus: popup menu windows (class "#32768"), TrackPopupMenu(Ex),
//! the menu bar used from the keyboard (WM_SYSCOMMAND SC_KEYMENU: Alt,
//! F10, Alt+letter, Alt+Space for the system menu) and the mouse
//! (SC_MOUSEMENU), and EndMenu.
//!
//! The menu runs a loop of its own with the mouse captured by the owner
//! window; keys and the mouse drive the menu, other messages are
//! dispatched. The orders below were measured on Windows 11
//! (win/tests/c/menutrack.c):
//!
//! * Start: WM_ENTERMENULOOP (TRUE for TrackPopupMenu), WM_INITMENU (the
//!   popup, or the window's bar, or for a window without one the hidden
//!   menu holding the system menu), WM_INITMENUPOPUP (menu, its position,
//!   whether it is the system menu) for each popup as it opens, then
//!   WM_MEASUREITEM for owner-drawn items never measured.
//! * Each selection: WM_DRAWITEM (ODA_SELECT) for owner-drawn items that
//!   lose and gain it, then WM_MENUSELECT (the item's id, or its position
//!   for a popup item; MF_HILITE, MF_POPUP, MF_OWNERDRAW, MF_CHECKED, the
//!   grayed state, MF_SYSMENU in the system menu, and MF_MOUSESELECT until
//!   the keyboard moves the selection: a menu opened by TrackPopupMenu
//!   starts in that mode).
//! * Down and Up move over separators (not over grayed items) and wrap;
//!   Right and Return open a popup item's submenu and select its first
//!   item; Left and Escape close a submenu (WM_UNINITMENUPOPUP, and
//!   WM_MENUSELECT of its item again); in the bar, Left and Right go to
//!   the next item, opening its popup if one was open, and past either end
//!   (WM_NEXTMENU first) to the system menu; Return on a grayed item, or
//!   with nothing selected, closes the menu with no command; Home and End
//!   do nothing.
//! * A character selects the item whose mnemonic it is and chooses it (a
//!   popup item opens; a grayed one is ignored); one matching no item is
//!   offered to the owner (WM_MENUCHAR, whose MNC_CLOSE, MNC_EXECUTE or
//!   MNC_SELECT answers are followed); SC_KEYMENU with a character that
//!   matches nothing closes the menu at once.
//! * End: the popups above the first close (WM_UNINITMENUPOPUP), the
//!   capture goes (WM_CAPTURECHANGED), the first popup closes,
//!   WM_MENUSELECT (0, 0xFFFF, NULL), WM_EXITMENULOOP. The command is
//!   posted afterwards: WM_COMMAND, WM_MENUCOMMAND for a menu with
//!   MNS_NOTIFYBYPOS, WM_SYSCOMMAND for the system menu; TrackPopupMenu
//!   with TPM_RETURNCMD returns it instead, and otherwise returns TRUE.
//!   TPM_NONOTIFY leaves out the WM_*MENU* messages but WM_MENUSELECT.
//! * The popup window: class "#32768" (atom 0x8000), WS_POPUP |
//!   WS_CLIPSIBLINGS | WS_BORDER, WS_EX_TOPMOST | WS_EX_TOOLWINDOW |
//!   WS_EX_DLGMODALFRAME | WS_EX_WINDOWEDGE, no owner, its items 3 pixels
//!   inside it. Placed at the point given (TPM_*ALIGN), moved left to fit
//!   the screen and above the point when it does not fit below.
//!
//! OpOS draws the whole popup window itself (the client area is the
//! window, so the compositor draws no frame of its own around it): a
//! light panel with a 1-pixel border, items highlighted with rounded
//! rectangles; owner-drawn items get WM_DRAWITEM with coordinates inside
//! the 3-pixel frame, as on Windows.

use super::bar::{self, ODA_DRAWENTIRE, ODA_SELECT, draw_item, measure, od_state};
use super::*;
use crate::controls::draw::{self, Canvas};
use crate::message::{self, Msg};
use crate::window::{self, send};
use alloc::vec;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// The frame inside a popup window.
pub const FRAME: i32 = 3;

const WM_CHAR: u32 = 0x0102;
const WM_SYSCHAR: u32 = 0x0106;
const WM_KEYDOWN: u32 = 0x0100;
const WM_KEYUP: u32 = 0x0101;
const WM_SYSKEYDOWN: u32 = 0x0104;
const WM_SYSKEYUP: u32 = 0x0105;
const WM_QUIT: u32 = 0x0012;
const WM_COMMAND: u32 = 0x0111;
const WM_SYSCOMMAND: u32 = 0x0112;
const WM_INITMENU: u32 = 0x0116;
const WM_INITMENUPOPUP: u32 = 0x0117;
const WM_MENUSELECT: u32 = 0x011F;
const WM_MENUCHAR: u32 = 0x0120;
const WM_ENTERIDLE: u32 = 0x0121;
const WM_MENUCOMMAND: u32 = 0x0126;
const WM_UNINITMENUPOPUP: u32 = 0x0125;
const WM_ENTERMENULOOP: u32 = 0x0211;
const WM_EXITMENULOOP: u32 = 0x0212;
const WM_NEXTMENU: u32 = 0x0213;
const WM_MOUSEMOVE: u32 = 0x0200;
const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_LBUTTONDBLCLK: u32 = 0x0203;
const WM_RBUTTONDOWN: u32 = 0x0204;
const WM_RBUTTONUP: u32 = 0x0205;
const WM_RBUTTONDBLCLK: u32 = 0x0206;
const WM_MBUTTONDOWN: u32 = 0x0207;
const WM_MOUSELAST: u32 = 0x020E;
const WM_NCMOUSEMOVE: u32 = 0x00A0;
const WM_NCLAST: u32 = 0x00AD;
const MSGF_MENU: usize = 2;

const VK_RETURN: usize = 0x0D;
const VK_ESCAPE: usize = 0x1B;
const VK_LEFT: usize = 0x25;
const VK_UP: usize = 0x26;
const VK_RIGHT: usize = 0x27;
const VK_DOWN: usize = 0x28;
const VK_MENU: usize = 0x12;
const VK_F10: usize = 0x79;

pub const TPM_CENTERALIGN: u32 = 0x4;
pub const TPM_RIGHTALIGN: u32 = 0x8;
pub const TPM_VCENTERALIGN: u32 = 0x10;
pub const TPM_BOTTOMALIGN: u32 = 0x20;
pub const TPM_NONOTIFY: u32 = 0x80;
pub const TPM_RETURNCMD: u32 = 0x100;
/// OpOS's own: the menu's commands are system commands (the caption's
/// context menu).
pub const TPM_SYSTEM: u32 = 0x8000_0000;

const MNC_CLOSE: usize = 1;
const MNC_EXECUTE: usize = 2;
const MNC_SELECT: usize = 3;

/// EndMenu was called.
static END: AtomicBool = AtomicBool::new(false);
/// The thread with a menu open (0: none).
static ACTIVE: AtomicU32 = AtomicU32::new(0);

/// The popups open: (menu, window, owner).
static OPEN: Lock<Vec<(usize, usize, usize)>> = Lock::new(Vec::new());
/// The bar in use: (menu, the position + 1 of the item whose popup is
/// open, or 0).
static BAR: Lock<(usize, usize)> = Lock::new((0, 0));

/// The window showing `menu` as a popup (0: none).
pub fn popup_window_of(menu: usize) -> usize {
    OPEN.with(|v| v.iter().find(|e| e.0 == menu).map_or(0, |e| e.1))
}

/// For a popup window: its menu and the screen origin of its items.
pub fn open_popup_of(hwnd: usize) -> Option<(usize, [i32; 2])> {
    let m = OPEN.with(|v| v.iter().find(|e| e.1 == hwnd).map(|e| e.0))?;
    let i = query(hwnd)?;
    Some((m, [i.window[0] + FRAME, i.window[1] + FRAME]))
}

/// The bar item whose popup is open, for drawing.
pub fn open_bar_item(menu: usize) -> Option<usize> {
    BAR.with(|b| (b.0 == menu && b.1 != 0).then(|| b.1 - 1))
}

/// Whether the bar `menu` is in use.
pub fn bar_focused(menu: usize) -> bool {
    BAR.with(|b| b.0 == menu)
}

#[unsafe(no_mangle)]
pub extern "system" fn EndMenu() -> i32 {
    if ACTIVE.load(Ordering::Acquire) != 0 {
        END.store(true, Ordering::Release);
    }
    1
}

// --------------------------------------------------- the popup window ----

const WM_NCCREATE: u32 = 0x0081;
const WM_NCCALCSIZE: u32 = 0x0083;
const WM_PAINT: u32 = 0x000F;
const WM_ERASEBKGND: u32 = 0x0014;
const WM_MOUSEACTIVATE: u32 = 0x0021;
const WM_NCHITTEST: u32 = 0x0084;
const WM_NCPAINT: u32 = 0x0085;
const MA_NOACTIVATE: isize = 3;

unsafe extern "system" fn popup_proc(h: usize, m: u32, wp: usize, lp: isize) -> isize {
    match m {
        WM_NCCREATE => {
            if lp != 0 {
                // SAFETY: the message's CREATESTRUCT.
                let menu = unsafe { (lp as *const window::CreateStruct).read().param };
                window::SetWindowLongPtrW(h, 0, menu as isize);
            }
            1
        }
        // The client area is the whole window: OpOS draws the frame.
        WM_NCCALCSIZE | WM_NCPAINT => 0,
        WM_ERASEBKGND => 1,
        WM_MOUSEACTIVATE => MA_NOACTIVATE,
        WM_NCHITTEST => 1,
        WM_PAINT => {
            let mut ps = crate::paint::PaintStruct::default();
            // SAFETY: our window and PAINTSTRUCT.
            let hdc = unsafe { crate::paint::BeginPaint(h, &mut ps) };
            if hdc != 0 {
                paint_popup(h, hdc, true);
            }
            // SAFETY: as above.
            unsafe { crate::paint::EndPaint(h, &ps) };
            0
        }
        // SAFETY: forwarded.
        _ => unsafe { window::def_proc(h, m, wp, lp, false) },
    }
}

/// Registers the popup menu class (user32's process attach): Windows
/// 11's style (CS_DBLCLKS | CS_SAVEBITS | CS_DROPSHADOW) and 24 window
/// bytes.
pub fn register() {
    let name: Vec<u16> = "#32768".encode_utf16().collect();
    let info = opos_winabi::user::ClassInfo {
        style: 0x0002_0808,
        flags: opos_winabi::user::UNICODE | opos_winabi::user::SYSTEM_CLASS,
        wndproc: popup_proc as unsafe extern "system" fn(usize, u32, usize, isize) -> isize as usize as u64,
        wnd_extra: 24,
        background: 5,
        ..Default::default()
    };
    let mut atom = 0u64;
    // SAFETY: valid structures and the name's units.
    unsafe { NtUserRegisterClass(&info as *const _ as usize, name.as_ptr() as usize, name.len(), &mut atom as *mut u64 as usize) };
}

/// Whether a popup is laid out the older way (owner-drawn items,
/// columns, or MNS_NOCHECK): text items 19 high, no check column.
fn classic(m: &Menu) -> bool {
    m.style & MNS_NOCHECK != 0 || m.items.iter().any(|i| i.ty & (MFT_OWNERDRAW | MF_MENUBREAK | MF_MENUBARBREAK) != 0)
}

/// The themed layout's columns: the check column, and what follows the
/// text (the arrow's room).
const CHECK_COLUMN: i32 = 28;

/// Lays out popup `menu` (owner-drawn items measured by `owner`): its
/// size inside the frame. Measured on Windows 11 (themed): items 22 high,
/// separators 9, 68 + the widest text (at least 9) + 23 + the widest
/// accelerator + 1 wide; with owner-drawn items or columns, text items
/// are 19 high and an owner-drawn one is its measured size, 14 wider, a
/// column holding a separator is 22 wider (21 for separators alone), and
/// columns are 4 apart.
pub fn layout(owner: usize, menu: usize) -> (i32, i32) {
    let Some(mut items) = items(menu) else { return (0, 0) };
    for it in items.iter_mut() {
        if it.ty & MFT_OWNERDRAW != 0 && it.measured.is_none() {
            it.measured = Some(measure(owner, it));
        }
    }
    let (style, _) = with(|t| t.get(menu).map_or((0, false), |m| (m.style, m.popup)));
    let m = draw::Measure::new(bar::font(false));
    let mb = draw::Measure::new(bar::font(true));
    let label_w = |it: &Item| {
        let (l, _) = it.label();
        bar::text_width(if it.state & MFS_DEFAULT != 0 { &mb } else { &m }, l)
    };
    let accel_w = |it: &Item| {
        let (_, a) = it.label();
        bar::text_width(&m, a)
    };
    let probe = Menu { items: items.clone(), style, ..Default::default() };
    let (w, h) = if !classic(&probe) {
        let text = items.iter().filter(|i| !i.separator() && i.ty & MFT_BITMAP == 0).map(label_w).max().unwrap_or(0);
        let accel = items.iter().filter(|i| !i.separator()).map(accel_w).max().unwrap_or(0);
        let w = 68 + if text > 0 { text.max(9) + 23 } else { 0 } + if accel > 0 { accel + 1 } else { 0 };
        let mut y = 0;
        for it in items.iter_mut() {
            let h = if it.separator() { 9 } else { 22 };
            it.rect = [0, y, w, y + h];
            y += h;
        }
        (w, y)
    } else {
        let nocheck = style & MNS_NOCHECK != 0;
        // Columns: [first, last) of the items.
        let mut cols: Vec<(usize, usize)> = Vec::new();
        let mut start = 0;
        for (i, it) in items.iter().enumerate() {
            if i > start && it.ty & (MF_MENUBREAK | MF_MENUBARBREAK) != 0 {
                cols.push((start, i));
                start = i;
            }
        }
        if !items.is_empty() {
            cols.push((start, items.len()));
        }
        let (mut x, mut height) = (0, 0);
        for (c, &(a, b)) in cols.iter().enumerate() {
            let mut cw = 0;
            let mut seps = false;
            let mut others = false;
            for it in &items[a..b] {
                if it.separator() {
                    seps = true;
                    continue;
                }
                others = true;
                let w = if let Some((w, _)) = it.measured.filter(|_| it.ty & MFT_OWNERDRAW != 0) {
                    w + 14
                } else {
                    let acc = accel_w(it);
                    label_w(it) + if nocheck { 64 } else { 43 } + if acc > 0 { acc + 8 } else { 0 }
                };
                cw = cw.max(w);
            }
            if seps {
                cw = if others { cw + 22 } else { 21 };
            }
            if c > 0 {
                x += 4;
            }
            let mut y = 0;
            for it in &mut items[a..b] {
                let h = if it.separator() {
                    9
                } else if let Some((_, h)) = it.measured.filter(|_| it.ty & MFT_OWNERDRAW != 0) {
                    h
                } else {
                    19
                };
                it.rect = [x, y, x + cw, y + h];
                y += h;
            }
            height = height.max(y);
            x += cw;
        }
        (x, height)
    };
    with(|t| {
        if let Some(mm) = t.get_mut(menu) {
            for (dst, src) in mm.items.iter_mut().zip(&items) {
                dst.rect = src.rect;
                dst.measured = src.measured;
            }
            mm.size = (w, h);
            mm.laid = true;
        }
    });
    (w, h)
}

pub const PANEL: u32 = 0xFCFCFD;
pub const BORDER: u32 = 0xC9CED6;
const ACCEL_TEXT: u32 = 0x6B7380;

/// Draws one of the HBMMENU_* glyphs (the system menu's, and the MDI
/// bar's), or a bitmap, centred in `r`.
pub fn draw_glyph(cv: &mut Canvas, bmp: usize, r: [i32; 4], color: u32) {
    let (cx, cy) = ((r[0] + r[2]) / 2, (r[1] + r[3]) / 2);
    let u = 32i64;
    let p = |x: i32, y: i32| (i64::from(x) * u + u / 2, i64::from(y) * u + u / 2);
    match bmp {
        // POPUP_CLOSE, MBAR_CLOSE(_D)
        8 | 5 | 6 => {
            cv.stroke(&[p(cx - 4, cy - 4), p(cx + 4, cy + 4)], u, color);
            cv.stroke(&[p(cx + 4, cy - 4), p(cx - 4, cy + 4)], u, color);
        }
        // POPUP_RESTORE, MBAR_RESTORE
        9 | 2 => {
            cv.frame([cx - 4, cy - 2, cx + 3, cy + 5], color);
            cv.fill([cx - 2, cy - 4, cx + 5, cy - 3], color);
            cv.fill([cx + 4, cy - 4, cx + 5, cy + 3], color);
        }
        // POPUP_MAXIMIZE
        10 => cv.frame([cx - 4, cy - 4, cx + 5, cy + 5], color),
        // POPUP_MINIMIZE, MBAR_MINIMIZE(_D)
        11 | 3 | 7 => cv.fill([cx - 4, cy, cx + 5, cy + 1], color),
        // HBMMENU_SYSTEM and callbacks: nothing to draw.
        1 | 4 => {}
        b if b > 11 && b != usize::MAX => {
            let mut info = [0u8; 32];
            // SAFETY: a BITMAP structure's room; plain calls on our DCs.
            unsafe {
                if draw::GetObjectW(b, 32, info.as_mut_ptr()) == 0 {
                    return;
                }
                let w = i32::from_le_bytes(info[4..8].try_into().unwrap_or([0; 4]));
                let h = i32::from_le_bytes(info[8..12].try_into().unwrap_or([0; 4]));
                let dc = draw::CreateCompatibleDC(cv.dc);
                let old = draw::SelectObject(dc, b);
                draw::BitBlt(cv.dc, cx - w / 2, cy - h / 2, w, h, dc, 0, 0, draw::SRCCOPY);
                draw::SelectObject(dc, old);
                draw::DeleteDC(dc);
            }
        }
        _ => {}
    }
}

/// The owner of an open popup window.
fn owner_of(hwnd: usize) -> usize {
    OPEN.with(|v| v.iter().find(|e| e.1 == hwnd).map_or(0, |e| e.2))
}

/// Paints popup window `hwnd` into `hdc`: everything but the owner-drawn
/// items, which get WM_DRAWITEM (ODA_DRAWENTIRE) when `od` is set.
fn paint_popup(hwnd: usize, hdc: usize, od: bool) {
    let menu = window::GetWindowLongPtrW(hwnd, 0);
    let Some((items, size, style)) = with(|t| t.get(menu).map(|m| (m.items.clone(), m.size, m.style))) else { return };
    let owner = owner_of(hwnd);
    let probe = Menu { items: items.clone(), style, ..Default::default() };
    let old_style = classic(&probe);
    let (w, h) = (size.0 + 2 * FRAME, size.1 + 2 * FRAME);
    let Some(mut cv) = Canvas::new(w, h) else { return };
    cv.fill([0, 0, w, h], PANEL);
    cv.frame([0, 0, w, h], BORDER);
    let cues = bar::CUES.load(Ordering::Relaxed);
    let m = draw::Measure::new(bar::font(false));
    for it in &items {
        if it.ty & MFT_OWNERDRAW != 0 {
            continue;
        }
        let r = [it.rect[0] + FRAME, it.rect[1] + FRAME, it.rect[2] + FRAME, it.rect[3] + FRAME];
        if it.separator() {
            let y = (r[1] + r[3]) / 2;
            cv.fill([r[0] + 6, y, r[2] - 6, y + 1], bar::BAR_LINE);
            continue;
        }
        if it.state & MF_HILITE != 0 {
            cv.round([r[0] + 2, r[1] + 1, r[2] - 2, r[3] - 1], 4, if it.disabled() { 0xF0F2F5 } else { bar::HOT });
        }
        let color = if it.disabled() { draw::DISABLED_TEXT } else { draw::TEXT };
        let check = if old_style { [r[0], r[1], r[0] + 20, r[3]] } else { [r[0] + 4, r[1], r[0] + CHECK_COLUMN - 2, r[3]] };
        if it.state & MF_CHECKED != 0 {
            if it.ty & MFT_RADIOCHECK != 0 {
                let (cx, cy) = ((check[0] + check[2]) / 2, (check[1] + check[3]) / 2);
                cv.disc(cx - 3, cy - 3, 6, color);
            } else {
                let s = 16;
                draw::check_mark(&mut cv, (check[0] + check[2] - s) / 2, (check[1] + check[3] - s) / 2, s, color);
            }
        } else if it.bmp != 0 {
            draw_glyph(&mut cv, it.bmp, check, color);
        }
        let tx = if old_style { r[0] + 20 } else { r[0] + CHECK_COLUMN + 4 };
        let (l, a) = it.label();
        let f = bar::font(it.state & MFS_DEFAULT != 0);
        let flags = draw::DT_SINGLELINE | draw::DT_VCENTER | if cues { 0 } else { draw::DT_HIDEPREFIX };
        cv.text(f, draw::cref(color), [tx, r[1], r[2] - 20, r[3]], l, flags);
        if !a.is_empty() {
            let aw = bar::text_width(&m, a);
            let ax = r[2] - 23 - aw;
            cv.text(bar::font(false), draw::cref(if it.disabled() { draw::DISABLED_TEXT } else { ACCEL_TEXT }), [ax, r[1], ax + aw + 2, r[3]], a, flags);
        }
        if it.sub != 0 {
            draw::chevron(&mut cv, [r[2] - 18, r[1], r[2] - 8, r[3]], 6, 3, color);
        }
    }
    // Owner-drawn items are the owner's: the panel is not drawn over them.
    // SAFETY: the DC we were given.
    unsafe {
        let saved = draw::SaveDC(hdc);
        for it in items.iter().filter(|i| i.ty & MFT_OWNERDRAW != 0) {
            draw::ExcludeClipRect(hdc, it.rect[0] + FRAME, it.rect[1] + FRAME, it.rect[2] + FRAME, it.rect[3] + FRAME);
        }
        cv.blit(hdc, 0, 0);
        draw::RestoreDC(hdc, saved);
    }
    if od && owner != 0 {
        for it in items.iter().filter(|i| i.ty & MFT_OWNERDRAW != 0) {
            od_draw(owner, menu, hdc, it, ODA_DRAWENTIRE);
        }
    }
}

/// WM_DRAWITEM for an owner-drawn item of an open popup (its coordinates
/// inside the frame).
fn od_draw(owner: usize, menu: usize, hdc: usize, it: &Item, action: u32) {
    let mut old = [0i32; 2];
    // SAFETY: the DC we were given.
    unsafe { draw::SetViewportOrgEx(hdc, FRAME, FRAME, &mut old) };
    draw_item(owner, menu, it, hdc, it.rect, action, od_state(it));
    // SAFETY: as above.
    unsafe { draw::SetViewportOrgEx(hdc, old[0], old[1], core::ptr::null_mut()) };
}

// ------------------------------------------------------- tracking ----

struct Level {
    menu: usize,
    /// Its popup window (0 for the bar).
    hwnd: usize,
    sel: Option<usize>,
    /// The system menu, or the bar's hidden menu holding it.
    sys: bool,
}

struct Tracker {
    owner: usize,
    notify: bool,
    flags: u32,
    /// The bar's menu (bar mode), and the hidden menu holding the system
    /// menu (0 without one).
    bar: usize,
    wrapper: usize,
    bar_mode: bool,
    levels: Vec<Level>,
    /// MF_MOUSESELECT: the mouse, not the keyboard, moved the selection.
    mouse: bool,
    done: bool,
    /// The item chosen: (menu, position, id, a system command).
    chosen: Option<(usize, usize, u32, bool)>,
    /// Where the mouse chose it (WM_SYSCOMMAND's lParam).
    point: isize,
    last: (i32, i32),
    /// When the system menu was opened by a press on the window's icon (a
    /// second press there soon after is a double click: Close).
    icon_press: Option<u32>,
}

fn makelong(lo: u32, hi: u32) -> usize {
    ((lo & 0xFFFF) | ((hi & 0xFFFF) << 16)) as usize
}

impl Tracker {
    fn item(&self, k: usize, pos: usize) -> Option<Item> {
        with(|t| t.get(self.levels[k].menu).and_then(|m| m.items.get(pos).cloned()))
    }

    fn count(&self, k: usize) -> usize {
        with(|t| t.get(self.levels[k].menu).map_or(0, |m| m.items.len()))
    }

    fn top(&self) -> usize {
        self.levels.len() - 1
    }

    /// Whether level `k` is drawn in a popup window (not the bar).
    fn is_popup(&self, k: usize) -> bool {
        self.levels[k].hwnd != 0
    }

    fn select_flags(&self, k: usize, it: &Item) -> u32 {
        let mut f = MF_HILITE | (it.ty & (MF_BITMAP | MF_OWNERDRAW)) | (it.state & MF_CHECKED);
        if it.sub != 0 {
            f |= MF_POPUP;
        }
        if it.state & MF_GRAYED != 0 {
            f |= it.state & MFS_GRAYED;
        }
        if self.levels[k].sys {
            f |= MF_SYSMENU;
        }
        if self.mouse {
            f |= MF_MOUSESELECT;
        }
        f
    }

    /// WM_MENUSELECT for level `k`'s selection.
    fn menuselect(&self, k: usize) {
        let Some(p) = self.levels[k].sel else { return };
        let Some(it) = self.item(k, p) else { return };
        let id = if it.sub != 0 { p as u32 } else { it.id };
        send(self.owner, WM_MENUSELECT, makelong(id, self.select_flags(k, &it)), self.levels[k].menu as isize, false);
    }

    fn set_hilite(&self, k: usize, pos: usize, on: bool) {
        with(|t| {
            if let Some(it) = t.get_mut(self.levels[k].menu).and_then(|m| m.items.get_mut(pos)) {
                if on {
                    it.state |= MF_HILITE;
                } else {
                    it.state &= !MF_HILITE;
                }
            }
        });
    }

    /// Draws level `k` again, with WM_DRAWITEM (ODA_SELECT) for the
    /// owner-drawn items at `changed`.
    fn repaint(&self, k: usize, changed: &[usize]) {
        let l = &self.levels[k];
        if l.hwnd == 0 {
            if !l.sys {
                bar::redraw(self.owner);
            }
            return;
        }
        let hdc = crate::paint::get_dc(l.hwnd, None, crate::paint::DCX_WINDOW | crate::paint::DCX_CACHE | crate::paint::DCX_SYSTEM);
        if hdc == 0 {
            return;
        }
        paint_popup(l.hwnd, hdc, false);
        for &p in changed {
            if let Some(it) = self.item(k, p).filter(|i| i.ty & MFT_OWNERDRAW != 0) {
                od_draw(self.owner, l.menu, hdc, &it, ODA_SELECT);
            }
        }
        crate::paint::release_dc(l.hwnd, hdc);
    }

    /// Moves level `k`'s selection to `pos` and says so (WM_DRAWITEM for
    /// owner-drawn items, then WM_MENUSELECT).
    fn select(&mut self, k: usize, pos: Option<usize>) {
        let old = self.levels[k].sel;
        if let Some(o) = old.filter(|&o| Some(o) != pos) {
            self.set_hilite(k, o, false);
        }
        if let Some(p) = pos {
            self.set_hilite(k, p, true);
        }
        self.levels[k].sel = pos;
        let mut changed = Vec::new();
        if let Some(o) = old.filter(|&o| Some(o) != pos) {
            changed.push(o);
        }
        if let Some(p) = pos.filter(|&p| Some(p) != old) {
            changed.push(p);
        }
        // Owner-drawn items: the one that lost the selection, then the one
        // that gained it (each drawn as it now is).
        if self.is_popup(k) {
            self.repaint(k, &changed);
        } else {
            self.repaint(k, &[]);
        }
        self.menuselect(k);
    }

    /// The next item of level `k` from `from` in direction `dir` that is
    /// not a separator (wrapping).
    fn step(&self, k: usize, from: Option<usize>, dir: i32) -> Option<usize> {
        let n = self.count(k);
        if n == 0 {
            return None;
        }
        let mut p = match from {
            Some(p) => p as i32,
            None => {
                if dir > 0 {
                    -1
                } else {
                    n as i32
                }
            }
        };
        for _ in 0..n {
            p = (p + dir).rem_euclid(n as i32);
            if self.item(k, p as usize).is_some_and(|i| !i.separator()) {
                return Some(p as usize);
            }
        }
        None
    }

    /// Where a popup of `size` hangs from level `k`'s selected item.
    fn place_sub(&self, k: usize, size: (i32, i32)) -> (i32, i32) {
        let (sw, sh) = window::screen();
        let (w, h) = (size.0 + 2 * FRAME, size.1 + 2 * FRAME);
        let l = &self.levels[k];
        let sel = l.sel.unwrap_or(0);
        if l.hwnd == 0 {
            // From the bar: under the item; the system menu under the
            // window's icon.
            let wi = query(self.owner);
            let (mut x, mut y, top) = if l.sys || l.menu == self.wrapper {
                let (b, top) = wi.as_ref().map_or((0, 0), |i| window::frame(i.style, i.ex_style & !0x200));
                let o = wi.as_ref().map_or([0, 0], |i| [i.window[0], i.window[1]]);
                let caption = top - b;
                (o[0] + b, o[1] + b + caption.min(window::caption_height()), o[1] + b)
            } else {
                let r = bar::item_screen_rect(self.owner, l.menu, sel).unwrap_or([0; 4]);
                (r[0], r[3], r[1])
            };
            if y + h > sh {
                y = top - h;
            }
            if x + w > sw {
                x = sw - w;
            }
            return (x.max(0), y.max(0));
        }
        let Some(pw) = query(l.hwnd) else { return (0, 0) };
        let it = self.item(k, sel).map_or([0; 4], |i| i.rect);
        let mut x = pw.window[2] - 2;
        let mut y = pw.window[1] + FRAME + it[1] - FRAME;
        if x + w > sw {
            x = (pw.window[0] - w + 2).max(0);
        }
        if y + h > sh {
            y = sh - h;
        }
        (x, y.max(0))
    }

    /// Makes and shows the window of popup `menu` at (x, y): a new level.
    fn show(&mut self, menu: usize, x: i32, y: i32, size: (i32, i32), sys: bool) {
        let name: Vec<u16> = "#32768\0".encode_utf16().collect();
        let (w, h) = (size.0 + 2 * FRAME, size.1 + 2 * FRAME);
        // SAFETY: a valid class name; plain values.
        let hwnd = unsafe {
            window::CreateWindowExW(0x189, name.as_ptr(), [0u16].as_ptr(), 0x8480_0000, x, y, w, h, 0, 0, crate::module(), menu)
        };
        if hwnd == 0 {
            return;
        }
        OPEN.with(|v| v.push((menu, hwnd, self.owner)));
        with(|t| {
            if let Some(m) = t.get_mut(menu) {
                m.hwnd = hwnd;
            }
        });
        window::ShowWindow(hwnd, 8); // SW_SHOWNA
        self.levels.push(Level { menu, hwnd, sel: None, sys });
    }

    /// Opens the submenu of level `k`'s selected item (WM_INITMENUPOPUP,
    /// then its window), selecting its first item if `first`.
    fn open_sub(&mut self, k: usize, first: bool) -> bool {
        let Some(p) = self.levels[k].sel else { return false };
        let Some(it) = self.item(k, p) else { return false };
        if it.sub == 0 || it.disabled() || !valid(it.sub) {
            return false;
        }
        let sys = self.levels[k].menu == self.wrapper || with(|t| t.get(it.sub).is_some_and(|m| m.system));
        if sys {
            bar::system_states(self.owner, it.sub);
        }
        if self.notify {
            send(self.owner, WM_INITMENUPOPUP, it.sub, makelong(p as u32, u32::from(sys)) as isize, false);
        }
        if !valid(it.sub) || self.done {
            return false;
        }
        let size = layout(self.owner, it.sub);
        let (x, y) = self.place_sub(k, size);
        self.show(it.sub, x, y, size, sys);
        if k == 0 && !self.is_popup(0) {
            BAR.with(|b| b.1 = p + 1);
            if !self.levels[0].sys {
                bar::redraw(self.owner);
            }
        }
        if first {
            let t = self.top();
            let f = self.step(t, None, 1);
            if f.is_some() {
                self.select(t, f);
            }
        }
        true
    }

    /// Closes the top level (WM_UNINITMENUPOPUP), and says which item of
    /// the level below is selected again if `reselect`.
    fn close_top(&mut self, reselect: bool) {
        let Some(l) = self.levels.pop() else { return };
        if let Some(p) = l.sel {
            with(|t| {
                if let Some(it) = t.get_mut(l.menu).and_then(|m| m.items.get_mut(p)) {
                    it.state &= !MF_HILITE;
                }
            });
        }
        OPEN.with(|v| v.retain(|e| e.1 != l.hwnd));
        with(|t| {
            if let Some(m) = t.get_mut(l.menu) {
                m.hwnd = 0;
            }
        });
        if l.hwnd != 0 {
            window::destroy(l.hwnd);
        }
        if self.levels.len() == 1 && !self.is_popup(0) {
            BAR.with(|b| b.1 = 0);
            bar::redraw(self.owner);
        }
        if self.notify {
            send(self.owner, WM_UNINITMENUPOPUP, l.menu, (makelong(0, if l.sys { MF_SYSMENU } else { 0 })) as isize, false);
        }
        if reselect && !self.levels.is_empty() {
            self.menuselect(self.top());
        }
    }

    fn close_above(&mut self, k: usize, reselect: bool) {
        while self.levels.len() > k + 1 {
            self.close_top(reselect && self.levels.len() == k + 2);
        }
    }

    /// Chooses level `k`'s item `pos`: a popup item opens, others end the
    /// menu with their command.
    fn activate(&mut self, k: usize, pos: usize) {
        let Some(it) = self.item(k, pos) else { return };
        if it.sub != 0 {
            self.open_sub(k, !self.mouse);
            return;
        }
        if it.disabled() || it.separator() {
            return;
        }
        let sys = self.levels[k].sys || self.flags & TPM_SYSTEM != 0;
        // The item chosen is drawn unselected before the menu closes (an
        // owner-drawn one gets WM_DRAWITEM; no WM_MENUSELECT).
        if self.levels[k].sel == Some(pos) {
            self.set_hilite(k, pos, false);
            self.repaint(k, &[pos]);
        }
        self.chosen = Some((self.levels[k].menu, pos, it.id, sys));
        self.done = true;
    }

    /// The bar's ring: its items, and the hidden system menu holder (as
    /// `usize::MAX`) between the last and the first.
    fn bar_move(&mut self, dir: i32) {
        let was_open = self.levels.len() > 1;
        self.close_above(0, true);
        let on_wrapper = self.levels[0].menu == self.wrapper && self.bar != 0;
        let n = if self.bar != 0 { with(|t| t.get(self.bar).map_or(0, |m| m.items.len())) } else { 0 };
        let cur = if on_wrapper || self.bar == 0 { None } else { self.levels[0].sel };
        // Crossing an end: the owner may give another menu (MDI); OpOS
        // goes on to the system menu.
        let crossing = match cur {
            None => true,
            Some(p) => (dir < 0 && p == 0) || (dir > 0 && p + 1 >= n),
        };
        if crossing {
            // The menu said to be left: the system menu itself, not the
            // hidden menu holding it.
            let from = if on_wrapper { with(|t| t.get(self.wrapper).and_then(|m| m.items.first()).map_or(0, |i| i.sub)) } else { self.levels[0].menu };
            let mut next = [from, 0, 0];
            let vk = if dir < 0 { VK_LEFT } else { VK_RIGHT };
            send(self.owner, WM_NEXTMENU, vk, next.as_mut_ptr() as isize, false);
            let _ = next;
        }
        let target: Option<(usize, usize)> = if crossing {
            if !on_wrapper && self.wrapper != 0 && self.bar != 0 {
                Some((self.wrapper, 0))
            } else if self.bar != 0 && n > 0 {
                Some((self.bar, if dir < 0 { n - 1 } else { 0 }))
            } else {
                None
            }
        } else {
            let p = cur.unwrap_or(0) as i32 + dir;
            Some((self.bar, p as usize))
        };
        let Some((menu, pos)) = target else { return };
        if menu != self.levels[0].menu {
            if let Some(o) = self.levels[0].sel {
                self.set_hilite(0, o, false);
            }
            self.levels[0].sel = None;
            self.levels[0].menu = menu;
            self.levels[0].sys = menu == self.wrapper;
            BAR.with(|b| *b = (if menu == self.bar { self.bar } else { 0 }, 0));
            bar::redraw(self.owner);
        }
        self.select(0, Some(pos));
        if was_open {
            self.open_sub(0, true);
        }
    }

    fn key(&mut self, vk: usize) {
        let t = self.top();
        let on_bar = self.bar_mode && t == 0;
        match vk {
            VK_DOWN | VK_UP => {
                self.mouse = false;
                if on_bar {
                    if self.levels[0].sel.is_some() {
                        self.open_sub(0, true);
                    }
                    return;
                }
                let s = self.step(t, self.levels[t].sel, if vk == VK_DOWN { 1 } else { -1 });
                if s.is_some() && s != self.levels[t].sel {
                    self.select(t, s);
                }
            }
            VK_RIGHT => {
                self.mouse = false;
                if on_bar {
                    self.bar_move(1);
                    return;
                }
                let sel = self.levels[t].sel.and_then(|p| self.item(t, p));
                if sel.as_ref().is_some_and(|i| i.sub != 0 && !i.disabled()) {
                    self.open_sub(t, true);
                } else if self.bar_mode {
                    self.bar_move(1);
                }
            }
            VK_LEFT => {
                self.mouse = false;
                if on_bar || (self.bar_mode && t == 1) {
                    self.bar_move(-1);
                } else if t > 0 {
                    self.close_top(true);
                }
            }
            VK_RETURN => {
                let Some(p) = self.levels[t].sel else {
                    self.done = true;
                    return;
                };
                let Some(it) = self.item(t, p) else { return };
                if it.sub != 0 && !it.disabled() {
                    self.mouse = false;
                    self.open_sub(t, true);
                } else if it.disabled() || it.separator() {
                    self.done = true;
                } else {
                    self.activate(t, p);
                }
            }
            VK_ESCAPE => {
                if t == 0 {
                    self.done = true;
                } else {
                    self.close_top(true);
                }
            }
            VK_MENU | VK_F10 => self.done = true,
            _ => {}
        }
    }

    /// The items of level `k` whose mnemonic is `c`.
    fn matches(&self, k: usize, c: u16) -> Vec<usize> {
        let up = upper(c);
        with(|t| {
            t.get(self.levels[k].menu)
                .map(|m| m.items.iter().enumerate().filter(|(_, i)| !i.separator() && i.mnemonic() == Some(up)).map(|(p, _)| p).collect())
                .unwrap_or_default()
        })
    }

    /// WM_MENUCHAR for level `k` and what its answer says; false if the
    /// owner ignored it.
    fn menu_char(&mut self, k: usize, c: u16) -> bool {
        let mut flags = if self.is_popup(k) { MF_POPUP } else { 0 };
        if self.levels[k].sys {
            flags |= MF_SYSMENU;
        }
        let r = send(self.owner, WM_MENUCHAR, makelong(u32::from(c), flags), self.levels[k].menu as isize, false) as usize;
        let pos = r & 0xFFFF;
        match (r >> 16) & 0xFFFF {
            MNC_CLOSE => self.done = true,
            MNC_EXECUTE => {
                if pos < self.count(k) {
                    self.select(k, Some(pos));
                    self.activate(k, pos);
                }
            }
            MNC_SELECT => {
                if pos < self.count(k) {
                    self.select(k, Some(pos));
                }
            }
            _ => return false,
        }
        true
    }

    fn chr(&mut self, c: u16) {
        if c < 0x20 {
            return;
        }
        let k = self.top();
        let found = self.matches(k, c);
        match found.len() {
            0 => {
                self.menu_char(k, c);
            }
            1 => {
                let p = found[0];
                if self.item(k, p).is_some_and(|i| i.disabled()) {
                    return;
                }
                if self.levels[k].sel != Some(p) {
                    self.select(k, Some(p));
                }
                self.activate(k, p);
            }
            _ => {
                let cur = self.levels[k].sel;
                let next = found.iter().copied().find(|&p| cur.is_some_and(|c| p > c)).unwrap_or(found[0]);
                self.select(k, Some(next));
            }
        }
    }

    /// The level and item under screen point (x, y): popups first (the top
    /// one first), then the bar.
    fn hit(&self, x: i32, y: i32) -> Option<(usize, Option<usize>)> {
        for k in (0..self.levels.len()).rev() {
            let l = &self.levels[k];
            if l.hwnd == 0 {
                if self.bar_mode && l.menu == self.bar && bar::hit(self.owner, x, y) {
                    return Some((k, bar::item_at(self.owner, x, y)));
                }
                if self.bar_mode && self.bar != 0 && bar::hit(self.owner, x, y) {
                    return Some((k, None));
                }
                continue;
            }
            let Some(i) = query(l.hwnd) else { continue };
            let w = i.window;
            if x < w[0] || x >= w[2] || y < w[1] || y >= w[3] {
                continue;
            }
            let (ix, iy) = (x - w[0] - FRAME, y - w[1] - FRAME);
            let pos = with(|t| t.get(l.menu).and_then(|m| m.items.iter().position(|it| ix >= it.rect[0] && ix < it.rect[2] && iy >= it.rect[1] && iy < it.rect[3])));
            return Some((k, pos));
        }
        None
    }

    fn mouse_msg(&mut self, msg: u32, x: i32, y: i32, time: u32) {
        let hit = self.hit(x, y);
        let msg = if (WM_NCMOUSEMOVE..=WM_NCLAST).contains(&msg) { msg + 0x160 } else { msg };
        match msg {
            WM_MOUSEMOVE => {
                if (x, y) == self.last {
                    return;
                }
                self.last = (x, y);
                let Some((k, Some(p))) = hit else { return };
                if k == 0 && self.bar_mode && !self.is_popup(0) {
                    // Over the bar: with a popup open, the item under the
                    // mouse opens its own.
                    if self.levels.len() > 1 && self.levels[0].sel != Some(p) {
                        self.close_above(0, false);
                        self.mouse = true;
                        self.select(0, Some(p));
                        self.open_sub(0, false);
                    }
                    return;
                }
                if self.levels[k].sel != Some(p) {
                    self.close_above(k, false);
                    self.mouse = true;
                    self.select(k, Some(p));
                    if self.item(k, p).is_some_and(|i| i.sub != 0 && !i.disabled()) {
                        self.open_sub(k, false);
                    }
                } else if self.levels.len() > k + 2 {
                    self.close_above(k + 1, false);
                }
            }
            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_LBUTTONDBLCLK | WM_RBUTTONDBLCLK => match hit {
                None => {
                    // A second press on the icon that opened the system
                    // menu, soon enough to be a double click: its default
                    // item (Close).
                    let soon = self.icon_press.is_some_and(|t| time.wrapping_sub(t) <= crate::input::GetDoubleClickTime());
                    if soon && (msg == WM_LBUTTONDOWN || msg == WM_LBUTTONDBLCLK) && crate::input::hit_test(self.owner, x, y) == crate::input::HTSYSMENU {
                        let k = self.top();
                        let def = with(|t| t.get(self.levels[k].menu).and_then(|m| m.items.iter().position(|i| i.state & MFS_DEFAULT != 0)));
                        if let Some(p) = def.filter(|_| self.is_popup(k)) {
                            self.point = makelong(x as u32, y as u32) as isize;
                            self.activate(k, p);
                            return;
                        }
                    }
                    self.done = true;
                }
                Some((0, Some(p))) if self.bar_mode && !self.is_popup(0) => {
                    if self.levels[0].sel == Some(p) && self.levels.len() > 1 {
                        self.done = true;
                    } else {
                        self.close_above(0, false);
                        self.mouse = true;
                        self.select(0, Some(p));
                        if !self.open_sub(0, false) {
                            self.activate(0, p);
                        }
                    }
                }
                _ => {}
            },
            WM_LBUTTONUP | WM_RBUTTONUP => {
                let Some((k, Some(p))) = hit else { return };
                if k == 0 && self.bar_mode && !self.is_popup(0) {
                    // Released over the bar item it was pressed on: one
                    // without a popup is chosen.
                    let plain = self.item(0, p).is_some_and(|i| i.sub == 0 && !i.disabled() && !i.separator());
                    if plain && self.levels[0].sel == Some(p) && self.levels.len() == 1 {
                        self.point = makelong(x as u32, y as u32) as isize;
                        self.activate(0, p);
                    }
                    return;
                }
                let Some(it) = self.item(k, p) else { return };
                if it.separator() || it.disabled() {
                    return;
                }
                if it.sub != 0 {
                    if self.levels.len() <= k + 1 {
                        self.mouse = true;
                        self.open_sub(k, false);
                    }
                    return;
                }
                self.mouse = true;
                self.point = makelong(x as u32, y as u32) as isize;
                self.activate(k, p);
            }
            _ => {}
        }
    }

    /// The loop: until the menu is done (or its owner goes).
    fn run(&mut self) {
        self.pump();
        // EndMenu takes the capture away first; the popups close after.
        if END.load(Ordering::Acquire) && crate::input::capture() == self.owner {
            crate::input::set_capture(0);
        }
    }

    fn pump(&mut self) {
        while !self.done && !END.load(Ordering::Acquire) {
            if !window::exists(self.owner) || crate::input::capture() != self.owner {
                self.done = true;
                break;
            }
            let mut m = Msg::default();
            // SAFETY: our MSG.
            if unsafe { message::PeekMessageW(&mut m, 0, 0, 0, 1) } == 0 {
                if self.notify {
                    let top = self.levels.iter().rev().find(|l| l.hwnd != 0).map_or(self.owner, |l| l.hwnd);
                    send(self.owner, WM_ENTERIDLE, MSGF_MENU, top as isize, false);
                }
                if self.done || END.load(Ordering::Acquire) {
                    break;
                }
                message::WaitMessage();
                continue;
            }
            if m.message != WM_QUIT && crate::hooks::filtered(&m, MSGF_MENU as i32) {
                continue;
            }
            match m.message {
                WM_QUIT => {
                    message::PostQuitMessage(m.wparam as i32);
                    self.done = true;
                }
                WM_KEYDOWN | WM_SYSKEYDOWN => {
                    // SAFETY: the message taken.
                    unsafe { crate::keyboard::TranslateMessage(&m) };
                    self.key(m.wparam);
                }
                WM_KEYUP | WM_SYSKEYUP => {}
                WM_CHAR | WM_SYSCHAR => self.chr(m.wparam as u16),
                x if (WM_MOUSEMOVE..=WM_MOUSELAST).contains(&x) || (WM_NCMOUSEMOVE..=WM_NCLAST).contains(&x) => self.mouse_msg(x, m.pt[0], m.pt[1], m.time),
                // SAFETY: a message the thread took.
                _ => unsafe {
                    message::DispatchMessageW(&m);
                },
            }
        }
    }

    /// Closes what is open, in Windows's order, and says the menu is
    /// done.
    fn finish(&mut self) {
        self.close_above(0, false);
        if crate::input::capture() == self.owner {
            crate::input::set_capture(0);
        }
        if self.is_popup(0) {
            self.close_top(false);
        } else {
            if let Some(p) = self.levels[0].sel {
                self.set_hilite(0, p, false);
            }
            BAR.with(|b| *b = (0, 0));
            bar::CUES.store(false, Ordering::Relaxed);
            bar::redraw(self.owner);
        }
        send(self.owner, WM_MENUSELECT, makelong(0, 0xFFFF), 0, false);
        if self.notify {
            send(self.owner, WM_EXITMENULOOP, usize::from(!self.bar_mode), 0, false);
        }
    }

    /// Posts the command chosen.
    fn post(&self, root_style: u32) {
        let Some((menu, pos, id, sys)) = self.chosen else { return };
        if sys {
            message::PostMessageW(self.owner, WM_SYSCOMMAND, id as usize, self.point);
        } else if root_style & MNS_NOTIFYBYPOS != 0 {
            message::PostMessageW(self.owner, WM_MENUCOMMAND, pos, menu as isize);
        } else {
            message::PostMessageW(self.owner, WM_COMMAND, (id & 0xFFFF) as usize, 0);
        }
    }
}

/// Claims the menu for this thread (one menu at a time).
fn begin() -> bool {
    let me = current_tid();
    if ACTIVE.compare_exchange(0, me, Ordering::AcqRel, Ordering::Acquire).is_err() {
        return false;
    }
    END.store(false, Ordering::Release);
    true
}

fn end() {
    END.store(false, Ordering::Release);
    ACTIVE.store(0, Ordering::Release);
}

/// TPMPARAMS.
#[repr(C)]
pub struct TpmParams {
    size: u32,
    exclude: [i32; 4],
}

/// Where a popup of `size` goes for TrackPopupMenu at (x, y).
fn place(x: i32, y: i32, size: (i32, i32), flags: u32) -> (i32, i32) {
    let (w, h) = (size.0 + 2 * FRAME, size.1 + 2 * FRAME);
    let (sw, sh) = window::screen();
    let mut px = if flags & TPM_RIGHTALIGN != 0 {
        x - w
    } else if flags & TPM_CENTERALIGN != 0 {
        x - w / 2
    } else {
        x
    };
    let mut py = if flags & TPM_BOTTOMALIGN != 0 {
        y - h
    } else if flags & TPM_VCENTERALIGN != 0 {
        y - h / 2
    } else {
        y
    };
    if px + w > sw {
        px = sw - w;
    }
    if py + h > sh {
        py = if y - h >= 0 { y - h } else { sh - h };
    }
    (px.max(0), py.max(0))
}

/// TrackPopupMenu(Ex).
pub fn track_popup(menu: usize, flags: u32, x: i32, y: i32, owner: usize) -> i32 {
    if !valid(menu) {
        set_error(ERROR_INVALID_MENU_HANDLE);
        return 0;
    }
    if owner == 0 || !window::exists(owner) {
        set_error(ERROR_INVALID_WINDOW_HANDLE);
        return 0;
    }
    if !begin() {
        return 0;
    }
    let notify = flags & TPM_NONOTIFY == 0;
    let sys = with(|t| t.get(menu).is_some_and(|m| m.system));
    let mut tr = Tracker {
        owner,
        notify,
        flags: flags | if sys { TPM_SYSTEM } else { 0 },
        bar: 0,
        wrapper: 0,
        bar_mode: false,
        levels: Vec::new(),
        mouse: true,
        done: false,
        chosen: None,
        point: 0,
        last: crate::cursor::cursor_point(),
        icon_press: None,
    };
    if notify {
        send(owner, WM_ENTERMENULOOP, 1, 0, false);
        send(owner, WM_INITMENU, menu, 0, false);
    }
    crate::input::set_capture(owner);
    if sys {
        bar::system_states(owner, menu);
    }
    if notify {
        send(owner, WM_INITMENUPOPUP, menu, makelong(0, u32::from(sys)) as isize, false);
    }
    if valid(menu) && window::exists(owner) {
        let size = layout(owner, menu);
        let (px, py) = place(x, y, size, flags);
        tr.show(menu, px, py, size, sys);
        if !tr.levels.is_empty() {
            tr.run();
        }
    }
    if !tr.levels.is_empty() {
        tr.finish();
    } else {
        if crate::input::capture() == owner {
            crate::input::set_capture(0);
        }
        send(owner, WM_MENUSELECT, makelong(0, 0xFFFF), 0, false);
        if notify {
            send(owner, WM_EXITMENULOOP, 1, 0, false);
        }
    }
    end();
    let style = with(|t| t.get(menu).map_or(0, |m| m.style));
    match tr.chosen {
        Some((_, _, id, _)) if flags & TPM_RETURNCMD != 0 => id as i32,
        Some(_) => {
            tr.post(style);
            1
        }
        None => i32::from(flags & TPM_RETURNCMD == 0),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn TrackPopupMenuEx(menu: usize, flags: u32, x: i32, y: i32, owner: usize, _params: *const TpmParams) -> i32 {
    track_popup(menu, flags & !TPM_SYSTEM, x, y, owner)
}

#[unsafe(no_mangle)]
pub extern "system" fn TrackPopupMenu(menu: usize, flags: u32, x: i32, y: i32, _reserved: i32, owner: usize, _rect: *const [i32; 4]) -> i32 {
    track_popup(menu, flags & !TPM_SYSTEM, x, y, owner)
}

/// How the bar's menu starts.
pub enum Start {
    /// From the keyboard: SC_KEYMENU's character (0 for Alt or F10 alone,
    /// ' ' for the system menu).
    Key(u16),
    /// From the mouse, pressed at this screen point (on the bar, or on the
    /// system menu's icon if `sys`).
    Mouse(i32, i32, bool),
}

/// DefWindowProc's SC_KEYMENU and SC_MOUSEMENU: the menu bar of `hwnd`'s
/// top-level window (and its system menu).
pub fn track_bar(hwnd: usize, start: Start) {
    let owner = window::top_level(hwnd);
    let bar_menu = bar::bar_of(owner).unwrap_or(0);
    let sysmenu = bar::system_menu(owner, true).unwrap_or(0);
    if bar_menu == 0 && sysmenu == 0 {
        return;
    }
    if !begin() {
        return;
    }
    let wrapper = if sysmenu != 0 {
        let w = create(false);
        with(|t| {
            if let Some(m) = t.get_mut(w) {
                m.items.push(Item { ty: 0, state: 0, id: sysmenu as u32, sub: sysmenu, ..Default::default() });
            }
        });
        w
    } else {
        0
    };
    let root = if bar_menu != 0 { bar_menu } else { wrapper };
    let mut tr = Tracker {
        owner,
        notify: true,
        flags: 0,
        bar: bar_menu,
        wrapper,
        bar_mode: true,
        levels: vec![Level { menu: root, hwnd: 0, sel: None, sys: root == wrapper }],
        mouse: matches!(start, Start::Mouse(..)),
        done: false,
        chosen: None,
        point: 0,
        last: crate::cursor::cursor_point(),
        icon_press: None,
    };
    if matches!(start, Start::Key(_)) {
        bar::CUES.store(true, Ordering::Relaxed);
    }
    BAR.with(|b| *b = (if root == bar_menu { bar_menu } else { 0 }, 0));
    send(owner, WM_ENTERMENULOOP, 0, 0, false);
    send(owner, WM_INITMENU, root, 0, false);
    crate::input::set_capture(owner);
    match start {
        Start::Key(c) => {
            if c == u16::from(b' ') && wrapper != 0 {
                tr.to_wrapper();
                tr.select(0, Some(0));
                tr.open_sub(0, true);
            } else if c == 0 {
                tr.select(0, Some(0));
            } else {
                let found = tr.matches(0, c);
                match found.first() {
                    None => {
                        if !tr.menu_char(0, c) {
                            tr.done = true;
                        }
                    }
                    Some(&p) => {
                        if tr.item(0, p).is_some_and(|i| i.disabled()) {
                            tr.done = true;
                        } else {
                            tr.select(0, Some(p));
                            tr.activate(0, p);
                        }
                    }
                }
            }
        }
        Start::Mouse(x, y, sys) => {
            if sys && wrapper != 0 {
                tr.icon_press = Some(message::GetMessageTime() as u32);
                tr.to_wrapper();
                tr.select(0, Some(0));
                tr.open_sub(0, false);
            } else if let Some(p) = bar::item_at(owner, x, y) {
                tr.select(0, Some(p));
                if !tr.open_sub(0, false) {
                    // An item without a popup: chosen when the button goes
                    // up over it (the loop sees the release).
                }
            } else {
                tr.done = true;
            }
        }
    }
    if !tr.done {
        tr.run();
    }
    tr.finish();
    end();
    if wrapper != 0 {
        with(|t| {
            if let Some(m) = t.get_mut(wrapper) {
                m.items.clear();
            }
            t.destroy(wrapper, 0);
        });
    }
    let style = with(|t| t.get(root).map_or(0, |m| m.style));
    tr.post(style);
}

impl Tracker {
    /// Makes the bar's level the hidden menu holding the system menu.
    fn to_wrapper(&mut self) {
        self.levels[0].menu = self.wrapper;
        self.levels[0].sys = true;
        BAR.with(|b| *b = (0, 0));
    }
}
