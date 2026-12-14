//! What comdlg32 calls in the system's other DLLs, and the structures and
//! constants that go with them.

#![allow(dead_code)]

use alloc::vec::Vec;

pub type DlgProc = unsafe extern "system" fn(usize, u32, usize, isize) -> isize;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn GetLastError() -> u32;
    pub fn SetLastError(e: u32);
    pub fn FindFirstFileW(name: *const u16, data: *mut FindData) -> usize;
    pub fn FindNextFileW(h: usize, data: *mut FindData) -> i32;
    pub fn FindClose(h: usize) -> i32;
    pub fn GetFileAttributesW(name: *const u16) -> u32;
    pub fn GetCurrentDirectoryW(size: u32, buf: *mut u16) -> u32;
    pub fn SetCurrentDirectoryW(name: *const u16) -> i32;
    pub fn GetLogicalDrives() -> u32;
    pub fn FindResourceW(module: usize, name: usize, ty: usize) -> usize;
    pub fn LoadResource(module: usize, entry: usize) -> usize;
    pub fn LockResource(data: usize) -> *const u8;
}

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn DialogBoxIndirectParamW(inst: usize, tpl: *const u8, owner: usize, proc_: DlgProc, param: isize) -> isize;
    pub fn CreateDialogIndirectParamW(inst: usize, tpl: *const u8, owner: usize, proc_: DlgProc, param: isize) -> usize;
    pub fn EndDialog(h: usize, result: isize) -> i32;
    pub fn GetDlgItem(h: usize, id: i32) -> usize;
    pub fn GetDlgCtrlID(h: usize) -> i32;
    pub fn SetDlgItemTextW(h: usize, id: i32, text: *const u16) -> i32;
    pub fn GetDlgItemTextW(h: usize, id: i32, buf: *mut u16, len: i32) -> u32;
    pub fn SendMessageW(h: usize, msg: u32, wp: usize, lp: isize) -> isize;
    pub fn SendDlgItemMessageW(h: usize, id: i32, msg: u32, wp: usize, lp: isize) -> isize;
    pub fn PostMessageW(h: usize, msg: u32, wp: usize, lp: isize) -> i32;
    pub fn SetWindowLongPtrW(h: usize, index: i32, v: isize) -> isize;
    pub fn GetWindowLongPtrW(h: usize, index: i32) -> isize;
    pub fn GetWindowLongW(h: usize, index: i32) -> i32;
    pub fn MessageBoxW(owner: usize, text: *const u16, caption: *const u16, style: u32) -> i32;
    pub fn ShowWindow(h: usize, cmd: i32) -> i32;
    pub fn EnableWindow(h: usize, enable: i32) -> i32;
    pub fn IsWindowEnabled(h: usize) -> i32;
    pub fn IsWindow(h: usize) -> i32;
    pub fn IsDlgButtonChecked(h: usize, id: i32) -> u32;
    pub fn CheckDlgButton(h: usize, id: i32, check: u32) -> i32;
    pub fn CheckRadioButton(h: usize, first: i32, last: i32, id: i32) -> i32;
    pub fn SetFocus(h: usize) -> usize;
    pub fn GetFocus() -> usize;
    pub fn GetParent(h: usize) -> usize;
    pub fn GetWindowRect(h: usize, r: *mut Rect) -> i32;
    pub fn GetClientRect(h: usize, r: *mut Rect) -> i32;
    pub fn SetWindowPos(h: usize, after: usize, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> i32;
    pub fn MapWindowPoints(from: usize, to: usize, pts: *mut Rect, n: u32) -> i32;
    pub fn SetWindowTextW(h: usize, text: *const u16) -> i32;
    pub fn GetWindowTextW(h: usize, buf: *mut u16, len: i32) -> i32;
    pub fn DestroyWindow(h: usize) -> i32;
    pub fn RegisterWindowMessageW(name: *const u16) -> u32;
    pub fn FillRect(dc: usize, r: *const Rect, brush: usize) -> i32;
    pub fn DrawTextW(dc: usize, text: *const u16, len: i32, r: *mut Rect, format: u32) -> i32;
    pub fn GetSysColor(index: i32) -> u32;
    pub fn InvalidateRect(h: usize, r: *const Rect, erase: i32) -> i32;
    pub fn MessageBeep(kind: u32) -> i32;
    pub fn SendNotifyMessageW(h: usize, msg: u32, wp: usize, lp: isize) -> i32;
    pub fn MapDialogRect(h: usize, r: *mut Rect) -> i32;
    pub fn SetCapture(h: usize) -> usize;
    pub fn ReleaseCapture() -> i32;
    pub fn BeginPaint(h: usize, ps: *mut PaintStruct) -> usize;
    pub fn EndPaint(h: usize, ps: *const PaintStruct) -> i32;
    pub fn CallWindowProcW(proc_: usize, h: usize, msg: u32, wp: usize, lp: isize) -> isize;
    pub fn DrawFocusRect(dc: usize, r: *const Rect) -> i32;
    pub fn GetDC(h: usize) -> usize;
    pub fn ReleaseDC(h: usize, dc: usize) -> i32;
    pub fn GetWindow(h: usize, cmd: u32) -> usize;
    pub fn SetDlgItemInt(h: usize, id: i32, v: u32, signed: i32) -> i32;
}

#[link(name = "gdi32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn CreateSolidBrush(color: u32) -> usize;
    pub fn CreatePen(style: i32, width: i32, color: u32) -> usize;
    pub fn DeleteObject(h: usize) -> i32;
    pub fn SelectObject(dc: usize, h: usize) -> usize;
    pub fn GetStockObject(i: i32) -> usize;
    pub fn SetTextColor(dc: usize, c: u32) -> u32;
    pub fn SetBkMode(dc: usize, mode: i32) -> i32;
    pub fn Rectangle(dc: usize, l: i32, t: i32, r: i32, b: i32) -> i32;
    pub fn RoundRect(dc: usize, l: i32, t: i32, r: i32, b: i32, w: i32, h: i32) -> i32;
    pub fn Polygon(dc: usize, pts: *const [i32; 2], n: i32) -> i32;
    pub fn MoveToEx(dc: usize, x: i32, y: i32, old: *mut [i32; 2]) -> i32;
    pub fn LineTo(dc: usize, x: i32, y: i32) -> i32;
    pub fn SetDIBitsToDevice(
        dc: usize, x: i32, y: i32, w: u32, h: u32, sx: i32, sy: i32, start: u32, lines: u32, bits: *const u8, bmi: *const u8, usage: u32,
    ) -> i32;
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

/// PAINTSTRUCT.
#[repr(C)]
#[derive(Default)]
pub struct PaintStruct {
    pub dc: usize,
    pub erase: i32,
    pub paint: Rect,
    pub restore: i32,
    pub inc_update: i32,
    pub reserved: [u8; 32],
}

/// BITMAPINFOHEADER.
#[repr(C)]
#[derive(Default)]
pub struct BitmapInfoHeader {
    pub size: u32,
    pub width: i32,
    pub height: i32,
    pub planes: u16,
    pub bit_count: u16,
    pub compression: u32,
    pub size_image: u32,
    pub x_ppm: i32,
    pub y_ppm: i32,
    pub clr_used: u32,
    pub clr_important: u32,
}

/// WIN32_FIND_DATAW (its FILETIMEs are pairs of DWORDs: 4-aligned, so
/// the name starts at byte 44; the declaration checks its layout).
pub use opos_winabi::find::FindDataW as FindData;

/// DRAWITEMSTRUCT.
#[repr(C)]
pub struct DrawItem {
    pub ctl_type: u32,
    pub ctl_id: u32,
    pub item_id: u32,
    pub action: u32,
    pub state: u32,
    pub item: usize,
    pub dc: usize,
    pub rect: Rect,
    pub data: usize,
}

/// MEASUREITEMSTRUCT.
#[repr(C)]
pub struct MeasureItem {
    pub ctl_type: u32,
    pub ctl_id: u32,
    pub item_id: u32,
    pub width: u32,
    pub height: u32,
    pub data: usize,
}

/// NMHDR.
#[repr(C)]
pub struct Nmhdr {
    pub from: usize,
    pub id: usize,
    pub code: u32,
}

/// OFNOTIFYW (and A: the same layout).
#[repr(C)]
pub struct OfNotify {
    pub hdr: Nmhdr,
    pub ofn: usize,
    pub file: usize,
}

// Messages.
pub const WM_SETFONT: u32 = 0x0030;
pub const WM_GETFONT: u32 = 0x0031;
pub const WM_CLOSE: u32 = 0x0010;
pub const WM_DESTROY: u32 = 0x0002;
pub const WM_NOTIFY: u32 = 0x004E;
pub const WM_HELP: u32 = 0x0053;
pub const WM_INITDIALOG: u32 = 0x0110;
pub const WM_COMMAND: u32 = 0x0111;
pub const WM_DRAWITEM: u32 = 0x002B;
pub const WM_MEASUREITEM: u32 = 0x002C;
pub const WM_CHARTOITEM: u32 = 0x002F;
pub const WM_VKEYTOITEM: u32 = 0x002E;
pub const WM_USER: u32 = 0x0400;
pub const WM_PAINT: u32 = 0x000F;
pub const WM_ERASEBKGND: u32 = 0x0014;
pub const WM_SETFOCUS: u32 = 0x0007;
pub const WM_KILLFOCUS: u32 = 0x0008;
pub const WM_GETDLGCODE: u32 = 0x0087;
pub const WM_KEYDOWN: u32 = 0x0100;
pub const WM_MOUSEMOVE: u32 = 0x0200;
pub const WM_LBUTTONDOWN: u32 = 0x0201;
pub const WM_LBUTTONUP: u32 = 0x0202;
pub const WM_CAPTURECHANGED: u32 = 0x0215;
pub const MK_LBUTTON: usize = 0x1;
pub const DLGC_WANTARROWS: isize = 0x1;
pub const WM_NEXTDLGCTL: u32 = 0x0028;
pub const DM_SETDEFID: u32 = 0x0401;
pub const EM_SETSEL: u32 = 0x00B1;
pub const EM_LIMITTEXT: u32 = 0x00C5;
pub const BM_SETCHECK: u32 = 0x00F1;
pub const BM_GETCHECK: u32 = 0x00F0;

pub const LB_ADDSTRING: u32 = 0x0180;
pub const LB_RESETCONTENT: u32 = 0x0184;
pub const LB_SETCURSEL: u32 = 0x0186;
pub const LB_GETSEL: u32 = 0x0187;
pub const LB_GETCURSEL: u32 = 0x0188;
pub const LB_GETCOUNT: u32 = 0x018B;
pub const LB_SETTOPINDEX: u32 = 0x0197;
pub const LB_GETITEMDATA: u32 = 0x0199;
pub const LB_SETITEMDATA: u32 = 0x019A;
pub const LB_SETCARETINDEX: u32 = 0x019E;
pub const LB_GETCARETINDEX: u32 = 0x019F;
pub const CB_ADDSTRING: u32 = 0x0143;
pub const CB_GETCURSEL: u32 = 0x0147;
pub const CB_GETITEMDATA: u32 = 0x0150;
pub const CB_SETITEMDATA: u32 = 0x0151;
pub const CB_RESETCONTENT: u32 = 0x014B;
pub const CB_SETCURSEL: u32 = 0x014E;
pub const CB_GETCOUNT: u32 = 0x0146;
pub const CB_SETITEMHEIGHT: u32 = 0x0153;

pub const LBN_SELCHANGE: u32 = 1;
pub const LBN_DBLCLK: u32 = 2;
pub const CBN_SELCHANGE: u32 = 1;
pub const CBN_SELENDOK: u32 = 9;
pub const EN_CHANGE: u32 = 0x300;
pub const BN_CLICKED: u32 = 0;

pub const ODS_SELECTED: u32 = 0x1;
pub const ODS_DISABLED: u32 = 0x4;
pub const ODS_FOCUS: u32 = 0x10;
pub const ODS_COMBOBOXEDIT: u32 = 0x1000;

pub const IDOK: i32 = 1;
pub const IDCANCEL: i32 = 2;
pub const IDYES: i32 = 6;

pub const MB_OK: u32 = 0;
pub const MB_YESNO: u32 = 4;
pub const MB_ICONEXCLAMATION: u32 = 0x30;
pub const MB_ICONHAND: u32 = 0x10;

pub const DWLP_MSGRESULT: i32 = 0;
pub const DWLP_USER: i32 = 16;
pub const GWL_STYLE: i32 = -16;

pub const SW_HIDE: i32 = 0;
pub const SW_SHOW: i32 = 5;
pub const SWP_NOSIZE: u32 = 0x1;
pub const SWP_NOMOVE: u32 = 0x2;
pub const SWP_NOZORDER: u32 = 0x4;
pub const SWP_NOACTIVATE: u32 = 0x10;
pub const GW_CHILD: u32 = 5;
pub const GW_HWNDNEXT: u32 = 2;

pub const TRANSPARENT: i32 = 1;
pub const NULL_PEN: i32 = 8;
pub const NULL_BRUSH: i32 = 5;
pub const DT_LEFT: u32 = 0;
pub const DT_RIGHT: u32 = 2;
pub const DT_VCENTER: u32 = 4;
pub const DT_SINGLELINE: u32 = 0x20;
pub const DT_NOPREFIX: u32 = 0x800;
pub const DT_END_ELLIPSIS: u32 = 0x8000;

pub const FILE_ATTRIBUTE_READONLY: u32 = 0x1;
pub const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
pub const FILE_ATTRIBUTE_SYSTEM: u32 = 0x4;
pub const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
pub const INVALID_FILE_ATTRIBUTES: u32 = u32::MAX;
pub const INVALID_HANDLE_VALUE: usize = usize::MAX;

/// A string as UTF-16 with a NUL.
pub fn wz(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(core::iter::once(0)).collect()
}

/// `v` with a NUL added.
pub fn z(v: &[u16]) -> Vec<u16> {
    let mut o = Vec::with_capacity(v.len() + 1);
    o.extend_from_slice(v);
    o.push(0);
    o
}

/// The UTF-16 string at `p` (NUL-terminated), without the NUL; empty for
/// NULL.
pub fn wide_at(p: usize) -> Vec<u16> {
    if p == 0 {
        return Vec::new();
    }
    let p = p as *const u16;
    let mut n = 0;
    // SAFETY: the caller's NUL-terminated string.
    while unsafe { p.add(n).read() } != 0 {
        n += 1;
    }
    // SAFETY: `n` units.
    unsafe { core::slice::from_raw_parts(p, n) }.to_vec()
}

/// The ANSI string at `p` as UTF-16, without the NUL; empty for NULL.
pub fn ansi_at(p: usize) -> Vec<u16> {
    if p == 0 {
        return Vec::new();
    }
    let p = p as *const u8;
    let mut n = 0;
    // SAFETY: the caller's NUL-terminated string.
    while unsafe { p.add(n).read() } != 0 {
        n += 1;
    }
    let mut w = Vec::with_capacity(n);
    // SAFETY: `n` bytes.
    let _ = opos_rtl::nls::decode(opos_rtl::nls::ANSI, unsafe { core::slice::from_raw_parts(p, n) }, 0, |u| w.push(u));
    w
}

/// A string at `p` in the caller's kind.
pub fn text_at(p: usize, ansi: bool) -> Vec<u16> {
    if ansi { ansi_at(p) } else { wide_at(p) }
}

/// `w` in the ANSI code page.
pub fn to_ansi(w: &[u16]) -> Vec<u8> {
    let mut b = Vec::with_capacity(w.len());
    let _ = opos_rtl::nls::encode(opos_rtl::nls::ANSI, w, 0, Some(b'?'), |c| b.push(c));
    b
}

/// A list of strings, each ended by a NUL and the list by another (as a
/// filter is given), in the caller's kind. Stops at the double NUL.
pub fn multi_at(p: usize, ansi: bool) -> Vec<Vec<u16>> {
    let mut out = Vec::new();
    if p == 0 {
        return out;
    }
    let mut at = p;
    loop {
        let s = text_at(at, ansi);
        let bytes = if ansi { to_ansi(&s).len() + 1 } else { (s.len() + 1) * 2 };
        if s.is_empty() {
            break;
        }
        at += bytes;
        out.push(s);
    }
    out
}

/// The window text of `h`.
pub fn window_text(h: usize) -> Vec<u16> {
    let mut b = [0u16; 1024];
    // SAFETY: a plain call into the buffer.
    let n = unsafe { GetWindowTextW(h, b.as_mut_ptr(), b.len() as i32) };
    b[..n.max(0) as usize].to_vec()
}

/// The text of dialog item `id`.
pub fn item_text(h: usize, id: i32) -> Vec<u16> {
    let mut b = alloc::vec![0u16; 1024];
    // SAFETY: a plain call into the buffer.
    let n = unsafe { GetDlgItemTextW(h, id, b.as_mut_ptr(), b.len() as i32) };
    b.truncate(n as usize);
    b
}

/// 0xRRGGBB as a COLORREF.
pub const fn rgb(c: u32) -> u32 {
    ((c & 0xFF) << 16) | (c & 0xFF00) | ((c >> 16) & 0xFF)
}
