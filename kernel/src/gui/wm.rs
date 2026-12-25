//! Windows and window classes: the kernel half of user32 (win32k's role
//! on Windows). All of it lives in one table under one lock, as win32k
//! keeps it under its one big lock: HWNDs are valid in every process, and
//! a window's parent, owner, children, styles and rectangles are read and
//! changed by every thread.
//!
//! The kernel only keeps the objects and their relationships; messages
//! are user32's business (it sends WM_NCCREATE, WM_DESTROY and the rest in
//! Windows's order through the queues in [`super::queue`]).
//!
//! Rules measured on Windows 11 and followed here:
//!
//! * A new top-level window goes on top of the z-order (below topmost
//!   windows unless it is one), a new child at the bottom of its siblings
//!   (so GW_CHILD is the first child made, as in dialogs).
//! * Top-level windows always have WS_CLIPSIBLINGS; overlapped ones (not
//!   WS_POPUP, not WS_CHILD) get WS_CAPTION. WS_EX_WINDOWEDGE goes with
//!   WS_DLGFRAME, WS_THICKFRAME or WS_EX_DLGMODALFRAME and only with them.
//!   WS_CHILD | WS_POPUP is a popup.
//! * A window given as the parent of a window that is not a child becomes
//!   its owner (its top-level window does).
//! * Window properties are kept in the order they were set; removing one
//!   moves the last one into its place.

use super::atom::{self, AtomTable};
use super::queue::{self, Queue};
use crate::ntstatus::*;
use crate::sync::SpinLock;
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_winabi::user as abi;

pub type Rect = [i32; 4];

pub const WS_POPUP: u32 = 0x8000_0000;
pub const WS_CHILD: u32 = 0x4000_0000;
pub const WS_VISIBLE: u32 = 0x1000_0000;
pub const WS_DISABLED: u32 = 0x0800_0000;
pub const WS_CLIPSIBLINGS: u32 = 0x0400_0000;
pub const WS_CAPTION: u32 = 0x00C0_0000;
pub const WS_DLGFRAME: u32 = 0x0040_0000;
pub const WS_THICKFRAME: u32 = 0x0004_0000;
pub const WS_EX_DLGMODALFRAME: u32 = 0x1;
pub const WS_EX_TOPMOST: u32 = 0x8;
pub const WS_EX_TOOLWINDOW: u32 = 0x80;
pub const WS_MINIMIZE: u32 = 0x2000_0000;
/// SetWindowPos's special places in the z-order (`hwndInsertAfter`).
pub const HWND_BOTTOM: u64 = 1;
pub const HWND_TOPMOST: u64 = u64::MAX;
pub const HWND_NOTOPMOST: u64 = u64::MAX - 1;
pub const WS_EX_WINDOWEDGE: u32 = 0x100;
pub const WS_EX_MDICHILD: u32 = 0x40;
pub const CS_GLOBALCLASS: u32 = 0x4000;
pub const CW_USEDEFAULT: i32 = i32::MIN;

/// Win32 errors the window manager reports.
pub const ERROR_ACCESS_DENIED: u32 = 5;
pub const ERROR_INVALID_PARAMETER: u32 = 87;
pub const ERROR_INVALID_WINDOW_HANDLE: u32 = 1400;
pub const ERROR_TLW_WITH_WSCHILD: u32 = 1406;
pub const ERROR_CANNOT_FIND_WND_CLASS: u32 = 1407;
pub const ERROR_CLASS_ALREADY_EXISTS: u32 = 1410;
pub const ERROR_CLASS_DOES_NOT_EXIST: u32 = 1411;
pub const ERROR_CLASS_HAS_WINDOWS: u32 = 1412;
pub const ERROR_INVALID_INDEX: u32 = 1413;

fn werr(e: u32) -> NtStatus {
    abi::win32_error(e)
}

/// How deep windows nest: a top-level window and 49 children each inside
/// the last (measured: the 50th child, and SetParent below the 49th, fail
/// with ERROR_INVALID_PARAMETER). Painting and destroying walk the tree.
const MAX_DEPTH: usize = 50;

const DESKTOP_INDEX: u16 = 1;
const MESSAGE_INDEX: u16 = 2;
/// The desktop window and the parent of message-only windows.
pub const DESKTOP: u32 = 0x0001_0000 | DESKTOP_INDEX as u32;
pub const MESSAGE_ROOT: u32 = 0x0001_0000 | MESSAGE_INDEX as u32;
const FIRST_INDEX: u16 = 3;
/// Most bytes of extra memory a class or window may ask for.
const MAX_EXTRA: i32 = 40_000;

// GCL_* and GWL_* indices.
const GCLP_MENUNAME: i32 = -8;
const GCLP_HBRBACKGROUND: i32 = -10;
const GCLP_HCURSOR: i32 = -12;
const GCLP_HICON: i32 = -14;
const GCLP_HMODULE: i32 = -16;
const GCL_CBWNDEXTRA: i32 = -18;
const GCL_CBCLSEXTRA: i32 = -20;
const GCLP_WNDPROC: i32 = -24;
const GCL_STYLE: i32 = -26;
const GCW_ATOM: i32 = -32;
const GCLP_HICONSM: i32 = -34;
pub const GWLP_WNDPROC: i32 = -4;
pub const GWLP_HINSTANCE: i32 = -6;
pub const GWLP_HWNDPARENT: i32 = -8;
pub const GWLP_ID: i32 = -12;
/// OpOS's own: a top-level window's menu (user32's SetMenu).
pub const GWLP_MENU: i32 = -0x4D45_4E55;
pub const GWL_STYLE: i32 = -16;
pub const GWL_EXSTYLE: i32 = -20;
pub const GWLP_USERDATA: i32 = -21;

pub struct Class {
    pub pid: u64,
    pub atom: u16,
    pub name: Vec<u16>,
    pub info: abi::ClassInfo,
    pub extra: Vec<u8>,
    /// Windows of the class that exist.
    pub windows: usize,
}

pub struct Window {
    pub hwnd: u32,
    pub tid: u64,
    pub pid: u64,
    pub queue: Arc<Queue>,
    pub class: usize,
    pub style: u32,
    pub ex_style: u32,
    /// DESKTOP or MESSAGE_ROOT for top-level windows.
    pub parent: u32,
    pub owner: u32,
    /// Children in z-order, top first.
    pub children: Vec<u32>,
    pub wndproc: u64,
    pub unicode: bool,
    pub instance: u64,
    pub id: u64,
    pub user_data: u64,
    pub extra: Vec<u8>,
    pub text: Vec<u16>,
    /// (atom, data, the atom was added for this property).
    pub props: Vec<(u16, u64, bool)>,
    /// Relative to the parent's client area.
    pub window: Rect,
    pub client: Rect,
    /// abi::DESTROYING, NEED_SIZE, LEGACY_FRAME.
    pub flags: u32,
    /// What the frame shows (abi::FRAME_*).
    pub frame: u32,
    /// Counts changes of `text` (the compositor's caption follows it).
    pub text_serial: u32,
    /// The update region (client coordinates) and abi::UPDATE_* flags.
    pub update: opos_gdi::Rgn,
    pub paint: u32,
    /// A visible top-level window's pixels ([`super::paint`]).
    pub surface: Option<alloc::boxed::Box<super::paint::Surface>>,
    /// How the compositor shows it (`abi::CA_*` with radius and
    /// transition), where it minimizes to, and its snap preview (screen;
    /// empty: none).
    pub compose: u32,
    pub min_rect: Rect,
    pub preview: Rect,
    /// The shell hook was told it is on the screen (HSHELL_WINDOWCREATED).
    pub announced: bool,
    /// Those that present its pictures.
    pub chains: crate::gpu::chain::Links,
}

/// A hot key (RegisterHotKey): WM_HOTKEY goes to `hwnd` (0: the thread
/// `tid`) when `vk` goes down with exactly the modifiers `mods`.
pub struct HotKey {
    pub hwnd: u32,
    pub tid: u64,
    pub queue: Arc<Queue>,
    pub id: i32,
    pub mods: u32,
    pub vk: u8,
}

struct Slot {
    generation: u16,
    window: Option<alloc::boxed::Box<Window>>,
}

pub struct Wm {
    slots: Vec<Slot>,
    free: Vec<u16>,
    classes: Vec<Option<Class>>,
    desktop_children: Vec<u32>,
    message_children: Vec<u32>,
    pub user_atoms: AtomTable,
    pub global_atoms: AtomTable,
    cascade: i32,
    /// Active and focus windows by thread ([`super::paint`]).
    pub threads: alloc::collections::BTreeMap<u64, super::paint::ThreadUi>,
    /// The foreground window and its thread (0: none).
    pub foreground: u32,
    pub fg_thread: u64,
    /// The thread that got the last input event (a key, a mouse button,
    /// a hot key): it may take the foreground (as Windows lets the
    /// process that received the last input event set the foreground
    /// window).
    pub input_thread: u64,
    /// The cursor, the keyboard and mouse tracking ([`super::router`]).
    pub input: super::router::State,
    /// The pictures of programs' own cursors ([`super::cursors`]).
    pub cursors: super::cursors::Table,
    /// What programs registered for raw input ([`super::rawinput`]).
    pub raw: super::rawinput::Table,
    /// Hot keys, in the order they were registered.
    pub hotkeys: Vec<HotKey>,
    /// Shell hook windows (RegisterShellHookWindow) and the message they
    /// get ("SHELLHOOK"'s atom; 0 until the first registers).
    pub shell_hooks: Vec<u32>,
    pub shell_msg: u16,
    /// The work area (None: the screen).
    pub work_area: Option<Rect>,
    /// The clipboard ([`super::clipboard`]).
    pub clip: super::clipboard::Clipboard,
}

pub static WM: SpinLock<Wm> = SpinLock::new(Wm {
    slots: Vec::new(),
    free: Vec::new(),
    classes: Vec::new(),
    desktop_children: Vec::new(),
    message_children: Vec::new(),
    user_atoms: AtomTable::new(),
    global_atoms: AtomTable::new(),
    cascade: 0,
    threads: alloc::collections::BTreeMap::new(),
    foreground: 0,
    fg_thread: 0,
    input_thread: 0,
    input: super::router::State::new(),
    cursors: super::cursors::Table::new(),
    raw: super::rawinput::Table::new(),
    hotkeys: Vec::new(),
    shell_hooks: Vec::new(),
    shell_msg: 0,
    work_area: None,
    clip: super::clipboard::Clipboard::new(),
});

/// The screen's size (the display's mode, else 1024x768).
pub fn screen() -> (i32, i32) {
    crate::gui::display::get().map_or((1024, 768), |d| {
        let i = d.info(false);
        (i.width as i32, i.height as i32)
    })
}

/// The screen has another size: the work area and the windows follow.
#[allow(dead_code)] // Phase 8's pieces 14 and 23
pub fn screen_changed() {
    super::resize::changed(&mut WM.lock());
}

fn is_child(style: u32) -> bool {
    style & (WS_CHILD | WS_POPUP) == WS_CHILD
}

/// WS_EX_WINDOWEDGE as Windows sets it for these styles.
pub fn window_edge(style: u32, ex: u32) -> u32 {
    if style & (WS_DLGFRAME | WS_THICKFRAME) != 0 || ex & WS_EX_DLGMODALFRAME != 0 { ex | WS_EX_WINDOWEDGE } else { ex & !WS_EX_WINDOWEDGE }
}

/// The 32 significant bits of a handle (Windows ignores the high half of
/// HWNDs, which programs sign-extend).
fn handle32(h: u64) -> Option<u32> {
    let hi = h >> 32;
    (hi == 0 || hi == 0xFFFF_FFFF).then_some(h as u32)
}

/// Where a class lookup searches.
pub struct Lookup<'a> {
    pub name: Option<&'a [u16]>,
    pub atom: u16,
    pub instance: u64,
    pub pid: u64,
}

impl Wm {
    // ----------------------------------------------------------- slots ----

    pub fn get(&self, h: u64) -> Option<&Window> {
        let h = handle32(h)?;
        let s = self.slots.get(usize::from(h as u16))?;
        let w = s.window.as_deref()?;
        (w.hwnd == h).then_some(w)
    }

    pub fn get_mut(&mut self, h: u64) -> Option<&mut Window> {
        let h = handle32(h)?;
        let s = self.slots.get_mut(usize::from(h as u16))?;
        let w = s.window.as_deref_mut()?;
        (w.hwnd == h).then_some(w)
    }

    /// The window `h` or ERROR_INVALID_WINDOW_HANDLE.
    pub fn window(&self, h: u64) -> Result<&Window, NtStatus> {
        self.get(h).ok_or(werr(ERROR_INVALID_WINDOW_HANDLE))
    }

    pub fn window_mut(&mut self, h: u64) -> Result<&mut Window, NtStatus> {
        self.get_mut(h).ok_or(werr(ERROR_INVALID_WINDOW_HANDLE))
    }

    /// How deep `h` is: 1 for a top-level window, 0 for the desktop.
    fn depth(&self, h: u32) -> usize {
        let mut n = 0;
        let mut cur = h;
        while let Some(w) = self.get(u64::from(cur)) {
            n += 1;
            if n > MAX_DEPTH {
                break;
            }
            cur = w.parent;
        }
        n
    }

    /// How many levels `h` and its descendants take (1: no children).
    fn height(&self, h: u32) -> usize {
        let mut most = 0;
        let mut stack = alloc::vec![(h, 1usize)];
        while let Some((x, d)) = stack.pop() {
            most = most.max(d);
            if let Some(kids) = self.children(x) {
                stack.extend(kids.iter().map(|&c| (c, d + 1)));
            }
        }
        most
    }

    /// Whether `h` names the desktop or the message-only windows' parent.
    pub fn is_root(h: u64) -> bool {
        handle32(h).is_some_and(|h| h == DESKTOP || h == MESSAGE_ROOT)
    }

    pub fn children(&self, h: u32) -> Option<&Vec<u32>> {
        match h {
            DESKTOP => Some(&self.desktop_children),
            MESSAGE_ROOT => Some(&self.message_children),
            _ => self.get(u64::from(h)).map(|w| &w.children),
        }
    }

    fn children_mut(&mut self, h: u32) -> Option<&mut Vec<u32>> {
        match h {
            DESKTOP => Some(&mut self.desktop_children),
            MESSAGE_ROOT => Some(&mut self.message_children),
            _ => self.get_mut(u64::from(h)).map(|w| &mut w.children),
        }
    }

    fn alloc_slot(&mut self) -> Result<u16, NtStatus> {
        if self.slots.is_empty() {
            self.slots.try_reserve(usize::from(FIRST_INDEX)).map_err(|_| NO_MEMORY)?;
            for _ in 0..FIRST_INDEX {
                self.slots.push(Slot { generation: 1, window: None });
            }
        }
        if let Some(i) = self.free.pop() {
            return Ok(i);
        }
        if self.slots.len() > usize::from(u16::MAX) {
            return Err(werr(1158)); // ERROR_NO_MORE_USER_HANDLES
        }
        self.slots.try_reserve(1).map_err(|_| NO_MEMORY)?;
        self.slots.push(Slot { generation: 0, window: None });
        Ok((self.slots.len() - 1) as u16)
    }

    /// The screen position of `h`'s client area (0,0 for the roots).
    pub fn origin(&self, h: u32) -> (i32, i32) {
        let mut x = 0;
        let mut y = 0;
        let mut cur = h;
        while let Some(w) = self.get(u64::from(cur)) {
            x += w.client[0];
            y += w.client[1];
            cur = w.parent;
        }
        (x, y)
    }

    /// The window and client rectangles of `w` on the screen.
    pub fn screen_rects(&self, w: &Window) -> (Rect, Rect) {
        let (x, y) = self.origin(w.parent);
        let sh = |r: Rect| [r[0] + x, r[1] + y, r[2] + x, r[3] + y];
        (sh(w.window), sh(w.client))
    }

    // --------------------------------------------------------- classes ----

    fn class_index(&self, l: &Lookup) -> Option<usize> {
        let matches = |c: &Class| {
            c.pid == l.pid
                && match l.name {
                    Some(n) => atom::same_name(&c.name, n),
                    None => c.atom == l.atom,
                }
        };
        let system = |c: &Class| c.info.flags & abi::SYSTEM_CLASS != 0;
        // Instance 0 asks for user32's own classes.
        if l.instance == 0 {
            return self.classes.iter().position(|c| c.as_ref().is_some_and(|c| matches(c) && system(c)));
        }
        // A local class of the module, then an application global class,
        // then one of user32's.
        let local = self.classes.iter().position(|c| c.as_ref().is_some_and(|c| matches(c) && !system(c) && c.info.style & CS_GLOBALCLASS == 0 && c.info.instance == l.instance));
        local
            .or_else(|| self.classes.iter().position(|c| c.as_ref().is_some_and(|c| matches(c) && !system(c) && c.info.style & CS_GLOBALCLASS != 0)))
            .or_else(|| self.classes.iter().position(|c| c.as_ref().is_some_and(|c| matches(c) && system(c))))
    }

    pub fn class(&self, i: usize) -> &Class {
        self.classes[i].as_ref().expect("window of a freed class")
    }

    /// RegisterClassEx.
    pub fn register_class(&mut self, pid: u64, info: &abi::ClassInfo, name: &[u16]) -> Result<u16, NtStatus> {
        if name.is_empty() || name.len() > atom::MAX_NAME || !(0..=MAX_EXTRA).contains(&info.cls_extra) || !(0..=MAX_EXTRA).contains(&info.wnd_extra) {
            return Err(werr(ERROR_INVALID_PARAMETER));
        }
        // A global class clashes with any class of the name, a local one
        // with the module's own and the global ones.
        // user32's own classes clash only with each other (a program's class
        // of the name is found first).
        let global = info.style & CS_GLOBALCLASS != 0;
        let sys = info.flags & abi::SYSTEM_CLASS != 0;
        let clash = self.classes.iter().flatten().any(|c| {
            c.pid == pid
                && atom::same_name(&c.name, name)
                && (sys == (c.info.flags & abi::SYSTEM_CLASS != 0))
                && (sys || global || c.info.style & CS_GLOBALCLASS != 0 || c.info.instance == info.instance)
        });
        if clash {
            return Err(werr(ERROR_CLASS_ALREADY_EXISTS));
        }
        let mut extra = Vec::new();
        extra.try_reserve_exact(info.cls_extra as usize).map_err(|_| NO_MEMORY)?;
        extra.resize(info.cls_extra as usize, 0);
        let mut copy = Vec::new();
        copy.try_reserve_exact(name.len()).map_err(|_| NO_MEMORY)?;
        copy.extend_from_slice(name);
        let slot = match self.classes.iter().position(Option::is_none) {
            Some(i) => i,
            None => {
                self.classes.try_reserve(1).map_err(|_| NO_MEMORY)?;
                self.classes.push(None);
                self.classes.len() - 1
            }
        };
        let a = self.user_atoms.add(name)?;
        let mut info = *info;
        info.atom = u32::from(a);
        self.classes[slot] = Some(Class { pid, atom: a, name: copy, info, extra, windows: 0 });
        Ok(a)
    }

    /// UnregisterClass.
    pub fn unregister_class(&mut self, l: &Lookup) -> Result<(), NtStatus> {
        let i = self.class_index(l).ok_or(werr(ERROR_CLASS_DOES_NOT_EXIST))?;
        if self.class(i).windows > 0 {
            return Err(werr(ERROR_CLASS_HAS_WINDOWS));
        }
        let c = self.classes[i].take().unwrap();
        self.user_atoms.delete(c.atom);
        Ok(())
    }

    /// GetClassInfoEx: instance 0 asks for user32's own classes.
    pub fn class_info(&self, l: &Lookup) -> Result<abi::ClassInfo, NtStatus> {
        let i = self.class_index(l).ok_or(werr(ERROR_CLASS_DOES_NOT_EXIST))?;
        Ok(self.class(i).info)
    }

    /// GetClassLong/SetClassLong of window `h`'s class. `size` is the
    /// width the caller reads or writes (2, 4 or 8). Returns the old value
    /// and, for the window procedure, whether it is Unicode.
    pub fn class_long(&mut self, h: u64, index: i32, value: u64, set: bool, size: u32, ansi_new: bool) -> Result<(u64, bool), NtStatus> {
        let ci = self.window(h)?.class;
        let c = self.classes[ci].as_mut().unwrap();
        let unicode = c.info.flags & abi::UNICODE != 0;
        if index >= 0 {
            let at = index as usize;
            let n = size as usize;
            if at + n > c.extra.len() {
                return Err(werr(ERROR_INVALID_INDEX));
            }
            let mut old = [0u8; 8];
            old[..n].copy_from_slice(&c.extra[at..at + n]);
            if set {
                c.extra[at..at + n].copy_from_slice(&value.to_le_bytes()[..n]);
            }
            return Ok((u64::from_le_bytes(old), unicode));
        }
        let i = &mut c.info;
        let field: &mut u64 = match index {
            GCLP_MENUNAME => &mut i.menu_name,
            GCLP_HBRBACKGROUND => &mut i.background,
            GCLP_HCURSOR => &mut i.cursor,
            GCLP_HICON => &mut i.icon,
            GCLP_HMODULE => &mut i.instance,
            GCLP_HICONSM => &mut i.icon_small,
            GCLP_WNDPROC => {
                let old = i.wndproc;
                if set {
                    i.wndproc = value;
                    i.flags = if ansi_new { i.flags & !abi::UNICODE } else { i.flags | abi::UNICODE };
                }
                return Ok((old, unicode));
            }
            GCL_CBWNDEXTRA | GCL_CBCLSEXTRA | GCL_STYLE | GCW_ATOM => {
                let (old, slot): (u64, Option<&mut i32>) = match index {
                    GCL_CBWNDEXTRA => (i.wnd_extra as u64, Some(&mut i.wnd_extra)),
                    GCL_CBCLSEXTRA => (i.cls_extra as u64, None),
                    GCL_STYLE => (u64::from(i.style), None),
                    _ => (u64::from(c.atom), None),
                };
                if set {
                    match (index, slot) {
                        (GCL_CBWNDEXTRA, Some(s)) => *s = (value as i32).clamp(0, MAX_EXTRA),
                        (GCL_STYLE, _) => i.style = value as u32,
                        (GCW_ATOM, _) | (GCL_CBCLSEXTRA, _) => return Err(werr(ERROR_INVALID_INDEX)),
                        _ => {}
                    }
                }
                return Ok((old, unicode));
            }
            _ => return Err(werr(ERROR_INVALID_INDEX)),
        };
        let old = *field;
        if set {
            *field = value;
        }
        Ok((old, unicode))
    }

    /// The class name of window `h`.
    pub fn class_name(&self, h: u64) -> Result<&[u16], NtStatus> {
        Ok(&self.class(self.window(h)?.class).name)
    }

    /// Frees the classes of process `pid` as it ends.
    pub fn process_ending(&mut self, pid: u64) {
        self.clip.process_gone(pid);
        self.raw.process_gone(pid);
        self.cursors.process_gone(pid);
        for i in 0..self.classes.len() {
            if self.classes[i].as_ref().is_some_and(|c| c.pid == pid) {
                let c = self.classes[i].take().unwrap();
                self.user_atoms.delete(c.atom);
            }
        }
    }

    // -------------------------------------------------------- creation ----

    /// CreateWindowEx's kernel half: checks the class and parent, makes the
    /// window and links it in. `exe` is the program's module (what an
    /// instance of 0 finds classes with).
    pub fn create(&mut self, p: &mut abi::CreateParams, l: &Lookup, q: &Arc<Queue>) -> Result<(), NtStatus> {
        let ci = self.class_index(l).ok_or(werr(ERROR_CANNOT_FIND_WND_CLASS))?;
        let style_in = p.style;
        let child = is_child(style_in);
        if p.ex_style & WS_EX_MDICHILD != 0 {
            return Err(werr(ERROR_INVALID_PARAMETER));
        }
        let (parent, owner, cs_parent) = if p.parent == abi::MESSAGE_PARENT {
            (MESSAGE_ROOT, 0, u64::from(MESSAGE_ROOT))
        } else if p.parent != 0 {
            let given = self.window(p.parent).map(|w| w.hwnd).or_else(|e| if Self::is_root(p.parent) { Ok(p.parent as u32) } else { Err(e) })?;
            if child {
                if self.depth(given) >= MAX_DEPTH {
                    return Err(werr(ERROR_INVALID_PARAMETER));
                }
                (given, 0, u64::from(given))
            } else {
                let owner = if given == DESKTOP || given == MESSAGE_ROOT { 0 } else { self.root(given) };
                (DESKTOP, owner, u64::from(given))
            }
        } else if child {
            return Err(werr(ERROR_TLW_WITH_WSCHILD));
        } else {
            (DESKTOP, 0, 0)
        };
        let top = !child;
        let mut style = style_in;
        if top {
            style |= WS_CLIPSIBLINGS;
            if style & WS_POPUP == 0 {
                style |= WS_CAPTION;
            }
        }
        let ex = window_edge(style, p.ex_style);
        let cs_ex = window_edge(style_in, p.ex_style);
        // Position and size (CW_USEDEFAULT: overlapped windows get a
        // cascading default, others 0).
        let overlapped = top && style_in & WS_POPUP == 0;
        let (sw, sh) = screen();
        let (mut x, mut y, mut cx, mut cy) = (p.x, p.y, p.cx, p.cy);
        let (mut cs_cx, mut cs_cy) = (cx, cy);
        if x == CW_USEDEFAULT {
            if overlapped && parent == DESKTOP {
                let step = 26 * (self.cascade % 8) + 26;
                self.cascade += 1;
                x = step;
                y = step;
            } else {
                x = 0;
                y = 0;
            }
        }
        if cx == CW_USEDEFAULT {
            if overlapped && parent == DESKTOP {
                cx = sw * 3 / 4;
                cy = sh * 3 / 4;
            } else {
                cx = 0;
                cy = 0;
                cs_cx = 0;
                cs_cy = 0;
            }
        }
        let cx = cx.clamp(0, 0xFFFF);
        let cy = cy.clamp(0, 0xFFFF);
        let index = self.alloc_slot()?;
        let generation = {
            let s = &mut self.slots[usize::from(index)];
            s.generation = s.generation.wrapping_add(1).max(1);
            s.generation
        };
        let hwnd = (u32::from(generation) << 16) | u32::from(index);
        // Make room in the parent's list before anything is committed.
        if let Err(e) = self.children_mut(parent).unwrap().try_reserve(1) {
            self.free.push(index);
            let _ = e;
            return Err(NO_MEMORY);
        }
        let c = self.classes[ci].as_mut().unwrap();
        let mut extra = Vec::new();
        if extra.try_reserve_exact(c.info.wnd_extra as usize).is_err() {
            self.free.push(index);
            return Err(NO_MEMORY);
        }
        extra.resize(c.info.wnd_extra as usize, 0);
        c.windows += 1;
        // As SetWindowPos in user32: a place and a size have 16 bits.
        let place = |v: i32| v.clamp(i32::from(i16::MIN), i32::from(i16::MAX));
        let size = |v: i32| v.clamp(0, i32::from(u16::MAX));
        let (left, top) = (place(x), place(y));
        let rect = [left, top, left + size(cx), top + size(cy)];
        let w = Window {
            hwnd,
            tid: q.tid,
            pid: q.pid,
            queue: q.clone(),
            class: ci,
            style,
            ex_style: ex,
            parent,
            owner,
            children: Vec::new(),
            wndproc: if p.flags & abi::CREATE_ANSI != 0 && c.info.wndproc_ansi != 0 { c.info.wndproc_ansi } else { c.info.wndproc },
            unicode: c.info.flags & abi::UNICODE != 0 && !(p.flags & abi::CREATE_ANSI != 0 && c.info.wndproc_ansi != 0),
            instance: p.instance,
            id: p.menu,
            user_data: 0,
            extra,
            text: Vec::new(),
            props: Vec::new(),
            window: rect,
            client: rect,
            flags: (if overlapped { abi::NEED_SIZE } else { 0 }) | (p.flags & abi::LEGACY_FRAME),
            frame: 0,
            text_serial: 0,
            update: opos_gdi::Rgn::empty(),
            paint: 0,
            surface: None,
            compose: 0,
            min_rect: [0; 4],
            preview: [0; 4],
            announced: false,
            chains: Default::default(),
        };
        p.hwnd = u64::from(hwnd);
        p.wndproc = w.wndproc;
        p.flags = if w.unicode { abi::UNICODE } else { 0 };
        p.out_style = style;
        p.out_ex_style = ex;
        p.cs_ex_style = cs_ex;
        p.cs_parent = cs_parent;
        p.cs = [x, y, cs_cx, cs_cy];
        self.slots[usize::from(index)].window = Some(alloc::boxed::Box::new(w));
        let topmost = ex & WS_EX_TOPMOST != 0;
        let at = if child {
            self.children(parent).unwrap().len()
        } else if topmost {
            0
        } else {
            // Below the topmost windows.
            let list = self.children(parent).unwrap().clone();
            list.iter().position(|&h| self.get(u64::from(h)).is_none_or(|w| w.ex_style & WS_EX_TOPMOST == 0)).unwrap_or(list.len())
        };
        self.children_mut(parent).unwrap().insert(at, hwnd);
        let (wr, _) = self.screen_rects(self.get(u64::from(hwnd)).unwrap());
        p.window = wr;
        Ok(())
    }

    /// The top-level window `h` belongs to (itself if top-level).
    pub fn root(&self, h: u32) -> u32 {
        let mut cur = h;
        while let Some(w) = self.get(u64::from(cur)) {
            if w.parent == DESKTOP || w.parent == MESSAGE_ROOT {
                return cur;
            }
            cur = w.parent;
        }
        cur
    }

    // ----------------------------------------------------- destruction ----

    /// `h` and its descendants, parents before children (in z-order).
    pub fn tree(&self, h: u32) -> Vec<u32> {
        let mut out = Vec::new();
        let mut stack = alloc::vec![h];
        while let Some(x) = stack.pop() {
            out.push(x);
            if let Some(w) = self.get(u64::from(x)) {
                stack.extend(w.children.iter().rev());
            }
        }
        out
    }

    /// `h` and its descendants, children before parents (siblings in
    /// z-order).
    pub fn tree_post(&self, h: u32) -> Vec<u32> {
        let mut out = Vec::new();
        // (window, its children were pushed)
        let mut stack = alloc::vec![(h, false)];
        while let Some((x, expanded)) = stack.pop() {
            if expanded {
                out.push(x);
                continue;
            }
            stack.push((x, true));
            if let Some(w) = self.get(u64::from(x)) {
                stack.extend(w.children.iter().rev().map(|&c| (c, false)));
            }
        }
        out
    }

    /// The top-level windows owned by `h` that thread `tid` made, in
    /// z-order.
    pub fn owned(&self, h: u32, tid: u64) -> Vec<u32> {
        self.desktop_children.iter().chain(&self.message_children).copied().filter(|&x| self.get(u64::from(x)).is_some_and(|w| w.owner == h && w.tid == tid)).collect()
    }

    /// Frees `h` and its descendants. Returns their queues and handles, for
    /// the posted messages and timers to be dropped (outside this lock).
    pub fn free(&mut self, h: u32) -> Vec<(Arc<Queue>, u32)> {
        let Some(w) = self.get(u64::from(h)) else { return Vec::new() };
        let parent = w.parent;
        if let Some(list) = self.children_mut(parent) {
            list.retain(|&x| x != h);
        }
        let all = self.tree(h);
        let mut out = Vec::new();
        for x in all {
            let index = usize::from(x as u16);
            let Some(w) = self.slots[index].window.take() else { continue };
            self.free.push(index as u16);
            self.hotkeys.retain(|k| k.hwnd != w.hwnd);
            self.shell_hooks.retain(|&k| k != w.hwnd);
            self.clip.window_gone(w.hwnd);
            if w.announced {
                self.shell_post(abi::HSHELL_WINDOWDESTROYED, w.hwnd);
            }
            if super::paint::needs_paint(&w) {
                queue::paint_need(&w.queue, false);
            }
            self.forget_activation(w.hwnd, w.tid);
            if let Some(c) = self.classes[w.class].as_mut() {
                c.windows -= 1;
            }
            for &(a, _, owned) in &w.props {
                if owned {
                    self.global_atoms.delete(a);
                }
            }
            out.push((w.queue.clone(), w.hwnd));
        }
        super::paint::changed();
        // Windows they owned lose their owner.
        for s in &mut self.slots {
            if let Some(w) = s.window.as_deref_mut() {
                if out.iter().any(|(_, x)| *x == w.owner) {
                    w.owner = 0;
                }
            }
        }
        out
    }

    /// The windows thread `tid` made that are not inside another of its
    /// windows (their subtrees are what it owns).
    pub fn thread_windows(&self, tid: u64) -> Vec<u32> {
        self.slots.iter().filter_map(|s| s.window.as_deref()).filter(|w| w.tid == tid).map(|w| w.hwnd).collect()
    }

    // -------------------------------------------------- relationships ----

    /// GetParent's answer.
    pub fn get_parent(&self, w: &Window) -> u32 {
        if w.style & WS_CHILD != 0 && w.style & WS_POPUP == 0 {
            w.parent
        } else if w.style & WS_POPUP != 0 {
            w.owner
        } else {
            0
        }
    }

    /// GetWindow and GetAncestor and the other `REL_*` questions.
    pub fn relation(&self, h: u64, cmd: u32, arg: u64) -> Result<u64, NtStatus> {
        match cmd {
            abi::REL_DESKTOP => return Ok(u64::from(DESKTOP)),
            abi::REL_MESSAGE_ROOT => return Ok(u64::from(MESSAGE_ROOT)),
            _ => {}
        }
        if Self::is_root(h) {
            let list = self.children(h as u32).unwrap();
            return Ok(match cmd {
                5 => list.first().map_or(0, |&x| u64::from(x)),
                abi::REL_IS_CHILD => 0,
                abi::REL_DLG_ITEM => self.dlg_item(list, arg),
                0..=6 | abi::REL_PARENT | abi::REL_ROOT | abi::REL_ROOT_OWNER | abi::REL_GET_PARENT => 0,
                _ => return Err(werr(ERROR_INVALID_PARAMETER)),
            });
        }
        let w = self.window(h)?;
        let siblings = self.children(w.parent).map(Vec::as_slice).unwrap_or(&[]);
        let pos = siblings.iter().position(|&x| x == w.hwnd);
        let r = match cmd {
            0 => siblings.first().copied().unwrap_or(0),
            1 => siblings.last().copied().unwrap_or(0),
            2 => pos.and_then(|i| siblings.get(i + 1)).copied().unwrap_or(0),
            3 => pos.and_then(|i| i.checked_sub(1)).and_then(|i| siblings.get(i)).copied().unwrap_or(0),
            4 => w.owner,
            5 => w.children.first().copied().unwrap_or(0),
            6 => {
                let found = self.desktop_children.iter().copied().find(|&x| {
                    self.get(u64::from(x)).is_some_and(|o| o.owner == w.hwnd && o.style & WS_POPUP != 0 && o.style & WS_VISIBLE != 0 && o.style & WS_DISABLED == 0)
                });
                found.unwrap_or(0)
            }
            abi::REL_PARENT => w.parent,
            abi::REL_ROOT => self.root(w.hwnd),
            abi::REL_ROOT_OWNER => {
                let mut x = self.root(w.hwnd);
                loop {
                    let o = self.get(u64::from(x)).map_or(0, |w| self.get_parent(w));
                    if o == 0 || Self::is_root(u64::from(o)) {
                        break x;
                    }
                    x = self.root(o);
                }
            }
            abi::REL_GET_PARENT => self.get_parent(w),
            abi::REL_IS_CHILD => {
                let mut x = self.get(arg);
                let mut found = false;
                while let Some(c) = x {
                    if !is_child(c.style) {
                        break;
                    }
                    if u64::from(c.parent) == u64::from(w.hwnd) {
                        found = true;
                        break;
                    }
                    x = self.get(u64::from(c.parent));
                }
                u32::from(found)
            }
            abi::REL_DLG_ITEM => return Ok(self.dlg_item(&w.children, arg)),
            _ => return Err(werr(ERROR_INVALID_PARAMETER)),
        };
        Ok(u64::from(r))
    }

    fn dlg_item(&self, list: &[u32], id: u64) -> u64 {
        list.iter().copied().find(|&x| self.get(u64::from(x)).is_some_and(|c| c.id as u32 == id as u32)).map_or(0, u64::from)
    }

    /// EnumWindows, EnumChildWindows, EnumThreadWindows: a snapshot.
    pub fn list(&self, parent: u64, tid: u64, recursive: bool) -> Result<Vec<u32>, NtStatus> {
        let p = if parent == 0 {
            DESKTOP
        } else if parent == abi::MESSAGE_PARENT {
            MESSAGE_ROOT
        } else if Self::is_root(parent) {
            parent as u32
        } else {
            self.window(parent)?.hwnd
        };
        let mut out = Vec::new();
        for &c in self.children(p).unwrap() {
            if recursive {
                out.extend(self.tree(c));
            } else {
                out.push(c);
            }
        }
        if tid != 0 {
            out.retain(|&x| self.get(u64::from(x)).is_some_and(|w| w.tid == tid));
        }
        Ok(out)
    }

    /// FindWindowEx: the first child of `parent` after `after` with the
    /// class and title asked for (titles compare without case). With no
    /// parent the top-level windows are searched and then the message-only
    /// ones (as Windows's FindWindow does).
    pub fn find(&self, parent: u64, after: u64, class: Option<Option<u16>>, title: Option<&[u16]>, pid: u64) -> Result<u32, NtStatus> {
        let r = self.find_in(parent, after, class, title, pid)?;
        if r != 0 || parent != 0 {
            return Ok(r);
        }
        let after_msg = self.get(after).is_some_and(|w| w.parent == MESSAGE_ROOT);
        self.find_in(abi::MESSAGE_PARENT, if after_msg { after } else { 0 }, class, title, pid)
    }

    fn find_in(&self, parent: u64, after: u64, class: Option<Option<u16>>, title: Option<&[u16]>, pid: u64) -> Result<u32, NtStatus> {
        let p = if parent == 0 {
            DESKTOP
        } else if parent == abi::MESSAGE_PARENT {
            MESSAGE_ROOT
        } else if Self::is_root(parent) {
            parent as u32
        } else {
            self.window(parent)?.hwnd
        };
        let list = self.children(p).unwrap();
        let start = if after == 0 {
            0
        } else {
            // A window that is not a child of `parent`: nothing found.
            let a = self.window(after)?.hwnd;
            match list.iter().position(|&x| x == a) {
                Some(i) => i + 1,
                None => return Ok(0),
            }
        };
        let _ = pid;
        for &x in &list[start..] {
            let w = self.get(u64::from(x)).unwrap();
            if let Some(c) = class {
                match c {
                    Some(a) if self.class(w.class).atom == a => {}
                    _ => continue,
                }
            }
            if let Some(t) = title {
                if !atom::same_name(&w.text, t) {
                    continue;
                }
            }
            return Ok(x);
        }
        Ok(0)
    }

    // ------------------------------------------------------ properties ----

    /// SetProp: Ok(true) if it was there already (then an atom added for
    /// the call is not kept twice).
    pub fn set_prop(&mut self, h: u64, key: u16, data: u64, owned: bool) -> Result<(), NtStatus> {
        let w = self.window_mut(h)?;
        if let Some(p) = w.props.iter_mut().find(|p| p.0 == key) {
            p.1 = data;
            if owned {
                self.global_atoms.delete(key);
            }
            return Ok(());
        }
        w.props.try_reserve(1).map_err(|_| NO_MEMORY)?;
        w.props.push((key, data, owned));
        Ok(())
    }

    pub fn get_prop(&self, h: u64, key: u16) -> Result<u64, NtStatus> {
        Ok(self.window(h)?.props.iter().find(|p| p.0 == key).map_or(0, |p| p.1))
    }

    pub fn remove_prop(&mut self, h: u64, key: u16) -> Result<u64, NtStatus> {
        let w = self.window_mut(h)?;
        let Some(i) = w.props.iter().position(|p| p.0 == key) else { return Ok(0) };
        let (_, data, owned) = w.props.swap_remove(i);
        if owned {
            self.global_atoms.delete(key);
        }
        Ok(data)
    }

    // ----------------------------------------------------- positions ----

    /// Stores new rectangles (screen coordinates) and the z-order.
    pub fn set_pos(&mut self, h: u64, window: Option<Rect>, client: Option<Rect>, after: Option<u64>) -> Result<(), NtStatus> {
        let w = self.window(h)?;
        let (hwnd, parent) = (w.hwnd, w.parent);
        let (x, y) = self.origin(parent);
        // No place, summed up over all parents, may leave what an i32 holds.
        const FARTHEST: i32 = 1 << 24;
        const { assert!(FARTHEST as i64 * (MAX_DEPTH as i64 + 2) < i32::MAX as i64) };
        let near = |v: i32, origin: i32| v.saturating_sub(origin).clamp(-FARTHEST, FARTHEST);
        let rel = |r: Rect| [near(r[0], x), near(r[1], y), near(r[2], x), near(r[3], y)];
        let w = self.window_mut(h)?;
        if let Some(r) = window {
            w.window = rel(r);
        }
        if let Some(r) = client {
            w.client = rel(r);
        }
        if let Some(a) = after {
            if parent == DESKTOP {
                self.place_top_level(hwnd, a);
            } else {
                let list = self.children_mut(parent).unwrap();
                list.retain(|&x| x != hwnd);
                let at = match a {
                    0 | HWND_TOPMOST | HWND_NOTOPMOST => 0,
                    HWND_BOTTOM => list.len(),
                    a => list.iter().position(|&x| u64::from(x) == a).map_or(0, |i| i + 1),
                };
                list.insert(at, hwnd);
            }
        }
        Ok(())
    }

    /// Whether top-level window `h` is topmost.
    pub fn topmost(&self, h: u32) -> bool {
        self.get(u64::from(h)).is_some_and(|w| w.ex_style & WS_EX_TOPMOST != 0)
    }

    /// Puts top-level window `h` after `a` in the z-order, keeping the
    /// topmost windows above the others: HWND_TOP is the top of the
    /// window's own band; HWND_TOPMOST makes it topmost and HWND_NOTOPMOST
    /// not (each at the top of its band); HWND_BOTTOM makes it not
    /// topmost, at the bottom; after a window, it joins that window's
    /// band.
    fn place_top_level(&mut self, h: u32, a: u64) {
        let after_topmost = (a > HWND_BOTTOM && a < HWND_NOTOPMOST).then(|| self.topmost(a as u32));
        let topmost = match a {
            HWND_TOPMOST => true,
            HWND_NOTOPMOST | HWND_BOTTOM => false,
            0 => self.topmost(h),
            _ => after_topmost.unwrap_or(self.topmost(h)),
        };
        if let Some(w) = self.get_mut(u64::from(h)) {
            w.ex_style = if topmost { w.ex_style | WS_EX_TOPMOST } else { w.ex_style & !WS_EX_TOPMOST };
        }
        let mut list = core::mem::take(&mut self.desktop_children);
        list.retain(|&x| x != h);
        // The first window of the non-topmost band.
        let band = list.iter().position(|&x| !self.topmost(x)).unwrap_or(list.len());
        let at = match a {
            HWND_BOTTOM => list.len(),
            0 | HWND_TOPMOST | HWND_NOTOPMOST => {
                if topmost {
                    0
                } else {
                    band
                }
            }
            a => match list.iter().position(|&x| u64::from(x) == a) {
                Some(i) => i + 1,
                None if topmost => 0,
                None => band,
            },
        };
        list.insert(at, h);
        self.desktop_children = list;
    }

    // ------------------------------------------------------- the shell ----

    /// Posts the shell hook's message (`code`, window `h`) to every shell
    /// hook window.
    pub fn shell_post(&self, code: u64, h: u32) {
        if self.shell_msg == 0 {
            return;
        }
        for &k in &self.shell_hooks {
            if let Some(w) = self.get(u64::from(k)) {
                let _ = queue::post(&w.queue, k, u32::from(self.shell_msg), code, u64::from(h));
            }
        }
    }

    /// Whether the shell hook hears about window `w`: an unowned
    /// top-level window that is not a tool window.
    fn hooked(w: &Window) -> bool {
        w.parent == DESKTOP && w.owner == 0 && w.ex_style & WS_EX_TOOLWINDOW == 0
    }

    /// Tells the shell hook that top-level window `h` appeared on the
    /// screen or left it, if it did since it was last told.
    pub fn announce(&mut self, h: u32, visible: bool) {
        let Some(w) = self.get_mut(u64::from(h)) else { return };
        let show = visible && Self::hooked(w);
        if show == w.announced {
            return;
        }
        w.announced = show;
        self.shell_post(if show { abi::HSHELL_WINDOWCREATED } else { abi::HSHELL_WINDOWDESTROYED }, h);
    }

    /// Tells the shell hook that window `h`'s title or state changed (it
    /// is on the screen).
    pub fn redraw(&self, h: u32) {
        if self.get(u64::from(h)).is_some_and(|w| w.announced) {
            self.shell_post(abi::HSHELL_REDRAW, h);
        }
    }

    /// The work area: where windows are maximized and snapped.
    pub fn work_area(&self) -> Rect {
        let (w, h) = screen();
        self.work_area.unwrap_or([0, 0, w, h])
    }

    /// SetParent: returns the old parent.
    pub fn set_parent(&mut self, h: u64, parent: u64) -> Result<u32, NtStatus> {
        let w = self.window(h)?;
        let hwnd = w.hwnd;
        let old = w.parent;
        let new = if parent == 0 || Self::is_root(parent) && parent as u32 == DESKTOP {
            DESKTOP
        } else if parent == abi::MESSAGE_PARENT || Self::is_root(parent) {
            MESSAGE_ROOT
        } else {
            self.window(parent)?.hwnd
        };
        // Not into itself or a descendant, nor deeper than windows go.
        let mut x = new;
        while let Some(p) = self.get(u64::from(x)) {
            if p.hwnd == hwnd {
                return Err(werr(ERROR_INVALID_PARAMETER));
            }
            x = p.parent;
        }
        if self.depth(new) + self.height(hwnd) > MAX_DEPTH {
            return Err(werr(ERROR_INVALID_PARAMETER));
        }
        self.children_mut(new).unwrap().try_reserve(1).map_err(|_| NO_MEMORY)?;
        self.children_mut(old).unwrap().retain(|&x| x != hwnd);
        self.children_mut(new).unwrap().insert(0, hwnd);
        let w = self.get_mut(h).unwrap();
        w.parent = new;
        if new == DESKTOP || new == MESSAGE_ROOT {
            w.style |= WS_CLIPSIBLINGS;
        }
        Ok(old)
    }
}

/// Called as thread `tid` ends: its windows go (no message is sent: the
/// thread can no longer run code).
pub fn thread_ending(tid: u64) {
    let gone = {
        let mut wm = WM.lock();
        let mut gone = Vec::new();
        for h in wm.thread_windows(tid) {
            gone.extend(wm.free(h));
        }
        wm.hotkeys.retain(|k| k.tid != tid);
        wm.clip.thread_gone(tid);
        super::router::thread_gone(&mut wm, tid);
        gone
    };
    for (q, h) in &gone {
        queue::forget_window(q, *h);
    }
    super::paint::unmap_retired();
}

/// Called as process `pid` ends: its classes go.
pub fn process_ending(pid: u64) {
    WM.lock().process_ending(pid);
}
