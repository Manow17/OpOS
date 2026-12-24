//! The Task Manager and Settings scenes (after the Terminal's).
//!
//! The harness puts `tmtest.exe` (desktop/tests/programs/tmtest.c, which
//! only waits) on the test disk; the scene is given its path. Then:
//!
//! * the shell starts and the scene starts tmtest; the Win key opens the
//!   launcher, "task" and Enter start Task Manager; "tm" typed into its
//!   list selects tmtest.exe's row (`taskmgr`);
//! * Delete asks first, in a message box captioned "End task"
//!   (`taskmgr-confirm`); Y answers Yes: tmtest must exit with Task
//!   Manager's exit code, 1, and its row go (`taskmgr-ended`);
//!   Ctrl+Tab turns to the page of the GPU (`taskmgr-gpu`); Alt+F4 closes
//!   Task Manager;
//! * the launcher starts Settings; a click on the second wallpaper
//!   changes the shell's wallpaper behind it (`settings-wallpaper`); a
//!   click on the fifth accent (Rose) gives the kernel the new accent,
//!   and Settings' own controls and the dock's bar take it
//!   (`settings-accent`); a click on the animations box turns them off;
//! * Settings closes, the shell ends, the kernel's settings are cleared,
//!   and a new shell starts: it must find the choices in the registry,
//!   draw the wallpaper and give the kernel the accent and no animations
//!   again; the launcher, opened and given "settings", shows the accent
//!   (`settings-restarted`);
//! * Settings again: a click on Light puts programs and the shell in the
//!   light mode at once, while Settings and the shell run: Settings'
//!   frame, the dock (`settings-light`; the shell scene checks that a new
//!   shell finds the mode in the registry); its Network button shows the
//!   network page: the adapter's state on the test network
//!   (`settings-network`); Manual, an address and a gateway typed, Apply:
//!   the adapter has the static address at once (`settings-network-static`);
//!   Automatic (DHCP) and Apply give it DHCP again, and Back the first
//!   page; then Restore defaults puts everything back (the kernel has the
//!   default settings again, dark); it closes and the shell ends.
//!
//! What changes from run to run or with every build is blanked in the
//! screenshots (`mask=`): Task Manager's graphs and the list's numbers,
//! Settings' memory (less by what the system itself takes), version and up
//! time.

use crate::display::Display;
use crate::pointer::Pointer;
use crate::scenes::shot_masked;
use crate::themescene::{MAX_FRAMES, Run};
use crate::windows::Windows;
use crate::{say, sys};
use alloc::format;
use opos_gfx::{Rect, Scene};
use opos_winabi::theme as t;
use opos_winabi::user as ua;

#[path = "../../taskmgr/src/layout.rs"]
#[allow(dead_code)]
mod tm;
#[path = "../../settings/src/layout.rs"]
#[allow(dead_code)]
mod st;

const TASK_MANAGER: &str = "Task Manager";
/// The caption of Task Manager's question before it ends a process.
const END_TASK: &str = "End task";
/// How far inside a message box's client area the masks stop: its
/// caption is glass (a blur of what is under it, here the list's
/// numbers), and its rim and corners blend with what is under them.
pub(crate) const BOX_INSET: i32 = 8;
const SETTINGS: &str = "Settings";
/// The accent the scene chooses (the fifth, Rose).
const ROSE: usize = 4;

impl Run<'_> {
    /// Opens the launcher, types `what` and Enter; frames until a window
    /// titled `title` shows, then until the scene is quiet.
    pub(crate) fn launch(&mut self, what: &str, title: &str) -> bool {
        self.find(what) && self.start(title)
    }

    /// Opens the launcher with the Win key and types `what` into it.
    pub(crate) fn find(&mut self, what: &str) -> bool {
        self.keys("key:meta_l", 2);
        if !self.until("the launcher did not open", |s| s.win.shown("Launcher")) {
            return false;
        }
        self.settle();
        self.keys(&format!("type:{what}"), 2 * what.len() as u64);
        let want = format!("Launcher - {what}");
        let ok = self.until("the launcher did not take what was typed", |s| s.win.title_of("Launcher").as_deref() == Some(want.as_str()));
        self.settle();
        ok
    }

    /// Enter in the launcher: frames until window `title` shows.
    pub(crate) fn start(&mut self, title: &str) -> bool {
        self.keys("key:ret", 2);
        let ok = self.until(&format!("{title} did not open"), |s| s.win.shown(title));
        self.settle();
        ok
    }

    /// Clicks the middle of `r` in window `title`'s client area.
    pub(crate) fn click_in(&mut self, title: &str, r: [i32; 4]) {
        let Some(c) = self.win.client_of(title) else {
            self.fail(&format!("{title} has no window to click"));
            return;
        };
        self.move_to(c[0] + (r[0] + r[2]) / 2, c[1] + (r[1] + r[3]) / 2);
        self.button(true);
        self.button(false);
    }

    /// Frames until the kernel's desktop settings are `want`, then until
    /// the scene is quiet.
    fn settings_become(&mut self, what: &str, want: u32) {
        self.until(what, |s| s.win.desktop() == want);
        self.settle();
    }

    /// Alt+F4 to window `title`; frames until it has gone.
    pub(crate) fn close(&mut self, title: &str) {
        self.keys("key:alt:down key:f4 key:alt:up", 4);
        self.until(&format!("{title} did not close"), |s| s.win.style_of(title).is_none());
        self.settle();
    }

    /// Ends the shell `shell` (`opshell exit`): frames until it has
    /// exited and its windows have gone.
    pub(crate) fn end_shell(&mut self, shell: usize) {
        let exit = sys::spawn("opshell exit");
        let mut code = None;
        for _ in 0..MAX_FRAMES {
            self.frame();
            code = sys::exit_code(shell);
            if code.is_some() && self.win.count() == 0 && !self.win.animating() {
                break;
            }
        }
        if exit != 0 {
            sys::close(exit);
        }
        sys::close(shell);
        match code {
            Some(0) => {}
            Some(c) => self.fail(&format!("opshell exited with {c:#x}")),
            None => self.fail("the shell did not end"),
        }
        if self.win.count() != 0 {
            self.fail("windows are left after the shell ended");
        }
    }

    /// Starts the shell; frames until its dock shows and the scene is
    /// quiet. The process handle, or 0.
    pub(crate) fn start_shell(&mut self) -> usize {
        let shell = sys::spawn("opshell");
        if shell == 0 {
            self.fail("cannot start opshell");
            return 0;
        }
        self.until("the shell did not show its dock", |s| s.win.shown("Dock") || sys::exit_code(shell).is_some());
        self.settle();
        shell
    }

    /// The rectangles of Task Manager's window that change from run to
    /// run, on the screen: the graphs, and the list's numbers.
    fn task_manager_masks(&self) -> alloc::vec::Vec<[i32; 4]> {
        let Some(c) = self.win.client_of(TASK_MANAGER) else { return alloc::vec::Vec::new() };
        let l = tm::Layout::of(c[2] - c[0], c[3] - c[1]);
        let at = |r: [i32; 4]| [c[0] + r[0], c[1] + r[1], c[0] + r[2], c[1] + r[3]];
        let cols = tm::Layout::columns(l.list[2] - l.list[0]);
        let numbers = [l.list[0] + cols[tm::PID].0, l.list[1] + 1, l.list[2] - 1, l.list[3] - 1];
        alloc::vec![at(l.cpu_graph), at(l.memory_graph), at(numbers)]
    }

    /// The memory's graph on a GPU's page.
    fn task_manager_gpu_masks(&self) -> alloc::vec::Vec<[i32; 4]> {
        let Some(c) = self.win.client_of(TASK_MANAGER) else { return alloc::vec::Vec::new() };
        let [first, .., last] = tm::Layout::of(c[2] - c[0], c[3] - c[1]).gpu_graphs;
        alloc::vec![[c[0] + first[0], c[1] + first[1], c[0] + last[2], c[1] + last[3]]]
    }

    /// [`task_manager_masks`](Self::task_manager_masks) and window
    /// `title` over them (its glass caption blurs what is under it), less
    /// the inside of that window's client area.
    fn task_manager_masks_under(&self, title: &str) -> alloc::vec::Vec<[i32; 4]> {
        let mut masks = self.task_manager_masks();
        let (Some(v), Some(c)) = (self.win.visible_of(title), self.win.client_of(title)) else { return masks };
        masks.push([v.x0, v.y0, v.x1, v.y1]);
        let hole = [c[0] + BOX_INSET, c[1] + BOX_INSET, c[2] - BOX_INSET, c[3] - BOX_INSET];
        masks.iter().flat_map(|m| minus(*m, hole)).collect()
    }

    /// Settings' memory, version and up time, on the screen.
    fn settings_masks(&self) -> alloc::vec::Vec<[i32; 4]> {
        let Some(c) = self.win.client_of(SETTINGS) else { return alloc::vec::Vec::new() };
        let y = st::SYSTEM_TITLE + st::TITLE_HEIGHT + st::LINE;
        let r = [st::VALUE_X, y, st::VALUE_X + 200, y + 3 * st::LINE];
        alloc::vec![[c[0] + r[0], c[1] + r[1], c[0] + r[2], c[1] + r[3]]]
    }
}

/// What of rectangle `m` is outside rectangle `hole` (at most four
/// rectangles).
pub(crate) fn minus(m: [i32; 4], hole: [i32; 4]) -> alloc::vec::Vec<[i32; 4]> {
    if hole[0] >= m[2] || hole[2] <= m[0] || hole[1] >= m[3] || hole[3] <= m[1] {
        return alloc::vec![m];
    }
    let (top, bottom) = (hole[1].max(m[1]), hole[3].min(m[3]));
    let parts = [
        [m[0], m[1], m[2], top],
        [m[0], bottom, m[2], m[3]],
        [m[0], top, hole[0].max(m[0]), bottom],
        [hole[2].min(m[2]), top, m[2], bottom],
    ];
    parts.into_iter().filter(|r| r[0] < r[2] && r[1] < r[3]).collect()
}

pub fn apps_scene(d: &mut Display, program: &str) -> u32 {
    let (w, h) = (d.width() as i32, d.height() as i32);
    let mut s = Scene::new(w as u32, h as u32, t::DESKTOP);
    let win = Windows::new(d.handle, Rect::new(0, 0, w, h));
    let (_, c) = d.read_cursor(0, Some(0));
    let p = Pointer::new(&mut s, c.x, c.y);
    let mut r = Run { d, s, win, p, c, failures: 0, name: "apps" };
    r.win.pointer(&mut r.s, c.x, c.y, c.buttons != 0);
    say!("opcomp: apps scene: tmtest is {program}");
    r.move_to(1200, 40);
    let shell = r.start_shell();
    if shell == 0 {
        return r.failures;
    }
    if r.win.desktop() != 0 {
        r.fail("the desktop's settings are not the defaults at the start");
    }

    // Task Manager: tmtest in its list, selected by typing, ended.
    let tmtest = sys::spawn(program);
    if tmtest == 0 {
        r.fail("cannot start tmtest");
        return r.failures;
    }
    r.launch("task", TASK_MANAGER);
    r.keys("type:tm", 4);
    r.settle();
    let masks = r.task_manager_masks();
    shot_masked("taskmgr", &masks);
    if sys::exit_code(tmtest).is_some() {
        r.fail("tmtest ended before Task Manager ended it");
    }
    // Delete asks first; Y answers Yes.
    r.keys("key:delete", 2);
    if r.until("Task Manager did not ask before ending tmtest", |s| s.win.shown(END_TASK)) {
        r.settle();
        if sys::exit_code(tmtest).is_some() {
            r.fail("tmtest ended before End task was answered");
        }
        let masks = r.task_manager_masks_under(END_TASK);
        shot_masked("taskmgr-confirm", &masks);
        r.keys("type:y", 2);
        r.until("the End task box did not close", |s| !s.win.shown(END_TASK));
    }
    r.until("Task Manager did not end tmtest", |_| sys::exit_code(tmtest).is_some());
    match sys::exit_code(tmtest) {
        Some(1) | None => {}
        Some(c) => r.fail(&format!("tmtest exited with {c:#x}, not Task Manager's 1")),
    }
    sys::close(tmtest);
    r.settle();
    let masks = r.task_manager_masks();
    shot_masked("taskmgr-ended", &masks);
    // The first GPU's page: the software one's, as the machine has no other.
    r.keys("key:ctrl:down key:tab key:ctrl:up", 4);
    r.settle();
    let masks = r.task_manager_gpu_masks();
    shot_masked("taskmgr-gpu", &masks);
    r.close(TASK_MANAGER);

    // Settings: a wallpaper, an accent, no animations; applied at once.
    r.launch("settings", SETTINGS);
    let before = r.win.updates_of("Desktop").unwrap_or(0);
    r.click_in(SETTINGS, st::wallpaper(1));
    r.until("the shell did not draw the new wallpaper", |s| s.win.updates_of("Desktop").unwrap_or(0) > before);
    r.settle();
    let masks = r.settings_masks();
    shot_masked("settings-wallpaper", &masks);
    let rose = t::ACCENTS[ROSE].1;
    r.click_in(SETTINGS, st::accent(ROSE));
    r.settings_become("the kernel did not get the new accent", rose);
    let masks = r.settings_masks();
    shot_masked("settings-accent", &masks);
    r.click_in(SETTINGS, st::ANIMATIONS);
    r.settings_become("the kernel did not get the animations turned off", rose | ua::DS_NO_ANIMATIONS);
    r.close(SETTINGS);

    // The desktop again: the new shell takes the choices from the
    // registry.
    r.end_shell(shell);
    if !sys::set_desktop_settings(0) {
        r.fail("cannot clear the desktop's settings");
    }
    r.frame();
    let shell = r.start_shell();
    if shell == 0 {
        return r.failures;
    }
    r.settings_become("the new shell did not give the kernel the settings kept in the registry", rose | ua::DS_NO_ANIMATIONS);
    // The launcher shows the accent kept (its selection and caret).
    r.find("settings");
    shot_masked("settings-restarted", &[]);

    // The light mode, chosen while Settings and the shell run (no other
    // window opens for it: each overlapped window opened moves the next
    // one's default place, and the later scenes' windows must stay where
    // they were).
    r.start(SETTINGS);
    r.click_in(SETTINGS, st::MODE_LIGHT);
    r.settings_become("the kernel did not get the light mode", rose | ua::DS_NO_ANIMATIONS | ua::DS_LIGHT_APPS | ua::DS_LIGHT_SYSTEM);
    let masks = r.settings_masks();
    shot_masked("settings-light", &masks);

    // The network page: the state, then a static address and DHCP again.
    r.click_in(SETTINGS, st::NETWORK);
    r.settle();
    shot_masked("settings-network", &[]);
    r.click_in(SETTINGS, st::NET_MANUAL);
    r.click_in(SETTINGS, st::net_field(0));
    r.keys("key:end key:shift:down key:home key:shift:up", 4);
    r.type_text("10.0.2.77", false);
    r.click_in(SETTINGS, st::net_field(2));
    r.type_text("10.0.2.2", false);
    r.click_in(SETTINGS, st::NET_APPLY);
    // The address is probed for 3 s (RFC 5227's three probes) before it
    // is used, and its gateway with it; the page reads the state each
    // second.
    r.wait_ms(4500);
    r.settle();
    shot_masked("settings-network-static", &[]);
    r.click_in(SETTINGS, st::NET_AUTO);
    r.click_in(SETTINGS, st::NET_APPLY);
    r.settle();
    r.click_in(SETTINGS, st::NET_BACK);
    r.settle();

    // Everything back as it was.
    r.click_in(SETTINGS, st::RESTORE);
    r.settings_become("Restore defaults did not give the kernel the default settings", 0);
    r.close(SETTINGS);
    r.end_shell(shell);
    r.win.clear(&mut r.s);
    r.failures
}
