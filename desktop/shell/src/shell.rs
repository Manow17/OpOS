//! The desktop shell's windows and what they do.
//!
//! Every part of the shell is an ordinary Win32 window of this process
//! (all of them WS_POPUP and WS_EX_TOOLWINDOW, so no shell hook or dock
//! lists them), which asks the compositor to show it its own way
//! (NtUserShell SH_SET_COMPOSE):
//!
//! * the wallpaper ("Desktop", class `OpShell`, the one FindWindow finds):
//!   the whole screen, kept at the bottom of the z-order, never
//!   activated. It is also the shell's main window: hot keys, the shell
//!   hook, WM_COPYDATA and WM_SETTINGCHANGE come to it;
//! * the dock: topmost, never activated, glass with rounded corners,
//!   rising from the bottom edge when it first appears. It holds the
//!   launcher's button, the pinned programs, the programs that run (each
//!   with a dot under it; the active one's is a longer accent bar), the
//!   speaker (its waves show the volume, the wheel over it turns it) and
//!   the notifications' bell. A click starts a program that does not run,
//!   activates or restores its window, or minimizes it if it is the
//!   foreground window. It tells the compositor where each window's icon
//!   is, so a window minimizes into its icon and is restored out of it
//!   (SH_SET_MIN_RECT). The work area is the screen less the dock's room
//!   (SPI_SETWORKAREA), so maximized and snapped windows leave it free.
//!   While a window in front covers the whole screen (the shell hook's
//!   `HSHELL_OPOS_FULLSCREEN`) the dock is away;
//! * the launcher: topmost glass above the dock, opened by the Win key
//!   alone or the dock's button. Typing filters the programs
//!   (`programs.rs`); Up and Down choose, Enter or a click starts one; Esc
//!   gives the foreground back to the window that had it; it closes when
//!   it loses the foreground;
//! * toasts: topmost, never activated, sliding in at the top right for
//!   four seconds (or until clicked); a program raises one by sending
//!   WM_COPYDATA to the shell (`opshell notify TITLE BODY` does);
//! * the notifications panel: the toasts so far, newest first, opened by
//!   the bell or Win+N;
//! * the volume panel (`volume.rs`): the system's volume, the output and a
//!   volume for each program that plays (`sound.rs`), opened by the
//!   speaker or Ctrl+Win+V;
//! * the on-screen level: topmost, never activated, above the dock for a
//!   moment when a volume key turns the volume with the panel closed.
//!
//! The shell plays the system's sounds (`opos-sounds`): with a toast, for
//! MessageBeep (the shell hook's `HSHELL_OPOS_SOUND`) and when the
//! volume's slider is let go.
//!
//! The desktop's settings (the wallpaper, the accent colour, whether
//! windows animate) are in the registry (`theme::SETTINGS_KEY`, which
//! Settings writes), and so are the light and dark modes, where Windows
//! keeps them (`theme::PERSONALIZE_KEY`: `AppsUseLightTheme`,
//! `SystemUsesLightTheme`). The shell reads them when it starts and again
//! when WM_SETTINGCHANGE comes (Settings broadcasts it): it draws the
//! wallpaper and its accents with them, its own windows in the system's
//! mode, and gives the accent, the animations and the modes to the kernel
//! (NtUserShell `SH_DESKTOP`) for the compositor and user32's controls.
//!
//! Ctrl+Alt+End ends the shell (and with it `opcomp desktop`).
//!
//! Win+Left, Win+Right, Win+Up and Win+Down are the shell's hot keys: it
//! posts WM_SYSCOMMAND `SC_SNAP` with the arrow to the foreground window,
//! whose own DefWindowProc snaps, maximizes, restores or minimizes it
//! (user32, `opos_winabi::snap::key`): the shell only forwards them.
//!
//! Alt+Tab switches between the open windows (`shell/switcher.rs`).
//!
//! The windows of other programs come and go through the shell hook
//! (RegisterShellHookWindow: created, destroyed, activated, redrawn).
//!
//! The state lives in one place that a handler takes while it runs; a
//! message sent back to the shell during a handler (Win32 calls send some)
//! finds it taken and gets DefWindowProc, so nothing is handled twice at
//! once. What must happen in such a case is posted instead (hiding the
//! launcher when it loses the foreground).

use crate::paint::{self, Painter};
use crate::programs::{self, Program};
use crate::say;
use crate::sound::{self, Sound};
use crate::sys::*;
use crate::volume::{self, Ask, Panel, Part};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicU32, AtomicUsize, Ordering, Ordering::Relaxed};
use opos_gfx::{Image, Rect};
use opos_sounds::Sound as Chime;
use opos_winabi::snap;
use opos_winabi::theme as t;
use opos_winabi::user as ua;

mod switcher;

const WS_POPUP: u32 = 0x8000_0000;
const WS_VISIBLE: u32 = 0x1000_0000;
const WS_EX_TOPMOST: u32 = 0x8;
const WS_EX_TOOLWINDOW: u32 = 0x80;
const WS_EX_NOACTIVATE: u32 = 0x0800_0000;
const GWL_STYLE: i32 = -16;
const GWL_EXSTYLE: i32 = -20;
const GW_OWNER: u32 = 4;

/// The window at the end of `h`'s chain of owners (`h` if it has none).
fn root_owner(h: usize) -> usize {
    let mut cur = h;
    // Owner chains are short; the bound only guards against a loop.
    for _ in 0..16 {
        // SAFETY: a plain call.
        let o = unsafe { GetWindow(cur, GW_OWNER) };
        if o == 0 {
            break;
        }
        cur = o;
    }
    cur
}

const SWP_NOSIZE: u32 = 0x1;
const SWP_NOMOVE: u32 = 0x2;
const SWP_NOZORDER: u32 = 0x4;
const SWP_NOACTIVATE: u32 = 0x10;
const SWP_SHOWWINDOW: u32 = 0x40;
const HWND_BOTTOM: usize = 1;
const HWND_BROADCAST: usize = 0xFFFF;
const SMTO_ABORTIFHUNG: u32 = 2;
const HWND_TOPMOST: usize = usize::MAX;
const SW_HIDE: i32 = 0;
const SW_SHOWNOACTIVATE: i32 = 4;

const WM_ACTIVATE: u32 = 0x0006;
const WM_PAINT: u32 = 0x000F;
const WM_CLOSE: u32 = 0x0010;
const WM_ERASEBKGND: u32 = 0x0014;
const WM_SETTINGCHANGE: u32 = 0x001A;
const WM_MOUSEACTIVATE: u32 = 0x0021;
const WM_DISPLAYCHANGE: u32 = 0x007E;
const WM_WINDOWPOSCHANGING: u32 = 0x0046;
const WM_COPYDATA: u32 = 0x004A;
const WM_KEYDOWN: u32 = 0x0100;
const WM_CHAR: u32 = 0x0102;
const WM_SYSCOMMAND: u32 = 0x0112;
const WM_TIMER: u32 = 0x0113;
const WM_MOUSEMOVE: u32 = 0x0200;
const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_MOUSEWHEEL: u32 = 0x020A;
const WM_CAPTURECHANGED: u32 = 0x0215;
const WM_MOUSELEAVE: u32 = 0x02A3;
/// Hides the launcher or the panel (posted to it when it loses the
/// foreground).
const WM_APP_HIDE: u32 = 0x8001;
/// The system's sound changed (`sound::watch`).
const WM_APP_SOUND: u32 = 0x8002;

const MA_NOACTIVATE: isize = 3;
const TME_LEAVE: u32 = 2;
const SC_MINIMIZE: usize = 0xF020;
const SC_RESTORE: usize = 0xF120;
const SPI_SETWORKAREA: u32 = 0x002F;
const IDC_ARROW: usize = 32512;

const VK_RETURN: usize = 0x0D;
const VK_ESCAPE: usize = 0x1B;
const VK_UP: usize = 0x26;
const VK_DOWN: usize = 0x28;
const VK_LWIN: u32 = 0x5B;
const VK_N: u32 = 0x4E;
const VK_V: u32 = 0x56;
const VK_VOLUME_MUTE: u32 = 0xAD;
const VK_VOLUME_DOWN: u32 = 0xAE;
const VK_VOLUME_UP: u32 = 0xAF;

/// Hot keys: Win and an arrow (snapping), the Win key alone (the
/// launcher), Win+N (the panel), Ctrl+Alt+End (the shell ends: the
/// desktop's way out, as signing out is Windows's), Ctrl+Win+V (the volume
/// panel, as on Windows) and the volume keys.
const HK_SNAP: [(i32, u32); 4] = [(1, snap::VK_LEFT), (2, snap::VK_RIGHT), (3, snap::VK_UP), (4, snap::VK_DOWN)];
const HK_LAUNCHER: i32 = 5;
const HK_PANEL: i32 = 6;
const HK_EXIT: i32 = 7;
const HK_VOLUME: i32 = 8;
const HK_MUTE: i32 = 9;
const HK_DOWN: i32 = 10;
const HK_UP: i32 = 11;
const VK_END: u32 = 0x23;

/// The timers of the volume's windows: the level goes away; the panel's
/// peaks are read again this often while something plays.
const TIMER_LEVEL: usize = 1;
const TIMER_PEAKS: usize = 2;
const PEAKS_MS: u32 = 50;

/// WM_COPYDATA's dwData for a notification: the data is the title and
/// the body, UTF-16, separated by a NUL.
pub const COPY_NOTIFY: usize = 1;

/// The main window's class (FindWindow finds the shell by it), and the
/// class of the others.
pub const MAIN_CLASS: &str = "OpShell";
const PANEL_CLASS: &str = "OpShellPanel";

// The launcher's layout.
const L_MARGIN: i32 = 14;
const L_SEARCH: i32 = 44;
const L_ROW: i32 = 40;
const L_ROWS: usize = 7;
const L_LIST: i32 = L_MARGIN + L_SEARCH + 10;
const L_HEIGHT: i32 = L_LIST + L_ROW * L_ROWS as i32 + 10;

// Toasts and the panel.
const TOAST_GAP: i32 = 10;
const MAX_TOASTS: usize = 3;
const NOTE_HEIGHT: i32 = 68;

#[repr(C)]
struct WindowPos {
    hwnd: usize,
    after: usize,
    x: i32,
    y: i32,
    cx: i32,
    cy: i32,
    flags: u32,
}

/// Something in the dock.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Item {
    Launcher,
    /// A program (index in the list): pinned, or running.
    Program(usize),
    /// A window of no program the shell knows.
    Window(usize),
    Speaker,
    Bell,
}

/// A window of another program, as the shell hook told of it.
struct Running {
    hwnd: usize,
    /// The program it belongs to (its name), if the shell started it.
    program: Option<String>,
    title: String,
}

struct Toast {
    hwnd: usize,
    title: String,
    body: String,
}

struct Shell {
    w: i32,
    h: i32,
    painter: Painter,
    programs: Vec<Program>,
    /// Processes the shell started, and their programs' names.
    launched: Vec<(u32, String)>,
    windows: Vec<Running>,
    /// The foreground window as the shell hook last said.
    active: usize,
    shell_msg: u32,
    pid: u32,
    main: usize,
    dock: usize,
    launcher: usize,
    panel: usize,
    /// The dock: its items and their places (dock coordinates), the
    /// separators' x, and its place on the screen.
    items: Vec<(Item, Rect)>,
    seps: Vec<i32>,
    dock_rect: Rect,
    hover: Option<Item>,
    pressed: Option<Item>,
    tracking: bool,
    /// The launcher: what was typed, the programs that match, the chosen
    /// one and the first one shown.
    query: String,
    matches: Vec<usize>,
    selected: usize,
    first: usize,
    /// The foreground window before the launcher opened.
    before: usize,
    toasts: Vec<Toast>,
    /// Every notification (title, body), oldest first.
    notes: Vec<(String, String)>,
    unread: bool,
    /// The panel's "Clear" (panel coordinates).
    clear_rect: Rect,
    look: Look,
    wallpaper: Image,
    sound: Sound,
    /// The volume panel's window and state, and the on-screen level's.
    volume: usize,
    volume_panel: Panel,
    volume_tracking: bool,
    level: usize,
    switcher: switcher::Switcher,
}

/// The desktop's settings as the shell last read them.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Look {
    /// An index into `opos_gfx::wallpaper::ALL`.
    wallpaper: usize,
    /// What the kernel gets (`user::DS_*`).
    ds: u32,
}

impl Look {
    /// The settings in the registry (the defaults for those missing):
    /// OpOS's own, and the light and dark modes where Windows keeps them.
    fn read() -> Look {
        let k = Key::open(HKEY_CURRENT_USER, t::SETTINGS_KEY);
        let get = |name: &str| k.as_ref().and_then(|k| k.dword(name));
        let wallpaper = get(t::WALLPAPER_VALUE).map_or(0, |i| i as usize);
        let mut ds = get(t::ACCENT_VALUE).unwrap_or(0) & ua::DS_ACCENT;
        if get(t::ANIMATIONS_VALUE) == Some(0) {
            ds |= ua::DS_NO_ANIMATIONS;
        }
        ds |= read_modes();
        Look { wallpaper: wallpaper.min(opos_gfx::wallpaper::ALL.len() - 1), ds }
    }

    /// The shell's colours (`SystemUsesLightTheme`).
    fn colors(&self) -> &'static t::Palette {
        ua::system_palette(self.ds)
    }

    /// The accent colour, opaque (0xFFRRGGBB).
    fn accent(&self) -> u32 {
        0xFF00_0000 | ua::accent_of(self.ds)
    }

    /// Gives the accent and the animations to the kernel.
    fn publish(&self) {
        if let Err(s) = shell(ua::SH_DESKTOP, 0, self.ds as usize, 1) {
            say!("opshell: SH_DESKTOP failed: {:#010x}", s as u32);
        }
    }
}

/// The light and dark modes as the registry keeps them, as desktop
/// settings (`DS_LIGHT_APPS`, `DS_LIGHT_SYSTEM`; missing values are dark,
/// OpOS's default).
pub fn read_modes() -> u32 {
    let k = Key::open(HKEY_CURRENT_USER, t::PERSONALIZE_KEY);
    let light = |name: &str| k.as_ref().and_then(|k| k.dword(name)).is_some_and(|v| v != 0);
    let mut ds = 0;
    if light(t::APPS_LIGHT_VALUE) {
        ds |= ua::DS_LIGHT_APPS;
    }
    if light(t::SYSTEM_LIGHT_VALUE) {
        ds |= ua::DS_LIGHT_SYSTEM;
    }
    ds
}

/// Writes the modes the registry lacks as dark (0), OpOS's default, so
/// that programs that read them, as Windows programs do to follow the
/// system, find what is shown (a missing value means light on Windows).
fn keep_modes() {
    let Some(k) = Key::create(HKEY_CURRENT_USER, t::PERSONALIZE_KEY) else { return };
    for name in [t::APPS_LIGHT_VALUE, t::SYSTEM_LIGHT_VALUE] {
        if k.dword(name).is_none() && !k.set_dword(name, 0) {
            say!("opshell: cannot write {name}");
        }
    }
}

/// The state: taken by the handler that runs.
struct Global(UnsafeCell<Option<Box<Shell>>>);

// SAFETY: the shell has one thread.
unsafe impl Sync for Global {}

static SHELL: Global = Global(UnsafeCell::new(None));
/// The windows, for handling messages without the state.
static MAIN: AtomicUsize = AtomicUsize::new(0);
static LAUNCHER: AtomicUsize = AtomicUsize::new(0);
static PANEL: AtomicUsize = AtomicUsize::new(0);
static VOLUME: AtomicUsize = AtomicUsize::new(0);
static SWITCHER: AtomicUsize = AtomicUsize::new(0);

/// Runs `f` with the state, unless a handler further up the stack has it
/// (None).
fn with<R>(f: impl FnOnce(&mut Shell) -> R) -> Option<R> {
    // SAFETY: one thread; the state is taken out while it is used, so
    // there is never more than one reference to it.
    let mut s = unsafe { (*SHELL.0.get()).take() }?;
    let r = f(&mut s);
    // SAFETY: as above.
    unsafe { *SHELL.0.get() = Some(s) };
    Some(r)
}

fn lparam_point(lp: isize) -> (i32, i32) {
    (lp as i16 as i32, (lp >> 16) as i16 as i32)
}

fn compose(hwnd: usize, flags: u32, radius: u32, transition: u32) {
    let v = flags | (radius << ua::CA_RADIUS_SHIFT) | (transition << ua::CA_TRANSITION_SHIFT);
    if let Err(s) = shell(ua::SH_SET_COMPOSE, hwnd, v as usize, 0) {
        say!("opshell: SH_SET_COMPOSE failed: {:#010x}", s as u32);
    }
}

/// The wheel's notches in WM_MOUSEWHEEL's wParam, up positive (at least
/// one: a finer wheel's small turns count too).
fn notches(wp: usize) -> i32 {
    let delta = i32::from((wp >> 16) as i16);
    if delta.abs() < 120 { delta.signum() } else { delta / 120 }
}

/// The sound MessageBeep's argument names (its MB_ICON* bits).
fn beep(kind: u32) -> Chime {
    match kind & 0xF0 {
        0x10 => Chime::Hand,
        0x20 => Chime::Question,
        0x30 => Chime::Exclamation,
        0x40 => Chime::Asterisk,
        _ => Chime::Default,
    }
}

/// Asks for WM_MOUSELEAVE once the cursor leaves `h`; whether it will
/// come.
fn track_leave(h: usize) -> bool {
    let mut tme = TrackMouse { size: size_of::<TrackMouse>() as u32, flags: TME_LEAVE, hwnd: h, hover_time: 0 };
    // SAFETY: a TRACKMOUSEEVENT.
    unsafe { TrackMouseEvent(&mut tme) != 0 }
}

fn invalidate(h: usize) {
    if h != 0 {
        // SAFETY: a plain call.
        unsafe { InvalidateRect(h, core::ptr::null(), 0) };
    }
}

fn set_work_area(r: [i32; 4]) {
    let mut r = r;
    // SAFETY: a RECT.
    unsafe { SystemParametersInfoW(SPI_SETWORKAREA, 0, r.as_mut_ptr().cast(), 0) };
}

fn screen_size() -> (i32, i32) {
    // SAFETY: plain calls.
    unsafe { (GetSystemMetrics(0), GetSystemMetrics(1)) }
}

/// Tells every window that the work area has changed, which has maximized
/// and snapped ones fitted to it.
/// Whether a thread tells the windows of the work area; [`TELL_AGAIN`]: it has
/// changed since that thread began.
static TELLS: AtomicU32 = AtomicU32::new(TELLS_NOBODY);
const TELLS_NOBODY: u32 = 0;
const TELLS_NOW: u32 = 1;
const TELL_AGAIN: u32 = 2;

unsafe extern "system" fn tell_work_area(_: usize) -> u32 {
    loop {
        TELLS.store(TELLS_NOW, Ordering::SeqCst);
        // SAFETY: a message without a string.
        unsafe { SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, SPI_SETWORKAREA as usize, 0, SMTO_ABORTIFHUNG, 1000, core::ptr::null_mut()) };
        if TELLS.compare_exchange(TELLS_NOW, TELLS_NOBODY, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
            return 0;
        }
    }
}

/// Keeps the dock's room free. (A thread of its own tells the windows: a
/// program that does not answer must not hold the shell up. One is enough,
/// however often this is called.)
fn keep_dock_free((w, h): (i32, i32)) {
    set_work_area([0, 0, w, h - t::DOCK_RESERVE]);
    if TELLS.swap(TELL_AGAIN, Ordering::SeqCst) != TELLS_NOBODY {
        return;
    }
    // SAFETY: a thread that uses nothing of the shell's; its handle is not
    // needed.
    unsafe {
        let thread = CreateThread(0, 0, tell_work_area, 0, 0, 0);
        if thread != 0 {
            CloseHandle(thread);
        } else {
            TELLS.store(TELLS_NOBODY, Ordering::SeqCst);
        }
    }
}

impl Shell {
    fn program_index(&self, name: &str) -> Option<usize> {
        self.programs.iter().position(|p| p.name == name)
    }

    /// The dock item a window belongs to.
    fn item_of(&self, w: &Running) -> Item {
        match w.program.as_deref().and_then(|n| self.program_index(n)) {
            Some(i) => Item::Program(i),
            None => Item::Window(w.hwnd),
        }
    }

    /// The windows of a dock item, oldest first.
    fn windows_of(&self, it: Item) -> Vec<usize> {
        self.windows.iter().filter(|w| self.item_of(w) == it).map(|w| w.hwnd).collect()
    }

    fn ours(&self, h: usize) -> bool {
        window_pid(h) == self.pid
    }

    // ------------------------------------------------ other windows ----

    /// A window the shell hook (or the first look) found: listed if it
    /// is a visible, unowned top-level window that is not a tool window
    /// and not the shell's.
    fn add_window(&mut self, h: usize) {
        if h == 0 || self.ours(h) || self.windows.iter().any(|w| w.hwnd == h) {
            return;
        }
        // SAFETY: plain calls.
        let (style, ex, owner) = unsafe { (GetWindowLongPtrW(h, GWL_STYLE) as u32, GetWindowLongPtrW(h, GWL_EXSTYLE) as u32, GetWindow(h, GW_OWNER)) };
        if style & WS_VISIBLE == 0 || ex & WS_EX_TOOLWINDOW != 0 || owner != 0 {
            return;
        }
        let pid = window_pid(h);
        let mut program = self.launched.iter().find(|l| l.0 == pid).map(|l| l.1.clone());
        // A window of a built-in program's own class belongs to it, whoever
        // started it: the Terminal's window, for one, is a second
        // terminal.exe's (the one kernel32 starts for the console).
        if program.is_none() {
            let class = window_class(h);
            program = self.programs.iter().find(|p| p.class.as_deref() == Some(class.as_str())).map(|p| p.name.clone());
        }
        let title = window_text(h);
        say!("opshell: window {:#x} {:?} ({})", h, title, program.as_deref().unwrap_or("not started by the shell"));
        self.windows.push(Running { hwnd: h, program, title });
    }

    fn hook(&mut self, code: u64, h: usize) {
        match code {
            ua::HSHELL_OPOS_SOUND => {
                opos_sounds::play(&beep(h as u32));
                return;
            }
            ua::HSHELL_OPOS_FULLSCREEN => {
                // SAFETY: a plain call.
                unsafe { ShowWindow(self.dock, if h == 0 { SW_SHOWNOACTIVATE } else { SW_HIDE }) };
                say!("opshell: the dock is {}", if h == 0 { "back" } else { "away" });
                return;
            }
            ua::HSHELL_WINDOWCREATED => self.add_window(h),
            ua::HSHELL_WINDOWDESTROYED => self.windows.retain(|w| w.hwnd != h),
            // An owned window (a dialog, a message box) stands for its
            // owner's: the program stays the active one in the dock.
            ua::HSHELL_WINDOWACTIVATED => self.active = root_owner(h),
            ua::HSHELL_REDRAW => {
                if let Some(w) = self.windows.iter_mut().find(|w| w.hwnd == h) {
                    w.title = window_text(h);
                }
            }
            _ => return,
        }
        self.layout_dock();
        if self.visible(self.launcher) {
            invalidate(self.launcher);
        }
    }

    fn visible(&self, h: usize) -> bool {
        // SAFETY: a plain call.
        h != 0 && unsafe { GetWindowLongPtrW(h, GWL_STYLE) } as u32 & WS_VISIBLE != 0
    }

    // ------------------------------------------------------- the dock ----

    fn dock_items(&self) -> Vec<Item> {
        let mut v = vec![Item::Launcher];
        for (i, p) in self.programs.iter().enumerate() {
            if p.pinned {
                v.push(Item::Program(i));
            }
        }
        for w in &self.windows {
            let it = self.item_of(w);
            if !v.contains(&it) {
                v.push(it);
            }
        }
        v.push(Item::Speaker);
        v.push(Item::Bell);
        v
    }

    /// Lays the dock out, resizes it about the middle of the screen's
    /// bottom edge, and tells the compositor where each window's icon is.
    fn layout_dock(&mut self) {
        let items = self.dock_items();
        let (pad, icon, gap) = (t::DOCK_PAD, t::DOCK_ICON, t::DOCK_GAP);
        let (mut x, mut rects, mut seps) = (pad, Vec::new(), Vec::new());
        for (k, &it) in items.iter().enumerate() {
            if k > 0 {
                // A separator after the launcher's button and before the
                // speaker.
                if items[k - 1] == Item::Launcher || it == Item::Speaker {
                    seps.push(x + gap);
                    x += 2 * gap + 1;
                } else {
                    x += gap;
                }
            }
            rects.push((it, Rect::new(x, pad, icon, icon)));
            x += icon;
        }
        let width = x + pad;
        let r = Rect::new((self.w - width) / 2, self.h - t::DOCK_BOTTOM - t::DOCK_HEIGHT, width, t::DOCK_HEIGHT);
        self.items = rects;
        self.seps = seps;
        if r != self.dock_rect {
            self.dock_rect = r;
            // SAFETY: a plain call.
            unsafe { SetWindowPos(self.dock, HWND_TOPMOST, r.x0, r.y0, r.width(), r.height(), SWP_NOACTIVATE) };
        }
        for w in &self.windows {
            let it = self.item_of(w);
            if let Some(&(_, rc)) = self.items.iter().find(|(i, _)| *i == it) {
                let s = rc.offset(self.dock_rect.x0, self.dock_rect.y0);
                let rect = [s.x0, s.y0, s.x1, s.y1];
                let _ = shell(ua::SH_SET_MIN_RECT, w.hwnd, rect.as_ptr() as usize, 0);
            }
        }
        invalidate(self.dock);
    }

    fn item_at(&self, x: i32, y: i32) -> Option<Item> {
        self.items.iter().find(|(_, r)| r.inflate(4).contains_point(x, y)).map(|&(i, _)| i)
    }

    fn draw_dock(&mut self) -> Image {
        let r = self.dock_rect;
        let (w, h) = (r.width(), r.height());
        let mut img = Image::new(w.max(1) as u32, h.max(1) as u32, 0);
        let p = self.look.colors();
        paint::clear(&mut img, p.dock_tint);
        self.painter.rim(&mut img, Rect::new(0, 0, w, h), t::DOCK_RADIUS, p.rim);
        for &x in &self.seps {
            paint::fill(&mut img, Rect::new(x, t::DOCK_PAD + 8, 1, t::DOCK_ICON - 16), p.separator);
        }
        let items = self.items.clone();
        for (it, rc) in items {
            if self.pressed == Some(it) {
                self.painter.round(&mut img, rc.inflate(4), 12, p.item_pressed);
            } else if self.hover == Some(it) {
                self.painter.round(&mut img, rc.inflate(4), 12, p.item_hover);
            }
            match it {
                Item::Launcher => {
                    self.painter.round(&mut img, rc, 10, p.button);
                    self.painter.rim(&mut img, rc, 10, p.button_rim);
                    paint::grid_glyph(&mut img, rc.x0 + 10, rc.y0 + 10, 20, p.button_glyph);
                }
                Item::Speaker => {
                    self.painter.round(&mut img, rc, 10, p.button);
                    self.painter.rim(&mut img, rc, 10, p.button_rim);
                    let v = self.sound.mix.as_ref().map(|m| m.master);
                    let (waves, muted) = v.map_or((0, true), |v| (opos_applib::volume::waves(v.percent), v.muted));
                    opos_gfx::volume::speaker(&mut img, rc.x0 + 9, rc.y0 + 9, 22, waves, muted, p.button_glyph);
                }
                Item::Bell => {
                    self.painter.round(&mut img, rc, 10, p.button);
                    self.painter.rim(&mut img, rc, 10, p.button_rim);
                    paint::bell_glyph(&mut img, rc.x0 + 9, rc.y0 + 9, 22, p.button_glyph);
                    if self.unread {
                        self.painter.round(&mut img, Rect::new(rc.x1 - 12, rc.y0 + 3, 9, 9), 5, self.look.accent());
                    }
                }
                Item::Program(i) => {
                    let name = self.programs[i].name.clone();
                    paint::tile(&mut self.painter, &mut img, rc, &name);
                }
                Item::Window(hw) => {
                    let title = self.windows.iter().find(|w| w.hwnd == hw).map(|w| w.title.clone()).unwrap_or_default();
                    paint::tile(&mut self.painter, &mut img, rc, &title);
                }
            }
            // A dot under a program that runs; a bar under the active one.
            let ws = self.windows_of(it);
            if !ws.is_empty() {
                // SAFETY: a plain call.
                let active = ws.contains(&self.active) && unsafe { IsIconic(self.active) } == 0;
                let pw = if active { 16 } else { 6 };
                let color = if active { self.look.accent() } else { p.running };
                self.painter.round(&mut img, Rect::new(rc.x0 + (rc.width() - pw) / 2, rc.y1 + 3, pw, 4), 2, color);
            }
        }
        img
    }

    fn dock_mouse(&mut self, m: u32, lp: isize) {
        let (x, y) = lparam_point(lp);
        match m {
            WM_MOUSEMOVE => {
                if !self.tracking {
                    self.tracking = track_leave(self.dock);
                }
                let it = self.item_at(x, y);
                if it != self.hover {
                    self.hover = it;
                    invalidate(self.dock);
                }
            }
            WM_MOUSELEAVE => {
                self.tracking = false;
                if self.hover.is_some() || self.pressed.is_some() {
                    self.hover = None;
                    self.pressed = None;
                    invalidate(self.dock);
                }
            }
            WM_LBUTTONDOWN => {
                self.pressed = self.item_at(x, y);
                invalidate(self.dock);
            }
            WM_LBUTTONUP => {
                let it = self.item_at(x, y);
                let p = self.pressed.take();
                invalidate(self.dock);
                if let Some(it) = it
                    && p == Some(it)
                {
                    self.click(it);
                }
            }
            _ => {}
        }
    }

    /// A click on a dock item.
    fn click(&mut self, it: Item) {
        match it {
            Item::Launcher => self.toggle_launcher(),
            Item::Speaker => self.toggle_volume(),
            Item::Bell => self.toggle_panel(),
            Item::Program(i) => {
                let ws = self.windows_of(it);
                if ws.is_empty() {
                    self.launch(i);
                } else {
                    self.switch_to(&ws);
                }
            }
            Item::Window(h) => self.switch_to(&[h]),
        }
    }

    /// Minimizes the foreground window if it is one of `ws`; else
    /// restores (if minimized) and activates the newest of them. The
    /// window does it itself (WM_SYSCOMMAND, as from its own caption), so
    /// its own placement is kept.
    fn switch_to(&mut self, ws: &[usize]) {
        // SAFETY: plain calls.
        unsafe {
            let fg = GetForegroundWindow();
            if let Some(&h) = ws.iter().find(|&&h| h == fg)
                && IsIconic(h) == 0
            {
                say!("opshell: minimizing {:#x}", h);
                PostMessageW(h, WM_SYSCOMMAND, SC_MINIMIZE, 0);
                return;
            }
            let Some(&h) = ws.last() else { return };
            if IsIconic(h) != 0 {
                say!("opshell: restoring {:#x}", h);
                PostMessageW(h, WM_SYSCOMMAND, SC_RESTORE, 0);
            }
            SetForegroundWindow(h);
        }
    }

    fn launch(&mut self, i: usize) {
        let Some(p) = self.programs.get(i).cloned() else { return };
        match spawn(&p.command) {
            Some(pid) => {
                say!("opshell: started {} (process {pid}): {}", p.name, p.command);
                self.launched.push((pid, p.name));
            }
            None => {
                say!("opshell: cannot start {}: {}", p.name, p.command);
                self.notify(&alloc::format!("Cannot start {}", p.name), &p.command);
            }
        }
    }

    // --------------------------------------------------- the launcher ----

    /// The programs that match what was typed. The launcher's window
    /// text says what was typed ("Launcher - text"), for the GUI tests
    /// (and screen readers, one day).
    fn filter(&mut self) {
        self.matches = programs::matching(&self.programs, &self.query);
        self.selected = 0;
        self.first = 0;
        let title = if self.query.is_empty() { String::from("Launcher") } else { alloc::format!("Launcher - {}", self.query) };
        // SAFETY: a terminated string.
        unsafe { SetWindowTextW(self.launcher, wide(&title).as_ptr()) };
    }

    /// Where the launcher is: above the dock.
    fn launcher_rect(&self) -> Rect {
        Rect::new((self.w - t::LAUNCHER_WIDTH) / 2, self.dock_rect.y0 - 12 - L_HEIGHT, t::LAUNCHER_WIDTH, L_HEIGHT)
    }

    fn toggle_launcher(&mut self) {
        if self.visible(self.launcher) {
            self.hide_launcher(true);
        } else {
            self.show_launcher();
        }
    }

    fn show_launcher(&mut self) {
        self.hide(self.panel);
        self.hide(self.volume);
        // SAFETY: a plain call.
        let fg = unsafe { GetForegroundWindow() };
        self.before = if fg != 0 && !self.ours(fg) { fg } else { 0 };
        self.programs = programs::load();
        self.layout_dock();
        self.query.clear();
        self.filter();
        let r = self.launcher_rect();
        // SAFETY: plain calls.
        unsafe {
            SetWindowPos(self.launcher, HWND_TOPMOST, r.x0, r.y0, r.width(), r.height(), SWP_SHOWWINDOW);
            SetForegroundWindow(self.launcher);
        }
        // From here on it has the keys: whoever waits for this may type.
        say!("opshell: launcher open ({} programs)", self.programs.len());
        invalidate(self.launcher);
    }

    /// Hides the launcher; `give_back`: the window that had the
    /// foreground before gets it again.
    fn hide_launcher(&mut self, give_back: bool) {
        if !self.visible(self.launcher) {
            return;
        }
        self.hide(self.launcher);
        if give_back && self.before != 0 {
            // SAFETY: plain calls.
            unsafe {
                if IsWindow(self.before) != 0 {
                    SetForegroundWindow(self.before);
                }
            }
        }
        self.before = 0;
    }

    fn hide(&self, h: usize) {
        if self.visible(h) {
            // SAFETY: a plain call.
            unsafe { ShowWindow(h, SW_HIDE) };
        }
    }

    fn launch_selected(&mut self) {
        let Some(&i) = self.matches.get(self.selected) else { return };
        // Hidden first: the program's window takes the foreground.
        self.hide_launcher(false);
        let ws = self.windows_of(Item::Program(i));
        if ws.is_empty() {
            self.launch(i);
        } else {
            self.switch_to(&ws);
        }
    }

    fn select(&mut self, k: usize) {
        if k >= self.matches.len() || k == self.selected {
            return;
        }
        self.selected = k;
        if k < self.first {
            self.first = k;
        } else if k >= self.first + L_ROWS {
            self.first = k + 1 - L_ROWS;
        }
        invalidate(self.launcher);
    }

    fn launcher_key(&mut self, vk: usize) -> bool {
        match vk {
            VK_ESCAPE => self.hide_launcher(true),
            VK_RETURN => self.launch_selected(),
            VK_UP => self.select(self.selected.saturating_sub(1)),
            VK_DOWN => self.select(self.selected + 1),
            _ => return false,
        }
        true
    }

    fn launcher_char(&mut self, c: u32) {
        match c {
            8 => {
                self.query.pop();
            }
            0x20..=0x7E | 0xA0.. => {
                if let Some(ch) = char::from_u32(c)
                    && self.query.chars().count() < 40
                {
                    self.query.push(ch);
                }
            }
            _ => return,
        }
        self.filter();
        invalidate(self.launcher);
    }

    /// The row of the launcher's list at (x, y), as an index into the
    /// matches.
    fn row_at(&self, x: i32, y: i32) -> Option<usize> {
        if x < 8 || x >= t::LAUNCHER_WIDTH - 8 || y < L_LIST {
            return None;
        }
        let k = self.first + ((y - L_LIST) / L_ROW) as usize;
        ((y - L_LIST) / L_ROW < L_ROWS as i32 && k < self.matches.len()).then_some(k)
    }

    fn draw_launcher(&mut self) -> Image {
        let (w, h) = (t::LAUNCHER_WIDTH, L_HEIGHT);
        let mut img = Image::new(w as u32, h as u32, 0);
        let p = self.look.colors();
        paint::clear(&mut img, p.panel_tint);
        let all = Rect::new(0, 0, w, h);
        self.painter.rim(&mut img, all, t::PANEL_RADIUS, p.rim);
        // The search field: a magnifier, what was typed and the caret.
        let field = Rect::new(L_MARGIN, L_MARGIN, w - 2 * L_MARGIN, L_SEARCH);
        self.painter.round(&mut img, field, 10, p.field);
        self.painter.rim(&mut img, field, 10, p.field_rim);
        paint::magnifier_glyph(&mut img, field.x0 + 13, field.y0 + 12, 20, p.shell_dim);
        let tx = field.x0 + 44;
        let base = field.y0 + 29;
        let clip = Rect::from_edges(tx, field.y0, field.x1 - 12, field.y1);
        if self.query.is_empty() {
            self.painter.text(&mut img, "Type to search programs", tx, base, t::SEARCH_PPEM, false, p.placeholder, clip);
            paint::fill(&mut img, Rect::new(tx - 1, field.y0 + 11, 2, 22), self.look.accent());
        } else {
            let q = self.query.clone();
            let end = self.painter.text(&mut img, &q, tx, base, t::SEARCH_PPEM, false, p.shell_text, clip);
            paint::fill(&mut img, Rect::new(end.min(clip.x1) + 1, field.y0 + 11, 2, 22), self.look.accent());
        }
        // The list.
        if self.matches.is_empty() {
            let msg = if self.programs.is_empty() { "No programs are registered" } else { "No programs match" };
            let mw = self.painter.width(msg, t::SHELL_PPEM, false);
            self.painter.text(&mut img, msg, (w - mw) / 2, L_LIST + 46, t::SHELL_PPEM, false, p.shell_dim, all);
        }
        let rows: Vec<usize> = self.matches.iter().copied().skip(self.first).take(L_ROWS).collect();
        for (k, i) in rows.into_iter().enumerate() {
            let r = Rect::new(8, L_LIST + k as i32 * L_ROW, w - 16, L_ROW);
            if self.first + k == self.selected {
                self.painter.round(&mut img, r, 8, (self.look.accent() & 0xFF_FFFF) | (p.item_selected_alpha << 24));
            }
            let prog = self.programs[i].clone();
            paint::tile(&mut self.painter, &mut img, Rect::new(r.x0 + 10, r.y0 + 6, 28, 28), &prog.name);
            let hint = if !self.windows_of(Item::Program(i)).is_empty() {
                "Running"
            } else if prog.pinned {
                "Pinned"
            } else {
                ""
            };
            let hw = self.painter.width(hint, t::SHELL_PPEM, false);
            self.painter.text(&mut img, hint, r.x1 - 14 - hw, r.y0 + 25, t::SHELL_PPEM, false, p.shell_dim, r);
            let name_clip = Rect::from_edges(r.x0, r.y0, r.x1 - 24 - hw, r.y1);
            self.painter.text(&mut img, &prog.name, r.x0 + 50, r.y0 + 26, t::SHELL_TITLE_PPEM, false, p.shell_text, name_clip);
        }
        img
    }

    // ---------------------------------------- toasts and the panel ----

    /// A notification: a toast, and an entry in the panel.
    fn notify(&mut self, title: &str, body: &str) {
        say!("opshell: notification {title:?}: {body:?}");
        opos_sounds::play(&Chime::Notification);
        self.notes.push((title.into(), body.into()));
        self.unread = true;
        while self.toasts.len() >= MAX_TOASTS {
            let old = self.toasts.remove(0);
            // SAFETY: a window of ours.
            unsafe { DestroyWindow(old.hwnd) };
        }
        let (tw, th) = t::TOAST_SIZE;
        // SAFETY: plain calls.
        let hwnd = unsafe {
            let class = wide(PANEL_CLASS);
            let name = wide("Notification");
            CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, class.as_ptr(), name.as_ptr(), WS_POPUP, 0, 0, tw, th, 0, 0, GetModuleHandleW(0), 0)
        };
        if hwnd == 0 {
            return;
        }
        compose(hwnd, ua::CA_ALPHA | ua::CA_GLASS | ua::CA_SHADOW, t::PANEL_RADIUS, ua::TRANSITION_SLIDE);
        self.toasts.push(Toast { hwnd, title: title.into(), body: body.into() });
        self.stack_toasts();
        // SAFETY: plain calls.
        unsafe {
            SetTimer(hwnd, 1, t::TOAST_MS, 0);
            SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
        }
        if self.visible(self.panel) {
            invalidate(self.panel);
        }
        invalidate(self.dock);
    }

    /// Puts the toasts in a column at the top right, newest at the top.
    fn stack_toasts(&self) {
        let (tw, th) = t::TOAST_SIZE;
        let x = self.w - tw - t::TOAST_MARGIN;
        for (k, toast) in self.toasts.iter().rev().enumerate() {
            let y = t::TOAST_MARGIN + k as i32 * (th + TOAST_GAP);
            // SAFETY: a plain call.
            unsafe { SetWindowPos(toast.hwnd, 0, x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE) };
        }
    }

    fn dismiss(&mut self, h: usize) {
        let Some(k) = self.toasts.iter().position(|t| t.hwnd == h) else { return };
        let toast = self.toasts.remove(k);
        // SAFETY: a window of ours.
        unsafe {
            KillTimer(toast.hwnd, 1);
            DestroyWindow(toast.hwnd);
        }
        self.stack_toasts();
    }

    fn draw_toast(&mut self, h: usize) -> Option<Image> {
        let toast = self.toasts.iter().find(|t| t.hwnd == h)?;
        let (title, body) = (toast.title.clone(), toast.body.clone());
        let (w, hh) = t::TOAST_SIZE;
        let mut img = Image::new(w as u32, hh as u32, 0);
        let p = self.look.colors();
        paint::clear(&mut img, p.panel_tint);
        let all = Rect::new(0, 0, w, hh);
        self.painter.rim(&mut img, all, t::PANEL_RADIUS, p.rim);
        let icon = Rect::new(16, 18, 32, 32);
        self.painter.round(&mut img, icon, 8, self.look.accent());
        paint::bell_glyph(&mut img, icon.x0 + 6, icon.y0 + 6, 20, 0xFFFF_FFFF);
        let clip = Rect::from_edges(60, 0, w - 16, hh);
        self.painter.text(&mut img, &title, 60, 37, t::SHELL_TITLE_PPEM, true, p.shell_text, clip);
        self.painter.text(&mut img, &body, 60, 59, t::SHELL_PPEM, false, p.shell_dim, clip);
        Some(img)
    }

    fn panel_rect(&self) -> Rect {
        let top = 12;
        let bottom = self.dock_rect.y0 - 12;
        Rect::from_edges(self.w - t::PANEL_WIDTH - 12, top, self.w - 12, bottom)
    }

    fn toggle_panel(&mut self) {
        if self.visible(self.panel) {
            self.hide(self.panel);
            return;
        }
        self.hide_launcher(false);
        self.hide(self.volume);
        self.unread = false;
        invalidate(self.dock);
        let r = self.panel_rect();
        // SAFETY: plain calls.
        unsafe {
            SetWindowPos(self.panel, HWND_TOPMOST, r.x0, r.y0, r.width(), r.height(), SWP_SHOWWINDOW);
            SetForegroundWindow(self.panel);
        }
        invalidate(self.panel);
    }

    fn draw_panel(&mut self) -> Image {
        let r = self.panel_rect();
        let (w, h) = (r.width(), r.height());
        let mut img = Image::new(w.max(1) as u32, h.max(1) as u32, 0);
        let p = self.look.colors();
        paint::clear(&mut img, p.panel_tint);
        let all = Rect::new(0, 0, w, h);
        self.painter.rim(&mut img, all, t::PANEL_RADIUS, p.rim);
        self.painter.text(&mut img, "Notifications", 20, 38, t::SHELL_TITLE_PPEM + 1, true, p.shell_text, all);
        self.clear_rect = Rect::EMPTY;
        if self.notes.is_empty() {
            let msg = "No notifications";
            let mw = self.painter.width(msg, t::SHELL_PPEM, false);
            self.painter.text(&mut img, msg, (w - mw) / 2, h / 2, t::SHELL_PPEM, false, p.shell_dim, all);
            return img;
        }
        let cw = self.painter.width("Clear", t::SHELL_PPEM, false);
        self.clear_rect = Rect::new(w - 20 - cw - 8, 20, cw + 16, 26);
        self.painter.round(&mut img, self.clear_rect, 6, p.clear);
        self.painter.text(&mut img, "Clear", w - 20 - cw, 38, t::SHELL_PPEM, false, p.shell_text, all);
        let mut y = 60;
        let notes: Vec<(String, String)> = self.notes.iter().rev().cloned().collect();
        for (title, body) in notes {
            if y + NOTE_HEIGHT > h - 12 {
                break;
            }
            let card = Rect::new(12, y, w - 24, NOTE_HEIGHT);
            self.painter.round(&mut img, card, 10, p.card);
            let clip = Rect::from_edges(card.x0 + 12, card.y0, card.x1 - 12, card.y1);
            self.painter.text(&mut img, &title, card.x0 + 14, card.y0 + 28, t::SHELL_TITLE_PPEM, true, p.shell_text, clip);
            self.painter.text(&mut img, &body, card.x0 + 14, card.y0 + 50, t::SHELL_PPEM, false, p.shell_dim, clip);
            y += NOTE_HEIGHT + 8;
        }
        img
    }

    // ----------------------------------------------------- the volume ----

    fn toggle_volume(&mut self) {
        if self.visible(self.volume) {
            self.hide(self.volume);
            return;
        }
        self.hide_launcher(false);
        self.hide(self.panel);
        self.hide(self.level);
        self.volume_panel.reset();
        self.sound.refresh();
        self.place_volume();
        // SAFETY: plain calls.
        unsafe {
            SetWindowPos(self.volume, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW);
            SetForegroundWindow(self.volume);
            SetTimer(self.volume, TIMER_PEAKS, PEAKS_MS, 0);
        }
        // As for the launcher: it has the keys now.
        say!("opshell: volumes shown");
    }

    /// Lays the volume panel out above the dock's speaker, on the screen,
    /// and draws it again.
    fn place_volume(&mut self) {
        let h = self.volume_panel.layout(self.sound.mix.as_ref());
        let speaker = self.items.iter().find(|i| i.0 == Item::Speaker).map_or(self.dock_rect.width() / 2, |i| i.1.x0 + i.1.width() / 2);
        let x = (self.dock_rect.x0 + speaker - volume::WIDTH / 2).clamp(12, (self.w - 12 - volume::WIDTH).max(12));
        // SAFETY: a plain call.
        unsafe { SetWindowPos(self.volume, 0, x, self.dock_rect.y0 - 12 - h, volume::WIDTH, h, SWP_NOZORDER | SWP_NOACTIVATE) };
        invalidate(self.volume);
    }

    /// Reads the sound again; what changed is shown.
    fn read_sound(&mut self) {
        let old = self.sound.mix.clone();
        if self.sound.refresh() {
            self.volume_panel.follow(old.as_ref(), self.sound.mix.as_ref());
            self.sound_changed();
        }
    }

    /// The sound changed: the dock's speaker and the panel show it.
    fn sound_changed(&mut self) {
        invalidate(self.dock);
        if self.visible(self.volume) {
            self.place_volume();
        }
    }

    /// Does what a part of the volume panel asks for.
    fn ask(&mut self, ask: Option<Ask>) {
        match ask {
            None => return,
            Some(Ask::Redraw) => {}
            Some(Ask::Master(v)) => self.sound.set_master(v),
            Some(Ask::Program(i, v)) => self.sound.set_playing(i, v),
            Some(Ask::Output(id)) => self.sound.set_output(id),
            Some(Ask::Settings) => {
                self.hide(self.volume);
                if let Some(pid) = spawn("settings.exe sound") {
                    self.launched.push((pid, "Settings".into()));
                }
                return;
            }
        }
        self.sound_changed();
    }

    /// A message for the volume panel's window.
    fn volume_message(&mut self, m: u32, wp: usize, lp: isize) -> bool {
        let (x, y) = lparam_point(lp);
        let mix = self.sound.mix.as_ref();
        let ask = match m {
            WM_MOUSEMOVE => {
                if !self.volume_tracking {
                    self.volume_tracking = track_leave(self.volume);
                }
                self.volume_panel.pointed(mix, x, y)
            }
            WM_MOUSELEAVE => {
                self.volume_tracking = false;
                self.volume_panel.left()
            }
            WM_LBUTTONDOWN => {
                // SAFETY: a plain call: the slider follows the cursor
                // outside the panel too.
                unsafe { SetCapture(self.volume) };
                self.volume_panel.pressed(mix, x, y)
            }
            WM_LBUTTONUP => {
                let (ask, slider) = self.volume_panel.released(mix, x, y);
                // SAFETY: a plain call.
                unsafe { ReleaseCapture() };
                match slider {
                    Some(Part::Master) => {
                        self.say_volume();
                        // How loud that is, as on Windows.
                        opos_sounds::play(&Chime::Default);
                    }
                    Some(Part::Program(i)) => self.say_program(i),
                    _ => {}
                }
                ask
            }
            WM_CAPTURECHANGED => {
                self.volume_panel.cancelled();
                None
            }
            WM_MOUSEWHEEL => {
                // The wheel comes with a point on the screen.
                let mut p = [x, y];
                // SAFETY: a POINT.
                unsafe { ScreenToClient(self.volume, p.as_mut_ptr()) };
                self.volume_panel.wheeled(mix, p[0], p[1], notches(wp))
            }
            WM_KEYDOWN if wp == VK_ESCAPE => {
                self.hide(self.volume);
                None
            }
            WM_KEYDOWN => {
                // SAFETY: a plain call (VK_SHIFT).
                let shift = unsafe { GetKeyState(0x10) } < 0;
                self.volume_panel.key(mix, wp, shift)
            }
            WM_TIMER => {
                if !self.visible(self.volume) {
                    // SAFETY: a plain call.
                    unsafe { KillTimer(self.volume, TIMER_PEAKS) };
                } else if mix.is_some_and(|m| !m.playing.is_empty()) {
                    self.read_sound();
                }
                None
            }
            _ => return false,
        };
        self.ask(ask);
        // A slider under the cursor says so when it is let go.
        match ask {
            Some(Ask::Master(_)) if m != WM_MOUSEMOVE && m != WM_LBUTTONDOWN => self.say_volume(),
            Some(Ask::Program(i, _)) if m != WM_MOUSEMOVE && m != WM_LBUTTONDOWN => self.say_program(i),
            _ => {}
        }
        true
    }

    /// A volume key: the volume turns, and the level shows where it is
    /// unless the panel does.
    fn volume_key(&mut self, id: i32) {
        let Some(v) = self.sound.mix.as_ref().map(|m| m.master) else { return };
        self.sound.set_master(if id == HK_MUTE { v.toggled() } else { v.stepped(id == HK_UP) });
        self.say_volume();
        self.sound_changed();
        if self.visible(self.volume) {
            return;
        }
        let (w, h) = volume::LEVEL;
        let v = self.sound.mix.as_ref().map_or(v, |m| m.master);
        let title = alloc::format!("Level {}{}", v.percent, if v.muted { " muted" } else { "" });
        let above = if self.visible(self.launcher) { self.dock_rect.y0 - 12 - L_HEIGHT } else { self.dock_rect.y0 };
        // SAFETY: plain calls.
        unsafe {
            SetWindowTextW(self.level, wide(&title).as_ptr());
            SetWindowPos(self.level, HWND_TOPMOST, (self.w - w) / 2, above - 12 - h, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
            SetTimer(self.level, TIMER_LEVEL, volume::LEVEL_MS, 0);
        }
        invalidate(self.level);
    }

    /// The wheel over the dock's speaker: a volume key for each notch, on
    /// screen as theirs.
    fn wheel_speaker(&mut self, notches: i32) {
        for _ in 0..notches.abs().min(50) {
            self.volume_key(if notches > 0 { HK_UP } else { HK_DOWN });
        }
    }

    fn say_volume(&self) {
        if let Some(m) = &self.sound.mix {
            say!("opshell: volume {}{}", m.master.percent, if m.master.muted { " muted" } else { "" });
        }
    }

    fn say_program(&self, i: usize) {
        if let Some(p) = self.sound.mix.as_ref().and_then(|m| m.playing.get(i)) {
            say!("opshell: volume of {} {}{}", p.program, p.volume.percent, if p.volume.muted { " muted" } else { "" });
        }
    }

    fn draw_volume(&mut self) -> Image {
        let programs = &self.programs;
        let names = |file: &str| {
            // The shell itself plays only the system's sounds.
            if file.eq_ignore_ascii_case("opshell.exe") {
                return Some(String::from("System sounds"));
            }
            programs.iter().find(|p| p.runs(file)).map(|p| p.name.clone())
        };
        self.volume_panel.draw(&mut self.painter, self.look.colors(), self.look.accent(), self.sound.mix.as_ref(), &names)
    }

    fn draw_level(&mut self) -> Option<Image> {
        let v = self.sound.mix.as_ref()?.master;
        Some(volume::draw_level(&mut self.painter, self.look.colors(), self.look.accent(), v))
    }

    // ------------------------------------------------------ messages ----

    fn paint(&mut self, h: usize) {
        let mut ps = PaintStruct { hdc: 0, erase: 0, rect: [0; 4], restore: 0, inc_update: 0, reserved: [0; 32] };
        // SAFETY: a PAINTSTRUCT.
        let hdc = unsafe { BeginPaint(h, &mut ps) };
        if hdc != 0 {
            let img = if h == self.main {
                None
            } else if h == self.dock {
                Some(self.draw_dock())
            } else if h == self.launcher {
                Some(self.draw_launcher())
            } else if h == self.panel {
                Some(self.draw_panel())
            } else if h == self.volume {
                Some(self.draw_volume())
            } else if h == self.level {
                self.draw_level()
            } else if h == self.switcher.hwnd {
                Some(self.draw_switcher())
            } else {
                self.draw_toast(h)
            };
            match &img {
                Some(img) => paint::blit(hdc, img),
                None if h == self.main => paint::blit(hdc, &self.wallpaper),
                None => {}
            }
        }
        // SAFETY: the PAINTSTRUCT BeginPaint filled.
        unsafe { EndPaint(h, &ps) };
    }

    /// WM_SETTINGCHANGE: the desktop's settings again, from the registry.
    fn settings_changed(&mut self) {
        let look = Look::read();
        if look == self.look {
            return;
        }
        look.publish();
        if look.wallpaper != self.look.wallpaper {
            self.wallpaper = opos_gfx::wallpaper::draw(look.wallpaper, self.w as u32, self.h as u32);
            invalidate(self.main);
        }
        if look.ds != self.look.ds {
            for h in [self.dock, self.launcher, self.panel, self.volume, self.level, self.switcher.hwnd].into_iter().chain(self.toasts.iter().map(|t| t.hwnd)) {
                invalidate(h);
            }
        }
        self.look = look;
    }

    /// WM_DISPLAYCHANGE: the wallpaper is drawn for the new size, and all
    /// that is shown finds its place on it.
    fn screen_changed(&mut self) {
        let size = screen_size();
        // (Even back at the old size: the kernel may have cut the area.)
        keep_dock_free(size);
        if size == (self.w, self.h) {
            return;
        }
        (self.w, self.h) = size;
        self.wallpaper = opos_gfx::wallpaper::draw(self.look.wallpaper, self.w as u32, self.h as u32);
        // SAFETY: a plain call.
        unsafe { SetWindowPos(self.main, HWND_BOTTOM, 0, 0, self.w, self.h, SWP_NOACTIVATE) };
        invalidate(self.main);
        self.layout_dock();
        self.stack_toasts();
        self.hide(self.level);
        if self.visible(self.launcher) {
            let r = self.launcher_rect();
            // SAFETY: a plain call.
            unsafe { SetWindowPos(self.launcher, 0, r.x0, r.y0, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE) };
        }
        if self.visible(self.panel) {
            let r = self.panel_rect();
            // SAFETY: a plain call.
            unsafe { SetWindowPos(self.panel, 0, r.x0, r.y0, r.width(), r.height(), SWP_NOZORDER | SWP_NOACTIVATE) };
            invalidate(self.panel);
        }
        if self.visible(self.volume) {
            self.place_volume();
        }
        say!("opshell: the screen is {}x{}", self.w, self.h);
    }

    fn hot_key(&mut self, id: i32) {
        if let Some(&(_, vk)) = HK_SNAP.iter().find(|k| k.0 == id) {
            // SAFETY: plain calls.
            unsafe {
                let fg = GetForegroundWindow();
                if fg != 0 && !self.ours(fg) {
                    PostMessageW(fg, WM_SYSCOMMAND, snap::SC_SNAP, vk as isize);
                }
            }
            return;
        }
        match id {
            HK_LAUNCHER => self.toggle_launcher(),
            HK_PANEL => self.toggle_panel(),
            HK_VOLUME => self.toggle_volume(),
            HK_MUTE | HK_DOWN | HK_UP => self.volume_key(id),
            switcher::HK_NEXT | switcher::HK_BACK => self.switch_key(id == switcher::HK_BACK),
            // SAFETY: a plain call.
            HK_EXIT => unsafe { PostQuitMessage(0) },
            _ => {}
        }
    }

    fn copy_data(&mut self, lp: isize) -> isize {
        // SAFETY: the COPYDATASTRUCT user32 passes with WM_COPYDATA.
        let cds = unsafe { &*(lp as *const CopyData) };
        if cds.data != COPY_NOTIFY || cds.ptr.is_null() {
            return 0;
        }
        // SAFETY: `len` bytes at `ptr`, which user32 copied into this
        // process.
        let bytes = unsafe { core::slice::from_raw_parts(cds.ptr, cds.len as usize) };
        let units: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        let text = String::from_utf16_lossy(&units);
        let mut parts = text.splitn(2, '\0');
        let title = String::from(parts.next().unwrap_or(""));
        let body = String::from(parts.next().unwrap_or("").trim_end_matches('\0'));
        self.notify(&title, &body);
        1
    }

    /// Handles message `m` for window `h` with the state: Some(result),
    /// or None for DefWindowProc.
    fn handle(&mut self, h: usize, m: u32, wp: usize, lp: isize) -> Option<isize> {
        if h == self.main && m == self.shell_msg && m != 0 {
            self.hook(wp as u64, lp as usize);
            return Some(0);
        }
        match m {
            WM_PAINT => self.paint(h),
            WM_APP_SOUND if h == self.main => {
                sound::seen();
                self.read_sound();
            }
            WM_MOUSEWHEEL if h == self.dock => {
                if self.hover == Some(Item::Speaker) {
                    self.wheel_speaker(notches(wp));
                }
            }
            _ if h == self.switcher.hwnd => {
                if !self.switcher_message(m, wp, lp) {
                    return None;
                }
            }
            _ if h == self.volume && m != WM_APP_HIDE => {
                if !self.volume_message(m, wp, lp) {
                    return None;
                }
            }
            WM_TIMER | WM_LBUTTONUP if h == self.level => {
                // SAFETY: a plain call.
                unsafe { KillTimer(h, TIMER_LEVEL) };
                self.hide(h);
            }
            ua_hotkey if ua_hotkey == ua::WM_HOTKEY && h == self.main => self.hot_key(wp as i32),
            WM_COPYDATA if h == self.main => return Some(self.copy_data(lp)),
            WM_SETTINGCHANGE if h == self.main => self.settings_changed(),
            WM_DISPLAYCHANGE if h == self.main => self.screen_changed(),
            WM_CLOSE if h == self.main => {
                // SAFETY: a plain call.
                unsafe { PostQuitMessage(0) };
            }
            WM_APP_HIDE => {
                // Hidden unless it got the foreground back meanwhile.
                // SAFETY: a plain call.
                if unsafe { GetForegroundWindow() } != h {
                    if h == self.launcher {
                        self.hide_launcher(false);
                    } else {
                        self.hide(h);
                    }
                }
            }
            WM_MOUSEMOVE | WM_MOUSELEAVE | WM_LBUTTONDOWN | WM_LBUTTONUP if h == self.dock => self.dock_mouse(m, lp),
            WM_KEYDOWN if h == self.launcher => {
                if !self.launcher_key(wp) {
                    return None;
                }
            }
            WM_CHAR if h == self.launcher => self.launcher_char(wp as u32),
            WM_MOUSEMOVE if h == self.launcher => {
                let (x, y) = lparam_point(lp);
                if let Some(k) = self.row_at(x, y) {
                    self.select(k);
                }
            }
            WM_LBUTTONUP if h == self.launcher => {
                let (x, y) = lparam_point(lp);
                if let Some(k) = self.row_at(x, y) {
                    self.selected = k;
                    self.launch_selected();
                }
            }
            WM_KEYDOWN if h == self.panel && wp == VK_ESCAPE => self.hide(self.panel),
            WM_LBUTTONUP if h == self.panel => {
                let (x, y) = lparam_point(lp);
                if self.clear_rect.contains_point(x, y) {
                    self.notes.clear();
                    invalidate(self.panel);
                }
            }
            WM_TIMER if self.toasts.iter().any(|t| t.hwnd == h) => self.dismiss(h),
            WM_LBUTTONUP if self.toasts.iter().any(|t| t.hwnd == h) => self.dismiss(h),
            _ => return None,
        }
        Some(0)
    }
}

unsafe extern "system" fn wndproc(h: usize, m: u32, wp: usize, lp: isize) -> isize {
    let main = MAIN.load(Relaxed);
    // The windows that take the foreground: the launcher, the panels and
    // Alt+Tab's list.
    let takes = [&LAUNCHER, &PANEL, &VOLUME, &SWITCHER].iter().any(|w| w.load(Relaxed) == h);
    match m {
        WM_ERASEBKGND => return 1,
        WM_MOUSEACTIVATE if !takes => return MA_NOACTIVATE,
        WM_WINDOWPOSCHANGING if h == main && main != 0 => {
            // The wallpaper stays at the bottom.
            // SAFETY: the WINDOWPOS of WM_WINDOWPOSCHANGING.
            let p = unsafe { &mut *(lp as *mut WindowPos) };
            if p.flags & SWP_NOZORDER == 0 {
                p.after = HWND_BOTTOM;
            }
        }
        WM_ACTIVATE if takes && wp & 0xFFFF == 0 => {
            // Losing the foreground: hidden, once the handler that took
            // it away (maybe the shell's own) is done.
            // SAFETY: a plain call.
            unsafe { PostMessageW(h, WM_APP_HIDE, 0, 0) };
        }
        _ => {}
    }
    if let Some(Some(r)) = with(|s| s.handle(h, m, wp, lp)) {
        return r;
    }
    // SAFETY: the message as it came.
    unsafe { DefWindowProcW(h, m, wp, lp) }
}

unsafe extern "system" fn enum_window(h: usize, _: isize) -> i32 {
    with(|s| s.add_window(h));
    1
}

fn create(class: &str, name: &str, ex: u32) -> usize {
    let (c, n) = (wide(class), wide(name));
    // SAFETY: terminated strings.
    unsafe { CreateWindowExW(ex, c.as_ptr(), n.as_ptr(), WS_POPUP, 0, 0, 0, 0, 0, 0, GetModuleHandleW(0), 0) }
}

/// Runs the shell until it is told to end (WM_CLOSE to its main window:
/// `opshell exit`). Returns the exit code.
pub fn run() -> u32 {
    let instance = unsafe { GetModuleHandleW(0) };
    let cursor = unsafe { LoadCursorW(0, IDC_ARROW) };
    for name in [MAIN_CLASS, PANEL_CLASS] {
        let n = wide(name);
        let c = WndClass { style: 0, wndproc, cls_extra: 0, wnd_extra: 0, instance, icon: 0, cursor, background: 0, menu_name: 0, class_name: n.as_ptr() };
        // SAFETY: a WNDCLASSW whose name lives through the call.
        if unsafe { RegisterClassW(&c) } == 0 {
            say!("opshell: cannot register the window class {name}");
            return 1;
        }
    }
    if unsafe { FindWindowW(wide(MAIN_CLASS).as_ptr(), core::ptr::null()) } != 0 {
        say!("opshell: a shell runs already");
        return 1;
    }
    let main = create(MAIN_CLASS, "Desktop", WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE);
    let dock = create(PANEL_CLASS, "Dock", WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE);
    let launcher = create(PANEL_CLASS, "Launcher", WS_EX_TOPMOST | WS_EX_TOOLWINDOW);
    let panel = create(PANEL_CLASS, "Notifications", WS_EX_TOPMOST | WS_EX_TOOLWINDOW);
    let volume = create(PANEL_CLASS, "Volume", WS_EX_TOPMOST | WS_EX_TOOLWINDOW);
    let level = create(PANEL_CLASS, "Level", WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE);
    let switcher = create(PANEL_CLASS, "Windows", WS_EX_TOPMOST | WS_EX_TOOLWINDOW);
    if [main, dock, launcher, panel, volume, level, switcher].contains(&0) {
        say!("opshell: cannot create its windows");
        return 1;
    }
    compose(main, 0, 0, ua::TRANSITION_NONE);
    compose(dock, ua::CA_ALPHA | ua::CA_GLASS | ua::CA_SHADOW, t::DOCK_RADIUS, ua::TRANSITION_RISE);
    compose(launcher, ua::CA_ALPHA | ua::CA_GLASS | ua::CA_SHADOW, t::PANEL_RADIUS, ua::TRANSITION_POP);
    compose(panel, ua::CA_ALPHA | ua::CA_GLASS | ua::CA_SHADOW, t::PANEL_RADIUS, ua::TRANSITION_SLIDE);
    compose(volume, ua::CA_ALPHA | ua::CA_GLASS | ua::CA_SHADOW, t::PANEL_RADIUS, ua::TRANSITION_POP);
    compose(level, ua::CA_ALPHA | ua::CA_GLASS | ua::CA_SHADOW, t::PANEL_RADIUS, ua::TRANSITION_POP);
    compose(switcher, ua::CA_ALPHA | ua::CA_GLASS | ua::CA_SHADOW, t::PANEL_RADIUS, ua::TRANSITION_NONE);
    MAIN.store(main, Relaxed);
    VOLUME.store(volume, Relaxed);
    LAUNCHER.store(launcher, Relaxed);
    PANEL.store(panel, Relaxed);
    SWITCHER.store(switcher, Relaxed);
    if let Some(set) = restore_mode() {
        say!("opshell: the screen's stored mode {}", if set { "is set" } else { "was refused" });
    }
    let (w, h) = screen_size();
    // The work area: the screen less the dock's room.
    keep_dock_free((w, h));
    // SAFETY: plain calls.
    let shell_msg = unsafe {
        RegisterShellHookWindow(main);
        RegisterWindowMessageW(wide("SHELLHOOK").as_ptr())
    };
    keep_modes();
    let look = Look::read();
    look.publish();
    let t0 = now_us();
    let wallpaper = opos_gfx::wallpaper::draw(look.wallpaper, w as u32, h as u32);
    let wallpaper_us = now_us() - t0;
    let programs = programs::load();
    let s = Shell {
        w,
        h,
        painter: Painter::new(),
        programs,
        launched: Vec::new(),
        windows: Vec::new(),
        active: 0,
        shell_msg,
        pid: window_pid(main),
        main,
        dock,
        launcher,
        panel,
        items: Vec::new(),
        seps: Vec::new(),
        dock_rect: Rect::EMPTY,
        hover: None,
        pressed: None,
        tracking: false,
        query: String::new(),
        matches: Vec::new(),
        selected: 0,
        first: 0,
        before: 0,
        toasts: Vec::new(),
        notes: Vec::new(),
        unread: false,
        clear_rect: Rect::EMPTY,
        look,
        wallpaper,
        sound: Sound::new(),
        volume,
        volume_panel: Panel::default(),
        volume_tracking: false,
        level,
        switcher: switcher::Switcher::new(switcher),
    };
    let n = s.programs.len();
    // SAFETY: one thread; nothing has the state yet.
    unsafe { *SHELL.0.get() = Some(Box::new(s)) };
    // The windows there are already.
    // SAFETY: a callback of the right type.
    unsafe { EnumWindows(enum_window, 0) };
    // SAFETY: plain calls.
    unsafe {
        SetWindowPos(main, HWND_BOTTOM, 0, 0, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        with(|s| s.layout_dock());
        SetWindowPos(dock, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
        for (id, vk) in HK_SNAP {
            if RegisterHotKey(main, id, ua::MOD_WIN, vk) == 0 {
                say!("opshell: cannot register Win+{vk:#x}");
            }
        }
        if RegisterHotKey(main, HK_LAUNCHER, 0, VK_LWIN) == 0
            || RegisterHotKey(main, HK_PANEL, ua::MOD_WIN, VK_N) == 0
            || RegisterHotKey(main, HK_VOLUME, ua::MOD_CONTROL | ua::MOD_WIN, VK_V) == 0
            || RegisterHotKey(main, HK_EXIT, ua::MOD_CONTROL | ua::MOD_ALT, VK_END) == 0
        {
            say!("opshell: cannot register its hot keys");
        }
        switcher::hot_keys(main);
        for (id, vk) in [(HK_MUTE, VK_VOLUME_MUTE), (HK_DOWN, VK_VOLUME_DOWN), (HK_UP, VK_VOLUME_UP)] {
            if RegisterHotKey(main, id, 0, vk) == 0 {
                say!("opshell: cannot register the volume key {vk:#x}");
            }
        }
    }
    sound::watch(main, WM_APP_SOUND);
    say!("opshell: ready: {n} programs, {w}x{h}, wallpaper drawn in {wallpaper_us} us");
    let mut msg = Msg::default();
    // SAFETY: a MSG.
    while unsafe { GetMessageW(&mut msg, 0, 0, 0) } > 0 {
        // SAFETY: the message just taken.
        unsafe {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    // The end: the work area is the whole screen again.
    // SAFETY: plain calls.
    unsafe {
        DeregisterShellHookWindow(main);
        let (w, h) = screen_size();
        set_work_area([0, 0, w, h]);
        let toasts: Vec<usize> = with(|s| s.toasts.iter().map(|t| t.hwnd).collect()).unwrap_or_default();
        for h in toasts.into_iter().chain([switcher, level, volume, panel, launcher, dock, main]) {
            DestroyWindow(h);
        }
    }
    say!("opshell: ended");
    0
}
