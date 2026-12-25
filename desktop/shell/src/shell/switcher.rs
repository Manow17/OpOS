//! Alt+Tab: the open windows as a list in the middle of the screen, above
//! everything (a game's full-screen window too), the one that was in front
//! first. While Alt is held, Tab and Down choose the next window, Shift+Tab
//! and Up the one before, the mouse any; letting Alt go (or Enter, or a
//! click) switches to it, Escape goes back. A quick Alt+Tab is over before
//! the list shows and switches between the two latest windows.
//!
//! The list takes the foreground, as the launcher does: only so does it hear
//! that Alt went up.

use super::*;

/// Alt+Tab and Alt+Shift+Tab.
pub const HK_NEXT: i32 = 12;
pub const HK_BACK: i32 = 13;

const VK_TAB: u32 = 0x09;
const VK_MENU: usize = 0x12;
const WM_KEYUP: u32 = 0x0101;
const WM_SYSKEYDOWN: u32 = 0x0104;
const WM_SYSKEYUP: u32 = 0x0105;

const MARGIN: i32 = 10;
const ROW: i32 = 44;
/// As many windows as are shown at a time.
const ROWS: usize = 10;

/// The list while it is open.
#[derive(Default)]
pub struct Switcher {
    pub hwnd: usize,
    /// The windows, the latest first.
    list: Vec<usize>,
    chosen: usize,
    /// The window in front before.
    before: usize,
}

impl Switcher {
    pub fn new(hwnd: usize) -> Self {
        Self { hwnd, ..Self::default() }
    }
}

/// Registers the hot keys with the shell's main window.
pub fn hot_keys(main: usize) {
    for (id, mods) in [(HK_NEXT, ua::MOD_ALT), (HK_BACK, ua::MOD_ALT | ua::MOD_SHIFT)] {
        // SAFETY: a plain call.
        if unsafe { RegisterHotKey(main, id, mods, VK_TAB) } == 0 {
            say!("opshell: cannot register Alt+Tab");
        }
    }
}

fn alt_is_down() -> bool {
    // SAFETY: a plain call.
    unsafe { GetAsyncKeyState(VK_MENU as i32) < 0 }
}

unsafe extern "system" fn collect(h: usize, list: isize) -> i32 {
    // SAFETY: `by_age`'s vector, for as long as EnumWindows runs.
    unsafe { (*(list as *mut Vec<usize>)).push(h) };
    1
}

impl Shell {
    /// The windows the dock lists, the one in front first, then as they
    /// lie on each other.
    fn by_age(&self) -> Vec<usize> {
        let mut all: Vec<usize> = Vec::new();
        // SAFETY: a callback of the right type, and its vector.
        unsafe { EnumWindows(collect, &mut all as *mut Vec<usize> as isize) };
        all.retain(|h| self.windows.iter().any(|w| w.hwnd == *h));
        if let Some(i) = all.iter().position(|&h| h == self.active) {
            let h = all.remove(i);
            all.insert(0, h);
        }
        all
    }

    /// Alt+Tab (`back`: with Shift).
    pub fn switch_key(&mut self, back: bool) {
        if !self.visible(self.switcher.hwnd) {
            self.open_switcher();
        }
        self.step(back);
        // Let go already, before the list could hear of it.
        if !alt_is_down() {
            self.close_switcher(true);
        }
    }

    fn open_switcher(&mut self) {
        let list = self.by_age();
        if list.is_empty() {
            return;
        }
        self.hide_launcher(false);
        // SAFETY: a plain call.
        let before = unsafe { GetForegroundWindow() };
        // With no window in front, the first is the next one.
        let chosen = if list[0] == self.active { 0 } else { list.len() - 1 };
        self.switcher = Switcher { list, chosen, before, ..self.switcher };
        let r = self.switcher_rect();
        // SAFETY: plain calls.
        unsafe {
            SetWindowPos(self.switcher.hwnd, HWND_TOPMOST, r.x0, r.y0, r.width(), r.height(), SWP_SHOWWINDOW);
            SetForegroundWindow(self.switcher.hwnd);
        }
        say!("opshell: Alt+Tab, {} windows", self.switcher.list.len());
    }

    fn step(&mut self, back: bool) {
        let n = self.switcher.list.len();
        if n > 0 {
            self.choose((self.switcher.chosen + if back { n - 1 } else { 1 }) % n);
        }
    }

    fn choose(&mut self, i: usize) {
        self.switcher.chosen = i;
        invalidate(self.switcher.hwnd);
    }

    /// Closes the list and switches to the chosen window (`go`), or back.
    fn close_switcher(&mut self, go: bool) {
        let list = core::mem::take(&mut self.switcher.list);
        let to = if go { list.get(self.switcher.chosen).copied().unwrap_or(0) } else { self.switcher.before };
        // SAFETY: plain calls.
        unsafe {
            if to != 0 && IsWindow(to) != 0 {
                if go && IsIconic(to) != 0 {
                    PostMessageW(to, WM_SYSCOMMAND, SC_RESTORE, 0);
                }
                SetForegroundWindow(to);
                say!("opshell: Alt+Tab to {to:#x}");
            }
        }
        self.hide(self.switcher.hwnd);
    }

    pub fn switcher_message(&mut self, m: u32, wp: usize, lp: isize) -> bool {
        match m {
            WM_KEYUP | WM_SYSKEYUP if wp == VK_MENU => self.close_switcher(true),
            WM_KEYDOWN | WM_SYSKEYDOWN => match wp {
                VK_RETURN => self.close_switcher(true),
                VK_ESCAPE => self.close_switcher(false),
                VK_UP => self.step(true),
                VK_DOWN => self.step(false),
                _ => return false,
            },
            WM_MOUSEMOVE | WM_LBUTTONUP => {
                if let Some(i) = self.switcher_row(lparam_point(lp)) {
                    if i != self.switcher.chosen {
                        self.choose(i);
                    }
                    if m == WM_LBUTTONUP {
                        self.close_switcher(true);
                    }
                }
            }
            // The foreground went elsewhere, unless it is back meanwhile.
            // SAFETY: a plain call.
            WM_APP_HIDE if unsafe { GetForegroundWindow() } != self.switcher.hwnd => {
                self.switcher.list.clear();
                self.hide(self.switcher.hwnd);
            }
            _ => return false,
        }
        true
    }

    /// The first window shown: the chosen one is always among them.
    fn first_row(&self) -> usize {
        (self.switcher.chosen + 1).saturating_sub(ROWS)
    }

    fn switcher_row(&self, (x, y): (i32, i32)) -> Option<usize> {
        let k = (y - MARGIN) / ROW;
        let i = self.first_row() + k as usize;
        (x >= MARGIN && x < t::LAUNCHER_WIDTH - MARGIN && y >= MARGIN && k < ROWS as i32 && i < self.switcher.list.len()).then_some(i)
    }

    fn switcher_rect(&self) -> Rect {
        let h = 2 * MARGIN + ROW * self.switcher.list.len().min(ROWS) as i32;
        Rect::new((self.w - t::LAUNCHER_WIDTH) / 2, (self.h - h) / 2, t::LAUNCHER_WIDTH, h)
    }

    pub fn draw_switcher(&mut self) -> Image {
        let r = self.switcher_rect();
        let mut img = Image::new(r.width() as u32, r.height() as u32, 0);
        let p = self.look.colors();
        paint::clear(&mut img, p.panel_tint);
        self.painter.rim(&mut img, Rect::new(0, 0, r.width(), r.height()), t::PANEL_RADIUS, p.rim);
        let first = self.first_row();
        for (k, &h) in self.switcher.list.iter().skip(first).take(ROWS).enumerate() {
            let row = Rect::new(MARGIN, MARGIN + k as i32 * ROW, r.width() - 2 * MARGIN, ROW);
            if first + k == self.switcher.chosen {
                self.painter.round(&mut img, row, 8, (self.look.accent() & 0xFF_FFFF) | (p.item_selected_alpha << 24));
            }
            let Some(w) = self.windows.iter().find(|w| w.hwnd == h) else { continue };
            let program = w.program.as_deref().unwrap_or(&w.title);
            paint::tile(&mut self.painter, &mut img, Rect::new(row.x0 + 10, row.y0 + 8, 28, 28), program);
            let text = Rect::from_edges(row.x0, row.y0, row.x1 - 12, row.y1);
            self.painter.text(&mut img, &w.title, row.x0 + 50, row.y0 + 28, t::SHELL_TITLE_PPEM, false, p.shell_text, text);
        }
        img
    }
}
