//! taskmgr.exe: Task Manager.
//!
//! One window: at the top, how busy the processors are and how much
//! memory is in use, as graphs of the last minute (drawn with gdi32); below
//! them the processes, in an owner-drawn list box under column headings:
//! name, process id, CPU, memory (working set) and threads. Everything is
//! sampled once a second (`procs.rs`). A click on a heading sorts by that
//! column (again: the other way). Typing a process's name in the list
//! selects it; End task (or Delete) ends the selected process
//! (OpenProcess with PROCESS_TERMINATE, TerminateProcess with exit code
//! 1). The selection follows its process when the list is sorted again.
//!
//! Selected rows are drawn in the desktop's accent colour (NtUserShell
//! SH_DESKTOP), read again on WM_SETTINGCHANGE.

#![no_std]
#![no_main]

extern crate alloc;

mod layout;
mod procs;

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use layout::{COLUMNS, Layout};
use opos_dllmem as _;
use opos_dllrt as _;
use opos_winapp::app::{self, State};
use opos_winapp::gdi::{self, Dc, Offscreen, mix};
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
const TIMER: usize = 1;
/// How often everything is sampled.
const PERIOD_MS: u32 = 1000;
/// Samples the graphs show.
const HISTORY: usize = 60;
/// Typed letters within this long of each other make one name to find.
const TYPE_MS: u64 = 1000;
const PROCESS_TERMINATE: u32 = 0x1;
const SYNCHRONIZE: u32 = 0x10_0000;
/// How long End task waits for the process to be gone before the list
/// is sampled again.
const END_WAIT_MS: u32 = 1000;
const VK_DELETE: u32 = 0x2E;

// Colours (0xRRGGBB): the light client area's, as user32's controls.
const TEXT: u32 = 0x1B1F26;
const TEXT_DIM: u32 = 0x5F6875;
const LINE: u32 = 0xD8DCE2;
const GRID: u32 = 0xEEF0F3;
const HEADER: u32 = 0xF3F4F6;
const WINDOW: u32 = 0xFFFFFF;
const MEMORY_COLOUR: u32 = 0x8E5FD8;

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
    /// The processes in the list's order.
    rows: Vec<Proc>,
    sort: Sort,
    /// The selected process.
    selected: Option<u64>,
    cpu: Vec<u32>,
    memory: Vec<u32>,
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
        rows: Vec::new(),
        sort: Sort { column: layout::NAME, descending: false },
        selected: None,
        cpu: Vec::new(),
        memory: Vec::new(),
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
    app::run_loop()
}

impl TaskManager {
    /// A new sample: the rows (sorted, the selection kept), the graphs'
    /// history.
    fn refresh(&mut self) {
        let s = self.sampler.sample();
        let push = |v: &mut Vec<u32>, x: u32| {
            if v.len() == HISTORY {
                v.remove(0);
            }
            v.push(x);
        };
        push(&mut self.cpu, s.cpu);
        let pct = if s.memory_total == 0 { 0 } else { (s.memory_used * 100 / s.memory_total) as u32 };
        push(&mut self.memory, pct);
        self.memory_used = s.memory_used;
        self.memory_total = s.memory_total;
        self.rows = s.procs;
        self.sort_rows();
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
        // SAFETY: plain messages to our own list box (none of them sends
        // anything back to this window).
        unsafe {
            let mut n = SendMessageW(list, LB_GETCOUNT, 0, 0).max(0) as usize;
            while n < self.rows.len() {
                SendMessageW(list, LB_ADDSTRING, 0, 0);
                n += 1;
            }
            while n > self.rows.len() {
                n -= 1;
                SendMessageW(list, LB_DELETESTRING, n, 0);
            }
            let sel = self.selected.and_then(|pid| self.rows.iter().position(|p| p.pid == pid));
            SendMessageW(list, LB_SETCURSEL, sel.map_or(usize::MAX, |i| i), 0);
            InvalidateRect(list, core::ptr::null(), 0);
        }
        let text = match &self.note {
            Some(n) => n.clone(),
            None => format!("{} processes", self.rows.len()),
        };
        app::set_text(self.status, &text);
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
        dc.fill([0, l.header[3], w, h], WINDOW);
        let top = [0, 0, w, l.header[3]];
        let Some(off) = Offscreen::new(dc.0, top) else { return };
        let d = off.dc;
        d.fill(top, WINDOW);
        let old = d.font(self.bold);
        let cpu_now = self.cpu.last().copied().unwrap_or(0);
        let mem = format!("{} of {} MB", self.memory_used >> 20, grouped(self.memory_total >> 20));
        self.graph(d, l.cpu_graph, "CPU", &format!("{cpu_now}%"), &self.cpu, self.accent);
        self.graph(d, l.memory_graph, "Memory", &mem, &self.memory, MEMORY_COLOUR);
        // The headings.
        let hr = l.header;
        d.fill(hr, HEADER);
        d.frame(hr, LINE);
        d.font(gdi::gui_font());
        for (i, (x0, x1)) in Layout::columns(hr[2] - hr[0]).into_iter().enumerate() {
            let (name, _, right) = COLUMNS[i];
            let r = [hr[0] + x0 + 6, hr[1], hr[0] + x1 - 6, hr[3]];
            let sorted = self.sort.column == i;
            d.text(name, r, if sorted { TEXT } else { TEXT_DIM }, if right { DT_RIGHT } else { DT_LEFT });
            if i > 0 {
                d.fill([hr[0] + x0, hr[1] + 5, hr[0] + x0 + 1, hr[3] - 5], LINE);
            }
            if sorted {
                // A small triangle: pointing up for ascending, down for
                // descending; left of a number's heading, right of the
                // name's.
                let cx = if right { r[0] + 4 } else { r[2] - 4 };
                let cy = (hr[1] + hr[3]) / 2;
                let pts = if self.sort.descending { [[cx - 4, cy - 2], [cx + 5, cy - 2], [cx, cy + 3]] } else { [[cx - 4, cy + 3], [cx + 5, cy + 3], [cx, cy - 2]] };
                d.polygon(&pts, TEXT_DIM);
            }
        }
        d.font(old);
    }

    /// A graph in `r`: its title and value above, the last minute's
    /// percentages below (newest on the right), a line over a tint.
    fn graph(&self, d: Dc, r: [i32; 4], title: &str, value: &str, history: &[u32], colour: u32) {
        let t = [r[0], r[1], r[2], r[1] + layout::GRAPH_TITLE];
        d.text(title, [t[0] + 2, t[1], t[2], t[3]], TEXT, DT_LEFT);
        d.font(gdi::gui_font());
        d.text(value, [t[0], t[1], t[2] - 2, t[3]], TEXT_DIM, DT_RIGHT);
        d.font(self.bold);
        let p = [r[0], t[3], r[2], r[3]];
        d.fill(p, WINDOW);
        let (pw, ph) = (p[2] - p[0] - 2, p[3] - p[1] - 2);
        for k in 1..4 {
            d.hline(p[0] + 1, p[2] - 1, p[1] + 1 + ph * k / 4, GRID);
        }
        for k in 1..6 {
            let x = p[0] + 1 + pw * k / 6;
            d.fill([x, p[1] + 1, x + 1, p[3] - 1], GRID);
        }
        if history.len() >= 2 {
            let step = |i: usize| p[0] + 1 + pw * (HISTORY - history.len() + i) as i32 / (HISTORY as i32 - 1);
            let y = |v: u32| p[3] - 1 - (ph * v.min(100) as i32 / 100);
            let line: Vec<[i32; 2]> = history.iter().enumerate().map(|(i, &v)| [step(i), y(v)]).collect();
            let mut area = line.clone();
            area.push([step(history.len() - 1), p[3] - 1]);
            area.push([step(0), p[3] - 1]);
            d.polygon(&area, mix(WINDOW, colour, 48));
            d.polyline(&line, colour, 2);
        }
        d.frame(p, LINE);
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
            format!("{}", p.threads),
        ];
        // The columns line up with the headings: the list's outer width,
        // less its border on the left.
        let l = self.layout();
        let outer = l.list[2] - l.list[0];
        let (inner, _) = app::client_size(self.list);
        let bar = if self.scrolls() { layout::SCROLL } else { 0 };
        let border = ((outer - inner - bar) / 2).max(0);
        for (i, (x0, x1)) in Layout::columns(outer).into_iter().enumerate() {
            let cr = [r[0] + x0 - border + 6, r[1], r[0] + x1 - border - 6, r[3]];
            d.text(&cells[i], cr, colour, if COLUMNS[i].2 { DT_RIGHT } else { DT_LEFT });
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

    /// A click in the headings: sorts by that column (again: the other
    /// way).
    fn header_click(&mut self, x: i32, y: i32) {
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
                let graphs = [l.cpu_graph[0], l.cpu_graph[1], l.memory_graph[2], l.memory_graph[3]];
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
                _ => {}
            },
            WM_CHARTOITEM => return Some(self.find(loword(wp))),
            WM_LBUTTONDOWN => self.header_click(lp as i16 as i32, (lp >> 16) as i16 as i32),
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
