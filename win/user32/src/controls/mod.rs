//! user32's own window classes, the standard controls: BUTTON, STATIC,
//! EDIT, LISTBOX, COMBOBOX (with its ComboLBox drop-down list) and
//! SCROLLBAR.
//!
//! The classes are registered for every process as it attaches user32
//! (as system classes: any module finds them after its own classes of the
//! name, and instance 0 asks for them), with the class information
//! measured on Windows 11 (win/tests/c/ctlbutton.c). Each class has two
//! window procedures, like Windows's: windows that CreateWindowExA makes
//! get the ANSI one (IsWindowUnicode is then FALSE), CreateWindowExW's the
//! Unicode one. Both are entries to one procedure that takes the kind of
//! the message as an argument, and [`dual`] lets `procs::call` hand a
//! message of the other kind straight to it: the controls' own messages
//! that carry text (LB_ADDSTRING, EM_REPLACESEL, CB_GETLBTEXT...) are read
//! and written in the caller's kind without a conversion layer.
//!
//! A control keeps its state in memory its window's extra bytes point to
//! (allocated on WM_NCCREATE, freed on WM_NCDESTROY), and user32 also
//! keeps, for each such window, the state and its kind: a control is
//! known by what its procedure made, not by its class name (a superclass
//! of a scroll bar or combo box is one, measured), and what a program
//! writes into the extra bytes is never taken for a state. It talks to its parent
//! with WM_COMMAND notifications and WM_CTLCOLOR* in Windows's order, and
//! draws itself through [`draw`]: the theme's shapes into a canvas, text
//! with gdi32, then one copy to the window. How it looks differs from
//! Windows on purpose (ARCHITECTURE.md lists the differences); sizes and
//! positions that programs can measure do not.

pub mod button;
pub mod combo;
pub mod draw;
pub mod edit;
pub mod listbox;
pub mod scrollbar;
pub mod static_ctl;

use crate::sys::*;
use alloc::boxed::Box;
use alloc::vec::Vec;
use opos_winabi::user as abi;

pub const WM_CTLCOLORMSGBOX: u32 = 0x0132;
pub const WM_CTLCOLOREDIT: u32 = 0x0133;
pub const WM_CTLCOLORLISTBOX: u32 = 0x0134;
pub const WM_CTLCOLORBTN: u32 = 0x0135;
pub const WM_CTLCOLORDLG: u32 = 0x0136;
pub const WM_CTLCOLORSCROLLBAR: u32 = 0x0137;
pub const WM_CTLCOLORSTATIC: u32 = 0x0138;

pub const WM_COMMAND: u32 = 0x0111;
pub const WM_GETDLGCODE: u32 = 0x0087;
pub const WM_SETFONT: u32 = 0x0030;
pub const WM_GETFONT: u32 = 0x0031;
pub const WM_ENABLE: u32 = 0x000A;
pub const WM_SETFOCUS: u32 = 0x0007;
pub const WM_KILLFOCUS: u32 = 0x0008;
pub const WM_PAINT: u32 = 0x000F;
pub const WM_ERASEBKGND: u32 = 0x0014;
pub const WM_PRINTCLIENT: u32 = 0x0318;
pub const WM_NCCREATE: u32 = 0x0081;
pub const WM_NCDESTROY: u32 = 0x0082;
pub const WM_CREATE: u32 = 0x0001;
pub const WM_DESTROY: u32 = 0x0002;
pub const WM_SIZE: u32 = 0x0005;
pub const WM_SETTEXT: u32 = 0x000C;
pub const WM_GETTEXT: u32 = 0x000D;
pub const WM_GETTEXTLENGTH: u32 = 0x000E;
pub const WM_NCHITTEST: u32 = 0x0084;
pub const WM_CAPTURECHANGED: u32 = 0x0215;
pub const WM_CANCELMODE: u32 = 0x001F;
pub const WM_KEYDOWN: u32 = 0x0100;
pub const WM_KEYUP: u32 = 0x0101;
pub const WM_CHAR: u32 = 0x0102;
pub const WM_SYSKEYDOWN: u32 = 0x0104;
pub const WM_SYSKEYUP: u32 = 0x0105;
pub const WM_SYSCHAR: u32 = 0x0106;
pub const WM_TIMER: u32 = 0x0113;
pub const WM_HSCROLL: u32 = 0x0114;
pub const WM_VSCROLL: u32 = 0x0115;
pub const WM_MOUSEMOVE: u32 = 0x0200;
pub const WM_LBUTTONDOWN: u32 = 0x0201;
pub const WM_LBUTTONUP: u32 = 0x0202;
pub const WM_LBUTTONDBLCLK: u32 = 0x0203;
pub const WM_RBUTTONDOWN: u32 = 0x0204;
pub const WM_RBUTTONUP: u32 = 0x0205;
pub const WM_MOUSEWHEEL: u32 = 0x020A;
pub const WM_STYLECHANGED: u32 = 0x007D;
pub const WM_STYLECHANGING: u32 = 0x007C;
pub const WM_WINDOWPOSCHANGED: u32 = 0x0047;
pub const WM_SHOWWINDOW: u32 = 0x0018;
pub const WM_DRAWITEM: u32 = 0x002B;
pub const WM_MEASUREITEM: u32 = 0x002C;
pub const WM_DELETEITEM: u32 = 0x002D;
pub const WM_VKEYTOITEM: u32 = 0x002E;
pub const WM_CHARTOITEM: u32 = 0x002F;
pub const WM_COMPAREITEM: u32 = 0x0039;
pub const WM_CONTEXTMENU: u32 = 0x007B;
pub const WM_UNDO: u32 = 0x0304;
pub const WM_CUT: u32 = 0x0300;
pub const WM_COPY: u32 = 0x0301;
pub const WM_PASTE: u32 = 0x0302;
pub const WM_CLEAR: u32 = 0x0303;
pub const WM_SYSTIMER: u32 = 0x0118;
pub const WM_MOUSEACTIVATE: u32 = 0x0021;

pub const DLGC_WANTARROWS: isize = 0x0001;
pub const DLGC_WANTTAB: isize = 0x0002;
pub const DLGC_WANTALLKEYS: isize = 0x0004;
pub const DLGC_HASSETSEL: isize = 0x0008;
pub const DLGC_DEFPUSHBUTTON: isize = 0x0010;
pub const DLGC_UNDEFPUSHBUTTON: isize = 0x0020;
pub const DLGC_RADIOBUTTON: isize = 0x0040;
pub const DLGC_WANTCHARS: isize = 0x0080;
pub const DLGC_STATIC: isize = 0x0100;
pub const DLGC_BUTTON: isize = 0x2000;

pub const WS_CHILD: u32 = 0x4000_0000;
pub const WS_VISIBLE: u32 = 0x1000_0000;
pub const WS_DISABLED: u32 = 0x0800_0000;
pub const WS_BORDER: u32 = 0x0080_0000;
pub const WS_VSCROLL: u32 = 0x0020_0000;
pub const WS_HSCROLL: u32 = 0x0010_0000;
pub const WS_GROUP: u32 = 0x0002_0000;
pub const WS_TABSTOP: u32 = 0x0001_0000;
pub const WS_EX_CLIENTEDGE: u32 = 0x0200;

pub const MK_SHIFT: usize = 4;
pub const MK_CONTROL: usize = 8;

pub const VK_SHIFT: u8 = 0x10;
pub const VK_CONTROL: u8 = 0x11;
pub const VK_MENU: u8 = 0x12;

// ------------------------------------------------------------ classes ----

/// The one procedure of a class: (window, message, wParam, lParam,
/// whether the message is ANSI).
pub type Worker = unsafe fn(usize, u32, usize, isize, bool) -> isize;

macro_rules! entries {
    ($($w:ident, $a:ident => $f:path;)*) => {
        $(
            unsafe extern "system" fn $w(h: usize, m: u32, wp: usize, lp: isize) -> isize {
                // SAFETY: forwarded.
                unsafe { $f(h, m, wp, lp, false) }
            }
            unsafe extern "system" fn $a(h: usize, m: u32, wp: usize, lp: isize) -> isize {
                // SAFETY: forwarded.
                unsafe { $f(h, m, wp, lp, true) }
            }
        )*
    };
}

entries! {
    button_w, button_a => button::proc_;
    static_w, static_a => static_ctl::proc_;
    edit_w, edit_a => edit::proc_;
    listbox_w, listbox_a => listbox::proc_;
    combo_w, combo_a => combo::proc_;
    combolbox_w, combolbox_a => listbox::proc_;
    scrollbar_w, scrollbar_a => scrollbar::proc_;
}

type Entry = unsafe extern "system" fn(usize, u32, usize, isize) -> isize;

struct Class {
    name: &'static str,
    style: u32,
    wnd_extra: i32,
    cursor: usize,
    w: Entry,
    a: Entry,
    worker: Worker,
}

const IDC_ARROW: usize = 32512;
const IDC_IBEAM: usize = 32513;

/// The classes as Windows 11 has them (GetClassInfoEx: style, window
/// bytes, cursor; no icon, background or menu).
const CLASSES: [Class; 7] = [
    Class { name: "Button", style: 0x8B, wnd_extra: 8, cursor: IDC_ARROW, w: button_w, a: button_a, worker: button::proc_ },
    Class { name: "Static", style: 0x88, wnd_extra: 8, cursor: IDC_ARROW, w: static_w, a: static_a, worker: static_ctl::proc_ },
    Class { name: "Edit", style: 0x88, wnd_extra: 8, cursor: IDC_IBEAM, w: edit_w, a: edit_a, worker: edit::proc_ },
    Class { name: "ListBox", style: 0x88, wnd_extra: 8, cursor: IDC_ARROW, w: listbox_w, a: listbox_a, worker: listbox::proc_ },
    Class { name: "ComboBox", style: 0x8B, wnd_extra: 8, cursor: IDC_ARROW, w: combo_w, a: combo_a, worker: combo::proc_ },
    Class { name: "ComboLBox", style: 0x808, wnd_extra: 8, cursor: IDC_ARROW, w: combolbox_w, a: combolbox_a, worker: listbox::proc_ },
    Class { name: "ScrollBar", style: 0x88, wnd_extra: 80, cursor: IDC_ARROW, w: scrollbar_w, a: scrollbar_a, worker: scrollbar::proc_ },
];

/// Registers the classes for this process (user32's process attach).
pub fn register() {
    for c in &CLASSES {
        let name: Vec<u16> = c.name.encode_utf16().collect();
        let info = abi::ClassInfo {
            style: c.style,
            flags: abi::UNICODE | abi::SYSTEM_CLASS,
            wndproc: c.w as usize as u64,
            wndproc_ansi: c.a as usize as u64,
            wnd_extra: c.wnd_extra,
            cursor: crate::input::LoadCursorW(0, c.cursor) as u64,
            ..Default::default()
        };
        let mut atom = 0u64;
        // SAFETY: valid structures and the name's units.
        unsafe { NtUserRegisterClass(&info as *const _ as usize, name.as_ptr() as usize, name.len(), &mut atom as *mut u64 as usize) };
    }
}

/// The procedure behind one of the classes' entries.
pub fn dual(p: usize) -> Option<Worker> {
    CLASSES.iter().find(|c| c.w as usize == p || c.a as usize == p).map(|c| c.worker)
}

/// The Unicode entry of class `name`'s procedure (superclassing helpers).
pub fn entry_of(worker: Worker) -> usize {
    CLASSES.iter().find(|c| c.worker as usize == worker as usize).map_or(0, |c| c.w as usize)
}

// -------------------------------------------------------------- state ----

/// The controls of this process: window, state, the state's kind.
static STATES: crate::sys::Lock<alloc::collections::BTreeMap<usize, (usize, core::any::TypeId)>> =
    crate::sys::Lock::new(alloc::collections::BTreeMap::new());

/// The state a control keeps (allocated on WM_NCCREATE), if `h` is a
/// control whose state is a `T`.
pub fn state<T: 'static>(h: usize) -> Option<&'static mut T> {
    let p = STATES.with(|m| m.get(&h).filter(|e| e.1 == core::any::TypeId::of::<T>()).map(|e| e.0))? as *mut T;
    // SAFETY: the state `attach` made for this window with this type; it
    // lives until WM_NCDESTROY, and only its own thread uses it.
    Some(unsafe { &mut *p })
}

/// Whether `h` is a control whose state is a `T` (whatever its class).
pub fn is<T: 'static>(h: usize) -> bool {
    STATES.with(|m| m.get(&h).is_some_and(|e| e.1 == core::any::TypeId::of::<T>()))
}

/// Allocates a control's state and stores the pointer in its window.
pub fn attach<T: 'static>(h: usize, v: T) -> bool {
    let p = Box::into_raw(Box::new(v));
    crate::window::SetWindowLongPtrW(h, 0, p as isize);
    if crate::window::GetWindowLongPtrW(h, 0) != p as usize {
        // SAFETY: the box made above.
        drop(unsafe { Box::from_raw(p) });
        return false;
    }
    let old = STATES.with(|m| m.insert(h, (p as usize, core::any::TypeId::of::<T>())));
    debug_assert!(old.is_none());
    true
}

/// Frees a control's state (WM_NCDESTROY).
pub fn detach<T: 'static>(h: usize) {
    let Some(p) = STATES.with(|m| {
        let e = m.get(&h).filter(|e| e.1 == core::any::TypeId::of::<T>()).map(|e| e.0);
        if e.is_some() {
            m.remove(&h);
        }
        e
    }) else {
        return;
    };
    crate::window::SetWindowLongPtrW(h, 0, 0);
    // SAFETY: the box `attach` made.
    drop(unsafe { Box::from_raw(p as *mut T) });
}

// --------------------------------------------------------- the parent ----

pub fn info(h: usize) -> Option<abi::WindowInfo> {
    query(h)
}

pub fn style(h: usize) -> u32 {
    query(h).map_or(0, |i| i.style)
}

pub fn ex_style(h: usize) -> u32 {
    query(h).map_or(0, |i| i.ex_style)
}

pub fn id(h: usize) -> u32 {
    query(h).map_or(0, |i| i.id as u32)
}

/// The window a control tells things (GetParent: the parent of a child,
/// the owner of a pop-up).
pub fn parent(h: usize) -> usize {
    crate::window::GetParent(h)
}

pub fn makewparam(lo: u32, hi: u32) -> usize {
    ((lo & 0xFFFF) | ((hi & 0xFFFF) << 16)) as usize
}

pub fn makelong(lo: i32, hi: i32) -> isize {
    ((lo as u32 & 0xFFFF) | ((hi as u32 & 0xFFFF) << 16)) as i32 as isize
}

pub fn send(h: usize, msg: u32, wp: usize, lp: isize) -> isize {
    crate::window::send(h, msg, wp, lp, false)
}

/// WM_COMMAND with notification `code` to the control's parent.
pub fn notify(h: usize, code: u32) {
    notify_to(parent(h), h, code);
}

pub fn notify_to(p: usize, h: usize, code: u32) {
    if p != 0 {
        send(p, WM_COMMAND, makewparam(id(h), code), h as isize);
    }
}

/// Whether the window still exists (a notification's receiver may have
/// destroyed it).
pub fn alive(h: usize) -> bool {
    crate::window::exists(h)
}

/// The brush a control paints its background with: what its parent
/// answers WM_CTLCOLOR* `msg` with (having set the DC's colours), or
/// DefWindowProc's.
pub fn ctlcolor(h: usize, hdc: usize, msg: u32) -> usize {
    ctlcolor_from(parent(h), h, hdc, msg)
}

pub fn ctlcolor_from(p: usize, h: usize, hdc: usize, msg: u32) -> usize {
    if p != 0 {
        let b = send(p, msg, hdc, h as isize) as usize;
        if b != 0 {
            return b;
        }
    }
    def_ctlcolor(msg, hdc) as usize
}

const COLOR_SCROLLBAR: i32 = 0;
const COLOR_WINDOW: i32 = 5;
const COLOR_WINDOWTEXT: i32 = 8;
const COLOR_BTNFACE: i32 = 15;

/// DefWindowProc's WM_CTLCOLOR* (measured: edit controls and list boxes
/// get the window colours, the others the button face; the text is
/// COLOR_WINDOWTEXT and the background mode is left alone).
pub fn def_ctlcolor(msg: u32, hdc: usize) -> isize {
    let bk = match msg {
        WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => COLOR_WINDOW,
        WM_CTLCOLORSCROLLBAR => COLOR_SCROLLBAR,
        _ => COLOR_BTNFACE,
    };
    // SAFETY: plain calls on the caller's DC.
    unsafe {
        draw::SetTextColor(hdc, crate::paint::GetSysColor(COLOR_WINDOWTEXT));
        draw::SetBkColor(hdc, crate::paint::GetSysColor(bk));
    }
    crate::paint::GetSysColorBrush(bk) as isize
}

// --------------------------------------------------------------- text ----

/// A string argument of a message (NUL-terminated, of the kind `ansi`
/// says).
///
/// # Safety
/// `lp` is null or a terminated string.
pub unsafe fn text_arg(lp: isize, ansi: bool) -> Vec<u16> {
    if lp == 0 {
        return Vec::new();
    }
    // SAFETY: the caller's string.
    unsafe { if ansi { to_wide(bytes_z(lp as *const u8)) } else { wide_z(lp as *const u16).to_vec() } }
}

/// Copies `s` and a NUL into a buffer of unknown size (LB_GETTEXT and
/// kin); returns the length written in the caller's units.
///
/// # Safety
/// `lp` has room for the text and a NUL.
pub unsafe fn text_out(lp: isize, ansi: bool, s: &[u16]) -> isize {
    if lp == 0 {
        return 0;
    }
    // SAFETY: as for the caller.
    unsafe {
        if ansi {
            let a = to_ansi(s);
            core::ptr::copy_nonoverlapping(a.as_ptr(), lp as *mut u8, a.len());
            (lp as *mut u8).add(a.len()).write(0);
            a.len() as isize
        } else {
            core::ptr::copy_nonoverlapping(s.as_ptr(), lp as *mut u16, s.len());
            (lp as *mut u16).add(s.len()).write(0);
            s.len() as isize
        }
    }
}

/// The length of `s` in the caller's units.
pub fn text_len(s: &[u16], ansi: bool) -> isize {
    if ansi { to_ansi(s).len() as isize } else { s.len() as isize }
}

/// The window's text (as DefWindowProc keeps it).
pub fn window_text(h: usize) -> Vec<u16> {
    crate::window::kernel_text(h).unwrap_or_default()
}

/// Upper case of a UTF-16 unit, for comparisons without case (Latin
/// letters and Latin-1's).
pub fn upper(c: u16) -> u16 {
    match c {
        0x61..=0x7A => c - 0x20,
        0xE0..=0xFE if c != 0xF7 => c - 0x20,
        _ => c,
    }
}

/// Compares without case (as lstrcmpi does for the controls' sorting and
/// searching: CompareString with NORM_IGNORECASE; the letters before the
/// other characters as Windows's word sort puts them).
pub fn compare_nocase(a: &[u16], b: &[u16]) -> core::cmp::Ordering {
    let mut i = 0;
    loop {
        match (a.get(i), b.get(i)) {
            (None, None) => return core::cmp::Ordering::Equal,
            (None, Some(_)) => return core::cmp::Ordering::Less,
            (Some(_), None) => return core::cmp::Ordering::Greater,
            (Some(&x), Some(&y)) => {
                let (x, y) = (sort_key(x), sort_key(y));
                if x != y {
                    return x.cmp(&y);
                }
            }
        }
        i += 1;
    }
}

/// Where a character sorts: punctuation and symbols, then digits, then
/// letters (without case), as the word sort of CompareString orders the
/// ASCII characters.
fn sort_key(c: u16) -> u32 {
    let u = upper(c);
    match u {
        0x30..=0x39 => 0x1000 + u32::from(u),
        0x41..=0x5A => 0x2000 + u32::from(u),
        0xC0..=0xDE => 0x2000 + u32::from(u),
        _ => u32::from(u),
    }
}

/// Whether `s` begins with `prefix`, without case.
pub fn starts_nocase(s: &[u16], prefix: &[u16]) -> bool {
    s.len() >= prefix.len() && s.iter().zip(prefix).all(|(&a, &b)| upper(a) == upper(b))
}

pub fn eq_nocase(a: &[u16], b: &[u16]) -> bool {
    a.len() == b.len() && starts_nocase(a, b)
}

// --------------------------------------------------------------- keys ----

pub fn key_down(vk: u8) -> bool {
    crate::keyboard::GetKeyState(i32::from(vk)) < 0
}

/// Takes the capture (if the window has not), so that releasing it tells
/// the window WM_CAPTURECHANGED as Windows's controls do.
pub fn grab(h: usize) {
    if crate::input::capture() != h {
        crate::input::set_capture(h);
    }
}

pub fn release() {
    crate::input::set_capture(0);
}

pub fn has_capture(h: usize) -> bool {
    crate::input::capture() == h
}

pub fn focus() -> usize {
    crate::focus::focus()
}

pub fn set_focus(h: usize) {
    crate::focus::set_focus(h);
}

pub fn visible(h: usize) -> bool {
    crate::window::visible(h)
}

pub fn client_size(h: usize) -> (i32, i32) {
    query(h).map_or((0, 0), |i| (i.client[2] - i.client[0], i.client[3] - i.client[1]))
}

pub fn invalidate(h: usize, erase: bool) {
    // SAFETY: a null rectangle.
    unsafe { crate::paint::InvalidateRect(h, core::ptr::null(), i32::from(erase)) };
}

pub fn invalidate_rect(h: usize, r: [i32; 4], erase: bool) {
    // SAFETY: a valid rectangle.
    unsafe { crate::paint::InvalidateRect(h, &r, i32::from(erase)) };
}

pub fn update(h: usize) {
    crate::paint::UpdateWindow(h);
}

/// Sets the style without WM_STYLECHANGING/WM_STYLECHANGED (BM_SETSTYLE,
/// the scroll bars' bits).
pub fn set_style(h: usize, style: u32) {
    crate::window::set_style_quietly(h, style);
}

pub fn lo(v: isize) -> i32 {
    v as i16 as i32
}

pub fn hi(v: isize) -> i32 {
    (v >> 16) as i16 as i32
}

// ----------------------------------------------------- dialog units ----

/// The dialog base units (measured: 8 by 16 on Windows 11,
/// win/tests/c/fontenum.c). They are Windows's, not worked out from
/// OpOS's system font (whose letters average a little narrower, which
/// would give 7): programs size windows by them, and with Windows's units
/// they get Windows's sizes, which OpOS's text fits.
#[unsafe(no_mangle)]
pub extern "system" fn GetDialogBaseUnits() -> i32 {
    makelong(8, 16) as i32
}
