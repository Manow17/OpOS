//! One console in one window: the Terminal hosts console `id` (it opens
//! `\Device\Console\Host\<id>`), shows the console's window of its active
//! screen buffer, sends what is typed, and closes when the last process
//! has left the console.
//!
//! * The host handle is signaled when something to show changed; the
//!   Terminal then takes a snapshot of the rows it shows (at most one a
//!   frame, 16 ms) and draws the cells that changed (see `grid`).
//! * Its window title is the console's title, set once the picture that
//!   goes with it has been painted (the GUI tests wait for a title to know
//!   that what a command wrote is on the screen).
//! * The mouse wheel shows rows above the console's window (three a
//!   notch); typing or new output goes back to it.
//! * Resizing the window resizes the console's window (and buffer width).
//! * Selecting (as Windows's console and Windows Terminal do): dragging
//!   with the left button selects text along the lines (with Alt, a
//!   block); Shift+click extends the selection, a double click selects a
//!   word; Ctrl+Shift+M starts mark mode, where the arrows, Home, End and
//!   the page keys move the mark and select with Shift. Enter, Ctrl+C
//!   while something is selected and Ctrl+Shift+C copy it to the
//!   clipboard (CF_UNICODETEXT) and end the selection, as the right
//!   button does; Escape ends it, other keys end it and are typed. While
//!   selecting the caption is "Select - " (or "Mark - ") and the title,
//!   as Windows's console shows it.
//! * Pasting: Ctrl+V, Ctrl+Shift+V, Shift+Insert and the right button
//!   (with nothing selected) type the clipboard's text into the console.
//! * Closing the window sends CTRL_CLOSE_EVENT to the processes attached;
//!   those still there three seconds later are ended.
//! * When it ends it logs OPOS-METRIC terminal_redraw: how long its
//!   redraws took (snapshot, drawing and painting), those that scrolled
//!   the picture apart.

use crate::grid::{Cell, Grid, PAD};
use crate::keys::{self, Keys};
use crate::select::{self, Pos, Selection};
use crate::sys::{self, Msg, PaintStruct, WndClass, wide};
use crate::say;
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::cell::UnsafeCell;
use opos_winabi::console as C;

const CLASS: &str = "OpOS Terminal";
const WS_OVERLAPPEDWINDOW: u32 = 0x00CF_0000;
const CW_USEDEFAULT: i32 = i32::MIN;
const WM_DESTROY: u32 = 0x0002;
const WM_SIZE: u32 = 0x0005;
const WM_PAINT: u32 = 0x000F;
const WM_CLOSE: u32 = 0x0010;
const WM_QUIT: u32 = 0x0012;
const WM_TIMER: u32 = 0x0113;
const WM_MOUSEWHEEL: u32 = 0x020A;
const WM_MOUSEMOVE: u32 = 0x0200;
const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_LBUTTONDBLCLK: u32 = 0x0203;
const WM_RBUTTONDOWN: u32 = 0x0204;
const WM_CAPTURECHANGED: u32 = 0x0215;
const MK_SHIFT: usize = 0x04;
const CS_DBLCLKS: u32 = 0x0008;
/// COMMON_LVB_REVERSE_VIDEO: how a selected cell is drawn.
const REVERSE: u16 = 0x4000;
/// The most text a paste types.
const MAX_PASTE: usize = 64 * 1024;
const PM_REMOVE: u32 = 1;
const QS_ALLINPUT: u32 = 0x04FF;
const WAIT_OBJECT_0: u32 = 0;
const INFINITE: u32 = u32::MAX;
const IDC_IBEAM: usize = 32513;
const SW_SHOW: i32 = 5;
/// The timer that ends what CTRL_CLOSE_EVENT did not.
const CLOSE_TIMER: usize = 1;
const CLOSE_GRACE_MS: u32 = 3000;
/// Least time between two redraws.
const FRAME_US: u64 = 16_000;
/// The window's first size, in cells.
const COLUMNS: i32 = 100;
const ROWS: i32 = 30;

struct Stats {
    /// Each redraw's time (snapshot to painted), and whether it scrolled.
    us: Vec<(u32, bool)>,
    /// Summed over the redraws: taking the snapshot, drawing the cells,
    /// waiting for WM_PAINT, copying the picture to the window.
    snapshot_us: u64,
    draw_us: u64,
    wait_us: u64,
    blit_us: u64,
    started: u64,
}

/// What the last snapshot showed: the buffer's size, the cursor, and the
/// cell in the grid's top left corner.
#[derive(Clone, Copy, Default)]
struct View {
    size: (i32, i32),
    cursor: Pos,
    first_row: i32,
    first_col: i32,
}

struct Term {
    host: usize,
    hwnd: usize,
    grid: Grid,
    keys: Keys,
    /// Rows shown above the console's window (the wheel).
    back: i32,
    /// The console's window and buffer as last seen.
    window_top: i32,
    view: View,
    /// The cells of the last snapshot, as the console has them.
    cells: Vec<Cell>,
    /// The selection, mark mode, and where the left button went down (and
    /// whether Alt was held) while it is held.
    sel: Option<Selection>,
    mark: bool,
    press: Option<(Pos, bool)>,
    /// Keys whose press the Terminal kept: their release goes too.
    kept: [bool; 256],
    /// The console's title (the caption adds what selecting shows).
    title: Vec<u16>,
    title_serial: u32,
    /// A title to set once the picture is painted.
    pending_title: Option<Vec<u16>>,
    closing: bool,
    /// The console has had processes and has none now.
    done: bool,
    reply: Vec<u8>,
    stats: Stats,
    /// When the redraw being painted began (and whether it scrolled), and
    /// when it asked for WM_PAINT.
    redraw: Option<(u64, bool, u64)>,
}

struct State(UnsafeCell<Option<Box<Term>>>, UnsafeCell<bool>);

// SAFETY: the Terminal has one thread.
unsafe impl Sync for State {}

static TERM: State = State(UnsafeCell::new(None), UnsafeCell::new(false));

/// Runs `f` on the Terminal's state, unless it is in use already (a
/// message sent while `f` runs), which gives None.
fn with<R>(f: impl FnOnce(&mut Term) -> R) -> Option<R> {
    // SAFETY: one thread; the flag keeps a second borrow out.
    unsafe {
        if *TERM.1.get() {
            return None;
        }
        let t = (*TERM.0.get()).as_deref_mut()?;
        *TERM.1.get() = true;
        let r = f(t);
        *TERM.1.get() = false;
        Some(r)
    }
}

fn client_size(hwnd: usize) -> (i32, i32) {
    let mut r = [0i32; 4];
    // SAFETY: a RECT to fill.
    unsafe { sys::GetClientRect(hwnd, &mut r) };
    (r[2] - r[0], r[3] - r[1])
}

fn bytes_of<T>(v: &T) -> &[u8] {
    // SAFETY: the ABI's plain repr(C) structs.
    unsafe { core::slice::from_raw_parts(v as *const T as *const u8, size_of::<T>()) }
}

impl Term {
    fn send(&self, code: u32, data: &[u8]) {
        let _ = sys::request(self.host, code, data, &mut []);
    }

    /// Tells the console how many cells the window shows (not while the
    /// window is minimized or not made yet: its client area is empty).
    fn resize(&mut self) {
        let (w, h) = client_size(self.hwnd);
        if self.hwnd == 0 || w <= 0 || h <= 0 {
            return;
        }
        self.grid.resize(w, h);
        self.end_selection();
        let size = C::Coord { x: self.grid.cols as i16, y: self.grid.rows as i16 };
        self.send(C::HOST_RESIZE, bytes_of(&size));
    }

    /// Takes a snapshot and draws what changed. Returns false once the
    /// console has no processes left.
    fn refresh(&mut self) -> bool {
        let t0 = sys::now_us();
        let (cols, rows) = (self.grid.cols, self.grid.rows);
        // The rows and columns the grid shows, counted from the window's
        // top left (only those columns come, however wide the buffer).
        let req = C::HostRequest { first_row: (-self.back).max(i32::from(i16::MIN)) as i16, rows: rows as i16, first_col: 0, cols: cols as i16, flags: 0 };
        let head = size_of::<C::HostState>();
        let n = match sys::request(self.host, C::HOST_SNAPSHOT, bytes_of(&req), &mut self.reply) {
            Ok(n) if n >= head => n,
            _ => return true,
        };
        let t1 = sys::now_us();
        // SAFETY: the reply starts with a HostState.
        let st: C::HostState = unsafe { (self.reply.as_ptr() as *const C::HostState).read_unaligned() };
        if st.processes == 0 && st.flags & C::HOST_HAD_PROCESSES != 0 {
            self.done = true;
            return false;
        }
        let width = st.cols.max(0) as usize;
        let left = i32::from(st.first_col);
        self.view = View {
            size: (i32::from(st.size.x), i32::from(st.size.y)),
            cursor: (i32::from(st.cursor.x), i32::from(st.cursor.y)),
            first_row: i32::from(st.first_row),
            first_col: left,
        };
        let mut cells: Vec<Cell> = vec![(0x20, st.attributes & 0xF0 | 0x07); (cols * rows) as usize];
        let data = &self.reply[head..n];
        for y in 0..(st.rows.max(0) as usize).min(rows as usize) {
            for x in 0..(cols as usize).min(width) {
                let k = (y * width + x) * 4;
                if k + 4 <= data.len() {
                    cells[y * cols as usize + x] = (u16::from_le_bytes([data[k], data[k + 1]]), u16::from_le_bytes([data[k + 2], data[k + 3]]));
                }
            }
        }
        self.cells.clone_from(&cells);
        // The selection is drawn in reverse video.
        if let Some(sel) = self.sel {
            for y in 0..rows {
                for x in 0..cols {
                    if sel.contains((left + x, self.view.first_row + y), self.view.size.0) {
                        cells[(y * cols + x) as usize].1 ^= REVERSE;
                    }
                }
            }
        }
        let recoloured = self.grid.set_colors(&st.colors);
        let scrolled = match self.grid.scrolled_by(&cells) {
            Some(k) => {
                self.grid.scroll(k);
                true
            }
            None => false,
        };
        self.window_top = i32::from(st.window.top);
        let cursor = (st.cursor_visible != 0 && self.back == 0)
            .then(|| (i32::from(st.cursor.x) - left, i32::from(st.cursor.y) - i32::from(st.first_row), st.cursor_size));
        let dirty = self.grid.draw(&cells, cursor);
        let t2 = sys::now_us();
        if st.title_serial != self.title_serial {
            self.title_serial = st.title_serial;
            let mut out = vec![0u8; 4 + 2 * 65536];
            if let Ok(n) = sys::request(self.host, C::GET_TITLE, &[], &mut out) {
                self.title = out[4..n].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                self.pending_title = Some(self.caption());
            }
        }
        // What changed goes to the window; the picture moved whole when it
        // scrolled or took new colours.
        let dirty = if scrolled || recoloured { self.grid.bounds() } else { dirty };
        if !dirty.is_empty() {
            self.stats.snapshot_us += t1 - t0;
            self.stats.draw_us += t2 - t1;
            self.redraw = Some((t0, scrolled, sys::now_us()));
            // SAFETY: a RECT.
            unsafe { sys::InvalidateRect(self.hwnd, &[dirty.x0, dirty.y0, dirty.x1, dirty.y1], 0) };
        } else if let Some(t) = self.pending_title.take() {
            // The picture is as it was: the title can go now.
            // SAFETY: a terminated title.
            unsafe { sys::SetWindowTextW(self.hwnd, t.as_ptr()) };
        }
        true
    }

    /// The caption: the console's title ("Terminal" if it has none), after
    /// "Mark - " in mark mode and "Select - " while something is selected,
    /// as Windows's console shows them; terminated.
    fn caption(&self) -> Vec<u16> {
        let prefix = if self.mark {
            "Mark - "
        } else if self.sel.is_some() {
            "Select - "
        } else {
            ""
        };
        let mut t: Vec<u16> = prefix.encode_utf16().collect();
        if self.title.is_empty() {
            t.extend("Terminal".encode_utf16());
        } else {
            t.extend_from_slice(&self.title);
        }
        t.push(0);
        t
    }

    /// The selection (or mark mode) changed: drawn again, and the caption
    /// with it once it is painted.
    fn selection_changed(&mut self, caption: bool) {
        if caption {
            self.pending_title = Some(self.caption());
        }
        self.refresh();
    }

    /// Ends the selection and mark mode (nothing copied).
    fn end_selection(&mut self) {
        let was = self.sel.is_some() || self.mark;
        self.sel = None;
        self.mark = false;
        self.press = None;
        if was {
            self.pending_title = Some(self.caption());
        }
    }

    /// The buffer cell under client point (`px`, `py`), kept inside the
    /// cells shown.
    fn cell_at(&self, px: i32, py: i32) -> Pos {
        let x = ((px - PAD).max(0) / self.grid.cw).min(self.grid.cols - 1);
        let y = ((py - PAD).max(0) / self.grid.ch).min(self.grid.rows - 1);
        let (w, h) = self.view.size;
        ((self.view.first_col + x).clamp(0, (w - 1).max(0)), (self.view.first_row + y).clamp(0, (h - 1).max(0)))
    }

    /// The characters of row `y`, columns `x0..=x1`, read from the
    /// console (spaces where the buffer ends).
    fn row_text(&self, y: i32, x0: i32, x1: i32) -> Vec<u16> {
        let cols = (x1 - x0 + 1).clamp(0, i32::from(i16::MAX));
        let req = C::HostRequest { first_row: y as i16, rows: 1, first_col: x0 as i16, cols: cols as i16, flags: C::HOST_ABSOLUTE };
        let head = size_of::<C::HostState>();
        let mut out = vec![0u8; head + 4 * cols as usize];
        let mut text = vec![0x20u16; cols as usize];
        if let Ok(n) = sys::request(self.host, C::HOST_SNAPSHOT, bytes_of(&req), &mut out) {
            for (i, c) in out[head..n].chunks_exact(4).enumerate().take(cols as usize) {
                text[i] = u16::from_le_bytes([c[0], c[1]]);
            }
        }
        text
    }

    /// Copies the selection to the clipboard and ends it.
    fn copy(&mut self) {
        if let Some(sel) = self.sel {
            let (top, bottom) = sel.rows();
            let width = self.view.size.0;
            let rows: Vec<Vec<u16>> = (top..=bottom).filter_map(|y| sel.columns(y, width).map(|(x0, x1)| self.row_text(y, x0, x1))).collect();
            let text = select::text(&rows);
            if !sys::copy_text(self.hwnd, &text) {
                say!("terminal: the clipboard could not be opened to copy");
            }
        }
        self.end_selection();
        self.refresh();
    }

    /// Types the clipboard's text into the console.
    fn paste(&mut self) {
        let Some(text) = sys::paste_text(self.hwnd, MAX_PASTE) else { return };
        let bytes: Vec<u8> = keys::text_records(&text).iter().flatten().copied().collect();
        self.send(C::HOST_WRITE_INPUT, &bytes);
        if self.back != 0 {
            self.back = 0;
            self.grid.forget();
            self.refresh();
        }
    }

    /// Scrolls the view (the wheel's rows above the console's window) so
    /// that buffer row `y`, where the mark went, is shown.
    fn show_row(&mut self, y: i32) {
        let top = self.window_top - self.back;
        let bottom = top + self.grid.rows - 1;
        let back = if y < top {
            self.window_top - y
        } else if y > bottom {
            self.window_top - (y - self.grid.rows + 1)
        } else {
            self.back
        };
        let back = back.clamp(0, self.window_top.max(0));
        if back != self.back {
            self.back = back;
            self.grid.forget();
        }
    }

    /// A key while selecting, or one of the Terminal's own keys; true if
    /// the Terminal keeps it (it is not typed into the console).
    fn own_key(&mut self, vk: usize) -> bool {
        const VK_RETURN: usize = 0x0D;
        const VK_ESCAPE: usize = 0x1B;
        const VK_PRIOR: usize = 0x21;
        const VK_NEXT: usize = 0x22;
        const VK_END: usize = 0x23;
        const VK_HOME: usize = 0x24;
        const VK_LEFT: usize = 0x25;
        const VK_UP: usize = 0x26;
        const VK_RIGHT: usize = 0x27;
        const VK_DOWN: usize = 0x28;
        const VK_INSERT: usize = 0x2D;
        let ctrl = keys::pressed(keys::VK_CONTROL);
        let shift = keys::pressed(keys::VK_SHIFT);
        let alt = keys::pressed(keys::VK_MENU);
        let modifier = matches!(vk, 0x10..=0x12 | 0x14 | 0x5B | 0x5C | 0xA0..=0xA5);
        if ctrl && shift && !alt && vk == usize::from(b'M') {
            if self.mark {
                self.end_selection();
                self.refresh();
            } else {
                self.mark = true;
                self.sel = Some(Selection::at(self.view.cursor));
                self.show_row(self.view.cursor.1);
                self.selection_changed(true);
            }
            return true;
        }
        if self.mark {
            let Some(mut sel) = self.sel else { return true };
            let (w, h) = self.view.size;
            let (mut x, mut y) = sel.end;
            match vk {
                VK_RETURN => self.copy(),
                VK_ESCAPE => {
                    self.end_selection();
                    self.refresh();
                }
                0x43 if ctrl => self.copy(),
                VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN | VK_HOME | VK_END | VK_PRIOR | VK_NEXT => {
                    match vk {
                        VK_LEFT => x -= 1,
                        VK_RIGHT => x += 1,
                        VK_UP => y -= 1,
                        VK_DOWN => y += 1,
                        VK_HOME => x = 0,
                        VK_END => x = w - 1,
                        VK_PRIOR => y -= self.grid.rows,
                        _ => y += self.grid.rows,
                    }
                    let p = (x.clamp(0, (w - 1).max(0)), y.clamp(0, (h - 1).max(0)));
                    sel.end = p;
                    if !shift {
                        sel.anchor = p;
                    }
                    self.sel = Some(sel);
                    self.show_row(p.1);
                    self.selection_changed(false);
                }
                _ => {}
            }
            // Everything typed in mark mode is the Terminal's.
            return true;
        }
        let paste = (ctrl && !alt && vk == 0x56) || (shift && !ctrl && !alt && vk == VK_INSERT);
        if self.sel.is_some() {
            match vk {
                VK_RETURN => self.copy(),
                0x43 if ctrl && !alt => self.copy(),
                _ if paste => {
                    self.end_selection();
                    self.refresh();
                    self.paste();
                }
                VK_ESCAPE => {
                    self.end_selection();
                    self.refresh();
                }
                _ if modifier => return false,
                _ => {
                    // Typing ends the selection; the key goes on.
                    self.end_selection();
                    self.refresh();
                    return false;
                }
            }
            return true;
        }
        if paste {
            self.paste();
            return true;
        }
        false
    }

    /// The left button went down at client point (`px`, `py`).
    fn button_down(&mut self, px: i32, py: i32, shift: bool) {
        let p = self.cell_at(px, py);
        let alt = keys::pressed(keys::VK_MENU);
        if shift && !self.mark {
            if let Some(mut sel) = self.sel {
                sel.end = p;
                self.sel = Some(sel);
                self.press = Some((sel.anchor, sel.block));
                // SAFETY: a plain call.
                unsafe { sys::SetCapture(self.hwnd) };
                self.selection_changed(false);
                return;
            }
        }
        let had = self.sel.is_some() || self.mark;
        self.sel = None;
        self.mark = false;
        self.press = Some((p, alt));
        // SAFETY: a plain call.
        unsafe { sys::SetCapture(self.hwnd) };
        if had {
            self.selection_changed(true);
        }
    }

    /// The mouse moved to client point (`px`, `py`) with the left button
    /// held: the selection follows it.
    fn drag(&mut self, px: i32, py: i32) {
        let Some((from, block)) = self.press else { return };
        let p = self.cell_at(px, py);
        match self.sel {
            Some(mut sel) if sel.end != p => {
                sel.end = p;
                self.sel = Some(sel);
                self.selection_changed(false);
            }
            None if p != from => {
                self.sel = Some(Selection { anchor: from, end: p, block });
                self.selection_changed(true);
            }
            _ => {}
        }
    }

    /// A double click: the word under it is selected.
    fn select_word(&mut self, px: i32, py: i32) {
        let p = self.cell_at(px, py);
        let cols = self.grid.cols as usize;
        let gy = (p.1 - self.view.first_row) as usize;
        let row: Vec<u16> = self.cells.get(gy * cols..(gy + 1) * cols).map_or(Vec::new(), |r| r.iter().map(|c| c.0).collect());
        let gx = (p.0 - self.view.first_col).max(0) as usize;
        let (a, b) = select::word(&row, gx);
        let first = self.view.first_col;
        self.sel = Some(Selection { anchor: (first + a as i32, p.1), end: (first + b as i32, p.1), block: false });
        self.mark = false;
        self.press = None;
        self.selection_changed(true);
    }

    /// WM_PAINT: the picture to the window. Returns the title to set now.
    fn paint(&mut self) -> Option<Vec<u16>> {
        let mut ps = PaintStruct { hdc: 0, erase: 0, rect: [0; 4], restore: 0, inc_update: 0, reserved: [0; 32] };
        let t3 = sys::now_us();
        // SAFETY: a PAINTSTRUCT to fill.
        let hdc = unsafe { sys::BeginPaint(self.hwnd, &mut ps) };
        let img = &self.grid.img;
        // BITMAPINFOHEADER: 32 bits per pixel, top-down.
        let mut bmi = [0u8; 40];
        bmi[0..4].copy_from_slice(&40u32.to_le_bytes());
        bmi[4..8].copy_from_slice(&(img.width as i32).to_le_bytes());
        bmi[8..12].copy_from_slice(&(-(img.height as i32)).to_le_bytes());
        bmi[12..14].copy_from_slice(&1u16.to_le_bytes());
        bmi[14..16].copy_from_slice(&32u16.to_le_bytes());
        // Only what is to be painted (gdi32 copies pixels one by one).
        let all = self.grid.bounds();
        let mut r = opos_gfx::Rect::from_edges(ps.rect[0], ps.rect[1], ps.rect[2], ps.rect[3]).intersect(&all);
        if r.is_empty() {
            r = all;
        }
        // SAFETY: the image's pixels and its header; the PAINTSTRUCT.
        unsafe {
            let (w, h) = (r.width() as u32, r.height() as u32);
            sys::SetDIBitsToDevice(hdc, r.x0, r.y0, w, h, r.x0, r.y0, 0, img.height, img.pixels.as_ptr().cast(), bmi.as_ptr(), 0);
            sys::EndPaint(self.hwnd, &ps);
        }
        if let Some((t0, scrolled, asked)) = self.redraw.take() {
            let now = sys::now_us();
            self.stats.us.push(((now - t0).min(u64::from(u32::MAX)) as u32, scrolled));
            self.stats.wait_us += t3.saturating_sub(asked);
            self.stats.blit_us += now - t3;
        }
        self.pending_title.take()
    }

    fn type_keys(&mut self, m: u32, wp: usize, lp: isize) {
        let vk = wp & 0xFF;
        match m {
            keys::WM_KEYDOWN | keys::WM_SYSKEYDOWN => {
                if self.own_key(vk) {
                    keys::drop_char(self.hwnd, m);
                    self.kept[vk] = true;
                    return;
                }
            }
            keys::WM_KEYUP | keys::WM_SYSKEYUP if core::mem::take(&mut self.kept[vk]) => return,
            _ => {}
        }
        let records = self.keys.records(self.hwnd, m, wp, lp);
        let bytes: Vec<u8> = records.iter().flatten().copied().collect();
        self.send(C::HOST_WRITE_INPUT, &bytes);
        if self.back != 0 {
            self.back = 0;
            self.grid.forget();
        }
    }

    fn wheel(&mut self, delta: i16) {
        let notches = i32::from(delta) / 120;
        let back = (self.back + 3 * notches).clamp(0, self.window_top.max(0));
        if back != self.back {
            self.back = back;
            self.grid.forget();
            self.refresh();
        }
    }

    /// WM_CLOSE: CTRL_CLOSE_EVENT to the processes, then a grace period.
    fn close(&mut self) {
        if self.closing {
            return;
        }
        self.closing = true;
        self.send(C::HOST_CLOSE, &0u32.to_le_bytes());
        // SAFETY: a plain call.
        unsafe { sys::SetTimer(self.hwnd, CLOSE_TIMER, CLOSE_GRACE_MS, 0) };
    }

    fn report(&self) {
        let all: Vec<u32> = self.stats.us.iter().map(|&(u, _)| u).collect();
        let scrolls: Vec<u32> = self.stats.us.iter().filter(|&&(_, s)| s).map(|&(u, _)| u).collect();
        let n = (all.len() as u64).max(1);
        let s = &self.stats;
        say!(
            "OPOS-METRIC terminal_redraw redraws={} scrolled={} us_avg={} us_p50={} us_max={} scroll_us_avg={} scroll_us_max={} snapshot_us_avg={} draw_us_avg={} paint_wait_us_avg={} blit_us_avg={} cells={}x{} alive_ms={}",
            all.len(),
            scrolls.len(),
            avg(&all),
            pct(&all, 50),
            pct(&all, 100),
            avg(&scrolls),
            pct(&scrolls, 100),
            s.snapshot_us / n,
            s.draw_us / n,
            s.wait_us / n,
            s.blit_us / n,
            self.grid.cols,
            self.grid.rows,
            (sys::now_us() - s.started) / 1000
        );
    }
}

fn avg(v: &[u32]) -> u64 {
    if v.is_empty() { 0 } else { v.iter().map(|&x| u64::from(x)).sum::<u64>() / v.len() as u64 }
}

fn pct(v: &[u32], p: usize) -> u32 {
    if v.is_empty() {
        return 0;
    }
    let mut s = v.to_vec();
    s.sort_unstable();
    s[((s.len() - 1) * p / 100).min(s.len() - 1)]
}

unsafe extern "system" fn wndproc(h: usize, m: u32, wp: usize, lp: isize) -> isize {
    match m {
        WM_PAINT => {
            let title = with(|t| t.paint());
            match title {
                Some(Some(title)) => {
                    // SAFETY: a terminated title.
                    unsafe { sys::SetWindowTextW(h, title.as_ptr()) };
                }
                Some(None) => {}
                // Not ours to paint (yet): let the default validate it.
                // SAFETY: forwarded.
                None => return unsafe { sys::DefWindowProcW(h, m, wp, lp) },
            }
            0
        }
        WM_SIZE => {
            with(|t| {
                // WM_SIZE comes during CreateWindowEx too.
                t.hwnd = h;
                t.resize();
                t.refresh();
            });
            0
        }
        // Alt+F4 closes the window, as in other programs.
        keys::WM_SYSKEYDOWN if wp == keys::VK_F4 => {
            // SAFETY: forwarded.
            unsafe { sys::DefWindowProcW(h, m, wp, lp) }
        }
        keys::WM_KEYDOWN | keys::WM_KEYUP | keys::WM_SYSKEYDOWN | keys::WM_SYSKEYUP | keys::WM_CHAR => {
            with(|t| t.type_keys(m, wp, lp));
            0
        }
        WM_MOUSEWHEEL => {
            with(|t| t.wheel((wp >> 16) as u16 as i16));
            0
        }
        WM_LBUTTONDOWN => {
            with(|t| t.button_down(lp as i16 as i32, (lp >> 16) as i16 as i32, wp & MK_SHIFT != 0));
            0
        }
        WM_MOUSEMOVE => {
            with(|t| t.drag(lp as i16 as i32, (lp >> 16) as i16 as i32));
            0
        }
        WM_LBUTTONUP => {
            with(|t| {
                if t.press.take().is_some() {
                    // SAFETY: a plain call.
                    unsafe { sys::ReleaseCapture() };
                }
            });
            0
        }
        WM_CAPTURECHANGED => {
            with(|t| t.press = None);
            0
        }
        WM_LBUTTONDBLCLK => {
            with(|t| t.select_word(lp as i16 as i32, (lp >> 16) as i16 as i32));
            0
        }
        // The right button copies what is selected, or pastes.
        WM_RBUTTONDOWN => {
            with(|t| if t.sel.is_some() { t.copy() } else { t.paste() });
            0
        }
        WM_CLOSE => {
            if with(|t| {
                t.close();
                t.done
            }) == Some(true)
            {
                // SAFETY: a plain call.
                unsafe { sys::DestroyWindow(h) };
            }
            0
        }
        WM_TIMER if wp == CLOSE_TIMER => {
            // The grace period is over: end what is left.
            with(|t| {
                t.send(C::HOST_CLOSE, &1u32.to_le_bytes());
                // SAFETY: a plain call.
                unsafe { sys::KillTimer(h, CLOSE_TIMER) };
            });
            0
        }
        WM_DESTROY => {
            // SAFETY: a plain call.
            unsafe { sys::PostQuitMessage(0) };
            0
        }
        // SAFETY: forwarded.
        _ => unsafe { sys::DefWindowProcW(h, m, wp, lp) },
    }
}

/// Hosts console `id` until its last process has gone; the exit code.
pub fn host(id: u64) -> u32 {
    let mut name = String::from(C::DEVICE_HOST);
    name.push_str(&alloc::format!("{id}"));
    let host = match sys::open_device(&name) {
        Ok(h) => h,
        Err(s) => {
            say!("terminal: cannot host console {id}: {:#010x}", s as u32);
            return 1;
        }
    };
    // SAFETY: plain calls.
    let instance = unsafe { sys::GetModuleHandleW(0) };
    let cursor = unsafe { sys::LoadCursorW(0, IDC_IBEAM) };
    let class = wide(CLASS);
    let c = WndClass { style: CS_DBLCLKS, wndproc, cls_extra: 0, wnd_extra: 0, instance, icon: 0, cursor, background: 0, menu_name: 0, class_name: class.as_ptr() };
    // SAFETY: a WNDCLASSW whose name lives through the call.
    if unsafe { sys::RegisterClassW(&c) } == 0 {
        say!("terminal: cannot register its window class");
        return 1;
    }
    let grid = Grid::new(COLUMNS * 9 + 2 * PAD, ROWS * 19 + 2 * PAD);
    let mut r = [0, 0, COLUMNS * grid.cw + 2 * PAD, ROWS * grid.ch + 2 * PAD];
    // SAFETY: a RECT to adjust.
    unsafe { sys::AdjustWindowRectEx(&mut r, WS_OVERLAPPEDWINDOW, 0, 0) };
    let title = wide("Terminal");
    let term = Term {
        host,
        hwnd: 0,
        grid,
        keys: Keys::new(),
        back: 0,
        window_top: 0,
        view: View::default(),
        cells: Vec::new(),
        sel: None,
        mark: false,
        press: None,
        kept: [false; 256],
        title: Vec::new(),
        title_serial: 0,
        pending_title: None,
        closing: false,
        done: false,
        reply: vec![0u8; size_of::<C::HostState>() + 4 * 250 * 200],
        stats: Stats { us: Vec::new(), snapshot_us: 0, draw_us: 0, wait_us: 0, blit_us: 0, started: sys::now_us() },
        redraw: None,
    };
    // SAFETY: one thread; no message has come yet.
    unsafe { *TERM.0.get() = Some(Box::new(term)) };
    // SAFETY: valid class and title.
    let hwnd = unsafe {
        sys::CreateWindowExW(0, class.as_ptr(), title.as_ptr(), WS_OVERLAPPEDWINDOW, CW_USEDEFAULT, CW_USEDEFAULT, r[2] - r[0], r[3] - r[1], 0, 0, instance, 0)
    };
    if hwnd == 0 {
        say!("terminal: cannot create its window");
        return 1;
    }
    with(|t| {
        t.hwnd = hwnd;
        t.send(C::HOST_SET_WINDOW, &(hwnd as u64).to_le_bytes());
        t.resize();
        t.refresh();
    });
    // SAFETY: plain call.
    unsafe { sys::ShowWindow(hwnd, SW_SHOW) };
    let mut msg = Msg::default();
    let mut next = 0u64;
    let code = 'outer: loop {
        // SAFETY: a MSG to fill.
        while unsafe { sys::PeekMessageW(&mut msg, 0, 0, 0, PM_REMOVE) } != 0 {
            if msg.message == WM_QUIT {
                break 'outer msg.wparam as u32;
            }
            // SAFETY: the message just taken.
            unsafe {
                sys::TranslateMessage(&msg);
                sys::DispatchMessageW(&msg);
            }
        }
        let now = sys::now_us();
        let r = if now >= next {
            // SAFETY: one handle of ours.
            unsafe { sys::MsgWaitForMultipleObjects(1, &host, 0, INFINITE, QS_ALLINPUT) }
        } else {
            let ms = ((next - now) / 1000 + 1) as u32;
            // SAFETY: no handles; messages or the time.
            unsafe { sys::MsgWaitForMultipleObjects(0, core::ptr::null(), 0, ms, QS_ALLINPUT) };
            // A redraw may be due now (the handle is looked at next time).
            continue;
        };
        if r == WAIT_OBJECT_0 {
            next = sys::now_us() + FRAME_US;
            if with(|t| t.refresh()) == Some(false) {
                // The last process has gone: the window closes.
                // SAFETY: a plain call.
                unsafe { sys::DestroyWindow(hwnd) };
            }
        }
    };
    with(|t| t.report());
    // SAFETY: our handle.
    unsafe { sys::CloseHandle(host) };
    code
}
