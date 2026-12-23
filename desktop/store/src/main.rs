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
//!   catalogue that is not signed by a trusted key, was changed after it
//!   was signed, or is older than one accepted before, is refused: the
//!   list stays empty and the details say why. Refresh loads it again; the
//!   list stays as it was meanwhile.
//! * Typing in the search box keeps the apps whose name, publisher or
//!   description hold every word typed, and chooses the first.
//! * Install and Update download the package (the progress bar fills as
//!   the bytes come), check it against the catalogue and its own
//!   signature, then install it (the bar fills again as files are
//!   written). A package that fails a check is refused: a message box
//!   says why, and nothing is installed. Remove asks first. Enter in the
//!   list installs or updates the chosen app, Delete removes it.
//! * All of that work (recovery and loading too: a server may take a
//!   minute to fail) runs on a thread of its own, so the window stays
//!   live: the thread posts its progress (the bar and the status line
//!   follow it) and, at the end, what it did. Meanwhile the buttons are
//!   off, and closing the window waits for the work to end (an install is
//!   never cut short by the store itself). Only loading changes no files:
//!   the caption says "Loading" then, and the window closes at once.
//!
//! The store logs what it does ("store: ..."): the GUI test checks the
//! log. The time an install takes (download, checks, files and
//! registry) is printed as OPOS-METRIC store_install.

#![no_std]
#![no_main]

extern crate alloc;

mod layout;

use alloc::boxed::Box;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use layout::{BUTTON_TEXT, COLUMNS, INSTALL, Layout, REFRESH, REMOVE, UPDATE};
use opos_dllmem as _;
use opos_dllrt as _;
use opos_pkg::install::Installed;
use opos_pkg::manifest::{App, Catalogue};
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

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn QueryPerformanceCounter(c: *mut i64) -> i32;
    fn QueryPerformanceFrequency(f: *mut i64) -> i32;
    fn CreateThread(sa: usize, stack: usize, start: extern "system" fn(usize) -> u32, parameter: usize, flags: u32, id: *mut u32) -> usize;
}

const CLASS: &str = "OpOS Store";
const TITLE: &str = "App Store";
/// The caption while a catalogue loads.
const TITLE_LOADING: &str = "App Store - Loading";
const ID_LIST: usize = 100;
const ID_SEARCH: usize = 101;
const ID_BUTTON: usize = 110;
const EN_CHANGE: u32 = 0x300;
const VK_RETURN: u32 = 0x0D;
const VK_DELETE: u32 = 0x2E;
const WM_CTLCOLOREDIT: u32 = 0x0133;
/// From the worker: progress (wParam the stage, lParam the percentage),
/// and the end (lParam a `Box<Done>`).
const WM_APP_PROGRESS: u32 = WM_APP + 1;
const WM_APP_DONE: u32 = WM_APP + 2;
/// The stages of the worker's work.
const DOWNLOADING: u8 = 0;
const INSTALLING: u8 = 1;
const REMOVING: u8 = 2;
const RECOVERING: u8 = 3;
const LOADING: u8 = 4;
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
    /// (stage, done, total) while downloading or installing.
    progress: Option<(u8, u64, u64)>,
    /// While the worker works: the app it works on ("Hello App 1.0";
    /// empty when it loads the catalogue).
    busy: Option<String>,
    /// The stage it is at.
    stage: u8,
    /// Whether the window closes when the work ends.
    close_when_done: bool,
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
    STATE.set(Ui {
        main,
        list,
        search,
        buttons,
        store: Store::new(repository_argument().as_deref()),
        installed: Vec::new(),
        rows: Vec::new(),
        selected: None,
        status: (String::new(), false),
        progress: None,
        busy: None,
        stage: LOADING,
        close_when_done: false,
        accent: opos_winabi::user::accent_of(desktop_settings()),
        bold: gdi::bold_font(13),
        title_font: gdi::bold_font(20),
    });
    STATE.with(|ui| ui.load(true));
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
    /// Starts loading the catalogue, after recovery the first time.
    fn load(&mut self, first: bool) {
        if let Err(e) = self.start(Work::Load { recover: first }) {
            self.loaded(Err(e), None);
            self.sync();
        }
    }

    /// Takes the catalogue loaded, or why there is none.
    fn loaded(&mut self, r: Result<(), String>, c: Option<Catalogue>) {
        self.status = match &r {
            Ok(()) => {
                let n = c.as_ref().map_or(0, |c| c.apps.len());
                say!("store: catalogue: {n} apps, {} installed", self.installed.len());
                (format!("{n} apps"), false)
            }
            Err(e) => {
                say!("store: refused: {e}");
                ("The catalogue could not be used.".into(), true)
            }
        };
        self.store.catalogue = c;
        self.store.error = r.err();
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
        let idle = self.busy.is_none();
        let enable = [st == Some(Status::NotInstalled), st == Some(Status::UpdateAvailable), matches!(st, Some(Status::Installed | Status::UpdateAvailable)), true].map(|on| on && idle);
        let title = wide(if !idle && matches!(self.stage, RECOVERING | LOADING) { TITLE_LOADING } else { TITLE });
        // SAFETY: plain messages to our controls, a terminated caption.
        unsafe {
            SetWindowTextW(self.main, title.as_ptr());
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

    /// Starts installing or updating the chosen app. Err holds the
    /// message for the box.
    fn install(&mut self) -> Result<(), String> {
        let a = self.chosen().ok_or("Choose an app first.")?;
        let update = self.status_of(&a) == Status::UpdateAvailable;
        self.start(Work::Install { app: a, update })
    }

    fn remove(&mut self, a: &App) -> Result<(), String> {
        self.start(Work::Remove(a.clone()))
    }

    /// Hands `work` to a thread of its own.
    fn start(&mut self, work: Work) -> Result<(), String> {
        let (what, stage) = match &work {
            Work::Load { recover } => (String::new(), if *recover { RECOVERING } else { LOADING }),
            Work::Install { app, .. } => (format!("{} {}", app.display, app.version), DOWNLOADING),
            Work::Remove(app) => (format!("{} {}", app.display, app.version), REMOVING),
        };
        let job = Box::into_raw(Box::new(Job { main: self.main, store: self.store.settings(), work }));
        // SAFETY: the thread takes the job; it is ours again if none starts.
        let t = unsafe { CreateThread(0, 0, worker, job as usize, 0, core::ptr::null_mut()) };
        if t == 0 {
            // SAFETY: the Box above, which no thread took.
            drop(unsafe { Box::from_raw(job) });
            return Err("The App Store could not start its work.".into());
        }
        // SAFETY: the thread's handle, not needed.
        unsafe { CloseHandle(t) };
        self.busy = Some(what);
        self.on_progress(stage, 0);
        self.sync();
        Ok(())
    }

    /// The worker's progress: the bar and the status line again.
    fn on_progress(&mut self, stage: u8, pct: u64) {
        let Some(what) = &self.busy else { return };
        self.stage = stage;
        self.status = match stage {
            DOWNLOADING => (format!("Downloading {what}... {pct}%"), false),
            INSTALLING => (format!("Installing {what}... {pct}%"), false),
            REMOVING => (format!("Removing {what}..."), false),
            _ => ("Loading the catalogue...".into(), false),
        };
        self.progress = matches!(stage, DOWNLOADING | INSTALLING).then_some((stage, pct, 100));
        let (w, h) = app::client_size(self.main);
        let r = [0, Layout::of(w, h).status[1], w, h];
        // SAFETY: a plain call.
        unsafe { InvalidateRect(self.main, &r, 0) };
    }

    /// The worker's end: what it did, logged and shown; the caption and
    /// text of a box to show when it failed.
    fn finish(&mut self, d: Done) -> Option<(&'static str, String)> {
        self.busy = None;
        self.progress = None;
        self.installed = self.store.installed();
        let failed = match (d.work, d.result) {
            (Work::Load { .. }, r) => {
                self.loaded(r, d.catalogue);
                None
            }
            (Work::Install { app: a, update }, Ok(())) => {
                let verb = if update { "updated" } else { "installed" };
                say!("store: {verb} {} {}", a.name, a.version);
                if !update {
                    say!("OPOS-METRIC store_install bytes={} ms={}.{:03}", a.size, d.us / 1000, d.us % 1000);
                }
                self.status = (format!("{} {} {}.", if update { "Updated to" } else { "Installed" }, a.display, a.version), false);
                None
            }
            (Work::Install { app: a, .. }, Err(e)) => {
                say!("store: refused: {e}");
                self.status = (format!("{} {} was not installed.", a.display, a.version), true);
                Some((NOT_INSTALLED, e))
            }
            (Work::Remove(a), Ok(())) => {
                say!("store: removed {}", a.name);
                self.status = (format!("Removed {}.", a.display), false);
                None
            }
            (Work::Remove(a), Err(e)) => {
                say!("store: cannot remove {}: {e}", a.name);
                self.status = (format!("{} was not removed.", a.display), true);
                Some((NOT_REMOVED, e))
            }
        };
        self.sync();
        failed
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
            WM_CLOSE if self.busy.is_some() && self.stage != LOADING => self.close_when_done = true,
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

/// What the worker does.
enum Work {
    /// Loads the catalogue, after finishing what an interrupted operation
    /// left if `recover`.
    Load { recover: bool },
    Install { app: App, update: bool },
    Remove(App),
}

/// The worker's job: the window to tell, the store's settings, the work.
struct Job {
    main: usize,
    store: Store,
    work: Work,
}

/// What the worker did, the catalogue it loaded, and how long it took
/// (microseconds).
struct Done {
    work: Work,
    result: Result<(), String>,
    catalogue: Option<Catalogue>,
    us: u64,
}

/// The worker thread: does `parameter`'s job (a `Box<Job>`), posting its
/// progress and then a `Box<Done>` to the window.
extern "system" fn worker(parameter: usize) -> u32 {
    // SAFETY: the Box `Ui::start` gave this thread.
    let Job { main, mut store, work } = *unsafe { Box::from_raw(parameter as *mut Job) };
    let t0 = now_us();
    let mut last = None;
    let mut progress = |stage: u8, n: u64, total: u64| {
        let pct = if total == 0 { 100 } else { n.min(total) * 100 / total };
        if last != Some((stage, pct)) {
            last = Some((stage, pct));
            // SAFETY: a plain call.
            unsafe { PostMessageW(main, WM_APP_PROGRESS, usize::from(stage), pct as isize) };
        }
    };
    let result = match &work {
        Work::Load { recover } => {
            if *recover {
                for line in store.recover() {
                    say!("store: recovered: {line}");
                }
            }
            // From here the window may close at any time.
            progress(LOADING, 0, 1);
            store.load().map(|_| ())
        }
        Work::Install { app, .. } => store.install(app, &mut progress),
        Work::Remove(app) => store.remove(&app.name),
    };
    let done = Box::into_raw(Box::new(Done { work, result, catalogue: store.catalogue.take(), us: now_us().saturating_sub(t0) }));
    // SAFETY: the window takes the Box; it is ours again if the post fails.
    if unsafe { PostMessageW(main, WM_APP_DONE, 0, done as isize) } == 0 {
        // SAFETY: the Box above, which nobody took.
        drop(unsafe { Box::from_raw(done) });
    }
    0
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
                    if ui.busy.is_none() {
                        ui.load(false);
                    }
                });
            }
            Action::Install => {
                let can = STATE.with(|ui| ui.busy.is_none() && ui.chosen().is_some_and(|a| ui.status_of(&a) != Status::Installed)).unwrap_or(false);
                if can {
                    if let Some(Err(e)) = STATE.with(|ui| ui.install()) {
                        message(h, NOT_INSTALLED, &e, MB_OK | MB_ICONERROR);
                    }
                }
            }
            Action::Remove => {
                let chosen = STATE.with(|ui| ui.chosen().filter(|a| ui.busy.is_none() && ui.installed_of(&a.name).is_some())).flatten();
                if let Some(a) = chosen {
                    let yes = message(h, REMOVE_APP, &format!("Remove {}?\n\nIts folder and everything in it are deleted.", a.display), MB_YESNO | MB_ICONEXCLAMATION | MB_DEFBUTTON2) == IDYES;
                    say!("store: remove {}? {}", a.name, if yes { "yes" } else { "no" });
                    if yes {
                        if let Some(Err(e)) = STATE.with(|ui| ui.remove(&a)) {
                            message(h, NOT_REMOVED, &e, MB_OK | MB_ICONERROR);
                        }
                    }
                }
            }
        }
        return ret;
    }
    match m {
        WM_APP_PROGRESS => {
            let close = STATE.with(|ui| {
                ui.on_progress(wp as u8, lp as u64);
                ui.close_when_done && ui.stage == LOADING
            });
            // Closed during recovery, which has ended.
            if close == Some(true) {
                // SAFETY: our window.
                unsafe { DestroyWindow(h) };
            }
            return 0;
        }
        WM_APP_DONE => {
            // SAFETY: the Box the worker posted, taken once.
            let mut done = Some(unsafe { Box::from_raw(lp as *mut Done) });
            match STATE.with(|ui| (done.take().and_then(|d| ui.finish(*d)), ui.close_when_done)) {
                Some((failed, close)) => {
                    if close {
                        // SAFETY: our window.
                        unsafe { DestroyWindow(h) };
                    } else if let Some((caption, text)) = failed {
                        message(h, caption, &text, MB_OK | MB_ICONERROR);
                    }
                }
                // A handler further up has the state (never seen): later.
                None => {
                    let lp = done.map_or(0, |d| Box::into_raw(d) as isize);
                    // SAFETY: the Box goes back into the queue.
                    unsafe { PostMessageW(h, WM_APP_DONE, 0, lp) };
                }
            }
            return 0;
        }
        _ => {}
    }
    if let Some(Some(r)) = STATE.with(|ui| ui.handle(h, m, wp, lp)) {
        return r;
    }
    // SAFETY: the default procedure.
    unsafe { DefWindowProcW(h, m, wp, lp) }
}
