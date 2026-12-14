//! Console screen buffers, as Windows's console keeps them, measured on
//! Windows 11 with probe programs (the C tests `conout`, `conscroll`,
//! `convt` and `conbufs` print the same things on both systems). The
//! kernel's console objects hold one [`Screen`] per screen buffer; the
//! Terminal draws the cells of the active one.
//!
//! * Cells are CHAR_INFOs: a UTF-16 character and an attribute (the
//!   colour nibbles, the reverse, underscore and grid bits).
//! * The cursor and the window (the part shown) are in buffer
//!   coordinates; SetConsoleCursorPosition scrolls the window as little
//!   as it can to show the cursor, a write that moves the cursor to
//!   another row keeps that row in it.
//! * Without virtual terminal processing ([`mode::VT`]) writes follow the
//!   console's own rules: CR, LF (with a CR), BS (never back over a line
//!   start), TAB (spaces in the current attribute up to the next multiple
//!   of eight) and BEL with processed output; a full line wraps at once;
//!   without wrapping, a run of characters that reaches the end of the
//!   line starts again where it began (what Windows does).
//! * With it, [`vt`] interprets the escape sequences programs use: SGR
//!   (as the legacy attributes Windows reports for them), cursor
//!   movement relative to the window, erasing, inserting and deleting,
//!   scroll margins, saved cursors, the alternate screen, titles, and
//!   the deferred wrap at the end of a line.
//!
//! Everything is integer arithmetic (the kernel has no floating point).

#![no_std]

extern crate alloc;
#[cfg(test)]
extern crate std;

pub mod color;
mod vt;
#[cfg(test)]
mod tests;

use alloc::boxed::Box;
use alloc::vec::Vec;

/// A space, what blank cells hold.
pub const SPACE: u16 = 0x20;

/// The characters code page 437 shows for bytes 0x00-0x1F (0x00 has
/// none), which the console stores for control characters that processed
/// output does not act on (and which kernel32 uses for the OEM code page).
pub const OEM_GLYPHS: [u16; 32] = [
    0x0000, 0x263A, 0x263B, 0x2665, 0x2666, 0x2663, 0x2660, 0x2022, 0x25D8, 0x25CB, 0x25D9, 0x2642, 0x2640, 0x266A, 0x266B, 0x263C, //
    0x25BA, 0x25C4, 0x2195, 0x203C, 0x00B6, 0x00A7, 0x25AC, 0x21A8, 0x2191, 0x2193, 0x2192, 0x2190, 0x221F, 0x2194, 0x25B2, 0x25BC,
];
/// The character code page 437 shows for 0x7F.
pub const OEM_HOUSE: u16 = 0x2302;

/// One cell (CHAR_INFO).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Cell {
    pub ch: u16,
    pub attr: u16,
}

/// A rectangle of cells, edges included (SMALL_RECT).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Rect {
    pub left: i16,
    pub top: i16,
    pub right: i16,
    pub bottom: i16,
}

impl Rect {
    pub const fn new(left: i16, top: i16, right: i16, bottom: i16) -> Self {
        Self { left, top, right, bottom }
    }

    pub fn width(&self) -> i16 {
        self.right - self.left + 1
    }

    pub fn height(&self) -> i16 {
        self.bottom - self.top + 1
    }

    pub fn is_empty(&self) -> bool {
        self.right < self.left || self.bottom < self.top
    }

    pub fn intersect(&self, o: &Rect) -> Rect {
        Rect::new(self.left.max(o.left), self.top.max(o.top), self.right.min(o.right), self.bottom.min(o.bottom))
    }

    pub fn union(&self, o: &Rect) -> Rect {
        if self.is_empty() {
            return *o;
        }
        if o.is_empty() {
            return *self;
        }
        Rect::new(self.left.min(o.left), self.top.min(o.top), self.right.max(o.right), self.bottom.max(o.bottom))
    }

    pub fn contains(&self, x: i16, y: i16) -> bool {
        x >= self.left && x <= self.right && y >= self.top && y <= self.bottom
    }
}

/// Output modes of a screen buffer (SetConsoleMode on an output handle).
pub mod mode {
    pub const PROCESSED: u32 = 0x1;
    pub const WRAP: u32 = 0x2;
    pub const VT: u32 = 0x4;
    pub const NO_AUTO_RETURN: u32 = 0x8;
    pub const LVB_GRID: u32 = 0x10;
    /// The bits SetConsoleMode takes.
    pub const ALL: u32 = 0x1F;
    /// A new screen buffer's.
    pub const DEFAULT: u32 = PROCESSED | WRAP;
}

/// Attribute bits FillConsoleOutputAttribute keeps (the colours, the grid
/// lines, reverse and underscore; not the DBCS lead and trail bits).
pub const ATTR_MASK: u16 = 0xDCFF;
/// COMMON_LVB_REVERSE_VIDEO.
pub const REVERSE: u16 = 0x4000;
/// COMMON_LVB_UNDERSCORE.
pub const UNDERSCORE: u16 = 0x8000;
/// COMMON_LVB_GRID_HORIZONTAL (what SGR 53, overline, sets).
pub const GRID_HORIZONTAL: u16 = 0x400;

/// Most cells a screen buffer may have (16 MiB of cells).
pub const MAX_CELLS: usize = 1 << 22;

/// Why a request fails (the Win32 errors Windows gives).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// ERROR_INVALID_PARAMETER (87).
    InvalidParameter,
    /// ERROR_ARITHMETIC_OVERFLOW (534): an empty rectangle to read.
    Overflow,
    /// ERROR_INVALID_FUNCTION (1): a place outside the caller's array.
    InvalidFunction,
    /// ERROR_NOT_ENOUGH_MEMORY (8).
    NoMemory,
    /// ERROR_UNHANDLED_EXCEPTION (574): what Windows's console answers
    /// when the empty rectangle it hands back would start left of or
    /// above -32768.
    Exception,
}

/// What a write did besides changing cells.
#[derive(Default, Debug)]
pub struct Effects {
    /// A new console title (an OSC sequence).
    pub title: Option<Vec<u16>>,
    /// Characters to put in the console's input (answers to DSR and DA).
    pub reply: Vec<u16>,
    /// BEL was written.
    pub bell: bool,
}

/// The state ReadConsoleOutput and WriteConsoleOutput move cells by: the
/// cells of `rect` go to or come from the caller's array starting at
/// column `at.0`, row `at.1` of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Transfer {
    pub rect: Rect,
    pub at: (i16, i16),
}

/// What GetConsoleScreenBufferInfo reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Info {
    pub size: (i16, i16),
    pub cursor: (i16, i16),
    pub attr: u16,
    pub window: Rect,
    pub max_window: (i16, i16),
}

/// The cells a host's snapshot copies: `rows` rows from buffer row
/// `first_row`, each `cols` cells from buffer column `first_col` on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct View {
    pub first_row: i16,
    pub rows: i16,
    pub first_col: i16,
    pub cols: i16,
}

/// What the alternate screen (DECSET 1049) keeps of the main one.
struct Saved {
    width: i16,
    height: i16,
    cells: Vec<Cell>,
    cursor: (i16, i16),
    window: Rect,
    attr: u16,
}

/// A screen buffer.
pub struct Screen {
    width: i16,
    height: i16,
    cells: Vec<Cell>,
    cursor: (i16, i16),
    /// The cursor's size in percent of a cell (1..100).
    pub cursor_size: u32,
    pub cursor_visible: bool,
    /// The attribute text is written in.
    pub attr: u16,
    /// What SGR 0 and the default colours (39, 49) go back to.
    pub default_attr: u16,
    pub popup_attr: u16,
    pub window: Rect,
    /// Output mode ([`mode`]).
    pub mode: u32,
    /// The colour table (COLORREFs).
    pub colors: [u32; 16],
    /// The largest window the screen can show (columns, rows).
    pub largest: (i16, i16),
    /// VT: the cursor is at the last column and the next character goes to
    /// the next line first.
    pending_wrap: bool,
    vt: vt::Parser,
    alt: Option<Box<Saved>>,
    /// Cells changed since the host last looked (buffer coordinates).
    dirty: Option<Rect>,
    /// Bumped by every change the host may want to show.
    serial: u64,
}

impl Screen {
    /// A buffer of `width` x `height` blank cells in `attr`, its window
    /// `window` cells at its top left (cut to the buffer).
    pub fn new(width: i16, height: i16, window: (i16, i16), attr: u16) -> Result<Self, Error> {
        if width <= 0 || height <= 0 {
            return Err(Error::InvalidParameter);
        }
        let cells = blank_cells(width, height, attr)?;
        let (ww, wh) = (window.0.clamp(1, width), window.1.clamp(1, height));
        Ok(Self {
            width,
            height,
            cells,
            cursor: (0, 0),
            cursor_size: 25,
            cursor_visible: true,
            attr,
            default_attr: attr,
            popup_attr: 0xF5,
            window: Rect::new(0, 0, ww - 1, wh - 1),
            mode: mode::DEFAULT,
            colors: color::DEFAULT_TABLE,
            largest: (width.max(ww), height.max(wh)),
            pending_wrap: false,
            vt: vt::Parser::new(),
            alt: None,
            dirty: Some(Rect::new(0, 0, width - 1, height - 1)),
            serial: 1,
        })
    }

    pub fn size(&self) -> (i16, i16) {
        (self.width, self.height)
    }

    pub fn cursor(&self) -> (i16, i16) {
        self.cursor
    }

    pub fn serial(&self) -> u64 {
        self.serial
    }

    pub fn in_alternate(&self) -> bool {
        self.alt.is_some()
    }

    pub fn info(&self) -> Info {
        Info {
            size: (self.width, self.height),
            cursor: self.cursor,
            attr: self.attr,
            window: self.window,
            max_window: (self.width.min(self.largest.0), self.height.min(self.largest.1)),
        }
    }

    pub fn cell(&self, x: i16, y: i16) -> Cell {
        self.cells[self.idx(x, y)]
    }

    /// Row `y`'s cells.
    pub fn row(&self, y: i16) -> &[Cell] {
        let i = self.idx(0, y);
        &self.cells[i..i + self.width as usize]
    }

    /// Which cells a host's snapshot copies: `rows` rows from `first_row`
    /// and `cols` columns from `first_col` (counted from the window's top
    /// left, or buffer coordinates if `absolute`), cut to the buffer and
    /// to `room` cells. Only the columns asked for are copied, so a very
    /// wide buffer still gives every row the window shows.
    pub fn host_view(&self, first_row: i16, rows: i16, first_col: i16, cols: i16, absolute: bool, room: usize) -> View {
        let (w, h) = (i32::from(self.width), i32::from(self.height));
        let (dy, dx) = if absolute { (0, 0) } else { (i32::from(self.window.top), i32::from(self.window.left)) };
        let top = (dy + i32::from(first_row)).clamp(0, h);
        let left = (dx + i32::from(first_col)).clamp(0, w);
        let cols = i32::from(cols).max(0).min(w - left);
        let fit = if cols == 0 { 0 } else { (room / cols as usize).min(h as usize) as i32 };
        let rows = i32::from(rows).max(0).min(h - top).min(fit);
        View { first_row: top as i16, rows: rows as i16, first_col: left as i16, cols: cols as i16 }
    }

    /// Takes the rectangle of cells changed since the last call.
    pub fn take_dirty(&mut self) -> Option<Rect> {
        self.dirty.take()
    }

    fn idx(&self, x: i16, y: i16) -> usize {
        y as usize * self.width as usize + x as usize
    }

    fn touch(&mut self, r: Rect) {
        let r = r.intersect(&Rect::new(0, 0, self.width - 1, self.height - 1));
        if r.is_empty() {
            return;
        }
        self.dirty = Some(self.dirty.map_or(r, |d| d.union(&r)));
        self.serial += 1;
    }

    /// Marks a change the host must show that is not a change of cells
    /// (the cursor, the window).
    fn bump(&mut self) {
        self.serial += 1;
    }

    fn touch_all(&mut self) {
        self.touch(Rect::new(0, 0, self.width - 1, self.height - 1));
    }

    fn put(&mut self, x: i16, y: i16, ch: u16, attr: u16) {
        let i = self.idx(x, y);
        self.cells[i] = Cell { ch, attr };
        self.touch(Rect::new(x, y, x, y));
    }

    /// Blanks cells `x0..=x1` of row `y` in `attr`.
    fn blank(&mut self, y: i16, x0: i16, x1: i16, attr: u16) {
        if y < 0 || y >= self.height {
            return;
        }
        let (x0, x1) = (x0.max(0), x1.min(self.width - 1));
        if x1 < x0 {
            return;
        }
        let i = self.idx(x0, y);
        for c in &mut self.cells[i..=i + (x1 - x0) as usize] {
            *c = Cell { ch: SPACE, attr };
        }
        self.touch(Rect::new(x0, y, x1, y));
    }

    /// Moves rows `top..=bottom` up by `n` (down if `n` is negative); the
    /// rows that come in are blank in `attr`.
    fn scroll_rows(&mut self, top: i16, bottom: i16, n: i16, attr: u16) {
        if top > bottom || n == 0 {
            return;
        }
        let w = self.width as usize;
        let rows = (bottom - top + 1) as usize;
        let k = (n.unsigned_abs() as usize).min(rows);
        let start = self.idx(0, top);
        let region = &mut self.cells[start..start + rows * w];
        if n > 0 {
            region.copy_within(k * w.., 0);
            for c in &mut region[(rows - k) * w..] {
                *c = Cell { ch: SPACE, attr };
            }
        } else {
            region.copy_within(..(rows - k) * w, k * w);
            for c in &mut region[..k * w] {
                *c = Cell { ch: SPACE, attr };
            }
        }
        self.touch(Rect::new(0, top, self.width - 1, bottom));
    }

    /// Scrolls the window, if it must, so that the cursor's row (and with
    /// `horizontal`, its column) is in it, as little as it can.
    fn follow(&mut self, horizontal: bool) {
        let (x, y) = self.cursor;
        let mut w = self.window;
        if y < w.top {
            w.bottom -= w.top - y;
            w.top = y;
        } else if y > w.bottom {
            w.top += y - w.bottom;
            w.bottom = y;
        }
        if horizontal {
            if x < w.left {
                w.right -= w.left - x;
                w.left = x;
            } else if x > w.right {
                w.left += x - w.right;
                w.right = x;
            }
        }
        if w != self.window {
            self.window = w;
            self.bump();
        }
    }

    // ------------------------------------------------------- writing ----

    /// Writes text (WriteConsole, WriteFile) at the cursor in the current
    /// attribute, by the legacy rules or, with [`mode::VT`], as a virtual
    /// terminal.
    pub fn write(&mut self, text: &[u16]) -> Effects {
        let mut fx = Effects::default();
        let before = self.cursor;
        if self.mode & mode::VT != 0 {
            self.write_vt(text, &mut fx);
        } else {
            self.write_legacy(text, &mut fx);
        }
        // The window follows the cursor's row when the write moved it
        // (not when the cursor was already outside it).
        if self.cursor.1 != before.1 {
            self.follow(false);
        }
        if self.cursor != before {
            self.bump();
        }
        fx
    }

    fn write_legacy(&mut self, text: &[u16], fx: &mut Effects) {
        let processed = self.mode & mode::PROCESSED != 0;
        let wrap = self.mode & mode::WRAP != 0;
        self.pending_wrap = false;
        // Where the current run of characters began (no wrapping: a run
        // that reaches the end of the line starts again there).
        let mut run: Option<i16> = None;
        for &c in text {
            if processed && matches!(c, 0x07 | 0x08 | 0x09 | 0x0A | 0x0D) {
                run = None;
                match c {
                    0x07 => fx.bell = true,
                    0x08 => {
                        if self.cursor.0 > 0 {
                            self.cursor.0 -= 1;
                        }
                    }
                    0x09 => {
                        let (x, y) = self.cursor;
                        // (In i32: the stop after column 32760 is 32768.)
                        let target = (i32::from(x) / 8 + 1) * 8;
                        self.blank(y, x, target.min(i32::from(self.width)) as i16 - 1, self.attr);
                        if target >= i32::from(self.width) {
                            if wrap {
                                self.cursor.0 = 0;
                                self.newline_legacy();
                            } else {
                                self.cursor.0 = self.width - 1;
                            }
                        } else {
                            self.cursor.0 = target as i16;
                        }
                    }
                    0x0A => {
                        if self.mode & mode::NO_AUTO_RETURN == 0 {
                            self.cursor.0 = 0;
                        }
                        self.newline_legacy();
                    }
                    _ => self.cursor.0 = 0,
                }
                continue;
            }
            // Other control characters are shown as code page 437's
            // pictures of them (ESC as an arrow, for example).
            let c = if processed && (1..0x20).contains(&c) { OEM_GLYPHS[usize::from(c)] } else { c };
            let start = *run.get_or_insert(self.cursor.0);
            let (x, y) = self.cursor;
            self.put(x, y, c, self.attr);
            self.cursor.0 += 1;
            if self.cursor.0 >= self.width {
                if wrap {
                    self.cursor.0 = 0;
                    self.newline_legacy();
                    run = None;
                } else {
                    self.cursor.0 = start;
                }
            }
        }
    }

    /// The cursor to the next row, the whole buffer scrolling up at its
    /// bottom.
    fn newline_legacy(&mut self) {
        if self.cursor.1 + 1 >= self.height {
            self.scroll_rows(0, self.height - 1, 1, self.attr);
        } else {
            self.cursor.1 += 1;
        }
    }

    // ----------------------------------------- the console's functions ----

    /// SetConsoleCursorPosition.
    pub fn set_cursor(&mut self, x: i16, y: i16) -> Result<(), Error> {
        if x < 0 || y < 0 || x >= self.width || y >= self.height {
            return Err(Error::InvalidParameter);
        }
        self.cursor = (x, y);
        self.pending_wrap = false;
        self.bump();
        self.follow(true);
        Ok(())
    }

    /// SetConsoleCursorInfo.
    pub fn set_cursor_info(&mut self, size: u32, visible: bool) -> Result<(), Error> {
        if !(1..=100).contains(&size) {
            return Err(Error::InvalidParameter);
        }
        self.cursor_size = size;
        self.cursor_visible = visible;
        self.bump();
        Ok(())
    }

    /// SetConsoleTextAttribute.
    pub fn set_attr(&mut self, attr: u16) {
        self.attr = attr;
    }

    /// FillConsoleOutputCharacter (`attr` false) or FillConsoleOutputAttribute:
    /// `n` cells from `at` on, row after row to the end of the buffer.
    /// Returns how many were filled (none for a place outside the buffer).
    pub fn fill(&mut self, at: (i16, i16), n: u32, value: u16, attr: bool) -> u32 {
        if at.0 < 0 || at.1 < 0 || at.0 >= self.width || at.1 >= self.height {
            return 0;
        }
        let start = self.idx(at.0, at.1);
        let count = (n as usize).min(self.cells.len() - start);
        for c in &mut self.cells[start..start + count] {
            if attr {
                c.attr = value & ATTR_MASK;
            } else {
                c.ch = value;
            }
        }
        self.touch_span(start, count);
        count as u32
    }

    fn touch_span(&mut self, start: usize, count: usize) {
        if count == 0 {
            return;
        }
        let w = self.width as usize;
        let (y0, y1) = ((start / w) as i16, ((start + count - 1) / w) as i16);
        if y0 == y1 {
            self.touch(Rect::new((start % w) as i16, y0, ((start + count - 1) % w) as i16, y0));
        } else {
            self.touch(Rect::new(0, y0, self.width - 1, y1));
        }
    }

    /// WriteConsoleOutputCharacter (`attr` false) or
    /// WriteConsoleOutputAttribute: the values from `at` on, row after row,
    /// to the end of the buffer at most. A place outside the buffer is an
    /// error.
    pub fn write_cells(&mut self, at: (i16, i16), values: &[u16], attr: bool) -> Result<u32, Error> {
        if at.0 < 0 || at.1 < 0 || at.0 >= self.width || at.1 >= self.height {
            return Err(Error::InvalidParameter);
        }
        let start = self.idx(at.0, at.1);
        let count = values.len().min(self.cells.len() - start);
        for (c, &v) in self.cells[start..start + count].iter_mut().zip(values) {
            if attr {
                c.attr = v;
            } else {
                c.ch = v;
            }
        }
        self.touch_span(start, count);
        Ok(count as u32)
    }

    /// ReadConsoleOutputCharacter (`attr` false) or ReadConsoleOutputAttribute:
    /// up to `n` values from `at` on (none for a place outside the
    /// buffer).
    pub fn read_cells(&self, at: (i16, i16), n: usize, attr: bool) -> Vec<u16> {
        if at.0 < 0 || at.1 < 0 || at.0 >= self.width || at.1 >= self.height {
            return Vec::new();
        }
        let start = self.idx(at.0, at.1);
        let count = n.min(self.cells.len() - start);
        self.cells[start..start + count].iter().map(|c| if attr { c.attr } else { c.ch }).collect()
    }

    /// Where ReadConsoleOutput moves cells (measured on Windows 11, 1082
    /// cases): `region` is first cut to the caller's array
    /// ([`cut_region`]), then refused when it is empty (an empty width or
    /// height: ERROR_INVALID_FUNCTION; a negative one: ERROR_ARITHMETIC_
    /// OVERFLOW, the cut rectangle handed back when it holds -2 cells, an
    /// empty one otherwise), when `coord` is negative (87, the cut
    /// rectangle), wider than 32767 cells or outside the buffer (87, an
    /// empty rectangle), or when `coord` is right of the array (87, the
    /// rectangle cut to the buffer). Widths are 16-bit numbers there, as
    /// on Windows. On an error, the rectangle Windows hands back.
    pub fn plan_read(&self, region: Rect, array: (i16, i16), coord: (i16, i16)) -> Result<Transfer, (Error, Rect)> {
        let c = cut_region(region, array, coord);
        let (w, h) = (i32::from(c.right) - i32::from(c.left) + 1, i32::from(c.bottom) - i32::from(c.top) + 1);
        let (w16, h16) = (i32::from(w as i16), i32::from(h as i16));
        if w16 == 0 || h16 == 0 {
            return Err(empty(Error::InvalidFunction, c));
        }
        if w < 0 || h < 0 || w16 == -1 || h16 == -1 {
            if w16 * h16 == -2 {
                return Err((Error::Overflow, c));
            }
            return Err(empty(Error::Overflow, c));
        }
        if coord.0 < 0 || coord.1 < 0 {
            return Err((Error::InvalidParameter, c));
        }
        if w16 < 0 || h16 < 0 {
            return Err(empty(Error::InvalidParameter, c));
        }
        let clipped = self.clip(c).ok_or_else(|| empty(Error::InvalidParameter, c))?;
        if coord.0 >= array.0 {
            return Err((Error::InvalidParameter, clipped));
        }
        Ok(Transfer { rect: clipped, at: at_in_array(c, clipped, coord) })
    }

    /// Where WriteConsoleOutput moves cells (measured as ReadConsoleOutput
    /// was): an empty region (16-bit widths) or no room in the array from
    /// `coord` on is refused with 87 and the region as it was; then the
    /// region is cut to the array, refused if that makes it negative
    /// (534, an empty rectangle), if `coord` is outside the array (87, the
    /// cut rectangle) or if it lies left of or above the buffer (87, an
    /// empty rectangle). A region right of or below the buffer writes
    /// nothing and succeeds, handing back the cut region (the transfer's
    /// rectangle is then outside the buffer).
    pub fn plan_write(&self, region: Rect, array: (i16, i16), coord: (i16, i16)) -> Result<Transfer, (Error, Rect)> {
        let w16 = (i32::from(region.right) - i32::from(region.left) + 1) as i16;
        let h16 = (i32::from(region.bottom) - i32::from(region.top) + 1) as i16;
        let aw16 = (i32::from(array.0) - i32::from(coord.0)) as i16;
        let ah16 = (i32::from(array.1) - i32::from(coord.1)) as i16;
        if w16 <= 0 || h16 <= 0 || aw16 <= 0 || ah16 <= 0 {
            return Err((Error::InvalidParameter, region));
        }
        let c = cut_region(region, array, coord);
        if i32::from(c.right) < i32::from(c.left) || i32::from(c.bottom) < i32::from(c.top) {
            return Err(empty(Error::Overflow, c));
        }
        if coord.0 < 0 || coord.1 < 0 || coord.0 >= array.0 {
            return Err((Error::InvalidParameter, c));
        }
        if c.right < 0 || c.bottom < 0 {
            return Err(empty(Error::InvalidParameter, c));
        }
        match self.clip(c) {
            Some(clipped) => Ok(Transfer { rect: clipped, at: at_in_array(c, clipped, coord) }),
            None => Ok(Transfer { rect: c, at: coord }),
        }
    }

    /// `r` cut to the buffer, if anything is left.
    fn clip(&self, r: Rect) -> Option<Rect> {
        let c = Rect::new(r.left.max(0), r.top.max(0), r.right.min(self.width - 1), r.bottom.min(self.height - 1));
        (c.left <= c.right && c.top <= c.bottom).then_some(c)
    }

    /// The cells of `r` (inside the buffer), row after row.
    pub fn read_rect(&self, r: Rect) -> Vec<Cell> {
        let mut out = Vec::with_capacity(r.width() as usize * r.height() as usize);
        for y in r.top..=r.bottom {
            let i = self.idx(r.left, y);
            out.extend_from_slice(&self.cells[i..i + r.width() as usize]);
        }
        out
    }

    /// Writes `cells` (row after row) into `r` (inside the buffer).
    pub fn write_rect(&mut self, r: Rect, cells: &[Cell]) {
        let w = r.width() as usize;
        for (k, y) in (r.top..=r.bottom).enumerate() {
            let i = self.idx(r.left, y);
            if let Some(src) = cells.get(k * w..(k + 1) * w) {
                self.cells[i..i + w].copy_from_slice(src);
            }
        }
        self.touch(r);
    }

    /// ScrollConsoleScreenBuffer: the cells of `src` (cut to the buffer)
    /// move so that its top left goes to `dest` (moved as far as the
    /// source was cut), within `clip` (the buffer if none); what the move
    /// leaves of the source is filled with `fill`, within `clip` too.
    pub fn scroll(&mut self, src: Rect, clip: Option<Rect>, dest: (i16, i16), fill: Cell) {
        let all = Rect::new(0, 0, self.width - 1, self.height - 1);
        let s = src.intersect(&all);
        let clip = clip.map_or(all, |c| c.intersect(&all));
        if s.is_empty() || clip.is_empty() {
            return;
        }
        let (dx, dy) = (i32::from(dest.0) + i32::from(s.left - src.left), i32::from(dest.1) + i32::from(s.top - src.top));
        let copy = self.read_rect(s);
        let (sw, sh) = (s.width() as i32, s.height() as i32);
        let dest_rect = (dx, dy, dx + sw - 1, dy + sh - 1);
        // Fill first: what the destination does not cover of the source.
        for y in s.top..=s.bottom {
            for x in s.left..=s.right {
                let (xi, yi) = (i32::from(x), i32::from(y));
                let covered = xi >= dest_rect.0 && xi <= dest_rect.2 && yi >= dest_rect.1 && yi <= dest_rect.3;
                if !covered && clip.contains(x, y) {
                    let i = self.idx(x, y);
                    self.cells[i] = fill;
                }
            }
        }
        for row in 0..sh {
            for col in 0..sw {
                let (x, y) = (dx + col, dy + row);
                if x < i32::from(clip.left) || x > i32::from(clip.right) || y < i32::from(clip.top) || y > i32::from(clip.bottom) {
                    continue;
                }
                let i = self.idx(x as i16, y as i16);
                self.cells[i] = copy[(row * sw + col) as usize];
            }
        }
        self.touch(clip);
    }

    /// SetConsoleScreenBufferSize. The window keeps its size, moved up or
    /// left if it would stick out; the text keeps its place (Windows
    /// re-wraps lines to a new width; OpOS does not), the cursor is
    /// brought into the buffer.
    /// Windows refuses a width of 32767 (error 87) and takes 32766.
    pub fn set_size(&mut self, w: i16, h: i16) -> Result<(), Error> {
        if w <= 0 || h <= 0 || w == i16::MAX || w < self.window.width() || h < self.window.height() {
            return Err(Error::InvalidParameter);
        }
        self.resize(w, h)
    }

    fn resize(&mut self, w: i16, h: i16) -> Result<(), Error> {
        if (w, h) == (self.width, self.height) {
            return Ok(());
        }
        let mut cells = blank_cells(w, h, self.attr)?;
        // Fewer rows: what goes is taken from the top, so that the last row
        // with text and the cursor's row stay (as Windows does: its
        // console copies the text into the new buffer, which scrolls).
        let drop = if h < self.height {
            let text = (0..self.height).rev().find(|&y| self.row(y).iter().any(|c| c.ch != SPACE)).unwrap_or(0);
            (text.max(self.cursor.1) + 1 - h).max(0)
        } else {
            0
        };
        let (cw, ch) = (w.min(self.width) as usize, h.min(self.height));
        for y in 0..ch {
            let src = self.idx(0, y + drop);
            let dst = y as usize * w as usize;
            cells[dst..dst + cw].copy_from_slice(&self.cells[src..src + cw]);
        }
        self.cells = cells;
        self.width = w;
        self.height = h;
        self.cursor = (self.cursor.0.min(w - 1), (self.cursor.1 - drop).clamp(0, h - 1));
        let mut win = self.window;
        // The window moves up with the text, as far as it can.
        let up = drop.min(win.top);
        win.top -= up;
        win.bottom -= up;
        let (ww, wh) = (win.width().min(w), win.height().min(h));
        win.left = win.left.min(w - ww).max(0);
        win.top = win.top.min(h - wh).max(0);
        win.right = win.left + ww - 1;
        win.bottom = win.top + wh - 1;
        self.window = win;
        self.vt.margins = None;
        self.touch_all();
        Ok(())
    }

    /// SetConsoleWindowInfo: `r` in buffer coordinates, or with
    /// `!absolute` added to the window's edges. A window larger than the
    /// buffer (or than the largest window) is refused; one that sticks
    /// out of the buffer is moved back into it.
    pub fn set_window(&mut self, absolute: bool, r: Rect) -> Result<(), Error> {
        let mut r = if absolute {
            r
        } else {
            let w = self.window;
            Rect::new(w.left.wrapping_add(r.left), w.top.wrapping_add(r.top), w.right.wrapping_add(r.right), w.bottom.wrapping_add(r.bottom))
        };
        if r.is_empty() {
            return Err(Error::InvalidParameter);
        }
        let (ww, wh) = (i32::from(r.right) - i32::from(r.left) + 1, i32::from(r.bottom) - i32::from(r.top) + 1);
        if ww > i32::from(self.width) || wh > i32::from(self.height) || ww > i32::from(self.largest.0) || wh > i32::from(self.largest.1) {
            return Err(Error::InvalidParameter);
        }
        let (ww, wh) = (ww as i16, wh as i16);
        r.left = r.left.clamp(0, self.width - ww);
        r.top = r.top.clamp(0, self.height - wh);
        r.right = r.left + ww - 1;
        r.bottom = r.top + wh - 1;
        if r != self.window {
            self.window = r;
            self.bump();
        }
        Ok(())
    }

    /// SetConsoleScreenBufferInfoEx's part for the buffer: its size, the
    /// window's size (`window`'s right and bottom are exclusive there),
    /// the attributes and colours. The cursor stays where it is (Windows
    /// ignores the one given).
    pub fn set_info(&mut self, size: (i16, i16), window: Rect, attr: u16, popup: u16, colors: [u32; 16]) -> Result<(), Error> {
        if size.0 <= 0 || size.1 <= 0 {
            return Err(Error::InvalidParameter);
        }
        // Measured: the window becomes as wide as the buffer, and as high
        // as the bottom less the top (the edges taken as exclusive); it
        // stays where it was.
        let ww = size.0;
        let wh = (window.bottom - window.top).clamp(1, size.1);
        // The window first if the buffer gets smaller than it.
        let (cw, ch) = (self.window.width().min(size.0), self.window.height().min(size.1));
        self.window = Rect::new(self.window.left, self.window.top, self.window.left + cw - 1, self.window.top + ch - 1);
        self.resize(size.0, size.1)?;
        let left = self.window.left.min(size.0 - ww);
        let top = self.window.top.min(size.1 - wh);
        self.window = Rect::new(left, top, left + ww - 1, top + wh - 1);
        self.attr = attr;
        self.popup_attr = popup;
        self.colors = colors;
        self.touch_all();
        Ok(())
    }

    /// The host changed the window's size (the Terminal's window was
    /// resized): the buffer is at least that large; the window keeps its
    /// bottom row where it can (so the cursor stays in it) and starts at
    /// the left edge. On the alternate screen, the main screen kept aside
    /// takes the new size too, and the alternate screen becomes exactly
    /// the window's size (it has no rows beyond the window, as on
    /// Windows).
    pub fn host_resize(&mut self, cols: i16, rows: i16, keep_width: bool) -> Result<(), Error> {
        let cols = cols.max(1);
        let rows = rows.max(1);
        if let Some(mut main) = self.alt.take() {
            // The main screen in its place for a moment.
            self.swap_saved(&mut main);
            let r = self.host_resize(cols, rows, keep_width);
            self.swap_saved(&mut main);
            self.alt = Some(main);
            r?;
            self.largest = (self.largest.0.max(cols), self.largest.1.max(rows));
            self.resize(cols, rows)?;
            self.window = Rect::new(0, 0, cols - 1, rows - 1);
            self.vt.margins = None;
            self.pending_wrap = false;
            self.touch_all();
            return Ok(());
        }
        let w = if keep_width { self.width.max(cols) } else { cols };
        let h = self.height.max(rows);
        self.largest = (self.largest.0.max(cols), self.largest.1.max(rows));
        self.resize(w, h)?;
        let bottom = self.window.bottom.max(self.cursor.1).max(rows - 1).min(h - 1);
        let top = bottom - rows + 1;
        self.window = Rect::new(0, top, cols - 1, bottom);
        self.vt.margins = None;
        self.touch_all();
        Ok(())
    }
}

/// ReadConsoleOutput's and WriteConsoleOutput's first step, as Windows
/// takes it: a region wider (in 16 bits) than the caller's array has
/// columns from `coord` on is cut to them, its right edge computed in 32
/// bits and kept in 16 (so a negative room wraps); the same for rows.
pub fn cut_region(region: Rect, array: (i16, i16), coord: (i16, i16)) -> Rect {
    let mut r = region;
    let aw = i32::from(array.0) - i32::from(coord.0);
    let ah = i32::from(array.1) - i32::from(coord.1);
    if i32::from((i32::from(r.right) - i32::from(r.left) + 1) as i16) > aw {
        r.right = (i32::from(r.left) + aw - 1) as i16;
    }
    if i32::from((i32::from(r.bottom) - i32::from(r.top) + 1) as i16) > ah {
        r.bottom = (i32::from(r.top) + ah - 1) as i16;
    }
    r
}

/// The error with the empty rectangle Windows hands back for `r`: its
/// left and top, ending one before them (ERROR_UNHANDLED_EXCEPTION and
/// `r` itself when that would wrap).
fn empty(e: Error, r: Rect) -> (Error, Rect) {
    if r.left == i16::MIN || r.top == i16::MIN {
        return (Error::Exception, r);
    }
    (e, Rect::new(r.left, r.top, r.left - 1, r.top - 1))
}

/// Where in the caller's array the cut region `c`'s part `clipped` starts.
fn at_in_array(c: Rect, clipped: Rect, coord: (i16, i16)) -> (i16, i16) {
    ((i32::from(coord.0) + i32::from(clipped.left) - i32::from(c.left)) as i16, (i32::from(coord.1) + i32::from(clipped.top) - i32::from(c.top)) as i16)
}

impl Screen {
    /// Exchanges the screen's cells, size, cursor, window and attribute
    /// with those kept in `s`.
    fn swap_saved(&mut self, s: &mut Saved) {
        core::mem::swap(&mut self.width, &mut s.width);
        core::mem::swap(&mut self.height, &mut s.height);
        core::mem::swap(&mut self.cells, &mut s.cells);
        core::mem::swap(&mut self.cursor, &mut s.cursor);
        core::mem::swap(&mut self.window, &mut s.window);
        core::mem::swap(&mut self.attr, &mut s.attr);
    }
}

fn blank_cells(width: i16, height: i16, attr: u16) -> Result<Vec<Cell>, Error> {
    let n = width as usize * height as usize;
    if n > MAX_CELLS {
        return Err(Error::NoMemory);
    }
    let mut v = Vec::new();
    v.try_reserve_exact(n).map_err(|_| Error::NoMemory)?;
    v.resize(n, Cell { ch: SPACE, attr });
    Ok(v)
}
