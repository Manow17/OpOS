//! ChooseFont (ANSI and Unicode): the Font dialog.
//!
//! Measured on Windows 11 with OpOS's fonts loaded privately (a probe,
//! then win/tests/c/cdlgfont.c):
//!
//! * The dialog: "Font", styled as the Color dialog, its client 431 by
//!   319 pixels (287 by 196 dialog units). Its controls, in this order,
//!   all WS_EX_NOPARENTNOTIFY: "&Font:" (stc1), the faces (cmb1, a simple
//!   owner-drawn sorted combo box), "Font st&yle:" (stc2) and the styles
//!   (cmb2, unsorted), "&Size:" (stc3) and the sizes (cmb3), the
//!   "Effects" group (grp1) with "Stri&keout" (chx1), "&Underline" (chx2),
//!   "&Color:" (stc4) and the colours (cmb4, an owner-drawn drop-down
//!   list), the "Sample" group (grp2) with a hidden "AaBbYyZz" (stc5,
//!   the sample is painted over the group), an empty description (stc6),
//!   "Sc&ript:" (stc7) and the scripts (cmb5, like cmb4), OK, Cancel, a
//!   hidden "&Apply" (psh3, shown with CF_APPLY) and a hidden "&Help"
//!   (pshHelp, shown with CF_SHOWHELP). Without CF_EFFECTS the Effects
//!   group, its boxes and stc4 and cmb4 are hidden. (Windows 11 also
//!   adds a "Show more fonts" link, which opens Settings: not built.)
//! * The faces are the families EnumFontFamiliesEx gives, each once
//!   (CF_FIXEDPITCHONLY: fixed pitch only; CF_NOVERTFONTS: none starting
//!   with `@`). A face's styles are its own faces' (elfStyle) in the
//!   order they are enumerated, then those Windows simulates that it
//!   lacks: "Oblique" (the regular face slanted), "Bold", "Bold Oblique"
//!   (none with CF_NOSIMULATIONS). With no face chosen the styles are
//!   "Regular", "Italic", "Bold", "Bold Italic". When the dialog starts
//!   with a face of a single style (CF_INITTOLOGFONTSTRUCT), only that
//!   style is listed until a face is chosen in the list. A face chosen in
//!   the list gets the style asked for (the LOGFONT's weight and slant,
//!   or lpszStyle with CF_USESTYLE, then the style last chosen) when it
//!   has it, else its first: Op Mono started bold shows Regular, and Op
//!   Sans chosen then shows Bold.
//! * The sizes are 8, 9, 10, 11, 12, 14, 16, 18, 20, 22, 24, 26, 28, 36,
//!   48, 72 (only those within nSizeMin..nSizeMax with CF_LIMITSIZE); the
//!   one shown first is the LOGFONT's height in points (rounded, either
//!   sign; typed into the box when it is not in the list) or 10 (none with
//!   CF_INITTOLOGFONTSTRUCT and no LOGFONT). Without
//!   CF_INITTOLOGFONTSTRUCT the dialog writes the LOGFONT it starts from
//!   into lpLogFont at once (10 points, weight 400, no face). The
//!   colours are the 16 of the VGA palette with their names, the item
//!   data each COLORREF, the one rgbColors names chosen. The scripts are
//!   the face's character sets (elfScript); with CF_NOSCRIPTSEL a lone
//!   "(none)", nothing chosen, and the box disabled once a face is.
//! * OK: the size must be a whole number ("Size must be a number.") and
//!   within the limits with CF_LIMITSIZE ("Size must be between 8 and 12
//!   points.", also for text that is not a number), each told in a
//!   message box over the dialog, which stays open (a size not a number
//!   leaves CF_NOSIZESEL in Flags, even if the dialog is then
//!   cancelled). The LOGFONT gets the
//!   height -MulDiv(size, LOGPIXELSY, 72), the style's weight (400 or
//!   700) and slant (lfItalic 255), strikeout and underline as checked,
//!   the script's
//!   character set (DEFAULT_CHARSET with CF_NOSCRIPTSEL),
//!   OUT_STROKE_PRECIS, CLIP_STROKE_PRECIS, DRAFT_QUALITY and the face's
//!   pitch and family, and the face; iPointSize the size in tenths;
//!   nFontType SCREEN_FONTTYPE | PRINTER_FONTTYPE, TRUETYPE_FONTTYPE and
//!   BOLD_FONTTYPE and ITALIC_FONTTYPE as the style is, or
//!   REGULAR_FONTTYPE (and SIMULATED_FONTTYPE for a simulated style);
//!   rgbColors the colour chosen; lpszStyle the style with CF_USESTYLE.
//!   With no face chosen in the list the LOGFONT has an empty face, no
//!   precisions, pitch or family, and nFontType is REGULAR_FONTTYPE alone;
//!   a face typed that the list does not have (or none) adds CF_NOFACESEL
//!   to Flags (one it has, in any case, does not). No style chosen adds
//!   CF_NOSTYLESEL; an empty size CF_NOSIZESEL (the height stays the one
//!   the dialog started with).
//! * The hook is asked first about every message (WM_INITDIALOG's lParam
//!   the CHOOSEFONT) but WM_MEASUREITEM, which the combo boxes send as
//!   they are made: the selection fields and the colour and script lists'
//!   items are 14 pixels high (the drop-down lists 20 with their frame),
//!   the faces' and styles' 16. Apply comes to the hook as WM_COMMAND
//!   psh3. WM_CHOOSEFONT_GETLOGFONT fills a LOGFONT (a LOGFONTA for
//!   ChooseFontA) with what is chosen; WM_CHOOSEFONT_SETLOGFONT chooses
//!   as a LOGFONT says.
//! * Errors: no structure: CDERR_INITIALIZATION; lStructSize not
//!   sizeof(CHOOSEFONT): CDERR_STRUCTSIZE; CF_ENABLEHOOK without a hook:
//!   CDERR_NOHOOK; CF_ENABLETEMPLATEHANDLE with hInstance NULL:
//!   CDERR_LOCKRESFAILURE; CF_ENABLETEMPLATE not found:
//!   CDERR_FINDRESFAILURE; CF_LIMITSIZE with nSizeMax below nSizeMin:
//!   CFERR_MAXLESSTHANMIN (in that order). Neither CF_SCREENFONTS nor CF_PRINTERFONTS, or
//!   CF_PRINTERFONTS without a printer DC, still shows the screen's fonts.
//!
//! A program's template is run in place of OpOS's, as in the Color
//! dialog. The lists are drawn by OpOS: each face in itself, each style
//! in its weight and slant.

use crate::sys::*;
use crate::tpl::{self, Tpl};
use alloc::boxed::Box;
use alloc::format;
use alloc::vec::Vec;

const CF_SHOWHELP: u32 = 0x4;
const CF_ENABLEHOOK: u32 = 0x8;
const CF_ENABLETEMPLATE: u32 = 0x10;
const CF_ENABLETEMPLATEHANDLE: u32 = 0x20;
const CF_INITTOLOGFONTSTRUCT: u32 = 0x40;
const CF_USESTYLE: u32 = 0x80;
const CF_EFFECTS: u32 = 0x100;
const CF_APPLY: u32 = 0x200;
const CF_NOSIMULATIONS: u32 = 0x1000;
const CF_LIMITSIZE: u32 = 0x2000;
const CF_FIXEDPITCHONLY: u32 = 0x4000;
const CF_NOFACESEL: u32 = 0x8_0000;
const CF_NOSTYLESEL: u32 = 0x10_0000;
const CF_NOSIZESEL: u32 = 0x20_0000;
const CF_NOSCRIPTSEL: u32 = 0x80_0000;
const CF_NOVERTFONTS: u32 = 0x100_0000;

const SIMULATED_FONTTYPE: u16 = 0x8000;
const PRINTER_FONTTYPE: u16 = 0x4000;
const SCREEN_FONTTYPE: u16 = 0x2000;
const BOLD_FONTTYPE: u16 = 0x100;
const ITALIC_FONTTYPE: u16 = 0x200;
const REGULAR_FONTTYPE: u16 = 0x400;

const CFERR_MAXLESSTHANMIN: u32 = 0x2002;

const WM_CHOOSEFONT_GETLOGFONT: u32 = WM_USER + 1;
const WM_CHOOSEFONT_SETLOGFONT: u32 = WM_USER + 101;

const STC1: i32 = 0x440;
const STC2: i32 = 0x441;
const STC3: i32 = 0x442;
const STC4: i32 = 0x443;
const STC5: i32 = 0x444;
const STC6: i32 = 0x445;
const STC7: i32 = 0x446;
const CMB1: i32 = 0x470;
const CMB2: i32 = 0x471;
const CMB3: i32 = 0x472;
const CMB4: i32 = 0x473;
const CMB5: i32 = 0x474;
const GRP1: i32 = 0x430;
const GRP2: i32 = 0x431;
const CHX1: i32 = 0x410;
const CHX2: i32 = 0x411;
const PSH3: i32 = 0x402;
const PSH_HELP: i32 = 0x40E;

const CB_INSERTSTRING: u32 = 0x014A;
const CB_FINDSTRINGEXACT: u32 = 0x0158;
const CB_GETLBTEXT: u32 = 0x0148;
const CB_GETLBTEXTLEN: u32 = 0x0149;
const CBN_EDITCHANGE: u32 = 5;

const SIZES: [i32; 16] = [8, 9, 10, 11, 12, 14, 16, 18, 20, 22, 24, 26, 28, 36, 48, 72];

/// The colours of cmb4: names and COLORREFs.
const COLORS: [(&str, u32); 16] = [
    ("Black", 0x000000),
    ("Maroon", 0x000080),
    ("Green", 0x008000),
    ("Olive", 0x008080),
    ("Navy", 0x800000),
    ("Purple", 0x800080),
    ("Teal", 0x808000),
    ("Gray", 0x808080),
    ("Silver", 0xc0c0c0),
    ("Red", 0x0000ff),
    ("Lime", 0x00ff00),
    ("Yellow", 0x00ffff),
    ("Blue", 0xff0000),
    ("Fuchsia", 0xff00ff),
    ("Aqua", 0xffff00),
    ("White", 0xffffff),
];

/// LOGFONTW.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct LogFont {
    pub height: i32,
    pub width: i32,
    pub escapement: i32,
    pub orientation: i32,
    pub weight: i32,
    pub italic: u8,
    pub underline: u8,
    pub strikeout: u8,
    pub charset: u8,
    pub out_precision: u8,
    pub clip_precision: u8,
    pub quality: u8,
    pub pitch_and_family: u8,
    pub face: [u16; 32],
}

impl LogFont {
    const ZERO: LogFont = LogFont {
        height: 0,
        width: 0,
        escapement: 0,
        orientation: 0,
        weight: 0,
        italic: 0,
        underline: 0,
        strikeout: 0,
        charset: 0,
        out_precision: 0,
        clip_precision: 0,
        quality: 0,
        pitch_and_family: 0,
        face: [0; 32],
    };

    fn face_name(&self) -> Vec<u16> {
        let n = self.face.iter().position(|c| *c == 0).unwrap_or(32);
        self.face[..n].to_vec()
    }
}

/// LOGFONTA's size (the face in 32 bytes).
const LOGFONTA_SIZE: usize = 60;

/// CHOOSEFONT (A and W have the same layout).
#[repr(C)]
pub struct Cf {
    size: u32,
    owner: usize,
    dc: usize,
    log_font: usize,
    point_size: i32,
    flags: u32,
    colors: u32,
    cust_data: isize,
    hook: usize,
    template: usize,
    instance: usize,
    style: usize,
    font_type: u16,
    missing: u16,
    size_min: i32,
    size_max: i32,
}

/// One family of the face list.
struct Family {
    name: Vec<u16>,
    pitch_and_family: u8,
}

/// One style of the chosen face.
#[derive(Clone)]
struct Style {
    name: Vec<u16>,
    weight: i32,
    italic: bool,
    simulated: bool,
}

struct Dlg {
    cf: *mut Cf,
    ansi: bool,
    hook: Option<DlgProc>,
    flags: u32,
    families: Vec<Family>,
    /// The face whose styles and scripts are listed (an index into
    /// `families`).
    face: Option<usize>,
    styles: Vec<Style>,
    /// The scripts listed: (character set, name).
    scripts: Vec<(u8, Vec<u16>)>,
    /// The font the dialog uses, and the sample's.
    font: usize,
    sample: usize,
    /// The style wanted (bold, italic): the caller's LOGFONT's, then the
    /// one last chosen. A face chosen in the list gets it when it has it.
    want: (bool, bool),
}

fn state(h: usize) -> Option<&'static mut Dlg> {
    // SAFETY: DWLP_USER holds the state from WM_INITDIALOG to the end of
    // the dialog (the state outlives it).
    let p = unsafe { GetWindowLongPtrW(h, DWLP_USER) } as *mut Dlg;
    if p.is_null() { None } else { Some(unsafe { &mut *p }) }
}

fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn lower(c: u16) -> u16 {
    if (u16::from(b'A')..=u16::from(b'Z')).contains(&c) { c + 32 } else { c }
}

fn eq_ci(a: &[u16], b: &[u16]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| lower(*x) == lower(*y))
}

// ------------------------------------------------------------ enumeration

#[link(name = "gdi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn EnumFontFamiliesExW(dc: usize, lf: *const LogFont, proc_: EnumProc, lp: isize, flags: u32) -> i32;
    fn CreateFontIndirectW(lf: *const LogFont) -> usize;
    fn GetDeviceCaps(dc: usize, index: i32) -> i32;
}

type EnumProc = unsafe extern "system" fn(*const EnumLogFontEx, *const u8, u32, isize) -> i32;

/// ENUMLOGFONTEXW: the LOGFONT, then the full name, the style and the
/// script.
#[repr(C)]
struct EnumLogFontEx {
    lf: LogFont,
    full: [u16; 64],
    style: [u16; 32],
    script: [u16; 32],
}

fn upto_nul(s: &[u16]) -> Vec<u16> {
    let n = s.iter().position(|c| *c == 0).unwrap_or(s.len());
    s[..n].to_vec()
}

unsafe extern "system" fn collect(lf: *const EnumLogFontEx, _tm: *const u8, _kind: u32, lp: isize) -> i32 {
    // SAFETY: the vector given to EnumFontFamiliesEx, and gdi32's entry.
    let (v, e) = unsafe { (&mut *(lp as *mut Vec<(LogFont, Vec<u16>, Vec<u16>)>), &*lf) };
    v.push((e.lf, upto_nul(&e.style), upto_nul(&e.script)));
    1
}

/// What EnumFontFamiliesEx gives for `face` (empty: each family) in every
/// character set: (LOGFONT, style, script).
fn enumerate(face: &[u16]) -> Vec<(LogFont, Vec<u16>, Vec<u16>)> {
    let mut lf = LogFont::ZERO;
    lf.charset = 1; // DEFAULT_CHARSET
    let n = face.len().min(31);
    lf.face[..n].copy_from_slice(&face[..n]);
    let mut out: Vec<(LogFont, Vec<u16>, Vec<u16>)> = Vec::new();
    // SAFETY: a screen DC, our LOGFONT and callback, and the vector it
    // fills.
    unsafe {
        let dc = GetDC(0);
        EnumFontFamiliesExW(dc, &lf, collect, &mut out as *mut _ as isize, 0);
        ReleaseDC(0, dc);
    }
    out
}

fn families(flags: u32) -> Vec<Family> {
    let mut v: Vec<Family> = Vec::new();
    for (lf, _, _) in enumerate(&[]) {
        let name = lf.face_name();
        if name.is_empty() || v.iter().any(|f| f.name == name) {
            continue;
        }
        if flags & CF_FIXEDPITCHONLY != 0 && lf.pitch_and_family & 3 != 1 {
            continue;
        }
        if flags & CF_NOVERTFONTS != 0 && name.first() == Some(&u16::from(b'@')) {
            continue;
        }
        v.push(Family { name, pitch_and_family: lf.pitch_and_family });
    }
    v
}

/// The styles of `face`: its own, then (with `simulate`) the ones Windows
/// makes that it lacks.
fn styles_of(face: &[u16], simulate: bool) -> (Vec<Style>, Vec<(u8, Vec<u16>)>) {
    let mut styles: Vec<Style> = Vec::new();
    let mut scripts: Vec<(u8, Vec<u16>)> = Vec::new();
    for (lf, style, script) in enumerate(face) {
        if !styles.iter().any(|s| s.name == style) {
            styles.push(Style { name: style, weight: lf.weight, italic: lf.italic != 0, simulated: false });
        }
        if !scripts.iter().any(|s| s.0 == lf.charset) {
            scripts.push((lf.charset, script));
        }
    }
    if simulate && !styles.is_empty() {
        let has = |bold: bool, italic: bool| styles.iter().any(|s| (s.weight >= 600) == bold && s.italic == italic);
        let mut add: Vec<Style> = Vec::new();
        for (name, bold, italic) in [("Oblique", false, true), ("Bold", true, false), ("Bold Oblique", true, true)] {
            if !has(bold, italic) {
                add.push(Style { name: w(name), weight: if bold { 700 } else { 400 }, italic, simulated: true });
            }
        }
        styles.extend(add);
    }
    (styles, scripts)
}

/// The styles listed with no face chosen.
fn default_styles() -> Vec<Style> {
    [("Regular", 400, false), ("Italic", 400, true), ("Bold", 700, false), ("Bold Italic", 700, true)]
        .iter()
        .map(|&(n, wt, it)| Style { name: w(n), weight: wt, italic: it, simulated: false })
        .collect()
}

// ------------------------------------------------------------ the call

fn run(cf: *mut Cf, ansi: bool) -> i32 {
    crate::set_error(0);
    if cf.is_null() {
        crate::set_error(crate::file::CDERR_INITIALIZATION);
        return 0;
    }
    // SAFETY: the caller's structure, of the size it says.
    let c = unsafe { &mut *cf };
    if c.size as usize != core::mem::size_of::<Cf>() {
        crate::set_error(crate::file::CDERR_STRUCTSIZE);
        return 0;
    }
    if c.flags & CF_ENABLEHOOK != 0 && c.hook == 0 {
        crate::set_error(crate::file::CDERR_NOHOOK);
        return 0;
    }
    let name = if ansi && c.template != 0 && c.template >> 16 != 0 { z(&ansi_at(c.template)) } else { Vec::new() };
    let tname = if name.is_empty() { c.template } else { name.as_ptr() as usize };
    let theirs = match crate::color::program_template(c.flags & CF_ENABLETEMPLATEHANDLE != 0, c.flags & CF_ENABLETEMPLATE != 0, c.instance, tname) {
        Err(e) => {
            crate::set_error(e);
            return 0;
        }
        Ok(t) => t,
    };
    if c.flags & CF_LIMITSIZE != 0 && c.size_max < c.size_min {
        crate::set_error(CFERR_MAXLESSTHANMIN);
        return 0;
    }
    let ours = template();
    let (inst, tp) = theirs.unwrap_or((crate::module(), ours.as_ptr() as usize));
    let mut d = Box::new(Dlg {
        cf,
        ansi,
        hook: if c.flags & CF_ENABLEHOOK != 0 {
            // SAFETY: the caller's hook (LPCFHOOKPROC has a dialog
            // procedure's signature).
            Some(unsafe { core::mem::transmute::<usize, DlgProc>(c.hook) })
        } else {
            None
        },
        flags: c.flags,
        families: families(c.flags),
        face: None,
        styles: default_styles(),
        scripts: Vec::new(),
        font: 0,
        sample: 0,
        want: (false, false),
    });
    let dp: *mut Dlg = &mut *d;
    // SAFETY: a template in memory; the state outlives the dialog.
    let r = unsafe { DialogBoxIndirectParamW(inst, tp as *const u8, c.owner, proc_, dp as isize) };
    if d.sample != 0 {
        // SAFETY: our font.
        unsafe { DeleteObject(d.sample) };
    }
    if r == -1 {
        crate::set_error(crate::file::CDERR_DIALOGFAILURE);
        return 0;
    }
    i32::from(r == 1)
}

/// The dialog's template, as Windows's (dialog units, measured).
fn template() -> Vec<u32> {
    let mut t = Tpl::new(
        tpl::WS_POPUP | tpl::WS_CLIPSIBLINGS | tpl::WS_CAPTION | tpl::WS_SYSMENU | tpl::DS_MODALFRAME | tpl::DS_3DLOOK | tpl::DS_SETFONT,
        0,
        287,
        196,
        &w("Font"),
    );
    const NPN: u32 = tpl::WS_EX_NOPARENTNOTIFY;
    const SIMPLE: u32 = 0x1 | 0x10 | 0x40 | 0x200 | 0x800; // CBS_SIMPLE, OWNERDRAWFIXED, AUTOHSCROLL, HASSTRINGS, DISABLENOSCROLL
    const SORT: u32 = 0x100;
    const DROPLIST: u32 = 0x3 | 0x10 | 0x40 | 0x200; // CBS_DROPDOWNLIST, OWNERDRAWFIXED, AUTOHSCROLL, HASSTRINGS
    const SS_CENTER: u32 = 0x1;
    const SS_NOPREFIX: u32 = 0x80;
    let v = tpl::WS_VISIBLE;
    let g = tpl::WS_GROUP;
    let ts = tpl::WS_TABSTOP;
    t.item(tpl::STATIC, STC1 as u16, &w("&Font:"), v | g, NPN, 7, 7, 40, 9);
    t.item(tpl::COMBOBOX, CMB1 as u16, &[], v | ts | SIMPLE | SORT, NPN, 7, 16, 98, 73);
    t.item(tpl::STATIC, STC2 as u16, &w("Font st&yle:"), v | g, NPN, 110, 7, 44, 9);
    t.item(tpl::COMBOBOX, CMB2 as u16, &[], v | ts | SIMPLE, NPN, 110, 16, 74, 76);
    t.item(tpl::STATIC, STC3 as u16, &w("&Size:"), v | g, NPN, 189, 7, 30, 9);
    t.item(tpl::COMBOBOX, CMB3 as u16, &[], v | ts | SIMPLE | SORT, NPN, 190, 16, 36, 71);
    t.item(tpl::BUTTON, GRP1 as u16, &w("Effects"), v | g | tpl::BS_GROUPBOX, NPN, 7, 97, 98, 72);
    t.item(tpl::BUTTON, CHX1 as u16, &w("Stri&keout"), v | ts | tpl::BS_AUTOCHECKBOX, NPN, 13, 110, 49, 10);
    t.item(tpl::BUTTON, CHX2 as u16, &w("&Underline"), v | ts | tpl::BS_AUTOCHECKBOX, NPN, 13, 123, 51, 10);
    t.item(tpl::STATIC, STC4 as u16, &w("&Color:"), v | g, NPN, 13, 136, 30, 9);
    t.item(tpl::COMBOBOX, CMB4 as u16, &[], v | ts | DROPLIST, NPN, 13, 146, 82, 100);
    t.item(tpl::BUTTON, GRP2 as u16, &w("Sample"), v | g | tpl::BS_GROUPBOX, NPN, 110, 97, 116, 43);
    t.item(tpl::STATIC, STC5 as u16, &w("AaBbYyZz"), g | SS_CENTER | SS_NOPREFIX, NPN, 118, 111, 100, 23);
    t.item(tpl::STATIC, STC6 as u16, &[], v | SS_NOPREFIX, NPN, 7, 172, 219, 20);
    t.item(tpl::STATIC, STC7 as u16, &w("Sc&ript:"), v | g, NPN, 110, 147, 30, 9);
    t.item(tpl::COMBOBOX, CMB5 as u16, &[], v | ts | DROPLIST, NPN, 110, 157, 116, 100);
    t.item(tpl::BUTTON, 1, &w("OK"), v | g | ts | tpl::BS_DEFPUSHBUTTON, NPN, 231, 16, 45, 14);
    t.item(tpl::BUTTON, 2, &w("Cancel"), v | g | ts, NPN, 231, 32, 45, 14);
    t.item(tpl::BUTTON, PSH3 as u16, &w("&Apply"), tpl::WS_DISABLED | g | ts, NPN, 231, 48, 45, 14);
    t.item(tpl::BUTTON, PSH_HELP as u16, &w("&Help"), tpl::WS_DISABLED | g | ts, NPN, 231, 64, 45, 14);
    t.finish()
}

/// The caller's LOGFONT, as LOGFONTW.
fn read_logfont(p: usize, ansi: bool) -> LogFont {
    if p == 0 {
        return LogFont::ZERO;
    }
    if !ansi {
        // SAFETY: the caller's LOGFONTW.
        return unsafe { (p as *const LogFont).read_unaligned() };
    }
    let mut lf = LogFont::ZERO;
    // SAFETY: the caller's LOGFONTA: the same head, then 32 bytes of face.
    unsafe {
        core::ptr::copy_nonoverlapping(p as *const u8, &mut lf as *mut LogFont as *mut u8, 28);
        let face = core::slice::from_raw_parts((p + 28) as *const u8, 32);
        let n = face.iter().position(|c| *c == 0).unwrap_or(32);
        let mut wv: Vec<u16> = Vec::new();
        let _ = opos_rtl::nls::decode(opos_rtl::nls::ANSI, &face[..n], 0, |u| wv.push(u));
        let k = wv.len().min(31);
        lf.face[..k].copy_from_slice(&wv[..k]);
    }
    lf
}

/// Writes `lf` to the caller's LOGFONT.
fn write_logfont(p: usize, ansi: bool, lf: &LogFont) {
    if p == 0 {
        return;
    }
    if !ansi {
        // SAFETY: the caller's LOGFONTW.
        unsafe { (p as *mut LogFont).write_unaligned(*lf) };
        return;
    }
    let mut b = [0u8; LOGFONTA_SIZE];
    // SAFETY: the head of our LOGFONT.
    unsafe { core::ptr::copy_nonoverlapping(lf as *const LogFont as *const u8, b.as_mut_ptr(), 28) };
    let mut face = to_ansi(&lf.face_name());
    face.truncate(31);
    b[28..28 + face.len()].copy_from_slice(&face);
    // SAFETY: the caller's LOGFONTA.
    unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), p as *mut u8, LOGFONTA_SIZE) };
}

// ------------------------------------------------------------ the dialog

fn call_hook(d: &Dlg, h: usize, msg: u32, wp: usize, lp: isize) -> isize {
    match d.hook {
        // SAFETY: the caller's hook procedure.
        Some(f) => unsafe { f(h, msg, wp, lp) },
        None => 0,
    }
}

unsafe extern "system" fn proc_(h: usize, msg: u32, wp: usize, lp: isize) -> isize {
    if msg == WM_INITDIALOG {
        // SAFETY: the state given to DialogBoxIndirectParam.
        unsafe { SetWindowLongPtrW(h, DWLP_USER, lp) };
        init(h);
        let Some(d) = state(h) else { return 1 };
        if d.hook.is_some() {
            let cf = d.cf as isize;
            return call_hook(d, h, WM_INITDIALOG, 0, cf);
        }
        return 1;
    }
    if msg == WM_MEASUREITEM {
        // The combo boxes ask as they are made (before WM_INITDIALOG):
        // the selection fields and the colour and script lists 14, the
        // face and style lists 16.
        let m = lp as *mut MeasureItem;
        // SAFETY: the combo box's MEASUREITEMSTRUCT.
        unsafe {
            (*m).height = if (*m).ctl_id == CMB4 as u32 || (*m).ctl_id == CMB5 as u32 || (*m).item_id == u32::MAX { 14 } else { 16 };
        }
        return 1;
    }
    let Some(d) = state(h) else { return 0 };
    if d.hook.is_some() {
        let r = call_hook(d, h, msg, wp, lp);
        if r != 0 {
            return r;
        }
    }
    match msg {
        WM_DRAWITEM => {
            // SAFETY: the combo box's DRAWITEMSTRUCT.
            draw_item(h, unsafe { &*(lp as *const DrawItem) });
            1
        }
        WM_COMMAND => {
            command(h, (wp & 0xFFFF) as i32, (wp >> 16) as u32 & 0xFFFF);
            1
        }
        WM_CLOSE => {
            // SAFETY: our dialog.
            unsafe { EndDialog(h, 0) };
            1
        }
        WM_CHOOSEFONT_GETLOGFONT => {
            if lp != 0 {
                let (lf, _) = chosen(h);
                write_logfont(lp as usize, d.ansi, &lf);
            }
            1
        }
        WM_CHOOSEFONT_SETLOGFONT => {
            if lp != 0 {
                let lf = read_logfont(lp as usize, d.ansi);
                choose_from(h, &lf, true);
            }
            1
        }
        WM_PAINT => {
            paint(h);
            1
        }
        _ => 0,
    }
}

fn send(h: usize, id: i32, msg: u32, wp: usize, lp: isize) -> isize {
    // SAFETY: a message to one of our controls.
    unsafe { SendDlgItemMessageW(h, id, msg, wp, lp) }
}

fn add_string(h: usize, id: i32, s: &[u16], data: isize) -> isize {
    let zs = z(s);
    let i = send(h, id, CB_ADDSTRING, 0, zs.as_ptr() as isize);
    if i >= 0 {
        send(h, id, CB_SETITEMDATA, i as usize, data);
    }
    i
}

fn hide(h: usize, id: i32) {
    // SAFETY: plain calls on our control.
    unsafe { ShowWindow(GetDlgItem(h, id), SW_HIDE) };
}

fn init(h: usize) {
    let Some(d) = state(h) else { return };
    // SAFETY: the caller's structure.
    let c = unsafe { &*d.cf };
    // SAFETY: a plain call.
    d.font = unsafe { SendMessageW(h, WM_GETFONT, 0, 0) } as usize;
    for (i, f) in d.families.iter().enumerate() {
        add_string(h, CMB1, &f.name, i as isize);
    }
    // The sizes go in in their order (the box sorts what is added).
    for pt in SIZES {
        if d.flags & CF_LIMITSIZE == 0 || (c.size_min..=c.size_max).contains(&pt) {
            let t = wz(&format!("{pt}"));
            send(h, CMB3, CB_INSERTSTRING, usize::MAX, t.as_ptr() as isize);
        }
    }
    if d.flags & CF_EFFECTS != 0 {
        for (name, color) in COLORS {
            add_string(h, CMB4, &w(name), color as isize);
        }
        let at = COLORS.iter().position(|(_, col)| *col == c.colors & 0xFF_FFFF);
        if let Some(at) = at {
            send(h, CMB4, CB_SETCURSEL, at, 0);
        }
    } else {
        for id in [GRP1, CHX1, CHX2, STC4, CMB4] {
            hide(h, id);
        }
    }
    if d.flags & CF_APPLY != 0 {
        // SAFETY: plain calls.
        unsafe {
            let b = GetDlgItem(h, PSH3);
            EnableWindow(b, 1);
            ShowWindow(b, SW_SHOW);
        }
    }
    if d.flags & CF_SHOWHELP != 0 {
        // SAFETY: plain calls.
        unsafe {
            let b = GetDlgItem(h, PSH_HELP);
            EnableWindow(b, 1);
            ShowWindow(b, SW_SHOW);
        }
    }
    let init = d.flags & CF_INITTOLOGFONTSTRUCT != 0;
    let lf = if init { read_logfont(c.log_font, d.ansi) } else { LogFont::ZERO };
    let given = init && c.log_font != 0;
    choose_from(h, &lf, given);
    if !init && c.log_font != 0 {
        // Windows gives the caller the LOGFONT it starts from: 10 points,
        // regular, no face.
        let mut start = LogFont::ZERO;
        start.height = -mul_div(10, dpi(), 72);
        start.weight = 400;
        write_logfont(c.log_font, d.ansi, &start);
    }
    if init && c.log_font == 0 {
        send(h, CMB3, CB_SETCURSEL, usize::MAX, 0);
        // SAFETY: an empty string.
        unsafe { SetDlgItemTextW(h, CMB3, [0u16].as_ptr()) };
    }
}

/// Shows the choice a LOGFONT makes (`given`: from the caller; otherwise
/// the defaults: no face, Regular, 10 points).
fn choose_from(h: usize, lf: &LogFont, given: bool) {
    let Some(d) = state(h) else { return };
    let flags = d.flags;
    // The face.
    let face = lf.face_name();
    let at = if given && !face.is_empty() && flags & CF_NOFACESEL == 0 { find(h, CMB1, &face) } else { -1 };
    if at >= 0 {
        send(h, CMB1, CB_SETCURSEL, at as usize, 0);
        let fi = send(h, CMB1, CB_GETITEMDATA, at as usize, 0) as usize;
        // Starting with a face of one style lists that style alone.
        list_face(h, Some(fi), true);
    } else {
        send(h, CMB1, CB_SETCURSEL, usize::MAX, 0);
        list_face(h, None, true);
    }
    let Some(d) = state(h) else { return };
    // The style: lpszStyle's name with CF_USESTYLE, else by weight and
    // slant.
    // SAFETY: the caller's structure.
    let c = unsafe { &*d.cf };
    let style_name = if flags & CF_USESTYLE != 0 && c.style != 0 { text_at(c.style, d.ansi) } else { Vec::new() };
    let bold = given && lf.weight >= 600;
    let italic = given && lf.italic != 0;
    let mut sel = d.styles.iter().position(|s| !style_name.is_empty() && eq_ci(&s.name, &style_name));
    if sel.is_none() {
        sel = d.styles.iter().position(|s| (s.weight >= 600) == bold && s.italic == italic).or(if d.styles.is_empty() { None } else { Some(0) });
    }
    d.want = match sel.and_then(|i| d.styles.get(i)) {
        Some(st) if !style_name.is_empty() => (st.weight >= 600, st.italic),
        _ => (bold, italic),
    };
    if flags & CF_NOSTYLESEL != 0 {
        sel = None;
    }
    send(h, CMB2, CB_SETCURSEL, sel.unwrap_or(usize::MAX), 0);
    // The size.
    send(h, CMB3, CB_SETCURSEL, usize::MAX, 0);
    if flags & CF_NOSIZESEL == 0 {
        let pt = if given && lf.height != 0 { mul_div(lf.height.abs(), 72, dpi()) } else { 10 };
        let t = wz(&format!("{pt}"));
        let i = send(h, CMB3, CB_FINDSTRINGEXACT, usize::MAX, t.as_ptr() as isize);
        if i >= 0 {
            send(h, CMB3, CB_SETCURSEL, i as usize, 0);
        } else {
            // SAFETY: NUL-terminated text.
            unsafe { SetDlgItemTextW(h, CMB3, t.as_ptr()) };
        }
    } else {
        // SAFETY: an empty string.
        unsafe { SetDlgItemTextW(h, CMB3, [0u16].as_ptr()) };
    }
    // Effects.
    if flags & CF_EFFECTS != 0 && given {
        // SAFETY: plain calls.
        unsafe {
            CheckDlgButton(h, CHX1, u32::from(lf.strikeout != 0));
            CheckDlgButton(h, CHX2, u32::from(lf.underline != 0));
        }
    }
    // The script.
    let Some(d) = state(h) else { return };
    if flags & CF_NOSCRIPTSEL == 0 {
        let at = d.scripts.iter().position(|s| given && s.0 == lf.charset).unwrap_or(0);
        if !d.scripts.is_empty() {
            send(h, CMB5, CB_SETCURSEL, at, 0);
        }
    }
    sample_changed(h);
}

fn find(h: usize, id: i32, s: &[u16]) -> isize {
    let zs = z(s);
    send(h, id, CB_FINDSTRINGEXACT, usize::MAX, zs.as_ptr() as isize)
}

fn dpi() -> i32 {
    // SAFETY: plain calls on the screen's DC (LOGPIXELSY).
    unsafe {
        let dc = GetDC(0);
        let v = GetDeviceCaps(dc, 90);
        ReleaseDC(0, dc);
        if v > 0 { v } else { 96 }
    }
}

/// MulDiv: a * b / c rounded half away from zero.
pub fn mul_div(a: i32, b: i32, c: i32) -> i32 {
    if c == 0 {
        return -1;
    }
    let n = i64::from(a) * i64::from(b);
    let c = i64::from(c);
    let q = (n.abs() * 2 + c.abs()) / (c.abs() * 2);
    (if (n < 0) != (c < 0) { -q } else { q }) as i32
}

/// Lists the styles and scripts of face `fi` (or the defaults).
fn list_face(h: usize, fi: Option<usize>, starting: bool) {
    let Some(d) = state(h) else { return };
    let flags = d.flags;
    d.face = fi;
    let (mut styles, scripts) = match fi {
        Some(i) => {
            let name = d.families[i].name.clone();
            styles_of(&name, flags & CF_NOSIMULATIONS == 0)
        }
        None => (default_styles(), Vec::new()),
    };
    if starting && fi.is_some() && styles.iter().filter(|s| !s.simulated).count() == 1 {
        styles.retain(|s| !s.simulated);
    }
    send(h, CMB2, CB_RESETCONTENT, 0, 0);
    for (i, s) in styles.iter().enumerate() {
        add_string(h, CMB2, &s.name, i as isize);
    }
    send(h, CMB5, CB_RESETCONTENT, 0, 0);
    if flags & CF_NOSCRIPTSEL != 0 {
        add_string(h, CMB5, &w("(none)"), 1);
        if fi.is_some() {
            // SAFETY: plain calls.
            unsafe { EnableWindow(GetDlgItem(h, CMB5), 0) };
        }
    } else {
        for (cs, name) in &scripts {
            add_string(h, CMB5, name, isize::from(*cs));
        }
    }
    let Some(d) = state(h) else { return };
    d.styles = styles;
    d.scripts = if flags & CF_NOSCRIPTSEL != 0 { Vec::new() } else { scripts };
    if !starting {
        let (bold, italic) = d.want;
        let at = d.styles.iter().position(|s| (s.weight >= 600) == bold && s.italic == italic).unwrap_or(0);
        if !d.styles.is_empty() {
            send(h, CMB2, CB_SETCURSEL, at, 0);
        }
        if !d.scripts.is_empty() {
            send(h, CMB5, CB_SETCURSEL, 0, 0);
        }
    }
}

fn selected_style(h: usize) -> Option<Style> {
    let d = state(h)?;
    let i = send(h, CMB2, CB_GETCURSEL, 0, 0);
    if i < 0 {
        return None;
    }
    let k = send(h, CMB2, CB_GETITEMDATA, i as usize, 0) as usize;
    d.styles.get(k).cloned()
}

/// The size box's text as a whole number of points, or None.
fn size_typed(h: usize) -> (Vec<u16>, Option<i32>) {
    let t = item_text(h, CMB3);
    let mut v: i64 = 0;
    if t.is_empty() || t.iter().any(|c| !(u16::from(b'0')..=u16::from(b'9')).contains(c)) {
        return (t, None);
    }
    for c in &t {
        v = (v * 10 + i64::from(*c - u16::from(b'0'))).min(100_000);
    }
    (t, Some(v as i32))
}

/// What the dialog shows, as a LOGFONT, and nFontType, with the flags
/// for what is not chosen.
fn chosen(h: usize) -> (LogFont, (u16, u32)) {
    let mut lf = LogFont::ZERO;
    let Some(d) = state(h) else { return (lf, (0, 0)) };
    let flags = d.flags;
    let mut add = 0u32;
    // The face: the list's choice, or the text typed when it names one.
    let typed = item_text(h, CMB1);
    let sel = send(h, CMB1, CB_GETCURSEL, 0, 0);
    let mut fi = if sel >= 0 { Some(send(h, CMB1, CB_GETITEMDATA, sel as usize, 0) as usize) } else { None };
    if fi.is_some_and(|i| !eq_ci(&d.families[i].name, &typed)) {
        fi = None;
    }
    let listed = fi.is_some() || d.families.iter().any(|f| !typed.is_empty() && eq_ci(&f.name, &typed));
    let style = selected_style(h);
    if style.is_none() {
        add |= CF_NOSTYLESEL;
    }
    let (_, pt) = size_typed(h);
    let pt = match pt {
        Some(p) => p,
        None => {
            add |= CF_NOSIZESEL;
            10
        }
    };
    lf.height = -mul_div(pt, dpi(), 72);
    lf.weight = style.as_ref().map_or(400, |s| if s.weight >= 600 { 700 } else { 400 });
    lf.italic = if style.as_ref().is_some_and(|s| s.italic) { 255 } else { 0 };
    if flags & CF_EFFECTS != 0 {
        // SAFETY: plain calls.
        unsafe {
            lf.strikeout = u8::from(IsDlgButtonChecked(h, CHX1) != 0);
            lf.underline = u8::from(IsDlgButtonChecked(h, CHX2) != 0);
        }
    }
    let mut kind: u16 = REGULAR_FONTTYPE;
    match fi {
        Some(i) => {
            let f = &d.families[i];
            let n = f.name.len().min(31);
            lf.face[..n].copy_from_slice(&f.name[..n]);
            lf.pitch_and_family = f.pitch_and_family;
            lf.out_precision = 3;
            lf.clip_precision = 2;
            lf.quality = 1;
            lf.charset = if flags & CF_NOSCRIPTSEL != 0 {
                1
            } else {
                let s = send(h, CMB5, CB_GETCURSEL, 0, 0);
                if s >= 0 { send(h, CMB5, CB_GETITEMDATA, s as usize, 0) as u8 } else { 0 }
            };
            kind = SCREEN_FONTTYPE | PRINTER_FONTTYPE | 4;
            let (bold, italic) = (lf.weight >= 600, lf.italic != 0);
            if bold {
                kind |= BOLD_FONTTYPE;
            }
            if italic {
                kind |= ITALIC_FONTTYPE;
            }
            if !bold && !italic {
                kind |= REGULAR_FONTTYPE;
            }
            if style.as_ref().is_some_and(|s| s.simulated) {
                kind |= SIMULATED_FONTTYPE;
            }
        }
        None if !listed => add |= CF_NOFACESEL,
        None => {}
    }
    (lf, (kind, add))
}

fn command(h: usize, id: i32, code: u32) {
    match (id, code) {
        (1, BN_CLICKED) => ok(h),
        (2, BN_CLICKED) => {
            // SAFETY: our dialog.
            unsafe { EndDialog(h, 0) };
        }
        (PSH_HELP, BN_CLICKED) => {
            let Some(d) = state(h) else { return };
            // SAFETY: the caller's structure.
            let owner = unsafe { (*d.cf).owner };
            if owner != 0 {
                let msg = {
                    let n = wz("commdlg_help");
                    // SAFETY: a NUL-terminated name.
                    unsafe { RegisterWindowMessageW(n.as_ptr()) }
                };
                // SAFETY: HELPMSGSTRING to the owner.
                unsafe { SendMessageW(owner, msg, h, d.cf as isize) };
            }
        }
        (CMB1, CBN_SELCHANGE) => {
            let sel = send(h, CMB1, CB_GETCURSEL, 0, 0);
            let fi = if sel >= 0 { Some(send(h, CMB1, CB_GETITEMDATA, sel as usize, 0) as usize) } else { None };
            list_face(h, fi, false);
            sample_changed(h);
        }
        (CMB2, CBN_SELCHANGE) => {
            if let (Some(st), Some(d)) = (selected_style(h), state(h)) {
                d.want = (st.weight >= 600, st.italic);
            }
            sample_changed(h);
        }
        (CMB1, CBN_EDITCHANGE) | (CMB3, CBN_SELCHANGE) | (CMB3, CBN_EDITCHANGE) | (CMB4, CBN_SELCHANGE) | (CMB5, CBN_SELCHANGE) => {
            sample_changed(h)
        }
        (CHX1, BN_CLICKED) | (CHX2, BN_CLICKED) => sample_changed(h),
        _ => {}
    }
}

fn message(h: usize, text: &str) {
    let t = wz(text);
    let c = z(&window_text(h));
    // SAFETY: NUL-terminated strings; the box's loop may send messages to
    // the dialog (no state is held across it).
    unsafe { MessageBoxW(h, t.as_ptr(), c.as_ptr(), MB_OK | MB_ICONEXCLAMATION) };
    // SAFETY: plain calls.
    unsafe {
        let b = GetDlgItem(h, CMB3);
        SetFocus(b);
        SendMessageW(b, 0x0142, 0, 0xFFFF_0000); // CB_SETEDITSEL: all
    }
}

fn ok(h: usize) {
    let Some(d) = state(h) else { return };
    let flags = d.flags;
    // SAFETY: the caller's structure.
    let (min, max) = unsafe { ((*d.cf).size_min, (*d.cf).size_max) };
    let (t, pt) = size_typed(h);
    if flags & CF_LIMITSIZE != 0 && !(t.is_empty() && flags & CF_NOSIZESEL != 0) && pt.is_none_or(|p| p < min || p > max) {
        message(h, &format!("Size must be between {min} and {max} points."));
        return;
    }
    if !t.is_empty() && pt.is_none() {
        // SAFETY: the caller's structure.
        unsafe { (*d.cf).flags |= CF_NOSIZESEL };
        message(h, "Size must be a number.");
        return;
    }
    let (lf, (kind, add)) = chosen(h);
    let Some(d) = state(h) else { return };
    // SAFETY: the caller's structure.
    let c = unsafe { &mut *d.cf };
    write_logfont(c.log_font, d.ansi, &lf);
    c.point_size = if add & CF_NOSIZESEL != 0 { 100 } else { pt.unwrap_or(10) * 10 };
    c.flags |= add;
    c.font_type = kind;
    if flags & CF_EFFECTS != 0 {
        let s = send(h, CMB4, CB_GETCURSEL, 0, 0);
        if s >= 0 {
            c.colors = send(h, CMB4, CB_GETITEMDATA, s as usize, 0) as u32;
        }
    }
    if flags & CF_USESTYLE != 0 && c.style != 0 {
        if let Some(st) = selected_style(h) {
            crate::file::put_text(c.style, &st.name, 32, d.ansi);
        }
    }
    // SAFETY: our dialog.
    unsafe { EndDialog(h, 1) };
}

// ------------------------------------------------------------ drawing

/// The choice changed: the sample is drawn again.
fn sample_changed(h: usize) {
    let r = sample_rect(h);
    // SAFETY: a plain call.
    unsafe { InvalidateRect(h, &r, 1) };
}

/// Where the sample is drawn: inside the Sample group, under its title.
fn sample_rect(h: usize) -> Rect {
    let mut r = Rect::default();
    // SAFETY: plain calls.
    unsafe {
        GetWindowRect(GetDlgItem(h, GRP2), &mut r);
        MapWindowPoints(0, h, &mut r, 2);
    }
    Rect { left: r.left + 2, top: r.top + 12, right: r.right - 2, bottom: r.bottom - 2 }
}

fn paint(h: usize) {
    let mut ps = PaintStruct::default();
    // SAFETY: our PAINTSTRUCT.
    let dc = unsafe { BeginPaint(h, &mut ps) };
    if dc == 0 {
        return;
    }
    let (mut lf, _) = chosen(h);
    if let Some(d) = state(h) {
        if lf.face[0] == 0 {
            // No face: the dialog's own.
            lf.face[..7].copy_from_slice(&w("Op Sans"));
        }
        if d.sample != 0 {
            // SAFETY: our font.
            unsafe { DeleteObject(d.sample) };
        }
        // SAFETY: a LOGFONTW.
        d.sample = unsafe { CreateFontIndirectW(&lf) };
        let color = if d.flags & CF_EFFECTS != 0 {
            let s = send(h, CMB4, CB_GETCURSEL, 0, 0);
            if s >= 0 { send(h, CMB4, CB_GETITEMDATA, s as usize, 0) as u32 } else { 0 }
        } else {
            0
        };
        let mut r = sample_rect(h);
        let text = w("AaBbYyZz");
        // SAFETY: drawing into our DC with our font.
        unsafe {
            let old = SelectObject(dc, d.sample);
            SetBkMode(dc, TRANSPARENT);
            SetTextColor(dc, color);
            DrawTextW(dc, text.as_ptr(), text.len() as i32, &mut r, 1 | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
            SelectObject(dc, old);
        }
    }
    // SAFETY: as above.
    unsafe { EndPaint(h, &ps) };
}

fn fill(dc: usize, r: &Rect, c: u32) {
    // SAFETY: a brush made and freed here.
    unsafe {
        let b = CreateSolidBrush(c);
        FillRect(dc, r, b);
        DeleteObject(b);
    }
}

fn draw_item(h: usize, di: &DrawItem) {
    let Some(d) = state(h) else { return };
    let dc = di.dc;
    let r = di.rect;
    let selected = di.state & ODS_SELECTED != 0;
    // SAFETY: plain calls (COLOR_HIGHLIGHT, COLOR_WINDOW, their texts).
    let (back, fore) = unsafe { if selected { (GetSysColor(13), GetSysColor(14)) } else { (GetSysColor(5), GetSysColor(8)) } };
    fill(dc, &r, back);
    if di.item_id == u32::MAX {
        return;
    }
    let id = di.ctl_id as i32;
    let len = send(h, id, CB_GETLBTEXTLEN, di.item_id as usize, 0);
    let mut text = alloc::vec![0u16; len.max(0) as usize + 1];
    send(h, id, CB_GETLBTEXT, di.item_id as usize, text.as_mut_ptr() as isize);
    text.truncate(len.max(0) as usize);
    let mut tr = Rect { left: r.left + 3, top: r.top, right: r.right - 2, bottom: r.bottom };
    // The face's or style's own look.
    let mut font = 0usize;
    if id == CMB1 || id == CMB2 {
        let mut lf = LogFont::ZERO;
        lf.height = -13;
        lf.weight = 400;
        let face = if id == CMB1 { text.clone() } else { d.face.map(|i| d.families[i].name.clone()).unwrap_or_else(|| w("Op Sans")) };
        if id == CMB2 {
            if let Some(s) = d.styles.get(di.data) {
                lf.weight = s.weight;
                lf.italic = u8::from(s.italic);
            }
        }
        let n = face.len().min(31);
        lf.face[..n].copy_from_slice(&face[..n]);
        // SAFETY: a LOGFONTW.
        font = unsafe { CreateFontIndirectW(&lf) };
    }
    if id == CMB4 {
        let sw = Rect { left: r.left + 3, top: r.top + 2, right: r.left + 27, bottom: r.bottom - 2 };
        fill(dc, &sw, rgb(0x000000));
        fill(dc, &Rect { left: sw.left + 1, top: sw.top + 1, right: sw.right - 1, bottom: sw.bottom - 1 }, di.data as u32 & 0xFF_FFFF);
        tr.left = sw.right + 4;
    }
    // SAFETY: drawing into the item's DC.
    unsafe {
        let old = SelectObject(dc, if font != 0 { font } else { d.font });
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, fore);
        DrawTextW(dc, text.as_ptr(), text.len() as i32, &mut tr, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS);
        SelectObject(dc, old);
        if font != 0 {
            DeleteObject(font);
        }
    }
    if di.state & ODS_FOCUS != 0 {
        // SAFETY: a plain call.
        unsafe { DrawFocusRect(dc, &r) };
    }
}

// ------------------------------------------------------------ exports

#[unsafe(no_mangle)]
pub extern "system" fn ChooseFontW(cf: *mut Cf) -> i32 {
    run(cf, false)
}

#[unsafe(no_mangle)]
pub extern "system" fn ChooseFontA(cf: *mut Cf) -> i32 {
    run(cf, true)
}
