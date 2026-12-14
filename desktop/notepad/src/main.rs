//! notepad.exe: Notepad, a plain text editor.
//!
//! One window: a menu bar, user32's multi-line EDIT control and a status
//! bar Notepad paints itself (the caret's line and column, the zoom, the
//! file's line endings and encoding). The title is the file's name, after
//! a `*` while there are unsaved changes, and " - Notepad".
//!
//! * File: New, New Window, Open, Save, Save As (comdlg32's dialogs; Save
//!   As adds an Encoding box below the dialog's own controls, a hook
//!   template in the Explorer style), Page Setup and Print (comdlg32's
//!   PageSetupDlg and PrintDlg: OpOS has no printers yet, and they say
//!   so as Windows does), Exit. New, Open, Exit and closing the window
//!   ask first when there are unsaved changes: Save, Don't Save or
//!   Cancel.
//! * Edit: Undo, Cut, Copy, Paste and Delete (the control's own), Find,
//!   Find Next, Find Previous and Replace (comdlg32's FindText and
//!   ReplaceText, modeless: the message loop gives them their keys),
//!   Go To, Select All, Time/Date.
//! * Format: Word Wrap (the control made again, with or without
//!   ES_AUTOHSCROLL), Font (comdlg32's ChooseFont: the face, style and
//!   size; Op Mono, Consolas's stand-in, at 11 points to begin with).
//! * View: Zoom In, Zoom Out, Restore Default Zoom (10% to 500%), Status
//!   Bar.
//!
//! Files: see `text.rs`. Notepad reads UTF-8 with or without a byte order
//! mark, UTF-16 LE and BE with one, and the ANSI code page; CR LF, LF and
//! CR line endings. It saves a file as it found it (encoding and line
//! endings) unless Save As chooses another encoding; new files are UTF-8
//! without a byte order mark, with CR LF line endings (the choice is
//! Windows's Notepad's since 2019, and CR LF is what every Windows
//! program reads).
//!
//! `notepad PATH` opens PATH (`.txt` added when the name has no
//! extension); when there is no such file it asks whether to make it.
//!
//! The settings (word wrap, status bar, font, zoom) last as long as the
//! window: they are not kept in the registry.

#![no_std]
#![no_main]

extern crate alloc;

mod dialogs;
mod sys;
mod text;

use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use opos_dllmem as _;
use opos_dllrt as _;
use opos_winapp::app::{self, State};
use opos_winapp::gdi::{self, Dc};
use opos_winapp::say;
use opos_winapp::sys::*;
use sys::{Accel, FindReplace, Ofn};
use text::{Encoding, Eol};

/// The personality routine that the prebuilt `compiler_builtins` names in
/// the unwind data of its 128-bit division (it was built for unwinding).
/// Notepad is built with panic=abort, so nothing ever unwinds and this is
/// never called (as in the compositor).
#[unsafe(no_mangle)]
pub extern "C" fn __CxxFrameHandler3() -> i32 {
    1 // ExceptionContinueSearch
}

/// The main window's class (Windows's Notepad's, which the dock pins).
const CLASS: &str = "Notepad";
/// The edit control's id (as in Windows's Notepad).
const ID_EDIT: usize = 15;
const STATUS_H: i32 = 24;
/// The client area of a new window.
const CLIENT: (i32, i32) = (760, 500);
/// The font Notepad starts with: Op Mono (Consolas's stand-in) at 11
/// points, 15 pixels at 96 dots an inch.
const FONT_PX: i32 = 15;

const CMD_NEW: u16 = 0x101;
const CMD_NEW_WINDOW: u16 = 0x102;
const CMD_OPEN: u16 = 0x103;
const CMD_SAVE: u16 = 0x104;
const CMD_SAVE_AS: u16 = 0x105;
const CMD_EXIT: u16 = 0x106;
const CMD_PAGE_SETUP: u16 = 0x107;
const CMD_PRINT: u16 = 0x108;
const CMD_UNDO: u16 = 0x110;
const CMD_CUT: u16 = 0x111;
const CMD_COPY: u16 = 0x112;
const CMD_PASTE: u16 = 0x113;
const CMD_DELETE: u16 = 0x114;
const CMD_FIND: u16 = 0x115;
const CMD_FIND_NEXT: u16 = 0x116;
const CMD_FIND_PREV: u16 = 0x117;
const CMD_REPLACE: u16 = 0x118;
const CMD_GOTO: u16 = 0x119;
const CMD_SELECT_ALL: u16 = 0x11A;
const CMD_TIME_DATE: u16 = 0x11B;
const CMD_WRAP: u16 = 0x120;
const CMD_FONT: u16 = 0x121;
const CMD_ZOOM_IN: u16 = 0x130;
const CMD_ZOOM_OUT: u16 = 0x131;
const CMD_ZOOM_RESET: u16 = 0x132;
const CMD_STATUS: u16 = 0x133;
const CMD_ABOUT: u16 = 0x140;

const WM_SETTEXT: u32 = 0x000C;
const WM_INITMENUPOPUP: u32 = 0x0117;
const WM_CUT: u32 = 0x0300;
const WM_COPY: u32 = 0x0301;
const WM_PASTE: u32 = 0x0302;
const WM_CLEAR: u32 = 0x0303;
const EM_GETSEL: u32 = 0x00B0;
const EM_SETSEL: u32 = 0x00B1;
const EM_SCROLLCARET: u32 = 0x00B7;
const EM_GETMODIFY: u32 = 0x00B8;
const EM_SETMODIFY: u32 = 0x00B9;
const EM_GETLINECOUNT: u32 = 0x00BA;
const EM_LINEINDEX: u32 = 0x00BB;
const EM_REPLACESEL: u32 = 0x00C2;
const EM_LIMITTEXT: u32 = 0x00C5;
const EM_CANUNDO: u32 = 0x00C6;
const EM_UNDO: u32 = 0x00C7;
const EM_LINEFROMCHAR: u32 = 0x00C9;
const ES_MULTILINE: u32 = 0x4;
const ES_AUTOVSCROLL: u32 = 0x40;
const ES_AUTOHSCROLL: u32 = 0x80;
const ES_NOHIDESEL: u32 = 0x100;
const WS_HSCROLL: u32 = 0x0010_0000;
const MF_GRAYED: u32 = 0x1;
const MF_CHECKED: u32 = 0x8;
const MF_POPUP: u32 = 0x10;
const MF_SEPARATOR: u32 = 0x800;
const MB_OKCANCEL: u32 = 0x1;
const MB_YESNOCANCEL: u32 = 0x3;
const MB_ICONINFORMATION: u32 = 0x40;
const IDOK: i32 = 1;
const IDNO: i32 = 7;
const CF_TEXT: u32 = 1;
const CF_UNICODETEXT: u32 = 13;
const FVIRTKEY: u8 = 0x1;
const FSHIFT: u8 = 0x4;
const FCONTROL: u8 = 0x8;

// The status bar's colours (0xRRGGBB), as Task Manager's headings.
const TEXT: u32 = 0x1B1F26;
const LINE: u32 = 0xD8DCE2;
const BAR_FILL: u32 = 0xF3F4F6;

/// What the window procedure needs while the state is taken (a modal
/// dialog runs inside a command): the edit control, whether the status
/// bar shows, the find dialog and its registered message.
static EDIT: AtomicUsize = AtomicUsize::new(0);
static SHOW_STATUS: AtomicBool = AtomicBool::new(true);
static FIND_DLG: AtomicUsize = AtomicUsize::new(0);
static FIND_MSG: AtomicU32 = AtomicU32::new(0);

/// What the status bar shows.
#[derive(Clone, PartialEq, Eq)]
struct Bar {
    line: usize,
    col: usize,
    zoom: u32,
    eol: Eol,
    encoding: Encoding,
}

static BAR: State<Bar> = State::new();

/// The find dialog's FINDREPLACE and its buffers (they must outlive the
/// dialog).
struct Find {
    fr: FindReplace,
    what: [u16; 256],
    with: [u16; 256],
}

struct Notepad {
    main: usize,
    menu: usize,
    font: usize,
    path: Option<String>,
    encoding: Encoding,
    eol: Eol,
    wrap: bool,
    /// The font chosen (its height at 100%).
    lf: sys::LogFont,
    zoom: u32,
    /// The unsaved-changes marker the title shows.
    modified: bool,
    /// Where Open and Save As start.
    folder: Option<String>,
    find: alloc::boxed::Box<Find>,
    /// The last search (F3): the text and FR_DOWN | FR_MATCHCASE.
    last: Vec<u16>,
    last_flags: u32,
}

static STATE: State<Notepad> = State::new();

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    exit(run())
}

fn run() -> u32 {
    if !app::register(CLASS, wndproc) {
        say!("notepad: cannot register its window class");
        return 1;
    }
    let name = wide("commdlg_FindReplace");
    // SAFETY: a terminated name.
    FIND_MSG.store(unsafe { sys::RegisterWindowMessageW(name.as_ptr()) }, Ordering::Relaxed);
    let menu = menus();
    let accel = accelerators();
    let lf = sys::LogFont::new("Op Mono", -FONT_PX);
    let font = make_font(&lf, 100);
    let main = create_main(menu);
    if main == 0 {
        say!("notepad: cannot create its window");
        return 1;
    }
    let edit = make_edit(main, false, font);
    if edit == 0 {
        say!("notepad: cannot create its edit control");
        return 1;
    }
    EDIT.store(edit, Ordering::Relaxed);
    BAR.set(Bar { line: 1, col: 1, zoom: 100, eol: Eol::Crlf, encoding: Encoding::Utf8 });
    let find = alloc::boxed::Box::new(Find {
        fr: FindReplace {
            size: size_of::<FindReplace>() as u32,
            owner: main,
            instance: 0,
            flags: 0,
            find_what: core::ptr::null_mut(),
            replace_with: core::ptr::null_mut(),
            find_len: 256,
            replace_len: 256,
            cust_data: 0,
            hook: 0,
            template_name: core::ptr::null(),
        },
        what: [0; 256],
        with: [0; 256],
    });
    STATE.set(Notepad {
        main,
        menu,
        font,
        path: None,
        encoding: Encoding::Utf8,
        eol: Eol::Crlf,
        wrap: false,
        lf,
        zoom: 100,
        modified: false,
        folder: None,
        find,
        last: Vec::new(),
        last_flags: sys::FR_DOWN,
    });
    layout(main);
    // SAFETY: plain calls on our window.
    unsafe {
        ShowWindow(main, SW_SHOW);
        UpdateWindow(main);
        SetFocus(edit);
    }
    let arg = arguments();
    let arg = arg.trim().trim_matches('"');
    let go_on = STATE
        .with(|n| {
            n.set_title();
            if arg.is_empty() { true } else { n.open_argument(arg) }
        })
        .unwrap_or(false);
    if !go_on {
        // SAFETY: our window.
        unsafe { DestroyWindow(main) };
    }
    message_loop(main, accel)
}

/// The main window, `CLIENT` inside (its menu bar too), where the system
/// puts new windows.
fn create_main(menu: usize) -> usize {
    let style = WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN;
    let mut r = [0, 0, CLIENT.0, CLIENT.1];
    let (c, t) = (wide(CLASS), wide("Untitled - Notepad"));
    // SAFETY: plain calls with valid strings and rectangle.
    unsafe {
        AdjustWindowRectEx(&mut r, style, 1, 0);
        CreateWindowExW(0, c.as_ptr(), t.as_ptr(), style, CW_USEDEFAULT, CW_USEDEFAULT, r[2] - r[0], r[3] - r[1], 0, menu, GetModuleHandleW(0), 0)
    }
}

/// The edit control (`wrap`: word wrap, no horizontal scrolling).
fn make_edit(main: usize, wrap: bool, font: usize) -> usize {
    let mut style = WS_VSCROLL | ES_MULTILINE | ES_AUTOVSCROLL | ES_NOHIDESEL | WS_TABSTOP;
    if !wrap {
        style |= WS_HSCROLL | ES_AUTOHSCROLL;
    }
    let e = app::control(main, "EDIT", "", style, 0, ID_EDIT, [0, 0, 0, 0]);
    if e != 0 {
        // SAFETY: plain calls on our control.
        unsafe {
            SendMessageW(e, WM_SETFONT, font, 0);
            SendMessageW(e, EM_LIMITTEXT, 0, 0);
        }
    }
    e
}

/// The font `lf` at `zoom` percent.
fn make_font(lf: &sys::LogFont, zoom: u32) -> usize {
    let mut l = *lf;
    let px = ((lf.height.unsigned_abs() * zoom + 50) / 100).max(4) as i32;
    l.height = if lf.height > 0 { px } else { -px };
    // SAFETY: a LOGFONT.
    let f = unsafe { sys::CreateFontIndirectW(&l) };
    if f == 0 { gdi::gui_font() } else { f }
}

/// A popup menu of `items` (id 0: a separator; a popup is added by its
/// handle with MF_POPUP).
fn popup(items: &[(u16, &str)]) -> usize {
    // SAFETY: plain calls with terminated strings.
    unsafe {
        let m = sys::CreatePopupMenu();
        for &(id, t) in items {
            if id == 0 {
                sys::AppendMenuW(m, MF_SEPARATOR, 0, core::ptr::null());
            } else {
                let w = wide(t);
                sys::AppendMenuW(m, 0, usize::from(id), w.as_ptr());
            }
        }
        m
    }
}

fn add_popup(to: usize, sub: usize, text: &str) {
    let w = wide(text);
    // SAFETY: a terminated string and our menus.
    unsafe { sys::AppendMenuW(to, MF_POPUP, sub, w.as_ptr()) };
}

fn menus() -> usize {
    let file = popup(&[
        (CMD_NEW, "&New\tCtrl+N"),
        (CMD_NEW_WINDOW, "New &Window\tCtrl+Shift+N"),
        (CMD_OPEN, "&Open...\tCtrl+O"),
        (CMD_SAVE, "&Save\tCtrl+S"),
        (CMD_SAVE_AS, "Save &As...\tCtrl+Shift+S"),
        (0, ""),
        (CMD_PAGE_SETUP, "Page Set&up..."),
        (CMD_PRINT, "&Print...\tCtrl+P"),
        (0, ""),
        (CMD_EXIT, "E&xit"),
    ]);
    let edit = popup(&[
        (CMD_UNDO, "&Undo\tCtrl+Z"),
        (0, ""),
        (CMD_CUT, "Cu&t\tCtrl+X"),
        (CMD_COPY, "&Copy\tCtrl+C"),
        (CMD_PASTE, "&Paste\tCtrl+V"),
        (CMD_DELETE, "De&lete\tDel"),
        (0, ""),
        (CMD_FIND, "&Find...\tCtrl+F"),
        (CMD_FIND_NEXT, "Find &Next\tF3"),
        (CMD_FIND_PREV, "Find Pre&vious\tShift+F3"),
        (CMD_REPLACE, "&Replace...\tCtrl+H"),
        (CMD_GOTO, "&Go To...\tCtrl+G"),
        (0, ""),
        (CMD_SELECT_ALL, "Select &All\tCtrl+A"),
        (CMD_TIME_DATE, "Time/&Date\tF5"),
    ]);
    let format = popup(&[(CMD_WRAP, "&Word Wrap"), (CMD_FONT, "&Font...")]);
    let zoom = popup(&[(CMD_ZOOM_IN, "Zoom &In\tCtrl+Plus"), (CMD_ZOOM_OUT, "Zoom &Out\tCtrl+Minus"), (CMD_ZOOM_RESET, "&Restore Default Zoom\tCtrl+0")]);
    let view = popup(&[]);
    add_popup(view, zoom, "&Zoom");
    let s = wide("&Status Bar");
    // SAFETY: a terminated string and our menu.
    unsafe { sys::AppendMenuW(view, 0, usize::from(CMD_STATUS), s.as_ptr()) };
    let help = popup(&[(CMD_ABOUT, "&About Notepad")]);
    // SAFETY: a plain call.
    let bar = unsafe { sys::CreateMenu() };
    add_popup(bar, file, "&File");
    add_popup(bar, edit, "&Edit");
    add_popup(bar, format, "F&ormat");
    add_popup(bar, view, "&View");
    add_popup(bar, help, "&Help");
    bar
}

fn accelerators() -> usize {
    let ctrl = FVIRTKEY | FCONTROL;
    let a = |virt: u8, key: u16, cmd: u16| Accel { virt, key, cmd };
    let t = [
        a(ctrl, u16::from(b'N'), CMD_NEW),
        a(ctrl | FSHIFT, u16::from(b'N'), CMD_NEW_WINDOW),
        a(ctrl, u16::from(b'O'), CMD_OPEN),
        a(ctrl, u16::from(b'S'), CMD_SAVE),
        a(ctrl | FSHIFT, u16::from(b'S'), CMD_SAVE_AS),
        a(ctrl, u16::from(b'P'), CMD_PRINT),
        a(ctrl, u16::from(b'F'), CMD_FIND),
        a(FVIRTKEY, 0x72, CMD_FIND_NEXT),          // F3
        a(FVIRTKEY | FSHIFT, 0x72, CMD_FIND_PREV), // Shift+F3
        a(ctrl, u16::from(b'H'), CMD_REPLACE),
        a(ctrl, u16::from(b'G'), CMD_GOTO),
        a(ctrl, u16::from(b'A'), CMD_SELECT_ALL),
        a(FVIRTKEY, 0x74, CMD_TIME_DATE), // F5
        a(ctrl, 0xBB, CMD_ZOOM_IN),       // VK_OEM_PLUS
        a(ctrl, 0x6B, CMD_ZOOM_IN),       // VK_ADD
        a(ctrl, 0xBD, CMD_ZOOM_OUT),      // VK_OEM_MINUS
        a(ctrl, 0x6D, CMD_ZOOM_OUT),      // VK_SUBTRACT
        a(ctrl, u16::from(b'0'), CMD_ZOOM_RESET),
        a(ctrl, 0x60, CMD_ZOOM_RESET), // VK_NUMPAD0
    ];
    // SAFETY: a table of the length given.
    unsafe { sys::CreateAcceleratorTableW(t.as_ptr(), t.len() as i32) }
}

/// The message loop: the find dialog's keys first, then the
/// accelerators; after each message, the status bar and title follow the
/// edit control.
fn message_loop(main: usize, accel: usize) -> u32 {
    let mut msg = Msg::default();
    // SAFETY: a MSG.
    while unsafe { GetMessageW(&mut msg, 0, 0, 0) } > 0 {
        let find = FIND_DLG.load(Ordering::Relaxed);
        // SAFETY: the message just taken, our window and table.
        let done = unsafe { find != 0 && sys::IsDialogMessageW(find, &msg) != 0 || sys::TranslateAcceleratorW(main, accel, &msg) != 0 };
        if !done {
            // SAFETY: as above.
            unsafe {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        STATE.with(|n| n.follow());
    }
    msg.wparam as u32
}

/// Places the edit control above the status bar.
fn layout(main: usize) {
    let (w, h) = app::client_size(main);
    let bar = if SHOW_STATUS.load(Ordering::Relaxed) { STATUS_H } else { 0 };
    app::place(EDIT.load(Ordering::Relaxed), [0, 0, w, (h - bar).max(0)]);
    invalidate_bar(main);
}

fn bar_rect(main: usize) -> [i32; 4] {
    let (w, h) = app::client_size(main);
    [0, h - STATUS_H, w, h]
}

fn invalidate_bar(main: usize) {
    if SHOW_STATUS.load(Ordering::Relaxed) {
        let r = bar_rect(main);
        // SAFETY: a valid rectangle.
        unsafe { InvalidateRect(main, &r, 0) };
    }
}

/// The status bar: from the right, the encoding, the line endings, the
/// zoom and the caret's line and column.
fn paint_bar(main: usize, dc: &Dc) {
    if !SHOW_STATUS.load(Ordering::Relaxed) {
        return;
    }
    let Some(b) = BAR.with(|b| b.clone()) else { return };
    let r = bar_rect(main);
    dc.fill(r, BAR_FILL);
    dc.hline(r[0], r[2], r[1], LINE);
    let old = dc.font(gdi::gui_font());
    let fields = [
        (format!("Ln {}, Col {}", b.line, b.col), 150),
        (format!("{}%", b.zoom), 60),
        (String::from(b.eol.name()), 130),
        (String::from(b.encoding.name()), 130),
    ];
    let mut x = r[2] - fields.iter().map(|f| f.1).sum::<i32>();
    for (text, w) in fields {
        dc.fill([x, r[1] + 5, x + 1, r[3] - 4], LINE);
        dc.text(&text, [x + 10, r[1] + 1, x + w - 4, r[3]], TEXT, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
        x += w;
    }
    dc.font(old);
}

unsafe extern "system" fn wndproc(h: usize, m: u32, wp: usize, lp: isize) -> isize {
    let find_msg = FIND_MSG.load(Ordering::Relaxed);
    if m == find_msg && find_msg != 0 {
        STATE.with(|n| n.find_message(lp as *const FindReplace));
        return 0;
    }
    match m {
        WM_SIZE => {
            layout(h);
            0
        }
        WM_SETFOCUS => {
            // SAFETY: a plain call.
            unsafe { SetFocus(EDIT.load(Ordering::Relaxed)) };
            0
        }
        WM_PAINT => {
            app::paint(h, |dc, _| paint_bar(h, &dc));
            0
        }
        WM_COMMAND if lp == 0 => {
            STATE.with(|n| n.command(loword(wp) as u16));
            0
        }
        WM_INITMENUPOPUP => {
            STATE.with(|n| n.init_menus());
            0
        }
        WM_CLOSE => {
            if STATE.with(|n| n.may_discard()) == Some(true) {
                // SAFETY: our window.
                unsafe { DestroyWindow(h) };
            }
            0
        }
        WM_DESTROY => {
            // SAFETY: a plain call.
            unsafe { PostQuitMessage(0) };
            0
        }
        // SAFETY: the default for the rest.
        _ => unsafe { DefWindowProcW(h, m, wp, lp) },
    }
}

fn send(h: usize, m: u32, wp: usize, lp: isize) -> isize {
    // SAFETY: messages to our own windows.
    unsafe { SendMessageW(h, m, wp, lp) }
}

fn message(owner: usize, text: &str, kind: u32) -> i32 {
    let (t, c) = (wide(text), wide("Notepad"));
    // SAFETY: terminated strings.
    unsafe { MessageBoxW(owner, t.as_ptr(), c.as_ptr(), kind) }
}

/// The last part of a path.
fn file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

/// A path's folder.
fn folder_of(path: &str) -> Option<String> {
    path.rfind(['\\', '/']).map(|i| String::from(&path[..i.max(3).min(path.len())]))
}

/// The NUL-terminated text at `p`.
fn text_at(p: *const u16, max: usize) -> Vec<u16> {
    let mut v = Vec::new();
    for i in 0..max {
        // SAFETY: within the caller's buffer of `max` characters.
        let c = unsafe { *p.add(i) };
        if c == 0 {
            break;
        }
        v.push(c);
    }
    v
}

impl Notepad {
    fn edit(&self) -> usize {
        EDIT.load(Ordering::Relaxed)
    }

    fn sel(&self) -> (usize, usize) {
        let (mut a, mut b) = (0u32, 0u32);
        send(self.edit(), EM_GETSEL, (&raw mut a) as usize, (&raw mut b) as isize);
        (a as usize, b as usize)
    }

    fn set_title(&mut self) {
        let name = self.path.as_deref().map_or("Untitled", file_name);
        app::set_text(self.main, &format!("{}{name} - Notepad", if self.modified { "*" } else { "" }));
    }

    /// After each message: the title's marker and the status bar follow
    /// the edit control.
    fn follow(&mut self) {
        let modified = send(self.edit(), EM_GETMODIFY, 0, 0) != 0;
        if modified != self.modified {
            self.modified = modified;
            self.set_title();
        }
        let (_, b) = self.sel();
        let line = send(self.edit(), EM_LINEFROMCHAR, b, 0).max(0) as usize;
        let start = send(self.edit(), EM_LINEINDEX, line, 0).max(0) as usize;
        let now = Bar { line: line + 1, col: b.saturating_sub(start) + 1, zoom: self.zoom, eol: self.eol, encoding: self.encoding };
        let changed = BAR.with(|bar| core::mem::replace(bar, now.clone()) != now).unwrap_or(false);
        if changed {
            invalidate_bar(self.main);
        }
    }

    fn command(&mut self, id: u16) {
        let e = self.edit();
        match id {
            CMD_NEW => {
                if self.may_discard() {
                    self.set_text(&[]);
                    self.path = None;
                    self.encoding = Encoding::Utf8;
                    self.eol = Eol::Crlf;
                    self.modified = false;
                    self.set_title();
                }
            }
            CMD_NEW_WINDOW => sys::start_another(),
            CMD_OPEN => {
                if !self.may_discard() {
                    return;
                }
                if let Some(p) = self.open_dialog() {
                    self.load(&p);
                }
            }
            CMD_SAVE => {
                self.save();
            }
            CMD_SAVE_AS => {
                self.save_as();
            }
            CMD_PAGE_SETUP => sys::page_setup(self.main),
            CMD_PRINT => sys::print(self.main),
            CMD_EXIT => {
                // SAFETY: our window.
                unsafe { PostMessageW(self.main, WM_CLOSE, 0, 0) };
            }
            CMD_UNDO => {
                send(e, EM_UNDO, 0, 0);
            }
            CMD_CUT => {
                send(e, WM_CUT, 0, 0);
            }
            CMD_COPY => {
                send(e, WM_COPY, 0, 0);
            }
            CMD_PASTE => {
                send(e, WM_PASTE, 0, 0);
            }
            CMD_DELETE => {
                send(e, WM_CLEAR, 0, 0);
            }
            CMD_FIND => self.open_find(false),
            CMD_REPLACE => self.open_find(true),
            CMD_FIND_NEXT | CMD_FIND_PREV => {
                if self.last.is_empty() {
                    self.open_find(false);
                } else {
                    let flags = (self.last_flags & !sys::FR_DOWN) | if id == CMD_FIND_NEXT { sys::FR_DOWN } else { 0 };
                    let what = self.last.clone();
                    self.search(&what, flags);
                }
            }
            CMD_GOTO => {
                let lines = send(e, EM_GETLINECOUNT, 0, 0).max(1) as usize;
                let (_, b) = self.sel();
                let current = send(e, EM_LINEFROMCHAR, b, 0).max(0) as usize + 1;
                if let Some(n) = dialogs::go_to(self.main, current, lines) {
                    let i = send(e, EM_LINEINDEX, n - 1, 0).max(0) as usize;
                    send(e, EM_SETSEL, i, i as isize);
                    send(e, EM_SCROLLCARET, 0, 0);
                }
            }
            CMD_SELECT_ALL => {
                send(e, EM_SETSEL, 0, -1);
            }
            CMD_TIME_DATE => {
                let t = wide(&sys::time_date());
                send(e, EM_REPLACESEL, 1, t.as_ptr() as isize);
            }
            CMD_WRAP => self.set_wrap(!self.wrap),
            CMD_FONT => {
                if let Some(lf) = sys::choose_font(self.main, &self.lf) {
                    self.lf = lf;
                    self.new_font();
                }
            }
            CMD_ZOOM_IN | CMD_ZOOM_OUT | CMD_ZOOM_RESET => {
                self.zoom = match id {
                    CMD_ZOOM_IN => (self.zoom + 10).min(500),
                    CMD_ZOOM_OUT => self.zoom.saturating_sub(10).max(10),
                    _ => 100,
                };
                self.new_font();
            }
            CMD_STATUS => {
                SHOW_STATUS.fetch_xor(true, Ordering::Relaxed);
                layout(self.main);
            }
            CMD_ABOUT => {
                let (t, c) = (wide("Notepad\r\n\r\nOpOS's plain text editor."), wide("About Notepad"));
                // SAFETY: terminated strings.
                unsafe { MessageBoxW(self.main, t.as_ptr(), c.as_ptr(), MB_ICONINFORMATION) };
            }
            _ => {}
        }
    }

    /// WM_INITMENUPOPUP: what can be done now.
    fn init_menus(&mut self) {
        let e = self.edit();
        let (a, b) = self.sel();
        // SAFETY: plain calls.
        let paste = unsafe { sys::IsClipboardFormatAvailable(CF_UNICODETEXT) != 0 || sys::IsClipboardFormatAvailable(CF_TEXT) != 0 };
        // SAFETY: a plain call.
        let empty = unsafe { sys::GetWindowTextLengthW(e) } == 0;
        let enable = |id: u16, on: bool| {
            // SAFETY: our menu.
            unsafe { sys::EnableMenuItem(self.menu, u32::from(id), if on { 0 } else { MF_GRAYED }) };
        };
        enable(CMD_UNDO, send(e, EM_CANUNDO, 0, 0) != 0);
        for id in [CMD_CUT, CMD_COPY, CMD_DELETE] {
            enable(id, a < b);
        }
        enable(CMD_PASTE, paste);
        for id in [CMD_FIND, CMD_FIND_NEXT, CMD_FIND_PREV] {
            enable(id, !empty);
        }
        let check = |id: u16, on: bool| {
            // SAFETY: our menu.
            unsafe { sys::CheckMenuItem(self.menu, u32::from(id), if on { MF_CHECKED } else { 0 }) };
        };
        check(CMD_WRAP, self.wrap);
        check(CMD_STATUS, SHOW_STATUS.load(Ordering::Relaxed));
    }

    fn set_text(&mut self, t: &[u16]) {
        let mut z = Vec::with_capacity(t.len() + 1);
        z.extend_from_slice(t);
        z.push(0);
        send(self.edit(), WM_SETTEXT, 0, z.as_ptr() as isize);
    }

    /// Unsaved changes: asks whether to save them. Whether to go on.
    fn may_discard(&mut self) -> bool {
        if send(self.edit(), EM_GETMODIFY, 0, 0) == 0 {
            return true;
        }
        let name = dialogs::display_name(self.path.as_deref());
        match dialogs::save_changes(self.main, &name) {
            dialogs::IDYES => self.save(),
            dialogs::IDNO => true,
            _ => false,
        }
    }

    /// `notepad PATH`: opens it, or asks whether to make it. Whether
    /// Notepad goes on (not after Cancel).
    fn open_argument(&mut self, arg: &str) -> bool {
        let mut path = sys::full_path(arg);
        if !sys::is_file(&path) && !file_name(&path).contains('.') {
            path.push_str(".txt");
        }
        if sys::is_file(&path) {
            self.load(&path);
            return true;
        }
        let q = format!("Cannot find the {} file.\r\n\r\nDo you want to create a new file?", file_name(&path));
        match message(self.main, &q, MB_YESNOCANCEL | MB_ICONEXCLAMATION) {
            IDYES => {
                match sys::write_file(&path, &[]) {
                    Ok(()) => {
                        self.load(&path);
                    }
                    Err(e) => {
                        message(self.main, &format!("{path}\r\n{}", sys::error_text(e)), MB_ICONEXCLAMATION);
                    }
                }
                true
            }
            IDNO => true,
            _ => false,
        }
    }

    /// Reads file `path` into the window.
    fn load(&mut self, path: &str) -> bool {
        match sys::read_file(path) {
            Ok(b) => {
                let d = text::decode(&b);
                self.set_text(&d.text);
                self.path = Some(String::from(path));
                self.folder = folder_of(path);
                self.encoding = d.encoding;
                self.eol = d.eol;
                self.modified = false;
                self.set_title();
                true
            }
            Err(e) => {
                message(self.main, &format!("{path}\r\n{}", sys::error_text(e)), MB_ICONEXCLAMATION);
                false
            }
        }
    }

    /// Writes the text to `path`. Whether it was saved.
    fn write(&mut self, path: &str, encoding: Encoding) -> bool {
        let t = sys::window_text(self.edit());
        let (bytes, lost) = text::encode(&t, encoding, self.eol);
        if lost
            && message(self.main, "Some characters in this file cannot be saved as ANSI and will be lost.\r\n\r\nSave it anyway?", MB_OKCANCEL | MB_ICONEXCLAMATION)
                != IDOK
        {
            return false;
        }
        match sys::write_file(path, &bytes) {
            Ok(()) => {
                send(self.edit(), EM_SETMODIFY, 0, 0);
                self.path = Some(String::from(path));
                self.folder = folder_of(path);
                self.encoding = encoding;
                self.modified = false;
                self.set_title();
                true
            }
            Err(e) => {
                message(self.main, &format!("{path}\r\n{}", sys::error_text(e)), MB_ICONEXCLAMATION);
                false
            }
        }
    }

    fn save(&mut self) -> bool {
        match self.path.clone() {
            Some(p) => self.write(&p, self.encoding),
            None => self.save_as(),
        }
    }

    fn ofn(&self, file: &mut [u16], filter: &[u16], ext: &[u16], dir: &[u16]) -> Ofn {
        Ofn {
            size: size_of::<Ofn>() as u32,
            owner: self.main,
            instance: 0,
            filter: filter.as_ptr(),
            custom_filter: core::ptr::null_mut(),
            max_cust_filter: 0,
            filter_index: 1,
            file: file.as_mut_ptr(),
            max_file: file.len() as u32,
            file_title: core::ptr::null_mut(),
            max_file_title: 0,
            initial_dir: if self.folder.is_some() { dir.as_ptr() } else { core::ptr::null() },
            title: core::ptr::null(),
            flags: sys::OFN_HIDEREADONLY | sys::OFN_PATHMUSTEXIST | sys::OFN_NOCHANGEDIR | sys::OFN_EXPLORER,
            file_offset: 0,
            file_extension: 0,
            def_ext: ext.as_ptr(),
            cust_data: 0,
            hook: None,
            template_name: core::ptr::null(),
            reserved_ptr: 0,
            reserved: 0,
            flags_ex: 0,
        }
    }

    fn open_dialog(&mut self) -> Option<String> {
        let filter = filter();
        let (ext, dir) = (wide("txt"), wide(self.folder.as_deref().unwrap_or("")));
        let mut file = vec![0u16; 1024];
        let mut o = self.ofn(&mut file, &filter, &ext, &dir);
        o.flags |= sys::OFN_FILEMUSTEXIST;
        // SAFETY: an OPENFILENAMEW whose buffers live through the call.
        if unsafe { sys::GetOpenFileNameW(&mut o) } == 0 {
            return None;
        }
        Some(String::from_utf16_lossy(&text_at(file.as_ptr(), file.len())))
    }

    /// Save As: the file's name and encoding chosen in comdlg32's dialog.
    fn save_as(&mut self) -> bool {
        let filter = filter();
        let (ext, dir) = (wide("txt"), wide(self.folder.as_deref().unwrap_or("")));
        let start = self.path.as_deref().map_or("*.txt", file_name);
        let mut file = vec![0u16; 1024];
        for (i, c) in start.encode_utf16().take(file.len() - 1).enumerate() {
            file[i] = c;
        }
        let child = dialogs::encoding_template();
        let mut o = self.ofn(&mut file, &filter, &ext, &dir);
        o.flags |= sys::OFN_OVERWRITEPROMPT | sys::OFN_ENABLEHOOK | sys::OFN_ENABLETEMPLATEHANDLE;
        o.instance = child.as_ptr() as usize;
        o.hook = Some(dialogs::encoding_hook);
        o.cust_data = self.encoding.index() as isize;
        // SAFETY: an OPENFILENAMEW whose buffers and template live through
        // the call.
        if unsafe { sys::GetSaveFileNameW(&mut o) } == 0 {
            return false;
        }
        let path = String::from_utf16_lossy(&text_at(file.as_ptr(), file.len()));
        let encoding = Encoding::ALL.get(dialogs::CHOSEN.load(Ordering::Relaxed)).copied().unwrap_or(self.encoding);
        self.write(&path, encoding)
    }

    /// Word wrap on or off: the edit control made again, with its text,
    /// selection and modified flag.
    fn set_wrap(&mut self, wrap: bool) {
        let old = self.edit();
        let t = sys::window_text(old);
        let (a, b) = self.sel();
        let modified = send(old, EM_GETMODIFY, 0, 0);
        let e = make_edit(self.main, wrap, self.font);
        if e == 0 {
            return;
        }
        EDIT.store(e, Ordering::Relaxed);
        self.wrap = wrap;
        self.set_text(&t);
        send(e, EM_SETSEL, a, b as isize);
        send(e, EM_SETMODIFY, modified as usize, 0);
        // SAFETY: plain calls on our windows.
        unsafe {
            DestroyWindow(old);
            SetFocus(e);
        }
        layout(self.main);
        send(e, EM_SCROLLCARET, 0, 0);
    }

    fn new_font(&mut self) {
        let f = make_font(&self.lf, self.zoom);
        send(self.edit(), WM_SETFONT, f, 1);
        if self.font != gdi::gui_font() {
            // SAFETY: our font, no longer selected.
            unsafe { DeleteObject(self.font) };
        }
        self.font = f;
        send(self.edit(), EM_SCROLLCARET, 0, 0);
    }

    /// Find or Replace: comdlg32's dialog, modeless (one at a time).
    fn open_find(&mut self, replace: bool) {
        let open = FIND_DLG.load(Ordering::Relaxed);
        if open != 0 {
            // SAFETY: a plain call.
            if unsafe { sys::IsWindow(open) } != 0 {
                // SAFETY: plain calls.
                unsafe {
                    DestroyWindow(open);
                }
            }
            FIND_DLG.store(0, Ordering::Relaxed);
        }
        // What is selected on one line is what to find, else the last.
        let (a, b) = self.sel();
        let t = sys::window_text(self.edit());
        let sel = &t[a.min(t.len())..b.min(t.len())];
        let what: Vec<u16> = if a < b && !sel.contains(&13) { sel.to_vec() } else { self.last.clone() };
        let f = &mut *self.find;
        f.what = [0; 256];
        for (i, &c) in what.iter().take(255).enumerate() {
            f.what[i] = c;
        }
        f.fr.owner = self.main;
        f.fr.find_what = f.what.as_mut_ptr();
        f.fr.replace_with = f.with.as_mut_ptr();
        f.fr.flags = (self.last_flags & (sys::FR_DOWN | sys::FR_MATCHCASE)) | sys::FR_HIDEWHOLEWORD;
        // SAFETY: a FINDREPLACEW that lives as long as Notepad.
        let h = unsafe { if replace { sys::ReplaceTextW(&mut f.fr) } else { sys::FindTextW(&mut f.fr) } };
        FIND_DLG.store(h, Ordering::Relaxed);
    }

    /// The find dialog's registered message.
    fn find_message(&mut self, fr: *const FindReplace) {
        // SAFETY: comdlg32 sends our own FINDREPLACEW.
        let flags = unsafe { (*fr).flags };
        if flags & sys::FR_DIALOGTERM != 0 {
            FIND_DLG.store(0, Ordering::Relaxed);
            return;
        }
        let what = text_at(self.find.what.as_ptr(), 256);
        let with = text_at(self.find.with.as_ptr(), 256);
        self.last = what.clone();
        self.last_flags = flags & (sys::FR_DOWN | sys::FR_MATCHCASE);
        let case = flags & sys::FR_MATCHCASE != 0;
        if flags & sys::FR_FINDNEXT != 0 {
            self.search(&what, flags);
        } else if flags & sys::FR_REPLACE != 0 {
            let (a, b) = self.sel();
            let t = sys::window_text(self.edit());
            if text::same(&t[a.min(t.len())..b.min(t.len())], &what, case) {
                let mut z = with.clone();
                z.push(0);
                send(self.edit(), EM_REPLACESEL, 1, z.as_ptr() as isize);
            }
            self.search(&what, flags | sys::FR_DOWN);
        } else if flags & sys::FR_REPLACEALL != 0 {
            self.replace_all(&what, &with, case);
        }
    }

    /// Selects the next (FR_DOWN) or previous place `what` is; says so
    /// when there is none.
    fn search(&mut self, what: &[u16], flags: u32) -> bool {
        let t = sys::window_text(self.edit());
        let (a, b) = self.sel();
        let down = flags & sys::FR_DOWN != 0;
        match text::find(&t, what, if down { b } else { a }, down, flags & sys::FR_MATCHCASE != 0) {
            Some(i) => {
                send(self.edit(), EM_SETSEL, i, (i + what.len()) as isize);
                send(self.edit(), EM_SCROLLCARET, 0, 0);
                true
            }
            None => {
                self.not_found(what);
                false
            }
        }
    }

    fn not_found(&self, what: &[u16]) {
        let find = FIND_DLG.load(Ordering::Relaxed);
        let owner = if find != 0 { find } else { self.main };
        message(owner, &format!("Cannot find \"{}\"", String::from_utf16_lossy(what)), MB_ICONINFORMATION);
    }

    /// Replaces every `what` (one change to undo).
    fn replace_all(&mut self, what: &[u16], with: &[u16], case: bool) {
        let t = sys::window_text(self.edit());
        let mut out = Vec::with_capacity(t.len());
        let (mut at, mut count) = (0, 0);
        while let Some(i) = text::find(&t, what, at, true, case) {
            out.extend_from_slice(&t[at..i]);
            out.extend_from_slice(with);
            at = i + what.len();
            count += 1;
        }
        if count == 0 {
            self.not_found(what);
            return;
        }
        out.extend_from_slice(&t[at..]);
        out.push(0);
        send(self.edit(), EM_SETSEL, 0, -1);
        send(self.edit(), EM_REPLACESEL, 1, out.as_ptr() as isize);
        send(self.edit(), EM_SETSEL, 0, 0);
        send(self.edit(), EM_SCROLLCARET, 0, 0);
    }
}

/// The file types Open and Save As offer.
fn filter() -> Vec<u16> {
    let mut f: Vec<u16> = "Text Documents (*.txt)\0*.txt\0All Files (*.*)\0*.*\0".encode_utf16().collect();
    f.push(0);
    f
}
