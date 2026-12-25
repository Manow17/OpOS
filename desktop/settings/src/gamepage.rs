//! The Game Mode page: the switch, and the programs the user has decided on.
//!
//! The kernel reads both from the registry (`kernel/src/gui/gamemode.rs`):
//! the switch where Windows keeps it, the programs under a key of OpOS's, by
//! their paths. Any program can change them, so the page reads them again
//! once a second. A program is added from those that have a window: a game
//! is behind Settings then, so it is no use to ask which one is played.

use crate::soundpage::{CB_RESETCONTENT, add, checked, enable, set_check};
use crate::{ERROR, TEXT, TEXT_DIM, WINDOW, layout};
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use opos_winabi::user as ua;
use opos_winapp::app;
use opos_winapp::dlg::{CB_GETCURSEL, CB_SETCURSEL, CBS_DROPDOWNLIST, CBS_HASSTRINGS};
use opos_winapp::gdi::{self, Dc};
use opos_winapp::listview::{self, Column};
use opos_winapp::reg::{HKEY_CURRENT_USER, Key};
use opos_winapp::say;
use opos_winapp::sys::*;

const SWITCH_KEY: &str = "Software\\Microsoft\\GameBar";
const SWITCH_VALUE: &str = "AutoGameModeEnabled";
/// Each value's name is a program's path; 0: never a game, else always.
const PROGRAMS_KEY: &str = "Software\\OpOS\\GameMode\\Programs";

const ID_SWITCH: usize = 470;
pub const ID_LIST: usize = 471;
const ID_TURN: usize = 472;
const ID_REMOVE: usize = 473;
const ID_OPEN: usize = 474;
const ID_ADD: usize = 475;

const CB_GETDROPPEDSTATE: u32 = 0x0157;
const KEY_SET_VALUE: u32 = 0x2;
const KEY_QUERY_VALUE: u32 = 0x1;
const REG_DWORD: u32 = 4;
const ERROR_MORE_DATA: u32 = 234;
const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
const GW_OWNER: u32 = 4;
const GWL_EXSTYLE: i32 = -20;
const WS_EX_TOOLWINDOW: isize = 0x80;
/// Longest name of a value, and longest path, with the zero after it.
const LONGEST: usize = 16_384;

/// The desktop's own programs, which are never games.
const DESKTOP: [&str; 2] = ["opshell.exe", "opcomp.exe"];

const COLUMNS: [Column; 3] = [
    Column { title: "Program", width: 170, right: false },
    Column { title: "Folder", width: 0, right: false },
    Column { title: "Game Mode", width: 96, right: false },
];

#[link(name = "advapi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn RegEnumValueW(key: usize, index: u32, name: *mut u16, count: *mut u32, reserved: usize, kind: *mut u32, data: *mut u8, size: *mut u32) -> u32;
    fn RegDeleteValueW(key: usize, name: *const u16) -> u32;
}

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn EnumWindows(f: unsafe extern "system" fn(usize, isize) -> i32, lp: isize) -> i32;
    fn GetWindowThreadProcessId(h: usize, pid: *mut u32) -> u32;
    fn GetWindowLongPtrW(h: usize, index: i32) -> isize;
    fn GetWindow(h: usize, cmd: u32) -> usize;
    fn IsWindowVisible(h: usize) -> i32;
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn QueryFullProcessImageNameW(process: usize, flags: u32, out: *mut u16, size: *mut u32) -> i32;
}

/// A program the user has decided on.
#[derive(Clone, PartialEq, Eq)]
struct Program {
    path: String,
    always: bool,
}

pub struct GamePage {
    main: usize,
    /// All of its controls, to show and hide.
    pub controls: Vec<usize>,
    switch: usize,
    pub list: usize,
    turn: usize,
    remove: usize,
    open: usize,
    add: usize,
    programs: Vec<Program>,
    /// The path of the chosen one.
    chosen: Option<String>,
    /// The paths in the drop-down list.
    offered: Vec<String>,
    /// What could not be done.
    message: String,
}

impl GamePage {
    /// Makes the page's controls in window `main`.
    pub fn new(main: usize) -> GamePage {
        let button = |text: &str, id: usize, r: [i32; 4]| app::control(main, "BUTTON", text, BS_PUSHBUTTON | WS_TABSTOP | WS_GROUP, 0, id, r);
        let switch = app::control(main, "BUTTON", "Use Game Mode", BS_AUTOCHECKBOX | WS_TABSTOP | WS_GROUP, 0, ID_SWITCH, layout::GAME_SWITCH);
        let style = LBS_OWNERDRAWFIXED | LBS_NOTIFY | LBS_NOINTEGRALHEIGHT | LBS_WANTKEYBOARDINPUT | WS_VSCROLL | WS_TABSTOP | WS_GROUP;
        let list = app::control(main, "LISTBOX", "", style, WS_EX_CLIENTEDGE, ID_LIST, layout::GAME_LIST);
        let (turn, remove) = (button("Set to Never", ID_TURN, layout::GAME_TURN), button("Remove", ID_REMOVE, layout::GAME_REMOVE));
        let [x0, y0, x1, _] = layout::GAME_OPEN;
        let room = [x0, y0, x1, y0 + layout::GAME_OPEN_DROPPED];
        let open = app::control(main, "COMBOBOX", "", CBS_DROPDOWNLIST | CBS_HASSTRINGS | WS_VSCROLL | WS_TABSTOP | WS_GROUP, 0, ID_OPEN, room);
        let add = button("Add", ID_ADD, layout::GAME_ADD);
        for h in [turn, remove, open, add] {
            enable(h, false);
        }
        let controls = vec![switch, list, turn, remove, open, add];
        GamePage { main, controls, switch, list, turn, remove, open, add, programs: Vec::new(), chosen: None, offered: Vec::new(), message: String::new() }
    }

    /// The page shows from now on.
    pub fn show(&mut self) {
        self.message.clear();
        self.refresh();
        // SAFETY: a plain call.
        unsafe { SetFocus(self.switch) };
    }

    /// Shows the registry and the open programs as they are now.
    pub fn refresh(&mut self) {
        set_check(self.switch, switched_on());
        let programs = decided();
        if programs != self.programs {
            self.programs = programs;
            self.show_programs();
        }
        self.offer();
    }

    /// Where the chosen program is in the list.
    fn at(&self) -> Option<usize> {
        let chosen = self.chosen.as_ref()?;
        self.programs.iter().position(|p| same(&p.path, chosen))
    }

    /// The list: as many items as programs, the choice on the chosen one.
    fn show_programs(&mut self) {
        let at = self.at();
        listview::set_count(self.list, self.programs.len());
        // SAFETY: plain calls on our own list box.
        unsafe {
            SendMessageW(self.list, LB_SETCURSEL, at.unwrap_or(usize::MAX), 0);
            InvalidateRect(self.list, core::ptr::null(), 0);
        }
        self.show_buttons();
    }

    /// The buttons under the list, for the chosen program.
    fn show_buttons(&self) {
        let chosen = self.at().map(|i| &self.programs[i]);
        app::set_text(self.turn, if chosen.is_some_and(|p| !p.always) { "Set to Always" } else { "Set to Never" });
        enable(self.turn, chosen.is_some());
        enable(self.remove, chosen.is_some());
    }

    /// The drop-down list: the open programs that are not decided on. It is
    /// left alone while it is open.
    fn offer(&mut self) {
        // SAFETY: a plain message to our own list.
        if unsafe { SendMessageW(self.open, CB_GETDROPPEDSTATE, 0, 0) } != 0 {
            return;
        }
        let mut offered = open_programs();
        offered.retain(|o| !self.programs.iter().any(|p| same(&p.path, o)));
        if offered == self.offered {
            return;
        }
        let before = self.to_add().cloned();
        // SAFETY: as above.
        unsafe { SendMessageW(self.open, CB_RESETCONTENT, 0, 0) };
        for path in &offered {
            let (folder, name) = split(path);
            add(self.open, &format!("{name} ({folder})"));
        }
        let i = offered.iter().position(|o| Some(o) == before.as_ref()).unwrap_or(0);
        // SAFETY: as above.
        unsafe { SendMessageW(self.open, CB_SETCURSEL, i, 0) };
        enable(self.open, !offered.is_empty());
        enable(self.add, !offered.is_empty());
        self.offered = offered;
    }

    /// The program the drop-down list shows.
    fn to_add(&self) -> Option<&String> {
        // SAFETY: a plain message to our own list.
        let i = unsafe { SendMessageW(self.open, CB_GETCURSEL, 0, 0) };
        self.offered.get(usize::try_from(i).ok()?)
    }

    /// WM_COMMAND `code` from control `id`; false: not one of the page's.
    pub fn command(&mut self, id: usize, code: u32) -> bool {
        match (id, code) {
            (ID_SWITCH, _) => {
                let on = checked(self.switch);
                let kept = Key::create(HKEY_CURRENT_USER, SWITCH_KEY).is_some_and(|k| k.set_dword(SWITCH_VALUE, u32::from(on)));
                self.done(kept, &format!("game mode {}", if on { "on" } else { "off" }));
            }
            (ID_LIST, LBN_SELCHANGE) => {
                // SAFETY: a plain message to our own list box.
                let i = unsafe { SendMessageW(self.list, LB_GETCURSEL, 0, 0) };
                self.chosen = usize::try_from(i).ok().and_then(|i| self.programs.get(i)).map(|p| p.path.clone());
                self.show_buttons();
            }
            (ID_LIST, LBN_DBLCLK) | (ID_TURN, _) => self.turn_chosen(),
            (ID_REMOVE, _) => self.remove_chosen(),
            (ID_ADD, _) => {
                if let Some(path) = self.to_add().cloned() {
                    self.chosen = Some(path.clone());
                    self.decide(&path, true);
                    // The keys go on with it: Space turns it.
                    // SAFETY: a plain call.
                    unsafe { SetFocus(self.list) };
                }
            }
            (ID_LIST | ID_OPEN, _) => {}
            _ => return false,
        }
        true
    }

    /// WM_VKEYTOITEM: key `vk` in the list; true: it was one of the page's.
    pub fn key(&mut self, vk: u32) -> bool {
        match vk {
            VK_SPACE => self.turn_chosen(),
            VK_DELETE => self.remove_chosen(),
            _ => return false,
        }
        true
    }

    fn turn_chosen(&mut self) {
        if let Some(p) = self.at().map(|i| self.programs[i].clone()) {
            self.decide(&p.path, !p.always);
        }
    }

    /// `path` is always a game from now on, or never.
    fn decide(&mut self, path: &str, always: bool) {
        let kept = Key::create(HKEY_CURRENT_USER, PROGRAMS_KEY).is_some_and(|k| k.set_dword(path, u32::from(always)));
        self.done(kept, &format!("game mode for {path}: {}", word(always)));
    }

    /// Takes the chosen program off the list; the next one is chosen.
    fn remove_chosen(&mut self) {
        let Some(i) = self.at() else { return };
        let path = self.programs[i].path.clone();
        let removed = forget(&path);
        if removed {
            let next = self.programs.get(i + 1).or_else(|| self.programs.get(i.checked_sub(1)?));
            self.chosen = next.map(|p| p.path.clone());
        }
        self.done(removed, &format!("game mode for {path}: as found"));
        // (The button may be of no use now, and would keep the keys.)
        // SAFETY: a plain call.
        unsafe { SetFocus(self.list) };
    }

    /// `what` was written to the registry, or could not be: shows how it is.
    fn done(&mut self, kept: bool, what: &str) {
        say!("settings: {}{what}", if kept { "" } else { "cannot save " });
        self.message = String::from(if kept { "" } else { "The choice could not be saved." });
        self.refresh();
        // SAFETY: a plain call.
        unsafe { InvalidateRect(self.main, &layout::GAME_MESSAGE, 0) };
    }

    /// WM_DRAWITEM for a row of the list.
    pub fn draw_row(&self, di: &DrawItem) {
        let (d, r) = (Dc(di.hdc), di.rect);
        let Some(p) = self.programs.get(di.item as usize) else {
            d.fill(r, WINDOW);
            return;
        };
        let accent = ua::accent_of(desktop_settings());
        let selected = di.state & ODS_SELECTED != 0;
        d.fill(r, if selected { accent } else { WINDOW });
        let old = d.font(gdi::gui_font());
        let (folder, name) = split(&p.path);
        let [x0, y0, x1, y1] = layout::GAME_LIST;
        let scrolls = self.programs.len() as i32 * layout::GAME_ROW > y1 - y0 - 4;
        let border = listview::border(self.list, x1 - x0, scrolls);
        listview::cells(d, r, &COLUMNS, &listview::edges(&COLUMNS, x1 - x0), border, &[name, folder, word(p.always)], if selected { WINDOW } else { TEXT }, 0);
        if di.state & ODS_FOCUS != 0 && !selected {
            d.frame(r, accent);
        }
        d.font(old);
    }

    /// Draws the page, its titles in font `bold`.
    pub fn paint(&self, d: Dc, bold: usize) {
        let ((w, h), m) = (layout::CLIENT, layout::MARGIN);
        d.fill([0, 0, w, h], WINDOW);
        let old = d.font(bold);
        for (y, text) in [(layout::GAME_TITLE, "Game Mode"), (layout::GAME_PROGRAMS_TITLE, "Programs")] {
            d.text(text, [m, y, w - m, y + layout::TITLE_HEIGHT], TEXT, DT_LEFT);
        }
        d.font(gdi::gui_font());
        d.text("While a game fills the screen it goes first, and other programs get less. Nothing is stopped.", layout::GAME_TEXT, TEXT_DIM, DT_LEFT);
        d.text("Always: a game in a window, too. Never: no game, even on the whole screen.", layout::GAME_HINT, TEXT_DIM, DT_LEFT);
        // (No column is sorted by: the programs are in their names' order.)
        listview::headings(d, layout::GAME_HEADER, &COLUMNS, &listview::edges(&COLUMNS, layout::GAME_HEADER[2] - layout::GAME_HEADER[0]), (COLUMNS.len(), false));
        let r = layout::GAME_OPEN;
        d.text("Open programs", [m, r[1], r[0] - 8, r[3]], TEXT, DT_LEFT);
        d.text(&self.message, layout::GAME_MESSAGE, ERROR, DT_LEFT);
        d.font(old);
    }
}

/// Whether Game Mode is on (it is if nothing was chosen).
pub fn switched_on() -> bool {
    Key::open(HKEY_CURRENT_USER, SWITCH_KEY).and_then(|k| k.dword(SWITCH_VALUE)) != Some(0)
}

fn word(always: bool) -> &'static str {
    if always { "Always" } else { "Never" }
}

/// The registry's names, and paths, are the same in either case.
fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// A path's folder and file name.
fn split(path: &str) -> (&str, &str) {
    path.rsplit_once('\\').unwrap_or(("", path))
}

/// What paths are sorted by: the file's name, then all of it.
fn order(path: &str) -> (String, String) {
    (split(path).1.to_lowercase(), path.to_lowercase())
}

/// Opens the programs' key, if there is one, and closes it after `f`.
fn with_programs<R>(access: u32, f: impl FnOnce(usize) -> R) -> Option<R> {
    let path = wide(PROGRAMS_KEY);
    let mut key = 0;
    // SAFETY: a terminated path and an out handle.
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, path.as_ptr(), 0, access, &mut key) } != 0 {
        return None;
    }
    let r = f(key);
    // SAFETY: the handle just opened.
    unsafe { RegCloseKey(key) };
    Some(r)
}

/// The programs decided on, in their names' order.
fn decided() -> Vec<Program> {
    let mut programs = with_programs(KEY_QUERY_VALUE, |key| {
        let mut name = vec![0u16; LONGEST];
        let mut found = Vec::new();
        for i in 0.. {
            let (mut count, mut kind, mut value, mut size) = (name.len() as u32, 0, 0u32, 4);
            // SAFETY: a buffer of `count` characters, 4 bytes for the value.
            match unsafe { RegEnumValueW(key, i, name.as_mut_ptr(), &mut count, 0, &mut kind, (&raw mut value).cast(), &mut size) } {
                0 if kind == REG_DWORD => found.push(Program { path: String::from_utf16_lossy(&name[..count as usize]), always: value != 0 }),
                // Something else that somebody put there.
                0 | ERROR_MORE_DATA => {}
                _ => break,
            }
        }
        found
    })
    .unwrap_or_default();
    programs.sort_by_cached_key(|p| order(&p.path));
    programs
}

/// Deletes the decision on `path`; whether it is gone.
fn forget(path: &str) -> bool {
    let name = wide(path);
    // SAFETY: an open key and a terminated name.
    with_programs(KEY_SET_VALUE, |key| unsafe { RegDeleteValueW(key, name.as_ptr()) } == 0).unwrap_or(false)
}

/// The paths of the programs that have a window on the desktop, but for the
/// desktop itself and Settings, in their names' order.
fn open_programs() -> Vec<String> {
    let mut processes: Vec<u32> = Vec::new();
    // SAFETY: the vector outlives the call, which alone uses it.
    unsafe { EnumWindows(note_process, &raw mut processes as isize) };
    // SAFETY: a plain call.
    let own = unsafe { GetCurrentProcessId() };
    let mut paths: Vec<String> = processes.into_iter().filter(|&p| p != own).filter_map(path_of).collect();
    paths.retain(|p| !DESKTOP.iter().any(|d| split(p).1.eq_ignore_ascii_case(d)));
    paths.sort_by_cached_key(|p| order(p));
    paths.dedup_by(|a, b| same(a, b));
    paths
}

/// EnumWindows: notes the process of a window that the dock would show.
unsafe extern "system" fn note_process(h: usize, processes: isize) -> i32 {
    // SAFETY: the vector of `open_programs`; plain calls.
    unsafe {
        if IsWindowVisible(h) != 0 && GetWindow(h, GW_OWNER) == 0 && GetWindowLongPtrW(h, GWL_EXSTYLE) & WS_EX_TOOLWINDOW == 0 {
            let mut pid = 0;
            GetWindowThreadProcessId(h, &mut pid);
            let processes = &mut *(processes as *mut Vec<u32>);
            if pid != 0 && !processes.contains(&pid) {
                processes.push(pid);
            }
        }
    }
    1
}

/// The path of the program process `pid` runs, as the kernel looks it up.
fn path_of(pid: u32) -> Option<String> {
    let mut path = vec![0u16; LONGEST];
    let mut size = path.len() as u32;
    // SAFETY: a buffer of `size` characters; our own handle.
    let known = unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process == 0 {
            return None;
        }
        let known = QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut size) != 0;
        CloseHandle(process);
        known
    };
    known.then(|| String::from_utf16_lossy(&path[..size as usize]))
}
