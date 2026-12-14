//! Dialog templates written in memory (DLGTEMPLATE), run by user32's
//! DialogBoxIndirectParam and CreateDialogIndirectParam.

use alloc::vec;
use alloc::vec::Vec;

pub const BUTTON: u16 = 0x80;
pub const EDIT: u16 = 0x81;
pub const STATIC: u16 = 0x82;
pub const LISTBOX: u16 = 0x83;
pub const COMBOBOX: u16 = 0x85;

pub const WS_POPUP: u32 = 0x8000_0000;
pub const WS_CHILD: u32 = 0x4000_0000;
pub const WS_VISIBLE: u32 = 0x1000_0000;
pub const WS_DISABLED: u32 = 0x0800_0000;
pub const WS_CLIPSIBLINGS: u32 = 0x0400_0000;
pub const WS_CLIPCHILDREN: u32 = 0x0200_0000;
pub const WS_CAPTION: u32 = 0x00C0_0000;
pub const WS_BORDER: u32 = 0x0080_0000;
pub const WS_VSCROLL: u32 = 0x0020_0000;
pub const WS_SYSMENU: u32 = 0x0008_0000;
pub const WS_GROUP: u32 = 0x0002_0000;
pub const WS_TABSTOP: u32 = 0x0001_0000;
pub const WS_EX_NOPARENTNOTIFY: u32 = 0x4;
pub const DS_3DLOOK: u32 = 0x4;
pub const DS_SETFONT: u32 = 0x40;
pub const DS_MODALFRAME: u32 = 0x80;
pub const DS_CONTROL: u32 = 0x400;

pub const BS_PUSHBUTTON: u32 = 0;
pub const BS_DEFPUSHBUTTON: u32 = 1;
pub const BS_AUTOCHECKBOX: u32 = 3;
pub const BS_GROUPBOX: u32 = 7;
pub const BS_AUTORADIOBUTTON: u32 = 9;
pub const ES_AUTOHSCROLL: u32 = 0x80;
pub const LBS_NOTIFY: u32 = 0x1;
pub const LBS_OWNERDRAWFIXED: u32 = 0x10;
pub const LBS_HASSTRINGS: u32 = 0x40;
pub const LBS_NOINTEGRALHEIGHT: u32 = 0x100;
pub const LBS_EXTENDEDSEL: u32 = 0x800;
pub const CBS_DROPDOWNLIST: u32 = 0x3;
pub const CBS_OWNERDRAWFIXED: u32 = 0x10;
pub const CBS_HASSTRINGS: u32 = 0x200;
pub const SS_LEFTNOWORDWRAP: u32 = 0xC;

/// A template being written (WORDs; items start on DWORDs).
pub struct Tpl {
    w: Vec<u16>,
    count_at: usize,
}

impl Tpl {
    /// The header: style, extended style, place and size in dialog
    /// units, caption; with DS_SETFONT, "MS Shell Dlg" at 8 points (Op
    /// Sans), the font of Windows's own comdlg32 templates.
    pub fn new(style: u32, ex: u32, cx: i16, cy: i16, caption: &[u16]) -> Tpl {
        let mut t = Tpl { w: Vec::new(), count_at: 0 };
        t.dword(style);
        t.dword(ex);
        t.count_at = t.w.len();
        t.word(0);
        for v in [0i16, 0, cx, cy] {
            t.word(v as u16);
        }
        t.word(0); // no menu
        t.word(0); // the dialog class
        t.text(caption);
        if style & DS_SETFONT != 0 {
            t.word(8);
            let face: Vec<u16> = "MS Shell Dlg".encode_utf16().collect();
            t.text(&face);
        }
        t
    }

    fn word(&mut self, v: u16) {
        self.w.push(v);
    }

    fn dword(&mut self, v: u32) {
        self.w.push(v as u16);
        self.w.push((v >> 16) as u16);
    }

    fn text(&mut self, s: &[u16]) {
        self.w.extend_from_slice(s);
        self.w.push(0);
    }

    /// One control: `class` an ordinal class (BUTTON...), `x, y, cx, cy`
    /// in dialog units.
    #[allow(clippy::too_many_arguments)]
    pub fn item(&mut self, class: u16, id: u16, text: &[u16], style: u32, ex: u32, x: i16, y: i16, cx: i16, cy: i16) {
        if self.w.len() % 2 != 0 {
            self.w.push(0);
        }
        self.dword(style | WS_CHILD);
        self.dword(ex);
        for v in [x, y, cx, cy] {
            self.word(v as u16);
        }
        self.word(id);
        self.word(0xFFFF);
        self.word(class);
        self.text(text);
        self.word(0);
        self.w[self.count_at] += 1;
    }

    /// The template in DWORD-aligned memory.
    pub fn finish(&self) -> Vec<u32> {
        let mut v = vec![0u32; self.w.len().div_ceil(2)];
        for (i, w) in self.w.iter().enumerate() {
            v[i / 2] |= u32::from(*w) << (16 * (i % 2));
        }
        v
    }
}
