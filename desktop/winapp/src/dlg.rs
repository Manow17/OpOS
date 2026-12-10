//! Dialogs from templates written in memory (DLGTEMPLATE), run by
//! user32's DialogBoxIndirectParam: a program describes its controls in
//! dialog units, in "MS Shell Dlg" at 8 points (Op Sans), as Windows's own
//! dialogs are, and the dialog manager does the rest (tab order, the
//! default button, Escape, the font).

use crate::sys::*;
use alloc::vec;
use alloc::vec::Vec;

pub const BUTTON: u16 = 0x80;
pub const EDIT: u16 = 0x81;
pub const STATIC: u16 = 0x82;
pub const COMBOBOX: u16 = 0x85;

pub const WS_POPUP: u32 = 0x8000_0000;
pub const WS_CAPTION: u32 = 0x00C0_0000;
pub const WS_SYSMENU: u32 = 0x0008_0000;
pub const WS_GROUP: u32 = 0x0002_0000;
pub const WS_CLIPSIBLINGS: u32 = 0x0400_0000;
pub const DS_3DLOOK: u32 = 0x4;
pub const DS_SETFONT: u32 = 0x40;
pub const DS_MODALFRAME: u32 = 0x80;
pub const DS_CONTROL: u32 = 0x400;
pub const DS_CENTER: u32 = 0x800;
pub const BS_DEFPUSHBUTTON: u32 = 0x1;
pub const ES_AUTOHSCROLL: u32 = 0x80;
pub const ES_NUMBER: u32 = 0x2000;
pub const SS_LEFT: u32 = 0x0;
pub const SS_LEFTNOWORDWRAP: u32 = 0xC;
pub const CBS_DROPDOWNLIST: u32 = 0x3;
pub const CBS_HASSTRINGS: u32 = 0x200;

pub const WM_INITDIALOG: u32 = 0x0110;
pub const IDOK: usize = 1;
pub const IDCANCEL: usize = 2;
pub const EM_SETSEL: u32 = 0x00B1;
pub const CB_ADDSTRING: u32 = 0x0143;
pub const CB_GETCURSEL: u32 = 0x0147;
pub const CB_SETCURSEL: u32 = 0x014E;

/// A dialog procedure.
pub type DlgProc = unsafe extern "system" fn(usize, u32, usize, isize) -> isize;

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn DialogBoxIndirectParamW(instance: usize, tpl: *const u32, parent: usize, proc_: DlgProc, param: isize) -> isize;
    pub fn EndDialog(h: usize, result: isize) -> i32;
    pub fn GetDlgItem(h: usize, id: i32) -> usize;
    pub fn SetDlgItemTextW(h: usize, id: i32, text: *const u16) -> i32;
    pub fn GetDlgItemTextW(h: usize, id: i32, text: *mut u16, n: i32) -> u32;
    pub fn SendDlgItemMessageW(h: usize, id: i32, m: u32, wp: usize, lp: isize) -> isize;
    fn GetWindow(h: usize, cmd: u32) -> usize;
    fn GetWindowRect(h: usize, r: *mut [i32; 4]) -> i32;
    fn SetWindowPos(h: usize, after: usize, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> i32;
}

/// Puts dialog `h` in the middle of its owner (WM_INITDIALOG).
pub fn center(h: usize) {
    const GW_OWNER: u32 = 4;
    const SWP_NOSIZE: u32 = 0x1;
    const SWP_NOZORDER: u32 = 0x4;
    let (mut o, mut r) = ([0; 4], [0; 4]);
    // SAFETY: plain calls with valid rectangles.
    unsafe {
        let owner = GetWindow(h, GW_OWNER);
        if owner == 0 || GetWindowRect(owner, &mut o) == 0 || GetWindowRect(h, &mut r) == 0 {
            return;
        }
        let x = o[0] + ((o[2] - o[0]) - (r[2] - r[0])) / 2;
        let y = o[1] + ((o[3] - o[1]) - (r[3] - r[1])) / 2;
        SetWindowPos(h, 0, x, y.max(0), 0, 0, SWP_NOSIZE | SWP_NOZORDER);
    }
}

/// A template being written (WORDs; items start on DWORDs).
pub struct Template {
    w: Vec<u16>,
    count_at: usize,
}

impl Template {
    /// A dialog `cx` by `cy` dialog units with `caption`: a modal frame
    /// with a caption and a close box, centred on its owner, in the
    /// dialog font. `style` adds to that.
    pub fn new(caption: &str, cx: i16, cy: i16, style: u32) -> Template {
        Template::styled(WS_POPUP | WS_CAPTION | WS_SYSMENU | DS_MODALFRAME | DS_3DLOOK | style, caption, cx, cy)
    }

    /// A child dialog `cx` by `cy` dialog units in the dialog font, as a
    /// common dialog's hook template is.
    pub fn child(cx: i16, cy: i16) -> Template {
        Template::styled(WS_CHILD | WS_CLIPSIBLINGS | DS_CONTROL | DS_3DLOOK, "", cx, cy)
    }

    fn styled(style: u32, caption: &str, cx: i16, cy: i16) -> Template {
        let mut t = Template { w: Vec::new(), count_at: 0 };
        t.dword(style | DS_SETFONT);
        t.dword(0);
        t.count_at = t.w.len();
        t.w.push(0);
        for v in [0i16, 0, cx, cy] {
            t.w.push(v as u16);
        }
        t.w.push(0); // no menu
        t.w.push(0); // the dialog class
        t.text(caption);
        t.w.push(8);
        t.text("MS Shell Dlg");
        t
    }

    fn dword(&mut self, v: u32) {
        self.w.push(v as u16);
        self.w.push((v >> 16) as u16);
    }

    fn text(&mut self, s: &str) {
        self.w.extend(s.encode_utf16());
        self.w.push(0);
    }

    /// A control of ordinal class `class` (BUTTON...) with `id`, `text`
    /// and `style` (WS_CHILD | WS_VISIBLE added) at `r` = x, y, cx, cy in
    /// dialog units.
    pub fn item(&mut self, class: u16, id: u16, text: &str, style: u32, r: [i16; 4]) -> &mut Template {
        if self.w.len() % 2 != 0 {
            self.w.push(0);
        }
        self.dword(style | WS_CHILD | WS_VISIBLE);
        self.dword(0);
        for v in r {
            self.w.push(v as u16);
        }
        self.w.push(id);
        self.w.push(0xFFFF);
        self.w.push(class);
        self.text(text);
        self.w.push(0);
        self.w[self.count_at] += 1;
        self
    }

    /// The template in DWORD-aligned memory.
    pub fn finish(&self) -> Vec<u32> {
        let mut v = vec![0u32; self.w.len().div_ceil(2)];
        for (i, w) in self.w.iter().enumerate() {
            v[i / 2] |= u32::from(*w) << (16 * (i % 2));
        }
        v
    }

    /// Runs the dialog, owned by `parent`, until EndDialog; its result
    /// (-1 if it could not be made).
    pub fn run(&self, parent: usize, proc_: DlgProc, param: isize) -> isize {
        let t = self.finish();
        // SAFETY: a complete template that lives through the call.
        unsafe { DialogBoxIndirectParamW(GetModuleHandleW(0), t.as_ptr(), parent, proc_, param) }
    }
}

/// The text of dialog `h`'s control `id`.
pub fn item_text(h: usize, id: i32) -> alloc::string::String {
    let mut b = vec![0u16; 1024];
    // SAFETY: a buffer of the length given.
    let n = unsafe { GetDlgItemTextW(h, id, b.as_mut_ptr(), b.len() as i32) } as usize;
    alloc::string::String::from_utf16_lossy(&b[..n.min(b.len())])
}

/// Sets the text of dialog `h`'s control `id`.
pub fn set_item_text(h: usize, id: i32, text: &str) {
    let t = wide(text);
    // SAFETY: a terminated string.
    unsafe { SetDlgItemTextW(h, id, t.as_ptr()) };
}
