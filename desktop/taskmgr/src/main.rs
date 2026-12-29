//! taskmgr.exe: Task Manager.
//!
//! One window with a page for the processes and one for each GPU, chosen by
//! the tabs at the top or with Ctrl+Tab. Everything is sampled once a second.
//!
//! The processes' page: how busy the processors are and how much memory is
//! in use, as graphs of the last minute (`graph.rs`); below them the
//! processes (`procs.rs`), in an owner-drawn list box under column headings:
//! name, process id, CPU, memory (working set), GPU, GPU memory and threads.
//! A click on a heading sorts by that column (again: the other way). Typing
//! a process's name in the list selects it; End task (or Delete) ends the selected process
//! (OpenProcess with PROCESS_TERMINATE, TerminateProcess with exit code
//! 1). The selection follows its process when the list is sorted again. The
//! program in Game Mode has a mark after its name.
//!
//! A GPU's page: how busy its engines are and how much memory is used on it
//! (`gpu.rs`).
//!
//! Selected rows are drawn in the desktop's accent colour (NtUserShell
//! SH_DESKTOP), read again on WM_SETTINGCHANGE.

#![no_std]
#![no_main]

extern crate alloc;

mod figures;
mod gpu;
mod graph;
mod layout;
mod procs;

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use gpu::{Gpu, Gpus};
use graph::History;
use layout::{COLUMNS, Layout};
use opos_dllmem as _;
use opos_dllrt as _;
use opos_winapp::app::{self, State};
use opos_winapp::gdi::{self, Dc, Offscreen};
use opos_winapp::listview::{self, Column, HEADER, LINE, TEXT, TEXT_DIM, WINDOW};
use opos_winapp::say;
use opos_winapp::sys::*;
use procs::{Proc, Sampler};

/// The personality routine that the prebuilt `compiler_builtins` names in
/// the unwind data of its 128-bit division (it was built for unwinding).
/// Task Manager is built with panic=abort, so nothing ever unwinds and
/// this is never called (as in the compositor).
#[unsafe(no_mangle)]
pub extern "C" fn __CxxFrameHandler3() -> i32 {
    1 // ExceptionContinueSearch
}

/// The main window's class.
const CLASS: &str = "OpOS Task Manager";
const ID_LIST: usize = 100;
const ID_END: usize = 101;
const ID_STATUS: usize = 102;
/// Ctrl+Tab.
const ID_NEXT_PAGE: u16 = 103;
const TIMER: usize = 1;
/// How often everything is sampled.
const PERIOD_MS: u32 = 1000;
/// Typed letters within this long of each other make one name to find.
const TYPE_MS: u64 = 1000;
const PROCESS_TERMINATE: u32 = 0x1;
const SYNCHRONIZE: u32 = 0x10_0000;
/// How long End task waits for the process to be gone before the list
/// is sampled again.
const END_WAIT_MS: u32 = 1000;
const VK_DELETE: u32 = 0x2E;
const VK_TAB: u16 = 0x09;
const FCONTROL: u8 = 0x08;

/// The list's columns (the layout's, which the compositor's test reads
/// too).
const COLS: [Column; COLUMNS.len()] = {
    let mut out = [Column { title: "", width: 0, right: false }; COLUMNS.len()];
    let mut i = 0;
    while i < COLUMNS.len() {
        out[i] = Column { title: COLUMNS[i].0, width: COLUMNS[i].1, right: COLUMNS[i].2 };
        i += 1;
    }
    out
};
// The graphs' colours; the CPU's and graphics' is the accent.
const MEMORY_COLOUR: u32 = 0x8E5FD8;
const COMPUTE_COLOUR: u32 = 0x2E9E6B;
const COPY_COLOUR: u32 = 0xD9822B;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Sort {
    column: usize,
    descending: bool,
}

struct TaskManager {
    main: usize,
    list: usize,
    end: usize,
    status: usize,
    sampler: Sampler,
    gpus: Gpus,
    /// 0: the processes; from 1 on the GPUs.
    page: usize,
    /// The processes in the list's order.
    rows: Vec<Proc>,
    sort: Sort,
    /// The selected process.
    selected: Option<u64>,
    /// The one in Game Mode.
    game: Option<u64>,
    cpu: History,
    memory: History,
    memory_used: u64,
    memory_total: u64,
    /// What was typed to find a process, and when the last letter came.
    typed: String,
    typed_at: u64,
    accent: u32,
    bold: usize,
    /// What the status line says after something was done (else the
    /// count of processes).
    note: Option<String>,
}

static STATE: State<TaskManager> = State::new();

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    exit(run())
}

fn run() -> u32 {
    if !app::register(CLASS, wndproc) {
        say!("taskmgr: cannot register its window class");
        return 1;
    }
    let main = app::create_main(CLASS, "Task Manager", WS_OVERLAPPEDWINDOW, layout::CLIENT.0, layout::CLIENT.1);
    if main == 0 {
        say!("taskmgr: cannot create its window");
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
    let end = app::control(main, "BUTTON", "End task", BS_PUSHBUTTON | WS_TABSTOP, 0, ID_END, l.end_task);
    let status = app::control(main, "STATIC", "", 0, 0, ID_STATUS, l.status);
    if list == 0 || end == 0 || status == 0 {
        say!("taskmgr: cannot create its controls");
        return 1;
    }
    let mut tm = TaskManager {
        main,
        list,
        end,
        status,
        sampler: Sampler::new(),
        gpus: Gpus::new(),
        page: 0,
        rows: Vec::new(),
        sort: Sort { column: layout::NAME, descending: false },
        selected: None,
        game: None,
        cpu: History::default(),
        memory: History::default(),
        memory_used: 0,
        memory_total: 0,
        typed: String::new(),
        typed_at: 0,
        accent: opos_winabi::user::accent_of(desktop_settings()),
        bold: gdi::bold_font(13),
        note: None,
    };
    tm.refresh();
    let count = tm.rows.len();
    STATE.set(tm);
    STATE.with(|tm| tm.sync_list());
    // SAFETY: plain calls.
    unsafe {
        SetTimer(main, TIMER, PERIOD_MS, 0);
        ShowWindow(main, SW_SHOW);
        UpdateWindow(main);
        SetFocus(list);
    }
    say!("taskmgr: ready: {count} processes");
    app::run_loop_accel(main, app::accelerators(&[(FCONTROL, VK_TAB, ID_NEXT_PAGE)]), |_| false)
}

impl TaskManager {
    /// A new sample: the rows (sorted, the selection kept), the graphs'
    /// history.
    fn refresh(&mut self) {
        let s = self.sampler.sample(&mut self.gpus);
        self.cpu.push(s.cpu);
        let pct = if s.memory_total == 0 { 0 } else { (s.memory_used * 100 / s.memory_total) as u32 };
        self.memory.push(pct);
        self.memory_used = s.memory_used;
        self.memory_total = s.memory_total;
        self.rows = s.procs;
        self.sort_rows();
        let game = self.gpus.game();
        if game != self.game {
            self.game = game;
            match self.rows.iter().find(|p| Some(p.pid) == game) {
                Some(p) => say!("taskmgr: {} is in Game Mode", p.name),
                None => say!("taskmgr: nothing is in Game Mode"),
            }
        }
        if self.selected.is_some_and(|pid| !self.rows.iter().any(|p| p.pid == pid)) {
            self.selected = None;
        }
    }

    fn sort_rows(&mut self) {
        let Sort { column, descending } = self.sort;
        self.rows.sort_by(|a, b| {
            let o = match column {
                layout::PID => a.pid.cmp(&b.pid),
                layout::CPU => a.cpu.cmp(&b.cpu),
                layout::MEMORY => a.memory.cmp(&b.memory),
                layout::GPU => a.gpu.busy.cmp(&b.gpu.busy),
                layout::GPU_MEMORY => a.gpu.memory.cmp(&b.gpu.memory),
                layout::THREADS => a.threads.cmp(&b.threads),
                _ => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            };
            let o = if descending { o.reverse() } else { o };
            o.then(a.pid.cmp(&b.pid))
        });
    }

    /// The list box: as many items as rows, the selection on the selected
    /// process's row, redrawn; and the status line.
    fn sync_list(&mut self) {
        let list = self.list;
        listview::set_count(list, self.rows.len());
        // SAFETY: plain messages to our own list box (none of them sends
        // anything back to this window).
        unsafe {
            let sel = self.selected.and_then(|pid| self.rows.iter().position(|p| p.pid == pid));
            SendMessageW(list, LB_SETCURSEL, sel.map_or(usize::MAX, |i| i), 0);
            InvalidateRect(list, core::ptr::null(), 0);
        }
        let text = match (self.gpu(), &self.note) {
            (Some(g), _) if g.has_engines() => format!("{} jobs, {} resets", grouped(g.figures.jobs), g.figures.resets),
            (Some(_), _) => String::new(),
            (None, Some(n)) => n.clone(),
            (None, None) => format!("{} processes", self.rows.len()),
        };
        app::set_text(self.status, &text);
    }

    /// The GPU whose page is shown.
    fn gpu(&self) -> Option<&Gpu> {
        self.gpus.all.get(self.page.checked_sub(1)?)
    }

    /// Shows page `page`: the controls are the processes' but the status.
    fn turn_to(&mut self, page: usize) {
        self.page = page;
        let show = if page == 0 { SW_SHOW } else { SW_HIDE };
        // SAFETY: plain calls.
        unsafe {
            ShowWindow(self.list, show);
            ShowWindow(self.end, show);
            SetFocus(if page == 0 { self.list } else { self.main });
            InvalidateRect(self.main, core::ptr::null(), 0);
        }
        self.sync_list();
        if let Some(g) = self.gpu() {
            let [graphics, compute, copy] = [0, 1, 2].map(|i| g.busy[i].last());
            let f = &g.figures;
            say!("taskmgr: gpu {}: graphics={graphics} compute={compute} copy={copy} memory={} jobs={} resets={} from={} to={}", g.adapter.id, f.memory, f.jobs, f.resets, self.gpus.since, self.gpus.at);
        }
    }

    fn layout(&self) -> Layout {
        let (w, h) = app::client_size(self.main);
        Layout::of(w, h)
    }

    /// WM_SIZE: the controls where the layout puts them.
    fn resize(&self) {
        let l = self.layout();
        app::place(self.list, l.list);
        app::place(self.end, l.end_task);
        app::place(self.status, l.status);
        // SAFETY: a plain call.
        unsafe { InvalidateRect(self.main, core::ptr::null(), 1) };
    }

    fn paint(&self, dc: Dc) {
        let l = self.layout();
        let (w, h) = app::client_size(self.main);
        // Below the headings: the controls (clipped out) on white.
        let below = if self.page == 0 { l.header[3] } else { l.status[1] };
        dc.fill([0, below, w, h], WINDOW);
        let top = [0, 0, w, below];
        let Some(off) = Offscreen::new(dc.0, top) else { return };
        let d = off.dc;
        d.fill(top, WINDOW);
        let old = d.font(self.bold);
        self.paint_tabs(d, w);
        match self.gpu() {
            Some(g) => self.paint_gpu(d, &l, g),
            None => {
                let mem = format!("{} of {} MB", self.memory_used >> 20, grouped(self.memory_total >> 20));
                self.cpu.draw(d, l.cpu_graph, "CPU", &format!("{}%", self.cpu.last()), self.accent);
                self.memory.draw(d, l.memory_graph, "Memory", &mem, MEMORY_COLOUR);
                let hr = l.header;
                listview::headings(d, hr, &COLS, &Layout::columns(hr[2] - hr[0]), (self.sort.column, self.sort.descending));
            }
        }
        d.font(old);
    }

    /// The tabs, the shown page's underlined.
    fn paint_tabs(&self, d: Dc, w: i32) {
        d.fill([0, 0, w, layout::TABS_HEIGHT], HEADER);
        d.hline(0, w, layout::TABS_HEIGHT - 1, LINE);
        for i in 0..=self.gpus.all.len() {
            let title = if i == 0 { String::from("Processes") } else { format!("GPU {}", i - 1) };
            let r = Layout::tab(i);
            let shown = i == self.page;
            d.text(&title, r, if shown { TEXT } else { TEXT_DIM }, DT_CENTER);
            if shown {
                d.fill([r[0], r[3] - 3, r[2], r[3]], self.accent);
            }
        }
    }

    fn paint_gpu(&self, d: Dc, l: &Layout, g: &Gpu) {
        let t = l.gpu_title;
        let middle = (t[1] + t[3]) / 2;
        d.text(&g.name, [t[0], t[1], t[2], middle], TEXT, DT_LEFT | DT_END_ELLIPSIS);
        let kind = if !g.has_engines() {
            format!("Draws with the {} processors; its work is in the CPU column", g.adapter.units)
        } else if g.adapter.unproven != 0 {
            format!("Execution units: {}. OpOS was not tried on this GPU", g.adapter.units)
        } else {
            format!("Execution units: {}", g.adapter.units)
        };
        let bold = d.font(gdi::gui_font());
        d.text(&kind, [t[0], middle, t[2], t[3]], TEXT_DIM, DT_LEFT | DT_END_ELLIPSIS);
        d.font(bold);
        let memory = format!("{} K", grouped(g.figures.memory / 1024));
        let [first, .., last] = l.gpu_graphs;
        if !g.has_engines() {
            g.memory.draw(d, [first[0], first[1], last[2], last[3]], "Memory", &memory, MEMORY_COLOUR);
            return;
        }
        for (i, (title, colour)) in [("Graphics", self.accent), ("Compute", COMPUTE_COLOUR), ("Copies", COPY_COLOUR)].into_iter().enumerate() {
            g.busy[i].draw(d, l.gpu_graphs[i], title, &format!("{}%", g.busy[i].last()), colour);
        }
        g.memory.draw(d, last, "Memory", &memory, MEMORY_COLOUR);
    }

    /// WM_DRAWITEM for the list's row `di.item`.
    fn draw_row(&self, di: &DrawItem) {
        let d = Dc(di.hdc);
        let r = di.rect;
        let selected = di.state & ODS_SELECTED != 0;
        let Some(p) = self.rows.get(di.item as usize) else {
            d.fill(r, WINDOW);
            return;
        };
        d.fill(r, if selected { self.accent } else { WINDOW });
        let colour = if selected { 0xFFFFFF } else { TEXT };
        let old = d.font(gdi::gui_font());
        let cells = [
            p.name.clone(),
            format!("{}", p.pid),
            format!("{}", p.cpu),
            format!("{} K", grouped(p.memory / 1024)),
            format!("{}", p.gpu.busy),
            format!("{} K", grouped(p.gpu.memory / 1024)),
            format!("{}", p.threads),
        ];
        // The columns line up with the headings: the list's outer width,
        // less its border on the left.
        let l = self.layout();
        let outer = l.list[2] - l.list[0];
        let border = listview::border(self.list, outer, self.scrolls());
        let texts: Vec<&str> = cells.iter().map(String::as_str).collect();
        let mut columns = Layout::columns(outer);
        let name = columns[layout::NAME];
        let mark = (self.game == Some(p.pid)).then(|| Layout::mark(r, (r[0] + name.0 - border, r[0] + name.1 - border), d.text_width(&p.name)));
        if let Some(m) = mark {
            // The name ends before it.
            columns[layout::NAME].1 = m[0] - r[0] + border;
        }
        listview::cells(d, r, &COLS, &columns, border, &texts, colour, 0);
        if let Some(m) = mark {
            let (fill, text) = if selected { (WINDOW, self.accent) } else { (self.accent, WINDOW) };
            d.round(m, 5, Some(fill), None);
            d.text("Game", m, text, DT_CENTER);
        }
        if di.state & ODS_FOCUS != 0 && !selected {
            d.frame(r, self.accent);
        }
        d.font(old);
    }

    /// Whether the list has more rows than it shows (and so a scroll bar).
    fn scrolls(&self) -> bool {
        let l = self.layout();
        (self.rows.len() as i32) * layout::ROW > l.list[3] - l.list[1] - 4
    }

    /// A click on a tab, or in the headings: sorts by that column (again:
    /// the other way).
    fn click(&mut self, x: i32, y: i32) {
        let inside = |r: [i32; 4]| (r[0]..r[2]).contains(&x) && (r[1]..r[3]).contains(&y);
        if let Some(page) = (0..=self.gpus.all.len()).find(|&i| inside(Layout::tab(i))) {
            return self.turn_to(page);
        }
        if self.page != 0 {
            return;
        }
        let l = self.layout();
        let hr = l.header;
        if y < hr[1] || y >= hr[3] {
            return;
        }
        let Some(i) = Layout::columns(hr[2] - hr[0]).iter().position(|&(x0, x1)| x >= hr[0] + x0 && x < hr[0] + x1) else { return };
        self.sort = if self.sort.column == i {
            Sort { column: i, descending: !self.sort.descending }
        } else {
            // Names A to Z; numbers largest first.
            Sort { column: i, descending: i != layout::NAME }
        };
        self.sort_rows();
        self.sync_list();
        if let Some(p) = self.rows.first() {
            say!("taskmgr: by {}: first {} gpu={} gpu_memory={} from={} to={}", COLUMNS[i].0, p.name, p.gpu.busy, p.gpu.memory, self.gpus.since, self.gpus.at);
        }
        // SAFETY: a plain call.
        unsafe { InvalidateRect(self.main, &hr, 0) };
    }

    /// WM_CHARTOITEM: a letter typed in the list; the row of the first
    /// process whose name starts with what was typed (letters typed within
    /// a second of each other add up), else -2 (nothing to do).
    fn find(&mut self, c: u32) -> isize {
        let Some(c) = char::from_u32(c).filter(|c| !c.is_control()) else { return -2 };
        // SAFETY: a plain call.
        let now = unsafe { GetTickCount64() };
        if now.saturating_sub(self.typed_at) > TYPE_MS {
            self.typed.clear();
        }
        self.typed_at = now;
        self.typed.extend(c.to_lowercase());
        match self.rows.iter().position(|p| p.name.to_lowercase().starts_with(&self.typed)) {
            Some(i) => {
                self.selected = Some(self.rows[i].pid);
                i as isize
            }
            None => -2,
        }
    }

    /// The selected process: its id and name.
    fn chosen(&self) -> Option<(u64, String)> {
        let pid = self.selected?;
        Some((pid, self.rows.iter().find(|p| p.pid == pid).map_or(String::new(), |p| p.name.clone())))
    }

    /// Ends process `pid` (`name`), after [`confirm`].
    fn end_task(&mut self, pid: u64, name: &str) {
        // SAFETY: plain calls.
        let ok = unsafe {
            let h = OpenProcess(PROCESS_TERMINATE | SYNCHRONIZE, 0, pid as u32);
            if h == 0 {
                Err(GetLastError())
            } else {
                let r = if TerminateProcess(h, 1) != 0 { Ok(()) } else { Err(GetLastError()) };
                if r.is_ok() {
                    // Gone before the list is sampled again.
                    WaitForSingleObject(h, END_WAIT_MS);
                }
                CloseHandle(h);
                r
            }
        };
        match ok {
            Ok(()) => {
                say!("taskmgr: ended {name} (process {pid})");
                self.note = Some(format!("Ended {name}"));
                self.selected = None;
            }
            Err(e) => {
                say!("taskmgr: cannot end {name} (process {pid}): error {e}");
                self.note = Some(format!("Cannot end {name} (error {e})"));
            }
        }
        self.refresh();
        self.sync_list();
        // SAFETY: a plain call.
        unsafe { InvalidateRect(self.main, core::ptr::null(), 0) };
    }

    fn handle(&mut self, h: usize, m: u32, wp: usize, lp: isize) -> Option<isize> {
        match m {
            WM_PAINT => app::paint(h, |dc, _| self.paint(dc)),
            WM_SIZE => self.resize(),
            WM_TIMER if wp == TIMER => {
                self.refresh();
                self.sync_list();
                let l = self.layout();
                let [first, .., last] = l.gpu_graphs;
                let (first, last) = if self.page == 0 { (l.cpu_graph, l.memory_graph) } else { (first, last) };
                let graphs = [first[0], first[1], last[2], last[3]];
                // SAFETY: a plain call.
                unsafe { InvalidateRect(self.main, &graphs, 0) };
            }
            WM_DRAWITEM if wp == ID_LIST => {
                // SAFETY: the DRAWITEMSTRUCT of the message.
                self.draw_row(unsafe { &*(lp as *const DrawItem) });
                return Some(1);
            }
            WM_COMMAND => match (loword(wp) as usize, hiword(wp)) {
                (ID_LIST, LBN_SELCHANGE) => {
                    // SAFETY: a plain message to our list box.
                    let i = unsafe { SendMessageW(self.list, LB_GETCURSEL, 0, 0) };
                    self.selected = usize::try_from(i).ok().and_then(|i| self.rows.get(i)).map(|p| p.pid);
                    self.note = None;
                }
                (id, _) if id == usize::from(ID_NEXT_PAGE) => self.turn_to((self.page + 1) % (self.gpus.all.len() + 1)),
                _ => {}
            },
            WM_CHARTOITEM => return Some(self.find(loword(wp))),
            WM_LBUTTONDOWN => self.click(lp as i16 as i32, (lp >> 16) as i16 as i32),
            WM_SETFOCUS => {
                // SAFETY: a plain call.
                unsafe { SetFocus(if self.page == 0 { self.list } else { self.main }) };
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
                // SAFETY: plain calls.
                unsafe {
                    KillTimer(h, TIMER);
                    PostQuitMessage(0);
                }
            }
            _ => return None,
        }
        Some(0)
    }
}

/// Asks before ending `name` (a message box over `owner`, captioned
/// "End task"; No is the default, so Enter alone ends nothing).
fn confirm(owner: usize, name: &str) -> bool {
    let text = wide(&format!("End {name}?\n\nIt stops at once, and whatever it has not saved is lost."));
    let caption = wide("End task");
    // SAFETY: terminated strings.
    let r = unsafe { MessageBoxW(owner, text.as_ptr(), caption.as_ptr(), MB_YESNO | MB_ICONEXCLAMATION | MB_DEFBUTTON2) };
    say!("taskmgr: end {name}? {}", if r == IDYES { "yes" } else { "no" });
    r == IDYES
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
        // The status line on the window's white (also while the state is
        // out: the line repaints when End task sets its text).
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
                AdjustWindowRectEx(&mut r, WS_OVERLAPPEDWINDOW, 0, 0);
                (lp as *mut u8).add(24).cast::<[i32; 2]>().write_unaligned([r[2] - r[0], r[3] - r[1]]);
            }
            return 0;
        }
        _ => {}
    }
    // End task (the button, or Delete in the list): asked first, outside
    // the state, so that the window samples and paints while the box is
    // up (the box is modal).
    let end = match m {
        WM_COMMAND if loword(wp) as usize == ID_END && hiword(wp) == BN_CLICKED => Some(0),
        WM_VKEYTOITEM if loword(wp) == VK_DELETE => Some(-2),
        _ => None,
    };
    if let Some(r) = end {
        if let Some(Some((pid, name))) = STATE.with(|tm| tm.chosen()) {
            if confirm(h, &name) {
                STATE.with(|tm| tm.end_task(pid, &name));
            }
        }
        return r;
    }
    if let Some(Some(r)) = STATE.with(|tm| tm.handle(h, m, wp, lp)) {
        return r;
    }
    // SAFETY: forwarded.
    unsafe { DefWindowProcW(h, m, wp, lp) }
}
