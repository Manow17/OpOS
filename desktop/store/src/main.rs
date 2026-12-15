//! store.exe: the App Store.
//!
//! One window: a search box, the repository's apps under column headings
//! (name, version, whether and which version is installed, publisher),
//! the chosen app's details, the buttons Install, Update, Remove and
//! Refresh, a progress bar and a line saying what the store did.
//!
//! * At the start the store finishes whatever an interrupted operation
//!   left (`opos_pkg::install::Installer::recover`), then loads the
//!   catalogue of the repository the registry names (`HKLM\SOFTWARE\
//!   OpOS\Store`, `Repository`; `store.exe /repo URL` names another). A
//!   catalogue that is not signed by a trusted key, or was changed after
//!   it was signed, is refused: the list stays empty and the details say
//!   why.
//! * Typing in the search box keeps the apps whose name, publisher or
//!   description hold every word typed, and chooses the first.
//! * Install and Update download the package (the progress bar fills as
//!   the bytes come), check it against the catalogue and its own
//!   signature, then install it (the bar fills again as files are
//!   written). A package that fails a check is refused: a message box
//!   says why, and nothing is installed. Remove asks first. Enter in the
//!   list installs or updates the chosen app, Delete removes it.
//! * The work runs in the window's own thread; the progress bar and the
//!   status line are drawn as the work goes (the window answers nothing
//!   else meanwhile).
//!
//! The store logs what it does ("store: ..."): the GUI test checks the
//! log. The time an install takes (download, checks, files and
//! registry) is printed as OPOS-METRIC store_install.

#![no_std]
#![no_main]

extern crate alloc;

mod layout;

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use layout::{BUTTON_TEXT, COLUMNS, INSTALL, Layout, REFRESH, REMOVE, UPDATE};
use opos_dllmem as _;
use opos_dllrt as _;
use opos_pkg::install::Installed;
use opos_pkg::manifest::App;
use opos_pkg::store::{self, Status};
use opos_pkgsys::Store;
use opos_winapp::app::{self, State};
use opos_winapp::gdi::{self, Dc, Offscreen, mix};
use opos_winapp::listview::{self, Column};
use opos_winapp::say;
use opos_winapp::sys::*;

/// The personality routine that the prebuilt `compiler_builtins` names in
/// its unwind data; never called (panic=abort).
#[unsafe(no_mangle)]
pub extern "C" fn __CxxFrameHandler3() -> i32 {
    1
}

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetDC(h: usize) -> usize;
    fn ReleaseDC(h: usize, dc: usize) -> i32;
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn QueryPerformanceCounter(c: *mut i64) -> i32;
    fn QueryPerformanceFrequency(f: *mut i64) -> i32;
}

const CLASS: &str = "OpOS Store";
const TITLE: &str = "App Store";
const ID_LIST: usize = 100;
const ID_SEARCH: usize = 101;
const ID_BUTTON: usize = 110;
const EN_CHANGE: u32 = 0x300;
const VK_RETURN: u32 = 0x0D;
const VK_DELETE: u32 = 0x2E;
const WM_CTLCOLOREDIT: u32 = 0x0133;
const DT_WORDBREAK: u32 = 0x10;

const TEXT: u32 = 0x1B1F26;
const TEXT_DIM: u32 = 0x5F6875;
const LINE: u32 = 0xD8DCE2;
const WINDOW: u32 = 0xFFFFFF;
const ERROR: u32 = 0xB3261E;

const COLS: [Column; 4] = {
    let mut out = [Column { title: "", width: 0, right: false }; 4];
    let mut i = 0;
    while i < 4 {
        out[i] = Column { title: COLUMNS[i].0, width: COLUMNS[i].1, right: false };
        i += 1;
    }
    out
};

struct Ui {
    main: usize,
    list: usize,
    search: usize,
    buttons: [usize; 4],
    store: Store,
    installed: Vec<Installed>,
    /// The catalogue's apps the search keeps (indices).
    rows: Vec<usize>,
    /// The chosen app's name.
    selected: Option<String>,
    /// What the status line says, and whether it is an error.
    status: (String, bool),
    /// (stage, bytes, total) while working.
    progress: Option<(u8, u64, u64)>,
    accent: u32,
    bold: usize,
    title_font: usize,
}

static STATE: State<Ui> = State::new();

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    exit(run())
}

/// `store.exe /repo URL`: the repository to use instead of the
/// registry's.
fn repository_argument() -> Option<String> {
    let args = arguments();
    let mut w = args.split_whitespace();
    while let Some(a) = w.next() {
        if a.eq_ignore_ascii_case("/repo") || a == "--repo" {
            return w.next().map(|s| s.trim_matches('"').to_string());
        }
    }
    None
}

fn run() -> u32 {
    if !app::register(CLASS, wndproc) {
        say!("store: cannot register its window class");
        return 1;
    }
    let main = app::create_main(CLASS, TITLE, WS_OVERLAPPEDWINDOW, layout::CLIENT.0, layout::CLIENT.1);
    if main == 0 {
        say!("store: cannot create its window");
        return 1;
    }
    let l = Layout::of(layout::CLIENT.0, layout::CLIENT.1);
    let list = app::control(
        main,
        "LISTBOX",
        "",
        LBS_OWNERDRAWFIXED | LBS_NOTIFY | LBS_NOINTEGRALHEIGHT | LBS_WANTKEYBOARDINPUT | WS_VSCROLL | WS_TABSTOP,
        WS_EX_CLIENTEDGE,
        ID_LIST,
        l.list,
    );
    let search = app::control(main, "EDIT", "", ES_AUTOHSCROLL | WS_TABSTOP, WS_EX_CLIENTEDGE, ID_SEARCH, l.search);
    let mut buttons = [0usize; 4];
    for (i, b) in buttons.iter_mut().enumerate() {
        *b = app::control(main, "BUTTON", BUTTON_TEXT[i], BS_PUSHBUTTON | WS_TABSTOP, 0, ID_BUTTON + i, l.buttons[i]);
    }
    if list == 0 || search == 0 || buttons.contains(&0) {
        say!("store: cannot create its controls");
        return 1;
    }
    let mut store = Store::new(repository_argument().as_deref());
    for line in store.recover() {
        say!("store: recovered: {line}");
    }
    let mut ui = Ui {
        main,
        list,
        search,
        buttons,
        store,
        installed: Vec::new(),
        rows: Vec::new(),
        selected: None,
        status: (String::new(), false),
        progress: None,
        accent: opos_winabi::user::accent_of(desktop_settings()),
        bold: gdi::bold_font(13),
        title_font: gdi::bold_font(20),
    };
    ui.reload();
    STATE.set(ui);
    STATE.with(|ui| ui.sync());
    // SAFETY: plain calls on our window.
    unsafe {
        ShowWindow(main, SW_SHOW);
        UpdateWindow(main);
        SetFocus(list);
    }
    app::run_loop()
}

fn now_us() -> u64 {
    let (mut c, mut f) = (0i64, 0i64);
    // SAFETY: out values.
    unsafe {
        QueryPerformanceCounter(&mut c);
        QueryPerformanceFrequency(&mut f);
    }
    if f <= 0 { 0 } else { (c as u128 * 1_000_000 / f as u128) as u64 }
}

impl Ui {
    /// Reads what is installed and loads the catalogue again.
    fn reload(&mut self) {
        self.installed = self.store.installed();
        match self.store.load() {
            Ok(c) => {
                say!("store: catalogue: {} apps, {} installed", c.apps.len(), self.installed.len());
                self.status = (format!("{} apps", c.apps.len()), false);
            }
            Err(e) => {
                say!("store: refused: {e}");
                self.status = ("The catalogue could not be used.".into(), true);
            }
        }
        self.filter();
    }

    fn apps(&self) -> &[App] {
        self.store.catalogue.as_ref().map_or(&[], |c| &c.apps)
    }

    /// The rows the search box keeps; the first is chosen when the chosen
    /// one is gone.
    fn filter(&mut self) {
        let mut buf = [0u16; 128];
        // SAFETY: a buffer of 128 units.
        let n = unsafe { GetWindowTextW(self.search, buf.as_mut_ptr(), buf.len() as i32) };
        let query = String::from_utf16_lossy(&buf[..n.clamp(0, 128) as usize]);
        self.rows = match &self.store.catalogue {
            Some(c) => {
                let keep = store::search(c, &query);
                c.apps.iter().enumerate().filter(|(_, a)| keep.iter().any(|k| k.name == a.name)).map(|(i, _)| i).collect()
            }
            None => Vec::new(),
        };
        let apps = self.apps();
        if !self.selected.as_ref().is_some_and(|s| self.rows.iter().any(|&i| apps[i].name == *s)) {
            self.selected = self.rows.first().map(|&i| apps[i].name.clone());
        }
    }

    fn chosen(&self) -> Option<App> {
        let s = self.selected.as_ref()?;
        self.apps().iter().find(|a| a.name == *s).cloned()
    }

    fn installed_of(&self, name: &str) -> Option<&Installed> {
        self.installed.iter().find(|i| i.name.eq_ignore_ascii_case(name))
    }

    fn status_of(&self, a: &App) -> Status {
        store::status(a, &self.installed)
    }

    fn sync(&mut self) {
        listview::set_count(self.list, self.rows.len());
        let sel = self.selected.as_ref().and_then(|s| self.rows.iter().position(|&i| self.apps()[i].name == *s));
        let chosen = self.chosen();
        let st = chosen.as_ref().map(|a| self.status_of(a));
        let enable = [st == Some(Status::NotInstalled), st == Some(Status::UpdateAvailable), matches!(st, Some(Status::Installed | Status::UpdateAvailable)), true];
        // SAFETY: plain messages to our controls.
        unsafe {
            SendMessageW(self.list, LB_SETCURSEL, sel.map_or(usize::MAX, |i| i), 0);
            InvalidateRect(self.list, core::ptr::null(), 0);
            for (b, on) in self.buttons.iter().zip(enable) {
                EnableWindow(*b, i32::from(on));
            }
            InvalidateRect(self.main, core::ptr::null(), 0);
        }
    }

    fn layout(&self) -> Layout {
        let (w, h) = app::client_size(self.main);
        Layout::of(w, h)
    }

    fn resize(&self) {
        let l = self.layout();
        app::place(self.list, l.list);
        app::place(self.search, l.search);
        for (b, r) in self.buttons.iter().zip(l.buttons) {
            app::place(*b, r);
        }
        // SAFETY: a plain call.
        unsafe { InvalidateRect(self.main, core::ptr::null(), 1) };
    }

    fn paint(&self, dc: Dc) {
        let l = self.layout();
        let (w, h) = app::client_size(self.main);
        let Some(off) = Offscreen::new(dc.0, [0, 0, w, h]) else { return };
        let d = off.dc;
        d.fill([0, 0, w, h], WINDOW);
        let old = d.font(self.title_font);
        d.text(TITLE, l.title, TEXT, DT_LEFT);
        d.font(gdi::gui_font());
        listview::headings(d, l.header, &COLS, &Layout::columns(l.header[2] - l.header[0]), (usize::MAX, false));
        self.paint_details(d, l.details);
        d.hline(0, w, l.details[3], LINE);
        paint_bottom(d, &l, w, h, self.accent, self.progress, &self.status);
        d.font(old);
    }

    fn paint_details(&self, d: Dc, r: [i32; 4]) {
        let line = |i: i32| [r[0] + 2, r[1] + 4 + i * 17, r[2], r[1] + 4 + (i + 1) * 17];
        if self.store.catalogue.is_none() {
            // Why there is nothing: the catalogue's refusal, wrapped.
            let why = self.store.error.clone().unwrap_or_default();
            let t: Vec<u16> = why.encode_utf16().collect();
            let mut rr = [r[0] + 2, r[1] + 2, r[2] - 2, r[3] - 2];
            d.font(gdi::gui_font());
            // SAFETY: the text and rectangle live through the call.
            unsafe {
                SetBkMode(d.0, TRANSPARENT);
                SetTextColor(d.0, gdi::cref(ERROR));
                DrawTextW(d.0, t.as_ptr(), t.len() as i32, &mut rr, DT_LEFT | DT_WORDBREAK | DT_NOPREFIX);
            }
            return;
        }
        let Some(a) = self.chosen() else { return };
        d.font(self.bold);
        d.text(&format!("{}  {}", a.display, a.version), line(0), TEXT, DT_LEFT);
        d.font(gdi::gui_font());
        d.text(&a.description, line(1), TEXT_DIM, DT_LEFT);
        let installed = match self.installed_of(&a.name) {
            Some(i) => format!("{} installed in {}", i.version, i.folder),
            None => "Not installed".to_string(),
        };
        // The size is left out: the test app's changes with every build, and the
        // screenshots would with it.
        d.text(&format!("{}  \u{b7}  {}", a.publisher, installed), line(2), TEXT_DIM, DT_LEFT);
    }

    fn draw_row(&self, di: &DrawItem) {
        let d = Dc(di.hdc);
        let r = di.rect;
        let selected = di.state & ODS_SELECTED != 0;
        let Some(a) = self.rows.get(di.item as usize).map(|&i| &self.apps()[i]) else {
            d.fill(r, WINDOW);
            return;
        };
        d.fill(r, if selected { self.accent } else { WINDOW });
        let colour = if selected { 0xFFFFFF } else { TEXT };
        let status = match (self.status_of(a), self.installed_of(&a.name)) {
            (Status::UpdateAvailable, Some(i)) => format!("Update ({} installed)", i.version),
            (Status::Installed, _) => "Installed".to_string(),
            _ => String::new(),
        };
        let old = d.font(gdi::gui_font());
        let version = a.version.to_string();
        let texts = [a.display.as_str(), version.as_str(), status.as_str(), a.publisher.as_str()];
        let l = self.layout();
        let outer = l.list[2] - l.list[0];
        let border = listview::border(self.list, outer, self.scrolls());
        listview::cells(d, r, &COLS, &Layout::columns(outer), border, &texts, colour, 0);
        if di.state & ODS_FOCUS != 0 && !selected {
            d.frame(r, self.accent);
        }
        d.font(old);
    }

    fn scrolls(&self) -> bool {
        let l = self.layout();
        (self.rows.len() as i32) * layout::ROW > l.list[3] - l.list[1] - 4
    }

    /// Installs or updates the chosen app. Err holds the message for the
    /// box.
    fn install(&mut self) -> Result<(), String> {
        let a = self.chosen().ok_or("Choose an app first.")?;
        let update = self.status_of(&a) == Status::UpdateAvailable;
        let what = format!("{} {}", a.display, a.version);
        let t0 = now_us();
        let mut bottom = Bottom { main: self.main, accent: self.accent, progress: &mut self.progress, status: &mut self.status };
        let r = self.store.install(&a, &mut |stage, n, total| bottom.show(stage, n, total, &what));
        let us = now_us().saturating_sub(t0);
        self.progress = None;
        self.installed = self.store.installed();
        match r {
            Ok(()) => {
                let verb = if update { "updated" } else { "installed" };
                say!("store: {verb} {} {}", a.name, a.version);
                if !update {
                    say!("OPOS-METRIC store_install bytes={} ms={}.{:03}", a.size, us / 1000, us % 1000);
                }
                self.status = (format!("{} {what}.", if update { "Updated to" } else { "Installed" }), false);
                Ok(())
            }
            Err(e) => {
                say!("store: refused: {e}");
                self.status = (format!("{what} was not installed."), true);
                Err(e)
            }
        }
    }

    fn remove(&mut self, a: &App) -> Result<(), String> {
        let r = self.store.remove(&a.name);
        self.installed = self.store.installed();
        match &r {
            Ok(()) => {
                say!("store: removed {}", a.name);
                self.status = (format!("Removed {}.", a.display), false);
            }
            Err(e) => {
                say!("store: cannot remove {}: {e}", a.name);
                self.status = (format!("{} was not removed.", a.display), true);
            }
        }
        r
    }

    fn handle(&mut self, h: usize, m: u32, wp: usize, lp: isize) -> Option<isize> {
        match m {
            WM_PAINT => app::paint(h, |dc, _| self.paint(dc)),
            WM_SIZE => self.resize(),
            WM_DRAWITEM if wp == ID_LIST => {
                // SAFETY: WM_DRAWITEM's structure.
                self.draw_row(unsafe { &*(lp as *const DrawItem) });
                return Some(1);
            }
            WM_COMMAND => match (loword(wp) as usize, hiword(wp)) {
                (ID_LIST, LBN_SELCHANGE) => {
                    // SAFETY: a plain message.
                    let i = unsafe { SendMessageW(self.list, LB_GETCURSEL, 0, 0) };
                    self.selected = usize::try_from(i).ok().and_then(|i| self.rows.get(i)).map(|&k| self.apps()[k].name.clone());
                    self.sync();
                }
                (ID_SEARCH, EN_CHANGE) => {
                    self.filter();
                    self.sync();
                }
                _ => return None,
            },
            WM_SETFOCUS => {
                // SAFETY: a plain call.
                unsafe { SetFocus(self.list) };
            }
            WM_SETTINGCHANGE => {
                self.accent = opos_winabi::user::accent_of(desktop_settings());
                // SAFETY: plain calls.
                unsafe {
                    InvalidateRect(self.main, core::ptr::null(), 0);
                    InvalidateRect(self.list, core::ptr::null(), 0);
                }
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

/// The bottom line while work runs: drawn at once, since the work runs
/// in the window's thread and no WM_PAINT comes until it ends.
struct Bottom<'a> {
    main: usize,
    accent: u32,
    progress: &'a mut Option<(u8, u64, u64)>,
    status: &'a mut (String, bool),
}

impl Bottom<'_> {
    fn show(&mut self, stage: u8, n: u64, total: u64, what: &str) {
        let pct = |n: u64, t: u64| if t == 0 { 100 } else { n.min(t) * 100 / t };
        if self.progress.map(|(s, n0, t0)| (s, pct(n0, t0))) == Some((stage, pct(n, total))) {
            return;
        }
        *self.progress = Some((stage, n, total));
        *self.status = (format!("{} {what}... {}%", if stage == 0 { "Downloading" } else { "Installing" }, pct(n, total)), false);
        let (w, h) = app::client_size(self.main);
        let l = Layout::of(w, h);
        // SAFETY: our window's device context, released below.
        unsafe {
            let dc = GetDC(self.main);
            if dc != 0 {
                if let Some(off) = Offscreen::new(dc, [0, l.status[1], w, h]) {
                    paint_bottom(off.dc, &l, w, h, self.accent, *self.progress, self.status);
                }
                ReleaseDC(self.main, dc);
            }
        }
    }
}

/// The progress bar and the status line.
fn paint_bottom(d: Dc, l: &Layout, w: i32, h: i32, accent: u32, progress: Option<(u8, u64, u64)>, status: &(String, bool)) {
    d.fill([0, l.status[1], w, h], WINDOW);
    let p = l.progress;
    d.round(p, 6, Some(mix(WINDOW, LINE, 160)), None);
    if let Some((_, n, total)) = progress {
        let fill = if total == 0 { p[2] - p[0] } else { ((p[2] - p[0]) as u64 * n.min(total) / total) as i32 };
        if fill > 0 {
            d.round([p[0], p[1], p[0] + fill.max(12), p[3]], 6, Some(accent), None);
        }
    }
    d.font(gdi::gui_font());
    let (text, bad) = status;
    d.text(text, l.status, if *bad { ERROR } else if progress.is_some() { TEXT } else { TEXT_DIM }, DT_LEFT);
}

/// The captions of the store's message boxes.
const NOT_INSTALLED: &str = "Not installed";
const REMOVE_APP: &str = "Remove app";
const NOT_REMOVED: &str = "Not removed";

fn message(owner: usize, caption: &str, text: &str, kind: u32) -> i32 {
    let (t, c) = (wide(text), wide(caption));
    // SAFETY: terminated strings.
    unsafe { MessageBoxW(owner, t.as_ptr(), c.as_ptr(), kind) }
}

/// What a button or key asks for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Install,
    Remove,
    Refresh,
}

unsafe extern "system" fn wndproc(h: usize, m: u32, wp: usize, lp: isize) -> isize {
    match m {
        WM_MEASUREITEM => {
            // SAFETY: MEASUREITEMSTRUCT's itemHeight at 16.
            unsafe { (lp as *mut u8).add(16).cast::<u32>().write_unaligned(layout::ROW as u32) };
            return 1;
        }
        WM_ERASEBKGND => return 1,
        WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT => {
            // SAFETY: the control's device context.
            unsafe {
                SetTextColor(wp, gdi::cref(TEXT));
                return GetStockObject(WHITE_BRUSH) as isize;
            }
        }
        WM_GETMINMAXINFO => {
            let mut r = [0, 0, layout::MIN_CLIENT.0, layout::MIN_CLIENT.1];
            // SAFETY: MINMAXINFO's ptMinTrackSize at 24.
            unsafe {
                AdjustWindowRectEx(&mut r, WS_OVERLAPPEDWINDOW, 0, 0);
                (lp as *mut u8).add(24).cast::<[i32; 2]>().write_unaligned([r[2] - r[0], r[3] - r[1]]);
            }
            return 0;
        }
        _ => {}
    }
    let action = match m {
        WM_COMMAND if hiword(wp) == BN_CLICKED => match (loword(wp) as usize).wrapping_sub(ID_BUTTON) {
            INSTALL | UPDATE => Some((Action::Install, 0)),
            REMOVE => Some((Action::Remove, 0)),
            REFRESH => Some((Action::Refresh, 0)),
            _ => None,
        },
        WM_VKEYTOITEM if loword(wp) == VK_RETURN => Some((Action::Install, -2)),
        WM_VKEYTOITEM if loword(wp) == VK_DELETE => Some((Action::Remove, -2)),
        _ => None,
    };
    if let Some((act, ret)) = action {
        match act {
            Action::Refresh => {
                STATE.with(|ui| {
                    ui.reload();
                    ui.sync();
                });
            }
            Action::Install => {
                let can = STATE.with(|ui| ui.chosen().is_some_and(|a| ui.status_of(&a) != Status::Installed)).unwrap_or(false);
                if can {
                    if let Some(Err(e)) = STATE.with(|ui| {
                        let r = ui.install();
                        ui.sync();
                        r
                    }) {
                        message(h, NOT_INSTALLED, &e, MB_OK | MB_ICONERROR);
                    }
                }
            }
            Action::Remove => {
                let chosen = STATE.with(|ui| ui.chosen().filter(|a| ui.installed_of(&a.name).is_some())).flatten();
                if let Some(a) = chosen {
                    let yes = message(h, REMOVE_APP, &format!("Remove {}?\n\nIts folder and everything in it are deleted.", a.display), MB_YESNO | MB_ICONEXCLAMATION | MB_DEFBUTTON2) == IDYES;
                    say!("store: remove {}? {}", a.name, if yes { "yes" } else { "no" });
                    if yes {
                        if let Some(Err(e)) = STATE.with(|ui| {
                            let r = ui.remove(&a);
                            ui.sync();
                            r
                        }) {
                            message(h, NOT_REMOVED, &e, MB_OK | MB_ICONERROR);
                        }
                    }
                }
            }
        }
        return ret;
    }
    if let Some(Some(r)) = STATE.with(|ui| ui.handle(h, m, wp, lp)) {
        return r;
    }
    // SAFETY: the default procedure.
    unsafe { DefWindowProcW(h, m, wp, lp) }
}
