//! files.exe: the File Manager.
//!
//! `files [FOLDER]` shows a folder of OpOS's volumes (without one, the
//! drives): Back, Up and an address box above a list of names, sizes,
//! types and dates under headings that sort it (`opos_winapp::listview`,
//! an owner-drawn list box: OpOS has no list view control). Folders come
//! first, names in natural order (`opos_applib::listing`).
//!
//! * **Going places.** Enter or a double click opens a drive or a folder;
//!   Back (Alt+Left, Backspace) goes where the window was, Up (Alt+Up)
//!   to the folder above and from a drive's root to the drives. A path
//!   typed into the address box (Ctrl+L, Alt+D or F4 to get there) and
//!   Enter goes there; a file's path opens it. Typing letters in the list
//!   finds a name.
//! * **Opening files** with their program, by `opos_applib::assoc`'s
//!   table: images with the Image Viewer, text files with Notepad,
//!   programs run (in their folder); other files say that nothing opens
//!   them.
//! * **New folder** (Ctrl+Shift+N) makes "New folder" and lets its name
//!   be typed at once; **Rename** (F2) edits a name in place (Enter keeps
//!   it, Escape does not, clicking elsewhere keeps it); **Delete** (the
//!   Delete key) asks first, then deletes files and folders with
//!   everything in them: OpOS has no Recycle Bin.
//! * **Copy, Cut and Paste** (Ctrl+C, Ctrl+X, Ctrl+V) go through the
//!   clipboard as CF_HDROP, the format Windows's Explorer uses, with
//!   "Preferred DropEffect" telling copied from cut (`opos_winapp::clip`).
//!   A copy into the folder it came from is named "NAME - Copy"; cut files
//!   move when pasted (within a drive by renaming them), and the clipboard
//!   is emptied after. As in Explorer, a file copied (or moved to another
//!   drive) keeps its attributes and its last write time ("Date
//!   modified"), and a file or folder that cannot be renamed for any reason
//!   but another drive is left where it is.
//! * Several rows can be selected (Shift and Ctrl with the mouse or the
//!   arrows; Ctrl+A for all) to copy, cut or delete together.
//!
//! What it does is logged for the desktop's tests ("files: ...").

#![no_std]
#![no_main]

extern crate alloc;

mod layout;

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicIsize, AtomicUsize, Ordering as AtomicOrdering};
use layout::{COLUMNS, Layout};
use opos_applib::assoc::{self, Opener};
use opos_applib::listing::{self, Column, Entry, Kind, Sort};
use opos_applib::paths;
use opos_dllmem as _;
use opos_dllrt as _;
use opos_winapp::app::{self, State};
use opos_winapp::gdi::{self, Dc, Offscreen};
use opos_winapp::listview::{self, Column as ListColumn, TEXT, TEXT_DIM, WINDOW};
use opos_winapp::sys::*;
use opos_winapp::{clip, fs, say};

/// The personality routine that the prebuilt `compiler_builtins` names in
/// the unwind data of its 128-bit division (it was built for unwinding).
/// The File Manager is built with panic=abort, so nothing ever unwinds and
/// this is never called (as in the compositor).
#[unsafe(no_mangle)]
pub extern "C" fn __CxxFrameHandler3() -> i32 {
    1 // ExceptionContinueSearch
}

const CLASS: &str = "OpOS File Manager";
const NAME: &str = "File Manager";
const ID_LIST: usize = 100;
const ID_BACK: usize = 101;
const ID_UP: usize = 102;
const ID_ADDRESS: usize = 103;
const ID_STATUS: usize = 104;
const ID_RENAME_EDIT: usize = 105;
// Commands.
const ID_OPEN: u16 = 10;
const ID_NEW_FOLDER: u16 = 11;
const ID_RENAME: u16 = 12;
const ID_DELETE: u16 = 13;
const ID_CLOSE: u16 = 14;
const ID_CUT: u16 = 20;
const ID_COPY: u16 = 21;
const ID_PASTE: u16 = 22;
const ID_SELECT_ALL: u16 = 23;
const ID_SORT: u16 = 30; // + the column
const ID_REFRESH: u16 = 35;
const ID_GO_BACK: u16 = 40;
const ID_GO_UP: u16 = 41;
const ID_DRIVES: u16 = 42;
const ID_ADDRESS_FOCUS: u16 = 43;
/// Posted by the rename box: wParam 1 keeps the name, 0 does not.
const WM_APP_RENAME: u32 = WM_APP + 1;
/// Posted by the address box: wParam 1 goes, 0 puts the path back.
const WM_APP_ADDRESS: u32 = WM_APP + 2;
/// Typed letters within this long of each other make one name to find.
const TYPE_MS: u64 = 1000;

/// The list's columns.
const COLS: [ListColumn; 4] = {
    let mut out = [ListColumn { title: "", width: 0, right: false }; 4];
    let mut i = 0;
    while i < 4 {
        out[i] = ListColumn { title: COLUMNS[i].0, width: COLUMNS[i].1, right: COLUMNS[i].2 };
        i += 1;
    }
    out
};

#[derive(Clone, PartialEq, Eq, Debug)]
enum Location {
    Drives,
    Folder(String),
}

impl Location {
    fn folder(&self) -> Option<&str> {
        match self {
            Location::Folder(p) => Some(p),
            Location::Drives => None,
        }
    }

    /// The address box's text.
    fn text(&self) -> String {
        match self {
            Location::Drives => String::from("Drives"),
            Location::Folder(p) => p.clone(),
        }
    }

    /// The caption's first part.
    fn title(&self) -> String {
        match self {
            Location::Drives => String::from("Drives"),
            Location::Folder(p) if paths::parent(p).is_none() => p.clone(),
            Location::Folder(p) => String::from(paths::file_name(p)),
        }
    }
}

/// A name being typed in place.
struct Rename {
    edit: usize,
    /// The row's name before.
    old: String,
    /// The folder was just made (its name is logged as made, then as
    /// renamed).
    fresh: bool,
}

struct Files {
    main: usize,
    list: usize,
    address: usize,
    status: usize,
    back: usize,
    up: usize,
    location: Location,
    rows: Vec<Entry>,
    sort: Sort,
    history: Vec<Location>,
    rename: Option<Rename>,
    note: Option<String>,
    accent: u32,
    typed: String,
    typed_at: u64,
    /// A message box to show once the handler is done: text, caption.
    pending: Option<(String, &'static str)>,
}

static STATE: State<Files> = State::new();
/// The edit boxes' own window procedures (they are subclassed).
static RENAME_PROC: AtomicIsize = AtomicIsize::new(0);
static ADDRESS_PROC: AtomicIsize = AtomicIsize::new(0);
/// The main window, for the subclassed boxes (they post to it).
static MAIN: AtomicUsize = AtomicUsize::new(0);

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    exit(run())
}

fn run() -> u32 {
    if !app::register(CLASS, wndproc) {
        say!("files: cannot register its window class");
        return 1;
    }
    let menu = app::menu_bar(&[
        (
            "&File",
            &[
                ("&Open\tEnter", ID_OPEN as usize),
                ("New &folder\tCtrl+Shift+N", ID_NEW_FOLDER as usize),
                ("", 0),
                ("Rena&me\tF2", ID_RENAME as usize),
                ("&Delete\tDel", ID_DELETE as usize),
                ("", 0),
                ("&Close\tAlt+F4", ID_CLOSE as usize),
            ],
        ),
        ("&Edit", &[("Cu&t\tCtrl+X", ID_CUT as usize), ("&Copy\tCtrl+C", ID_COPY as usize), ("&Paste\tCtrl+V", ID_PASTE as usize), ("", 0), ("Select &all\tCtrl+A", ID_SELECT_ALL as usize)]),
        (
            "&View",
            &[
                ("By &name", (ID_SORT + 0) as usize),
                ("By &size", (ID_SORT + 1) as usize),
                ("By &type", (ID_SORT + 2) as usize),
                ("By &date modified", (ID_SORT + 3) as usize),
                ("", 0),
                ("&Refresh\tF5", ID_REFRESH as usize),
            ],
        ),
        ("&Go", &[("&Back\tAlt+Left", ID_GO_BACK as usize), ("&Up\tAlt+Up", ID_GO_UP as usize), ("&Drives", ID_DRIVES as usize)]),
    ]);
    // SAFETY: a plain call (SM_CYMENU).
    let menu_h = unsafe { GetSystemMetrics(15) };
    let main = app::create_main(CLASS, NAME, WS_OVERLAPPEDWINDOW, layout::CLIENT.0, layout::CLIENT.1 + menu_h);
    if main == 0 {
        say!("files: cannot create its window");
        return 1;
    }
    MAIN.store(main, AtomicOrdering::Relaxed);
    // SAFETY: a plain call.
    unsafe { SetMenu(main, menu) };
    let (w, h) = app::client_size(main);
    let l = Layout::of(w, h);
    let list = app::control(
        main,
        "LISTBOX",
        "",
        LBS_OWNERDRAWFIXED | LBS_NOTIFY | LBS_NOINTEGRALHEIGHT | LBS_WANTKEYBOARDINPUT | LBS_EXTENDEDSEL | WS_VSCROLL | WS_TABSTOP | WS_CLIPSIBLINGS,
        WS_EX_CLIENTEDGE,
        ID_LIST,
        l.list,
    );
    let back = app::control(main, "BUTTON", "Back", BS_PUSHBUTTON, 0, ID_BACK, l.back);
    let up = app::control(main, "BUTTON", "Up", BS_PUSHBUTTON, 0, ID_UP, l.up);
    let address = app::control(main, "EDIT", "", ES_AUTOHSCROLL | WS_TABSTOP, WS_EX_CLIENTEDGE, ID_ADDRESS, l.address);
    let status = app::control(main, "STATIC", "", 0, 0, ID_STATUS, l.status);
    if list == 0 || back == 0 || up == 0 || address == 0 || status == 0 {
        say!("files: cannot create its controls");
        return 1;
    }
    // SAFETY: subclassing our own edit box.
    unsafe { ADDRESS_PROC.store(SetWindowLongPtrW(address, GWLP_WNDPROC, address_proc as *const () as usize as isize), AtomicOrdering::Relaxed) };
    let start = paths::first_argument(&arguments()).and_then(|p| paths::normalize(&p, None));
    STATE.set(Files {
        main,
        list,
        address,
        status,
        back,
        up,
        location: Location::Drives,
        rows: Vec::new(),
        sort: Sort::NAME,
        history: Vec::new(),
        rename: None,
        note: None,
        accent: opos_winabi::user::accent_of(desktop_settings()),
        typed: String::new(),
        typed_at: 0,
        pending: None,
    });
    STATE.with(|f| {
        let ok = match &start {
            Some(p) => f.go(Location::Folder(p.clone()), None, false),
            None => false,
        };
        if !ok {
            f.go(Location::Drives, None, false);
        }
        f.update_view_menu();
    });
    // SAFETY: plain calls.
    unsafe {
        ShowWindow(main, SW_SHOW);
        UpdateWindow(main);
        SetFocus(list);
    }
    show_pending();
    let accel = app::accelerators(&[
        (FCONTROL | FSHIFT, b'N' as u16, ID_NEW_FOLDER),
        (0, VK_F2 as u16, ID_RENAME),
        (0, VK_F5 as u16, ID_REFRESH),
        (FCONTROL, b'X' as u16, ID_CUT),
        (FCONTROL, b'C' as u16, ID_COPY),
        (FCONTROL, b'V' as u16, ID_PASTE),
        (FCONTROL, b'A' as u16, ID_SELECT_ALL),
        (FALT, VK_LEFT as u16, ID_GO_BACK),
        (FALT, VK_UP as u16, ID_GO_UP),
        (FCONTROL, b'L' as u16, ID_ADDRESS_FOCUS),
        (FALT, b'D' as u16, ID_ADDRESS_FOCUS),
        (0, VK_F4 as u16, ID_ADDRESS_FOCUS),
    ]);
    // Keys typed into the address or a name being typed are theirs.
    app::run_loop_accel(main, accel, |m| {
        // SAFETY: a plain call.
        let focus = unsafe { GetFocus() };
        focus != 0 && (focus == m.hwnd) && is_edit(focus)
    })
}

/// Whether `h` is one of our edit boxes.
fn is_edit(h: usize) -> bool {
    // SAFETY: plain calls.
    let id = unsafe { GetDlgCtrlID(h) } as usize;
    id == ID_ADDRESS || id == ID_RENAME_EDIT
}

/// Shows the message box a handler left, outside the state (the box is
/// modal: the window keeps painting under it).
fn show_pending() {
    if let Some(Some((owner, text, caption))) = STATE.with(|f| f.pending.take().map(|(t, c)| (f.main, t, c))) {
        message_box(owner, &text, caption, MB_OK | MB_ICONWARNING);
    }
}

/// The entries of `location`, sorted.
fn read_location(location: &Location, sort: Sort) -> Result<Vec<Entry>, u32> {
    let mut rows: Vec<Entry> = match location {
        Location::Drives => fs::drives().into_iter().map(|d| Entry { name: d, kind: Kind::Drive, size: 0, modified: 0 }).collect(),
        Location::Folder(p) => fs::list(p)?.into_iter().map(|f| Entry { kind: if f.dir { Kind::Folder } else { Kind::File }, name: f.name, size: f.size, modified: f.modified }).collect(),
    };
    listing::sort(&mut rows, sort);
    Ok(rows)
}

impl Files {
    fn layout(&self) -> Layout {
        let (w, h) = app::client_size(self.main);
        Layout::of(w, h)
    }

    /// Goes to `to` (remembering where it was if `remember`), selecting
    /// the row named `select` (else the first). False if it cannot be
    /// read (a message box says why).
    fn go(&mut self, to: Location, select: Option<&str>, remember: bool) -> bool {
        self.end_rename(true);
        let rows = match read_location(&to, self.sort) {
            Ok(r) => r,
            Err(e) => {
                self.pending = Some((format!("Cannot open {}.\n\n{}", to.text(), fs::error_text(e)), NAME));
                say!("files: cannot open {}: error {e}", to.text());
                return false;
            }
        };
        if remember && to != self.location {
            self.history.push(self.location.clone());
        }
        self.location = to;
        self.rows = rows;
        self.note = None;
        self.typed.clear();
        say!("files: showing {} ({} items)", self.location.text(), self.rows.len());
        app::set_text(self.main, &format!("{} - {NAME}", self.location.title()));
        app::set_text(self.address, &self.location.text());
        // SAFETY: plain calls.
        unsafe { EnableWindow(self.back, i32::from(!self.history.is_empty())) };
        let names: Vec<String> = select.map(String::from).into_iter().collect();
        self.show_rows(&names, 0);
        true
    }

    /// Fills the list with the rows, selects those named `select` (else
    /// the row at `fallback`), and puts the caret on the first selected.
    fn show_rows(&mut self, select: &[String], fallback: usize) {
        let list = self.list;
        // SAFETY: plain messages to our list box.
        unsafe {
            SendMessageW(list, LB_RESETCONTENT, 0, 0);
            listview::set_count(list, self.rows.len());
            let mut first = None;
            for (i, r) in self.rows.iter().enumerate() {
                if select.iter().any(|s| s.eq_ignore_ascii_case(&r.name)) {
                    SendMessageW(list, LB_SETSEL, 1, i as isize);
                    first.get_or_insert(i);
                }
            }
            if first.is_none() && !self.rows.is_empty() {
                let i = fallback.min(self.rows.len() - 1);
                SendMessageW(list, LB_SETSEL, 1, i as isize);
                first = Some(i);
            }
            if let Some(i) = first {
                SendMessageW(list, LB_SETCARETINDEX, i, 0);
            }
            InvalidateRect(list, core::ptr::null(), 0);
        }
        self.update_status();
    }

    /// Reads the location again, keeping the selection.
    fn refresh(&mut self) {
        let keep: Vec<String> = self.selected().into_iter().map(|i| self.rows[i].name.clone()).collect();
        let caret = self.caret().unwrap_or(0);
        if let Ok(rows) = read_location(&self.location, self.sort) {
            self.rows = rows;
        }
        self.show_rows(&keep, caret);
    }

    fn update_status(&self) {
        let text = match &self.note {
            Some(n) => n.clone(),
            None => listing::count_text(self.rows.len(), self.selected().len()),
        };
        app::set_text(self.status, &text);
    }

    /// The selected rows, in order.
    fn selected(&self) -> Vec<usize> {
        let n = self.rows.len();
        let mut v = alloc::vec![0i32; n.max(1)];
        // SAFETY: room for n indices.
        let got = unsafe { SendMessageW(self.list, LB_GETSELITEMS, n, v.as_mut_ptr() as isize) };
        v.truncate(got.max(0) as usize);
        v.into_iter().map(|i| i as usize).filter(|&i| i < n).collect()
    }

    /// The row with the caret (the focus).
    fn caret(&self) -> Option<usize> {
        // SAFETY: a plain message.
        let i = unsafe { SendMessageW(self.list, LB_GETCARETINDEX, 0, 0) };
        usize::try_from(i).ok().filter(|&i| i < self.rows.len())
    }

    /// The full path of row `i`.
    fn path_of(&self, i: usize) -> String {
        match &self.location {
            Location::Drives => format!("{}\\", self.rows[i].name),
            Location::Folder(p) => paths::join(p, &self.rows[i].name),
        }
    }

    /// Opens the caret's row: goes into a drive or folder, starts a
    /// file's program.
    fn open(&mut self) {
        let Some(i) = self.caret() else { return };
        let e = self.rows[i].clone();
        let path = self.path_of(i);
        match e.kind {
            Kind::Drive | Kind::Folder => {
                self.go(Location::Folder(path), None, true);
            }
            Kind::File => self.open_file(&path),
        }
    }

    /// Starts the program that opens file `path`.
    fn open_file(&mut self, path: &str) {
        let name = paths::file_name(path);
        let Some(cmd) = assoc::command(path) else {
            let what = match assoc::extension(name) {
                Some(ext) => format!(".{} files", ext.to_lowercase()),
                None => String::from("files without an extension"),
            };
            self.pending = Some((format!("OpOS has no program that opens {what}.\n\n{name} was not opened."), NAME));
            return;
        };
        let dir = paths::parent(path);
        say!("files: open {path} with {cmd}");
        if let Err(e) = opos_winapp::sys::start(&cmd, dir.as_deref()) {
            let program = match assoc::opener(name) {
                Opener::Viewer => assoc::VIEWER,
                Opener::Notepad => assoc::NOTEPAD,
                _ => name,
            };
            say!("files: cannot start {program}: error {e}");
            self.pending = Some((format!("Cannot start {program} to open {name}.\n\n{}", fs::error_text(e)), NAME));
        } else {
            self.note = Some(format!("Opened {name}"));
            self.update_status();
        }
    }

    fn go_up(&mut self) {
        match &self.location {
            Location::Drives => {}
            Location::Folder(p) => {
                let from = String::from(paths::file_name(p));
                match paths::parent(p) {
                    Some(parent) => self.go(Location::Folder(parent), Some(&from), true),
                    None => self.go(Location::Drives, Some(&from), true),
                };
            }
        }
    }

    fn go_back(&mut self) {
        let Some(to) = self.history.pop() else { return };
        // The folder it came from, if it was inside the one it goes back
        // to.
        let from = match (&to, &self.location) {
            (Location::Folder(t), Location::Folder(c)) if paths::parent(c).is_some_and(|p| paths::same(&p, t)) => Some(String::from(paths::file_name(c))),
            (Location::Drives, Location::Folder(c)) if paths::parent(c).is_none() => Some(String::from(paths::file_name(c))),
            _ => None,
        };
        if !self.go(to.clone(), from.as_deref(), false) {
            self.history.push(to);
        }
        // SAFETY: a plain call.
        unsafe { EnableWindow(self.back, i32::from(!self.history.is_empty())) };
    }

    /// Goes where the address box says (Enter in it).
    fn go_typed(&mut self) {
        let typed = window_text(self.address);
        let t = typed.trim();
        if t.eq_ignore_ascii_case("drives") || t.is_empty() {
            self.go(Location::Drives, None, true);
        } else {
            match paths::normalize(t, self.location.folder()) {
                Some(p) if fs::is_dir(&p) => {
                    self.go(Location::Folder(p), None, true);
                }
                Some(p) if fs::exists(&p) => {
                    app::set_text(self.address, &self.location.text());
                    self.open_file(&p);
                }
                _ => {
                    self.pending = Some((format!("Cannot find \u{201c}{t}\u{201d}.\n\nCheck the spelling and try again."), NAME));
                    return;
                }
            }
        }
        // SAFETY: a plain call.
        unsafe { SetFocus(self.list) };
    }

    /// Makes a new folder here and lets its name be typed.
    fn new_folder(&mut self) {
        let Some(folder) = self.location.folder().map(String::from) else { return };
        let name = paths::new_folder_name(|n| self.rows.iter().any(|r| r.name.eq_ignore_ascii_case(n)) || fs::exists(&paths::join(&folder, n)));
        let path = paths::join(&folder, &name);
        if let Err(e) = fs::make_dir(&path) {
            self.pending = Some((format!("Cannot make the folder {name}.\n\n{}", fs::error_text(e)), NAME));
            return;
        }
        say!("files: made folder {path}");
        self.refresh_selecting(&[name.clone()]);
        if let Some(i) = self.rows.iter().position(|r| r.name == name) {
            self.begin_rename(i, true);
        }
    }

    /// Reads the location again and selects `names`.
    fn refresh_selecting(&mut self, names: &[String]) {
        if let Ok(rows) = read_location(&self.location, self.sort) {
            self.rows = rows;
        }
        let at = self.caret().unwrap_or(0);
        self.show_rows(names, at);
    }

    /// Starts typing row `i`'s name in place.
    fn begin_rename(&mut self, i: usize, fresh: bool) {
        self.end_rename(true);
        if self.location == Location::Drives || i >= self.rows.len() {
            return;
        }
        // Only the row being renamed is selected, and it is in view.
        let name = self.rows[i].name.clone();
        self.show_rows(&[name.clone()], i);
        let mut item = [0i32; 4];
        // SAFETY: a RECT for the item's rectangle (list coordinates).
        unsafe { SendMessageW(self.list, LB_GETITEMRECT, i, item.as_mut_ptr() as isize) };
        let l = self.layout();
        let outer = l.list[2] - l.list[0];
        let border = listview::border(self.list, outer, self.scrolls());
        let edges = Layout::columns(outer);
        // The name's cell, in the main window (where its text starts, less
        // the box's border and margin).
        let x0 = l.list[0] + edges[layout::NAME].0 + 6 + layout::ICON_ROOM - 4;
        let x1 = l.list[0] + edges[layout::NAME].1;
        let y0 = l.list[1] + border + item[1];
        let r = [x0, y0, x1, y0 + layout::ROW];
        let edit = app::control(self.main, "EDIT", &name, ES_AUTOHSCROLL | WS_BORDER, 0, ID_RENAME_EDIT, r);
        if edit == 0 {
            return;
        }
        // SAFETY: subclassing our own edit box; plain calls.
        unsafe {
            RENAME_PROC.store(SetWindowLongPtrW(edit, GWLP_WNDPROC, rename_proc as *const () as usize as isize), AtomicOrdering::Relaxed);
            SetWindowPos(edit, HWND_TOP, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
            // The name without its extension is selected (all of a
            // folder's).
            let stem = match (self.rows[i].kind, assoc::extension(&name)) {
                (Kind::File, Some(ext)) => name.encode_utf16().count() - ext.encode_utf16().count() - 1,
                _ => name.encode_utf16().count(),
            };
            SendMessageW(edit, EM_SETSEL, 0, stem as isize);
            SetFocus(edit);
        }
        self.rename = Some(Rename { edit, old: name, fresh });
    }

    /// Ends typing a name: keeps it (`keep`) or not.
    fn end_rename(&mut self, keep: bool) {
        let Some(r) = self.rename.take() else { return };
        let typed = window_text(r.edit);
        // SAFETY: plain calls; the focus goes back to the list before the
        // box goes.
        unsafe {
            SetFocus(self.list);
            DestroyWindow(r.edit);
        }
        let Some(folder) = self.location.folder().map(String::from) else { return };
        if !keep {
            return;
        }
        let new = match paths::valid_name(&typed) {
            Ok(n) => n,
            Err(why) => {
                self.pending = Some((format!("{why}\n\n\u{201c}{}\u{201d} keeps its name.", r.old), NAME));
                return;
            }
        };
        if new == r.old {
            return;
        }
        let taken = !new.eq_ignore_ascii_case(&r.old) && (self.rows.iter().any(|x| x.name.eq_ignore_ascii_case(&new)) || fs::exists(&paths::join(&folder, &new)));
        if taken {
            self.pending = Some((format!("There is already a file or folder named \u{201c}{new}\u{201d} here.\n\n\u{201c}{}\u{201d} keeps its name.", r.old), NAME));
            return;
        }
        let (from, to) = (paths::join(&folder, &r.old), paths::join(&folder, &new));
        match fs::rename(&from, &to) {
            Ok(()) => {
                say!("files: renamed {from} to {to}{}", if r.fresh { " (new folder)" } else { "" });
                self.refresh_selecting(&[new]);
            }
            Err(e) => {
                self.pending = Some((format!("Cannot rename \u{201c}{}\u{201d}.\n\n{}", r.old, fs::error_text(e)), NAME));
            }
        }
    }

    /// What Delete would delete: the selected rows (paths and names), or
    /// none in the drives.
    fn to_delete(&self) -> Vec<(String, String, bool)> {
        if self.location == Location::Drives {
            return Vec::new();
        }
        self.selected().into_iter().map(|i| (self.path_of(i), self.rows[i].name.clone(), self.rows[i].kind == Kind::Folder)).collect()
    }

    /// Deletes `items` (already asked).
    fn delete(&mut self, items: &[(String, String, bool)]) {
        let at = self.selected().first().copied().unwrap_or(0);
        let mut failed = Vec::new();
        for (path, name, _) in items {
            match fs::remove(path) {
                Ok(()) => say!("files: deleted {path}"),
                Err(e) => {
                    say!("files: cannot delete {path}: error {e}");
                    failed.push(format!("{name}: {}", fs::error_text(e)));
                }
            }
        }
        if let Ok(rows) = read_location(&self.location, self.sort) {
            self.rows = rows;
        }
        self.show_rows(&[], at);
        self.note = Some(match items.len() - failed.len() {
            1 => String::from("Deleted 1 item"),
            n => format!("Deleted {n} items"),
        });
        self.update_status();
        if !failed.is_empty() {
            self.pending = Some((format!("Some items could not be deleted.\n\n{}", failed.join("\n")), NAME));
        }
    }

    /// Copy or Cut: the selected rows' paths go on the clipboard.
    fn copy(&mut self, effect: u32) {
        if self.location == Location::Drives {
            return;
        }
        let paths: Vec<String> = self.selected().into_iter().map(|i| self.path_of(i)).collect();
        if paths.is_empty() {
            return;
        }
        let what = if effect == clip::DROPEFFECT_MOVE { "cut" } else { "copied" };
        if clip::set_files(self.main, &paths, effect) {
            say!("files: {what} {} to the clipboard", paths.join(", "));
            self.note = Some(match paths.len() {
                1 => format!("{} 1 item", capital(what)),
                n => format!("{} {n} items", capital(what)),
            });
        } else {
            self.note = Some(String::from("Cannot use the clipboard"));
        }
        self.update_status();
    }

    /// Paste: the clipboard's files into this folder.
    fn paste(&mut self) {
        let Some(dest) = self.location.folder().map(String::from) else { return };
        let Some((sources, effect)) = clip::files(self.main) else { return };
        let moving = effect == clip::DROPEFFECT_MOVE;
        let mut pasted = Vec::new();
        let mut failed = Vec::new();
        for src in &sources {
            let name = String::from(paths::file_name(src));
            let dir = fs::is_dir(src);
            if !fs::exists(src) {
                failed.push(format!("{name}: {}", fs::error_text(2)));
                continue;
            }
            if dir && paths::is_within(&dest, src) {
                failed.push(format!("{name}: a folder cannot go into itself."));
                continue;
            }
            let same_place = paths::parent(src).is_some_and(|p| paths::same(&p, &dest));
            if moving && same_place {
                pasted.push(name);
                continue;
            }
            let target_name = if fs::exists(&paths::join(&dest, &name)) { paths::copy_name(&name, dir, |n| fs::exists(&paths::join(&dest, n))) } else { name.clone() };
            let target = paths::join(&dest, &target_name);
            let r = if moving {
                fs::move_to(src, &target)
            } else {
                fs::copy(src, &target).map(|_| ())
            };
            match r {
                Ok(()) => {
                    say!("files: {} {src} to {target}", if moving { "moved" } else { "pasted" });
                    pasted.push(target_name);
                }
                Err(e) => failed.push(format!("{name}: {}", fs::error_text(e))),
            }
        }
        if moving {
            // What was cut has moved: the clipboard's paths are gone.
            // SAFETY: plain calls.
            unsafe {
                if OpenClipboard(self.main) != 0 {
                    EmptyClipboard();
                    CloseClipboard();
                }
            }
        }
        self.refresh_selecting(&pasted);
        self.note = Some(match pasted.len() {
            1 => String::from("Pasted 1 item"),
            n => format!("Pasted {n} items"),
        });
        self.update_status();
        if !failed.is_empty() {
            self.pending = Some((format!("Some items could not be pasted.\n\n{}", failed.join("\n")), NAME));
        }
    }

    fn select_all(&mut self) {
        // SAFETY: plain messages to our list box.
        unsafe {
            SendMessageW(self.list, LB_SETSEL, 1, -1);
        }
        self.note = None;
        self.update_status();
    }

    fn set_sort(&mut self, s: Sort) {
        let keep: Vec<String> = self.selected().into_iter().map(|i| self.rows[i].name.clone()).collect();
        self.sort = s;
        listing::sort(&mut self.rows, s);
        self.show_rows(&keep, 0);
        let hr = self.layout().header;
        // SAFETY: a plain call.
        unsafe { InvalidateRect(self.main, &hr, 0) };
        self.update_view_menu();
    }

    fn update_view_menu(&self) {
        let c = listing::COLUMNS.iter().position(|&c| c == self.sort.column).unwrap_or(0) as u32;
        // SAFETY: plain calls on our menu.
        unsafe { CheckMenuRadioItem(GetMenu(self.main), u32::from(ID_SORT), u32::from(ID_SORT) + 3, u32::from(ID_SORT) + c, MF_BYCOMMAND) };
    }

    /// Whether command `id` can be done now.
    fn can(&self, id: u16) -> bool {
        let here = self.location != Location::Drives;
        match id {
            ID_OPEN => self.caret().is_some(),
            ID_NEW_FOLDER => here,
            ID_RENAME => here && self.caret().is_some(),
            ID_DELETE | ID_CUT | ID_COPY => here && !self.selected().is_empty(),
            // SAFETY: a plain call.
            ID_PASTE => here && unsafe { IsClipboardFormatAvailable(clip::CF_HDROP) } != 0,
            ID_GO_BACK => !self.history.is_empty(),
            ID_GO_UP => here,
            _ => true,
        }
    }

    /// WM_INITMENUPOPUP: greys what cannot be done now.
    fn init_menu(&self) {
        // SAFETY: a plain call.
        let menu = unsafe { GetMenu(self.main) };
        for id in [ID_OPEN, ID_NEW_FOLDER, ID_RENAME, ID_DELETE, ID_CUT, ID_COPY, ID_PASTE, ID_GO_BACK, ID_GO_UP] {
            // SAFETY: a plain call on our menu.
            unsafe { EnableMenuItem(menu, u32::from(id), if self.can(id) { MF_ENABLED } else { MF_GRAYED }) };
        }
    }

    /// Whether the list has more rows than it shows.
    fn scrolls(&self) -> bool {
        let l = self.layout();
        (self.rows.len() as i32) * layout::ROW > l.list[3] - l.list[1] - 4
    }

    fn resize(&self) {
        let l = self.layout();
        app::place(self.list, l.list);
        app::place(self.back, l.back);
        app::place(self.up, l.up);
        app::place(self.address, l.address);
        app::place(self.status, l.status);
        // SAFETY: a plain call.
        unsafe { InvalidateRect(self.main, core::ptr::null(), 1) };
    }

    fn paint(&self, dc: Dc) {
        let l = self.layout();
        let (w, h) = app::client_size(self.main);
        // Around the controls (they clip themselves out): white.
        dc.fill([0, 0, w, l.header[1]], WINDOW);
        dc.fill([0, l.header[1], l.header[0], h], WINDOW);
        dc.fill([l.header[2], l.header[1], w, h], WINDOW);
        dc.fill([0, l.list[3], w, h], WINDOW);
        let hr = l.header;
        let Some(off) = Offscreen::new(dc.0, hr) else { return };
        let local = [0, 0, hr[2] - hr[0], hr[3] - hr[1]];
        let col = listing::COLUMNS.iter().position(|&c| c == self.sort.column).unwrap_or(0);
        listview::headings(off.dc, local, &COLS, &Layout::columns(hr[2] - hr[0]), (col, self.sort.descending));
    }

    /// WM_DRAWITEM for the list's row `di.item`.
    fn draw_row(&self, di: &DrawItem) {
        let d = Dc(di.hdc);
        let r = di.rect;
        let selected = di.state & ODS_SELECTED != 0;
        let Some(e) = self.rows.get(di.item as usize) else {
            d.fill(r, WINDOW);
            return;
        };
        d.fill(r, if selected { self.accent } else { WINDOW });
        let colour = if selected { 0xFFFFFF } else { TEXT };
        let l = self.layout();
        let outer = l.list[2] - l.list[0];
        let border = listview::border(self.list, outer, self.scrolls());
        let edges = Layout::columns(outer);
        let size = listing::size_column(e);
        let kind = listing::type_text(e);
        let date = listing::date_text(e.modified);
        let old = d.font(gdi::gui_font());
        listview::cells(d, r, &COLS, &edges, border, &[&e.name, &size, &kind, &date], colour, layout::ICON_ROOM);
        d.font(old);
        icon(d, r[0] + edges[layout::NAME].0 - border + 6, r[1] + (r[3] - r[1] - 16) / 2, e);
        if di.state & ODS_FOCUS != 0 && !selected {
            d.frame(r, self.accent);
        }
    }

    /// WM_CHARTOITEM: a typed letter finds the next name starting with
    /// what was typed (letters within a second add up); the row, or -2.
    fn find(&mut self, c: u32) -> isize {
        let Some(c) = char::from_u32(c).filter(|c| !c.is_control()) else { return -2 };
        // SAFETY: a plain call.
        let now = unsafe { GetTickCount64() };
        if now.saturating_sub(self.typed_at) > TYPE_MS {
            self.typed.clear();
        }
        self.typed_at = now;
        self.typed.extend(c.to_lowercase());
        match self.rows.iter().position(|e| e.name.to_lowercase().starts_with(&self.typed)) {
            Some(i) => i as isize,
            None => -2,
        }
    }

    /// A click in the headings sorts by that column.
    fn header_click(&mut self, x: i32, y: i32) {
        let hr = self.layout().header;
        let edges = Layout::columns(hr[2] - hr[0]);
        if let Some(i) = listview::heading_at(hr, &edges, x, y) {
            self.set_sort(self.sort.clicked(listing::COLUMNS[i]));
        }
    }

    fn command(&mut self, id: u16) {
        match id {
            ID_OPEN => self.open(),
            ID_NEW_FOLDER => self.new_folder(),
            ID_RENAME => {
                if let Some(i) = self.caret() {
                    self.begin_rename(i, false);
                }
            }
            ID_CLOSE => {
                // SAFETY: a plain call.
                unsafe { PostMessageW(self.main, WM_CLOSE, 0, 0) };
            }
            ID_CUT => self.copy(clip::DROPEFFECT_MOVE),
            ID_COPY => self.copy(clip::DROPEFFECT_COPY),
            ID_PASTE => self.paste(),
            ID_SELECT_ALL => self.select_all(),
            ID_REFRESH => self.refresh(),
            ID_GO_BACK => self.go_back(),
            ID_GO_UP => self.go_up(),
            ID_DRIVES => {
                self.go(Location::Drives, None, true);
            }
            ID_ADDRESS_FOCUS => {
                // SAFETY: plain calls on our edit box.
                unsafe {
                    SetFocus(self.address);
                    SendMessageW(self.address, EM_SETSEL, 0, -1);
                }
            }
            i if (ID_SORT..ID_SORT + 4).contains(&i) => {
                let c = listing::COLUMNS[(i - ID_SORT) as usize];
                let s = if self.sort.column == c { self.sort } else { Sort::NAME.clicked(c) };
                self.set_sort(if c == Column::Name && self.sort.column != c { Sort::NAME } else { s });
            }
            _ => {}
        }
    }

    fn handle(&mut self, h: usize, m: u32, wp: usize, lp: isize) -> Option<isize> {
        match m {
            WM_PAINT => app::paint(h, |dc, _| self.paint(dc)),
            WM_SIZE => {
                self.end_rename(true);
                self.resize();
            }
            WM_DRAWITEM if wp == ID_LIST => {
                // SAFETY: the DRAWITEMSTRUCT of the message.
                self.draw_row(unsafe { &*(lp as *const DrawItem) });
                return Some(1);
            }
            WM_COMMAND => match (loword(wp) as usize, hiword(wp)) {
                (ID_LIST, LBN_SELCHANGE) => {
                    self.note = None;
                    self.update_status();
                }
                (ID_LIST, LBN_DBLCLK) => self.open(),
                (ID_BACK, BN_CLICKED) => {
                    self.go_back();
                    // SAFETY: a plain call.
                    unsafe { SetFocus(self.list) };
                }
                (ID_UP, BN_CLICKED) => {
                    self.go_up();
                    // SAFETY: a plain call.
                    unsafe { SetFocus(self.list) };
                }
                (ID_LIST | ID_ADDRESS | ID_STATUS | ID_RENAME_EDIT, _) => {}
                (id, _) if lp == 0 => self.command(id as u16),
                _ => {}
            },
            WM_APP_RENAME => self.end_rename(wp != 0),
            WM_APP_ADDRESS => {
                if wp != 0 {
                    self.go_typed();
                } else {
                    app::set_text(self.address, &self.location.text());
                    // SAFETY: a plain call.
                    unsafe { SetFocus(self.list) };
                }
            }
            WM_CHARTOITEM => return Some(self.find(loword(wp))),
            WM_VKEYTOITEM => {
                let r = match loword(wp) {
                    VK_RETURN => {
                        self.open();
                        -2
                    }
                    VK_BACK => {
                        self.go_back();
                        -2
                    }
                    VK_F2 => {
                        self.command(ID_RENAME);
                        -2
                    }
                    _ => -1,
                };
                return Some(r);
            }
            WM_INITMENUPOPUP => {
                self.init_menu();
                return None;
            }
            WM_LBUTTONDOWN => {
                let (x, y) = point(lp);
                self.header_click(x, y);
            }
            WM_SETFOCUS => {
                // SAFETY: a plain call.
                unsafe { SetFocus(if let Some(r) = &self.rename { r.edit } else { self.list }) };
            }
            WM_SETTINGCHANGE => {
                self.accent = opos_winabi::user::accent_of(desktop_settings());
                // SAFETY: a plain call.
                unsafe { InvalidateRect(self.list, core::ptr::null(), 0) };
                return None;
            }
            WM_DESTROY => {
                // SAFETY: a plain call.
                unsafe { PostQuitMessage(0) };
            }
            _ => return None,
        }
        Some(0)
    }
}

/// `s` with its first letter in capitals.
fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// A row's 16 × 16 icon at (x, y): a drive, a folder, or a page marked
/// by what the file is.
fn icon(d: Dc, x: i32, y: i32, e: &Entry) {
    const OUTLINE: u32 = 0x8A93A3;
    match e.kind {
        Kind::Drive => {
            d.round([x + 1, y + 4, x + 16, y + 13], 2, Some(0xC9CED6), Some((OUTLINE, 1)));
            d.fill([x + 3, y + 10, x + 14, y + 11], OUTLINE);
            d.fill([x + 11, y + 7, x + 13, y + 9], 0x3FAE5A);
        }
        Kind::Folder => {
            d.polygon_framed(&[[x + 1, y + 3], [x + 6, y + 3], [x + 8, y + 5], [x + 15, y + 5], [x + 15, y + 14], [x + 1, y + 14]], 0xE0A63A, 0xB98226);
            d.fill([x + 2, y + 7, x + 15, y + 14], 0xF4C55C);
        }
        Kind::File => {
            let page = [[x + 3, y + 1], [x + 10, y + 1], [x + 13, y + 4], [x + 13, y + 15], [x + 3, y + 15]];
            match assoc::opener(&e.name) {
                Opener::Run => {
                    d.round([x + 1, y + 2, x + 16, y + 14], 1, Some(0xFFFFFF), Some((OUTLINE, 1)));
                    d.fill([x + 2, y + 3, x + 15, y + 6], 0x4C8DFF);
                }
                Opener::Viewer => {
                    d.polygon_framed(&page, 0xFFFFFF, OUTLINE);
                    d.fill([x + 5, y + 7, x + 12, y + 13], 0x7FB2FF);
                    d.polygon(&[[x + 5, y + 13], [x + 8, y + 9], [x + 12, y + 13]], 0x3F8F5A);
                }
                Opener::Notepad => {
                    d.polygon_framed(&page, 0xFFFFFF, OUTLINE);
                    for k in 0..4 {
                        d.fill([x + 5, y + 6 + 2 * k, x + 12 - (k % 2) * 2, y + 7 + 2 * k], 0x9AA3B2);
                    }
                }
                Opener::Nothing => d.polygon_framed(&page, 0xFFFFFF, OUTLINE),
            }
        }
    }
}

/// The menu a right click on the list opens; the command chosen, or 0.
fn context_menu(h: usize, lp: isize) -> u16 {
    let (mut x, mut y) = point(lp);
    if lp == -1 {
        let mut p = [40, 80];
        // SAFETY: a POINT.
        unsafe { ClientToScreen(h, &mut p) };
        (x, y) = (p[0], p[1]);
    }
    let items: &[(&str, u16)] = &[
        ("&Open", ID_OPEN),
        ("", 0),
        ("Cu&t", ID_CUT),
        ("&Copy", ID_COPY),
        ("&Paste", ID_PASTE),
        ("", 0),
        ("Rena&me", ID_RENAME),
        ("&Delete", ID_DELETE),
        ("", 0),
        ("New &folder", ID_NEW_FOLDER),
    ];
    let enabled: Vec<bool> = STATE.with(|f| items.iter().map(|&(_, id)| f.can(id)).collect()).unwrap_or_default();
    // SAFETY: plain calls; the menu is destroyed after use.
    unsafe {
        let menu = CreatePopupMenu();
        if menu == 0 {
            return 0;
        }
        for (k, &(text, id)) in items.iter().enumerate() {
            if id == 0 {
                AppendMenuW(menu, MF_SEPARATOR, 0, core::ptr::null());
            } else {
                let t = wide(text);
                let on = enabled.get(k).copied().unwrap_or(false);
                AppendMenuW(menu, if on { MF_STRING } else { MF_STRING | MF_GRAYED }, id as usize, t.as_ptr());
            }
        }
        let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, x, y, 0, h, core::ptr::null()) as u16;
        DestroyMenu(menu);
        cmd
    }
}

/// Asks before deleting `items`.
fn confirm_delete(owner: usize, items: &[(String, String, bool)]) -> bool {
    let text = match items {
        [(_, name, true)] => format!("Delete the folder \u{201c}{name}\u{201d} and everything in it?"),
        [(_, name, false)] => format!("Delete \u{201c}{name}\u{201d}?"),
        _ => format!("Delete these {} items?", items.len()),
    };
    let text = format!("{text}\n\nOpOS has no Recycle Bin: this cannot be undone.");
    let r = message_box(owner, &text, "Delete", MB_YESNO | MB_ICONEXCLAMATION);
    let names: Vec<&str> = items.iter().map(|i| i.1.as_str()).collect();
    say!("files: delete {}? {}", names.join(", "), if r == IDYES { "yes" } else { "no" });
    r == IDYES
}

/// Deletes the selection, asking first (outside the state, so the window
/// paints under the box).
fn delete_asked(h: usize) {
    let Some(items) = STATE.with(|f| f.to_delete()) else { return };
    if items.is_empty() {
        return;
    }
    if confirm_delete(h, &items) {
        STATE.with(|f| f.delete(&items));
    }
}

unsafe extern "system" fn wndproc(h: usize, m: u32, wp: usize, lp: isize) -> isize {
    match m {
        // Sent while the list box is made, before the state is.
        WM_MEASUREITEM => {
            // SAFETY: the MEASUREITEMSTRUCT of the message (itemHeight at
            // 16).
            unsafe { (lp as *mut u8).add(16).cast::<u32>().write_unaligned(layout::ROW as u32) };
            return 1;
        }
        WM_ERASEBKGND => return 1,
        WM_CTLCOLORSTATIC => {
            // SAFETY: the control's device context; a stock brush.
            unsafe {
                SetBkMode(wp, TRANSPARENT);
                SetTextColor(wp, gdi::cref(TEXT_DIM));
                return GetStockObject(WHITE_BRUSH) as isize;
            }
        }
        WM_GETMINMAXINFO => {
            let mut r = [0, 0, layout::MIN_CLIENT.0, layout::MIN_CLIENT.1];
            // SAFETY: the MINMAXINFO of the message (ptMinTrackSize at
            // 24); a RECT.
            unsafe {
                AdjustWindowRectEx(&mut r, WS_OVERLAPPEDWINDOW, 1, 0);
                (lp as *mut u8).add(24).cast::<[i32; 2]>().write_unaligned([r[2] - r[0], r[3] - r[1]]);
            }
            return 0;
        }
        // Delete (the key in the list, the menu) asks first, outside the
        // state.
        WM_VKEYTOITEM if loword(wp) == VK_DELETE => {
            delete_asked(h);
            show_pending();
            return -2;
        }
        WM_COMMAND if lp == 0 && loword(wp) as u16 == ID_DELETE => {
            delete_asked(h);
            show_pending();
            return 0;
        }
        WM_CONTEXTMENU => {
            let cmd = context_menu(h, lp);
            match cmd {
                0 => {}
                ID_DELETE => delete_asked(h),
                id => {
                    STATE.with(|f| f.command(id));
                }
            }
            show_pending();
            return 0;
        }
        _ => {}
    }
    let r = STATE.with(|f| f.handle(h, m, wp, lp));
    show_pending();
    if let Some(Some(r)) = r {
        return r;
    }
    // SAFETY: forwarded.
    unsafe { DefWindowProcW(h, m, wp, lp) }
}

/// The name box's procedure: Enter keeps the name, Escape does not, and
/// losing the focus keeps it (each posted to the main window).
unsafe extern "system" fn rename_proc(h: usize, m: u32, wp: usize, lp: isize) -> isize {
    let main = MAIN.load(AtomicOrdering::Relaxed);
    match m {
        WM_GETDLGCODE => return DLGC_WANTALLKEYS,
        WM_KEYDOWN if wp as u32 == VK_RETURN || wp as u32 == VK_ESCAPE => {
            // SAFETY: a plain call.
            unsafe { PostMessageW(main, WM_APP_RENAME, usize::from(wp as u32 == VK_RETURN), 0) };
            return 0;
        }
        WM_CHAR if wp as u32 == VK_RETURN || wp as u32 == VK_ESCAPE => return 0,
        WM_KILLFOCUS => {
            // SAFETY: a plain call.
            unsafe { PostMessageW(main, WM_APP_RENAME, 1, 0) };
        }
        _ => {}
    }
    // SAFETY: the edit box's own procedure.
    unsafe { CallWindowProcW(RENAME_PROC.load(AtomicOrdering::Relaxed), h, m, wp, lp) }
}

/// The address box's procedure: Enter goes there, Escape puts the path
/// back (each posted to the main window).
unsafe extern "system" fn address_proc(h: usize, m: u32, wp: usize, lp: isize) -> isize {
    let main = MAIN.load(AtomicOrdering::Relaxed);
    match m {
        WM_GETDLGCODE => return DLGC_WANTALLKEYS,
        WM_KEYDOWN if wp as u32 == VK_RETURN || wp as u32 == VK_ESCAPE => {
            // SAFETY: a plain call.
            unsafe { PostMessageW(main, WM_APP_ADDRESS, usize::from(wp as u32 == VK_RETURN), 0) };
            return 0;
        }
        WM_CHAR if wp as u32 == VK_RETURN || wp as u32 == VK_ESCAPE => return 0,
        _ => {}
    }
    // SAFETY: the edit box's own procedure.
    unsafe { CallWindowProcW(ADDRESS_PROC.load(AtomicOrdering::Relaxed), h, m, wp, lp) }
}
