//! Virtual terminal sequences ([`mode::VT`](crate::mode::VT)), as
//! Windows's console interprets them for a screen buffer:
//!
//! * C0: BEL, BS, TAB (to the next stop, never past the last column), LF,
//!   VT and FF (a CR too unless [`NO_AUTO_RETURN`](crate::mode::NO_AUTO_RETURN)),
//!   CR;
//! * ESC: `7`/`8` (save and restore the cursor, attribute and character
//!   set), `D` (index), `E` (next line), `M` (reverse index), `c` (reset),
//!   `(0`/`(B` (DEC line drawing in G0, or ASCII);
//! * CSI: cursor movement (`A`-`G`, `H`/`f`, `d`, `` ` ``, `a`, `e`),
//!   whose rows count from the window's top and stop at its edges (and at
//!   the scroll margins from inside them); erasing (`J`, `K`, `X`; `2J`
//!   moves the window below the last row of text first, as Windows does),
//!   inserting and deleting characters and lines (`@`, `P`, `L`, `M`),
//!   scrolling (`S`, `T`), SGR (`m`), margins (`r`), `s`/`u`, DSR and DA
//!   (answered into the console's input), private modes `?25` (cursor
//!   shown), `?7` (wrapping, which is the console mode's bit) and `?1049`
//!   (the alternate screen), `!p` (soft reset);
//! * OSC 0 and 2: the console's title, ended by BEL or ST.
//!
//! SGR keeps the legacy attributes Windows reports for it: the colours as
//! the nibbles (bold brightens the foreground), reverse as
//! COMMON_LVB_REVERSE_VIDEO, overline as COMMON_LVB_GRID_HORIZONTAL;
//! underline, italics and the rest leave no trace in the attribute; 256
//! colours and direct colours become the nearest of the sixteen.

use crate::{Cell, Effects, GRID_HORIZONTAL, REVERSE, Rect, SPACE, Saved, Screen, color, mode};
use alloc::boxed::Box;
use alloc::vec::Vec;

const MAX_PARAMS: usize = 32;
const MAX_OSC: usize = 4096;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum State {
    Ground,
    Escape,
    /// ESC followed by intermediates (0x20..0x2F); the first one.
    EscInter(u16),
    Csi,
    Osc,
    /// ESC inside an OSC string: `\` ends it.
    OscEsc,
}

#[derive(Clone, Copy, Debug)]
struct SavedCursor {
    cursor: (i16, i16),
    attr: u16,
    graphics: bool,
}

pub(crate) struct Parser {
    state: State,
    params: [u32; MAX_PARAMS],
    count: usize,
    /// Whether a digit came for the current parameter.
    digits: bool,
    private: u16,
    inter: u16,
    osc: Vec<u16>,
    /// G0 is DEC's line drawing set.
    graphics: bool,
    saved: Option<SavedCursor>,
    /// The top and bottom scroll margins, rows relative to the window.
    pub(crate) margins: Option<(i16, i16)>,
    /// The attribute the SGR state below belongs to; if the attribute
    /// changed otherwise (SetConsoleTextAttribute), the state is taken
    /// from it again.
    sync: Option<u16>,
    fg: u8,
    bold: bool,
}

impl Parser {
    pub(crate) fn new() -> Self {
        Self {
            state: State::Ground,
            params: [0; MAX_PARAMS],
            count: 0,
            digits: false,
            private: 0,
            inter: 0,
            osc: Vec::new(),
            graphics: false,
            saved: None,
            margins: None,
            sync: None,
            fg: 7,
            bold: false,
        }
    }

    fn clear_params(&mut self) {
        self.params = [0; MAX_PARAMS];
        self.count = 0;
        self.digits = false;
        self.private = 0;
        self.inter = 0;
    }

    /// Parameter `i` (0 when missing).
    fn p(&self, i: usize) -> u32 {
        if i < self.count { self.params[i] } else { 0 }
    }

    /// Parameter `i` as a count: missing or 0 is 1.
    fn n(&self, i: usize) -> i16 {
        self.p(i).clamp(1, 32767) as i16
    }
}

/// What DEC's special graphics set puts for 0x5F..0x7E.
const DEC_GRAPHICS: [u16; 32] = [
    0x00A0, 0x25C6, 0x2592, 0x2409, 0x240C, 0x240D, 0x240A, 0x00B0, 0x00B1, 0x2424, 0x240B, 0x2518, 0x2510, 0x250C, 0x2514, 0x253C, //
    0x23BA, 0x23BB, 0x2500, 0x23BC, 0x23BD, 0x251C, 0x2524, 0x2534, 0x252C, 0x2502, 0x2264, 0x2265, 0x03C0, 0x2260, 0x00A3, 0x00B7,
];

impl Screen {
    pub(crate) fn write_vt(&mut self, text: &[u16], fx: &mut Effects) {
        for &c in text {
            self.vt_char(c, fx);
        }
    }

    fn vt_char(&mut self, c: u16, fx: &mut Effects) {
        match self.vt.state {
            State::Ground => match c {
                0x1B => {
                    self.vt.clear_params();
                    self.vt.state = State::Escape;
                }
                0x00..=0x1F | 0x7F => self.control(c, fx),
                _ => self.print(c),
            },
            State::Escape => self.escape(c, fx),
            State::EscInter(first) => {
                if (0x20..=0x2F).contains(&c) {
                    return;
                }
                self.vt.state = State::Ground;
                if first == u16::from(b'(') {
                    match c {
                        0x30 => self.vt.graphics = true,
                        0x42 => self.vt.graphics = false,
                        _ => {}
                    }
                }
            }
            State::Csi => self.csi_char(c, fx),
            State::Osc => match c {
                0x07 => self.osc_end(fx),
                0x1B => self.vt.state = State::OscEsc,
                _ => {
                    if self.vt.osc.len() < MAX_OSC {
                        self.vt.osc.push(c);
                    }
                }
            },
            State::OscEsc => {
                if c == u16::from(b'\\') {
                    self.osc_end(fx);
                } else {
                    self.vt.osc.clear();
                    self.vt.state = State::Escape;
                    self.vt.clear_params();
                    self.escape(c, fx);
                }
            }
        }
    }

    fn control(&mut self, c: u16, fx: &mut Effects) {
        match c {
            0x07 => fx.bell = true,
            0x08 => {
                self.pending_wrap = false;
                if self.cursor.0 > 0 {
                    self.cursor.0 -= 1;
                }
            }
            0x09 => {
                self.pending_wrap = false;
                self.cursor.0 = ((i32::from(self.cursor.0) / 8 + 1) * 8).min(i32::from(self.width) - 1) as i16;
            }
            0x0A..=0x0C => {
                if self.mode & mode::NO_AUTO_RETURN == 0 {
                    self.cursor.0 = 0;
                }
                self.pending_wrap = false;
                self.index();
            }
            0x0D => {
                self.pending_wrap = false;
                self.cursor.0 = 0;
            }
            _ => {}
        }
    }

    fn print(&mut self, c: u16) {
        if self.pending_wrap {
            self.pending_wrap = false;
            if self.mode & mode::WRAP != 0 {
                self.cursor.0 = 0;
                self.index();
            }
        }
        let ch = if self.vt.graphics && (0x5F..=0x7E).contains(&c) { DEC_GRAPHICS[usize::from(c - 0x5F)] } else { c };
        let (x, y) = self.cursor;
        self.put(x, y, ch, self.attr);
        if x >= self.width - 1 {
            self.pending_wrap = self.mode & mode::WRAP != 0;
        } else {
            self.cursor.0 += 1;
        }
    }

    fn escape(&mut self, c: u16, fx: &mut Effects) {
        self.vt.state = State::Ground;
        match c {
            0x5B => {
                self.vt.clear_params();
                self.vt.state = State::Csi;
            }
            0x5D => {
                self.vt.osc.clear();
                self.vt.state = State::Osc;
            }
            0x20..=0x2F => self.vt.state = State::EscInter(c),
            0x37 => self.save_cursor(),
            0x38 => self.restore_cursor(),
            0x44 => {
                self.pending_wrap = false;
                self.index();
            }
            0x45 => {
                self.pending_wrap = false;
                self.cursor.0 = 0;
                self.index();
            }
            0x4D => {
                self.pending_wrap = false;
                self.reverse_index();
            }
            0x63 => self.reset_all(),
            0x1B => {
                self.vt.clear_params();
                self.vt.state = State::Escape;
            }
            0x00..=0x1A | 0x1C..=0x1F => {
                self.control(c, fx);
                self.vt.state = State::Escape;
            }
            _ => {}
        }
    }

    fn csi_char(&mut self, c: u16, fx: &mut Effects) {
        match c {
            0x30..=0x39 => {
                let i = self.vt.count.max(1) - 1;
                if self.vt.count == 0 {
                    self.vt.count = 1;
                }
                if i < MAX_PARAMS {
                    self.vt.params[i] = (self.vt.params[i] * 10 + u32::from(c - 0x30)).min(65535);
                }
                self.vt.digits = true;
            }
            0x3A | 0x3B => {
                if self.vt.count == 0 {
                    self.vt.count = 1;
                }
                if self.vt.count < MAX_PARAMS {
                    self.vt.count += 1;
                }
                self.vt.digits = false;
            }
            0x3C..=0x3F => {
                if self.vt.count == 0 && self.vt.private == 0 {
                    self.vt.private = c;
                }
            }
            0x20..=0x2F => self.vt.inter = c,
            0x40..=0x7E => {
                self.vt.state = State::Ground;
                self.dispatch(c as u8, fx);
            }
            0x1B => {
                self.vt.clear_params();
                self.vt.state = State::Escape;
            }
            0x18 | 0x1A => self.vt.state = State::Ground,
            0x00..=0x1F => self.control(c, fx),
            _ => {}
        }
    }

    fn osc_end(&mut self, fx: &mut Effects) {
        self.vt.state = State::Ground;
        let s = core::mem::take(&mut self.vt.osc);
        let Some(semi) = s.iter().position(|&c| c == u16::from(b';')) else { return };
        let kind: &[u16] = &s[..semi];
        if kind == [u16::from(b'0')] || kind == [u16::from(b'2')] {
            fx.title = Some(s[semi + 1..].to_vec());
        }
    }

    // --------------------------------------------------- the cursor ----

    /// The rows the cursor moves between and scrolling happens in: the
    /// margins if there are any, else the window.
    fn region(&self) -> (i16, i16) {
        match self.vt.margins {
            Some((t, b)) => ((self.window.top + t).min(self.height - 1), (self.window.top + b).min(self.height - 1)),
            None => (self.window.top, self.window.bottom),
        }
    }

    /// LF, IND: down a row; at the bottom of the region it scrolls. Without
    /// margins at the window's bottom the window moves down a row (the row
    /// it uncovers is erased) or, at the buffer's bottom, the whole buffer
    /// scrolls.
    fn index(&mut self) {
        let y = self.cursor.1;
        if let Some((top, bottom)) = self.vt.margins.map(|_| self.region()) {
            if y == bottom {
                self.scroll_rows(top, bottom, 1, self.attr);
            } else if y < self.window.bottom.min(self.height - 1) {
                self.cursor.1 += 1;
            }
            return;
        }
        if y == self.window.bottom {
            if self.window.bottom >= self.height - 1 {
                self.scroll_rows(0, self.height - 1, 1, self.attr);
            } else {
                self.window.top += 1;
                self.window.bottom += 1;
                self.cursor.1 += 1;
                let w = self.width;
                self.blank(self.cursor.1, 0, w - 1, self.attr);
                self.bump();
            }
        } else if y < self.height - 1 {
            self.cursor.1 += 1;
        }
    }

    /// RI: up a row; at the top of the region it scrolls down.
    fn reverse_index(&mut self) {
        let (top, bottom) = self.region();
        if self.cursor.1 == top {
            self.scroll_rows(top, bottom, -1, self.attr);
        } else if self.cursor.1 > 0 {
            self.cursor.1 -= 1;
        }
    }

    fn save_cursor(&mut self) {
        self.vt.saved = Some(SavedCursor { cursor: self.cursor, attr: self.attr, graphics: self.vt.graphics });
    }

    fn restore_cursor(&mut self) {
        if let Some(s) = self.vt.saved {
            self.cursor = (s.cursor.0.min(self.width - 1), s.cursor.1.min(self.height - 1));
            self.attr = s.attr;
            self.vt.graphics = s.graphics;
        } else {
            self.cursor = (0, self.window.top);
        }
        self.pending_wrap = false;
    }

    /// RIS: the whole buffer blank in the default attribute, the cursor at
    /// the top left.
    fn reset_all(&mut self) {
        self.attr = self.default_attr;
        let (w, h) = (self.width, self.height);
        for c in &mut self.cells {
            *c = Cell { ch: SPACE, attr: self.default_attr };
        }
        self.touch(Rect::new(0, 0, w - 1, h - 1));
        let (ww, wh) = (self.window.width(), self.window.height());
        self.window = Rect::new(0, 0, ww - 1, wh - 1);
        self.cursor = (0, 0);
        self.pending_wrap = false;
        self.cursor_visible = true;
        self.vt.graphics = false;
        self.vt.saved = None;
        self.vt.margins = None;
        self.vt.sync = None;
    }

    /// Rows the vertical movements stop at: the margins from inside them,
    /// else the window.
    fn vertical_limits(&self) -> (i16, i16) {
        let (wt, wb) = (self.window.top, self.window.bottom.min(self.height - 1));
        match self.vt.margins {
            Some(_) => {
                let (t, b) = self.region();
                let y = self.cursor.1;
                (if y >= t { t } else { wt }, if y <= b { b } else { wb })
            }
            None => (wt, wb),
        }
    }

    fn move_rows(&mut self, n: i16) {
        let (top, bottom) = self.vertical_limits();
        self.cursor.1 = (self.cursor.1.saturating_add(n)).clamp(top, bottom.max(top));
    }

    fn set_column(&mut self, x: i32) {
        self.cursor.0 = x.clamp(0, i32::from(self.width) - 1) as i16;
    }

    /// A row counted from the window's top (1 is the first), kept in it.
    fn set_row(&mut self, row: i16) {
        let y = i32::from(self.window.top) + i32::from(row.max(1)) - 1;
        self.cursor.1 = y.min(i32::from(self.window.bottom.min(self.height - 1))) as i16;
    }

    // --------------------------------------------------- dispatching ----

    fn dispatch(&mut self, f: u8, fx: &mut Effects) {
        let private = self.vt.private;
        if private == u16::from(b'?') {
            match f {
                b'h' | b'l' => self.private_modes(f == b'h'),
                _ => {}
            }
            return;
        }
        if private != 0 {
            return;
        }
        if self.vt.inter != 0 {
            if self.vt.inter == u16::from(b'!') && f == b'p' {
                self.soft_reset();
            }
            return;
        }
        let (x, y) = self.cursor;
        let n = self.vt.n(0);
        let moves = matches!(f, b'A'..=b'H' | b'f' | b'd' | b'`' | b'a' | b'e');
        if moves {
            self.pending_wrap = false;
        }
        match f {
            b'A' => self.move_rows(-n),
            b'B' | b'e' => self.move_rows(n),
            b'C' | b'a' => self.set_column(i32::from(x) + i32::from(n)),
            b'D' => self.set_column(i32::from(x) - i32::from(n)),
            b'E' => {
                self.move_rows(n);
                self.cursor.0 = 0;
            }
            b'F' => {
                self.move_rows(-n);
                self.cursor.0 = 0;
            }
            b'G' | b'`' => self.set_column(i32::from(n) - 1),
            b'H' | b'f' => {
                self.set_row(n);
                self.set_column(i32::from(self.vt.n(1)) - 1);
            }
            b'd' => self.set_row(n),
            b'J' => self.erase_display(self.vt.p(0)),
            b'K' => {
                let w = self.width;
                match self.vt.p(0) {
                    0 => self.blank(y, x, w - 1, self.attr),
                    1 => self.blank(y, 0, x, self.attr),
                    2 => self.blank(y, 0, w - 1, self.attr),
                    _ => {}
                }
            }
            b'X' => {
                let end = (i32::from(x) + i32::from(n) - 1).min(i32::from(self.width) - 1) as i16;
                self.blank(y, x, end, self.attr);
            }
            b'@' | b'P' => {
                let w = self.width as usize;
                let k = (n as usize).min(w - x as usize);
                let i = self.idx(0, y);
                let row = &mut self.cells[i..i + w];
                let blank = Cell { ch: SPACE, attr: self.attr };
                if f == b'@' {
                    row.copy_within(x as usize..w - k, x as usize + k);
                    row[x as usize..x as usize + k].fill(blank);
                } else {
                    row.copy_within(x as usize + k.., x as usize);
                    row[w - k..].fill(blank);
                }
                let wm = self.width - 1;
                self.touch(Rect::new(x, y, wm, y));
            }
            b'L' | b'M' => {
                let (top, bottom) = self.region();
                if y >= top && y <= bottom {
                    self.scroll_rows(y, bottom, if f == b'L' { -n } else { n }, self.attr);
                    self.cursor.0 = 0;
                }
            }
            b'S' | b'T' => {
                let (top, bottom) = self.region();
                self.scroll_rows(top, bottom, if f == b'S' { n } else { -n }, self.attr);
            }
            b'm' => self.sgr(),
            b'r' => self.set_margins(),
            b's' => self.vt.saved = Some(SavedCursor { cursor: self.cursor, attr: self.attr, graphics: self.vt.graphics }),
            b'u' => {
                if let Some(s) = self.vt.saved {
                    self.cursor = (s.cursor.0.min(self.width - 1), s.cursor.1.min(self.height - 1));
                    self.pending_wrap = false;
                }
            }
            b'n' => match self.vt.p(0) {
                5 => push_str(&mut fx.reply, "\x1b[0n"),
                6 => {
                    let row = i32::from(self.cursor.1) - i32::from(self.window.top) + 1;
                    push_str(&mut fx.reply, "\x1b[");
                    push_num(&mut fx.reply, row.max(1) as u32);
                    fx.reply.push(u16::from(b';'));
                    push_num(&mut fx.reply, u32::from(self.cursor.0 as u16) + 1);
                    fx.reply.push(u16::from(b'R'));
                }
                _ => {}
            },
            b'c' => {
                if self.vt.p(0) == 0 {
                    push_str(&mut fx.reply, "\x1b[?1;0c");
                }
            }
            _ => {}
        }
    }

    fn private_modes(&mut self, set: bool) {
        for i in 0..self.vt.count.max(1) {
            match self.vt.p(i) {
                25 => {
                    self.cursor_visible = set;
                    self.bump();
                }
                7 => {
                    if set {
                        self.mode |= mode::WRAP;
                    } else {
                        self.mode &= !mode::WRAP;
                        self.pending_wrap = false;
                    }
                }
                47 | 1047 | 1049 => {
                    if set {
                        self.enter_alternate();
                    } else {
                        self.leave_alternate();
                    }
                }
                _ => {}
            }
        }
    }

    /// DECSTR: attributes, margins, the cursor's visibility, the saved
    /// cursor and the character set as at the start.
    fn soft_reset(&mut self) {
        self.attr = self.default_attr;
        self.vt.sync = None;
        self.vt.margins = None;
        self.vt.saved = None;
        self.vt.graphics = false;
        self.cursor_visible = true;
        self.pending_wrap = false;
    }

    fn set_margins(&mut self) {
        let wh = self.window.height();
        let top = self.vt.p(0).max(1) as i32;
        let bottom = if self.vt.p(1) == 0 { i32::from(wh) } else { self.vt.p(1) as i32 };
        if top >= bottom || bottom > i32::from(wh) {
            return;
        }
        self.vt.margins = if top == 1 && bottom == i32::from(wh) { None } else { Some((top as i16 - 1, bottom as i16 - 1)) };
        self.cursor = (0, self.window.top);
        self.pending_wrap = false;
    }

    /// ED.
    fn erase_display(&mut self, how: u32) {
        let (x, y) = self.cursor;
        let w = self.width;
        let bottom = self.window.bottom.min(self.height - 1);
        match how {
            0 => {
                self.blank(y, x, w - 1, self.attr);
                for r in y + 1..=bottom {
                    self.blank(r, 0, w - 1, self.attr);
                }
            }
            1 => {
                for r in self.window.top..y {
                    self.blank(r, 0, w - 1, self.attr);
                }
                self.blank(y, 0, x, self.attr);
            }
            2 => {
                // The window moves below the last row with text (the
                // buffer scrolling up if it must), so that what was shown
                // stays above it; the cursor keeps its place in the window.
                let last = (0..self.height).rev().find(|&r| self.row(r).iter().any(|c| c.ch != SPACE));
                if let Some(last) = last {
                    let wh = self.window.height();
                    let mut top = last + 1;
                    if i32::from(top) + i32::from(wh) > i32::from(self.height) {
                        let up = top + wh - self.height;
                        self.scroll_rows(0, self.height - 1, up, self.attr);
                        top = self.height - wh;
                    }
                    let shift = top - self.window.top;
                    self.window.top = top;
                    self.window.bottom = top + wh - 1;
                    self.cursor.1 = (self.cursor.1 + shift).clamp(0, self.height - 1);
                    self.bump();
                }
                for r in self.window.top..=self.window.bottom.min(self.height - 1) {
                    self.blank(r, 0, w - 1, self.attr);
                }
            }
            3 => {
                // The rows above the window go.
                let top = self.window.top;
                if top > 0 {
                    self.scroll_rows(0, self.height - 1, top, self.attr);
                    self.window.top = 0;
                    self.window.bottom -= top;
                    self.cursor.1 = (self.cursor.1 - top).max(0);
                    self.bump();
                }
            }
            _ => {}
        }
    }

    // ---------------------------------------------------------- SGR ----

    fn sgr(&mut self) {
        if self.vt.sync != Some(self.attr) {
            self.vt.fg = (self.attr & 0xF) as u8;
            self.vt.bold = false;
        }
        let mut fg = self.vt.fg;
        let mut bg = ((self.attr >> 4) & 0xF) as u8;
        let mut flags = self.attr & 0xFF00;
        let mut bold = self.vt.bold;
        let (dfg, dbg) = ((self.default_attr & 0xF) as u8, ((self.default_attr >> 4) & 0xF) as u8);
        let count = self.vt.count.max(1);
        let mut i = 0;
        while i < count {
            match self.vt.p(i) {
                0 => {
                    fg = dfg;
                    bg = dbg;
                    bold = false;
                    flags = self.default_attr & 0xFF00;
                }
                1 => bold = true,
                22 => bold = false,
                7 => flags |= REVERSE,
                27 => flags &= !REVERSE,
                53 => flags |= GRID_HORIZONTAL,
                55 => flags &= !GRID_HORIZONTAL,
                p @ 30..=37 => fg = color::from_ansi((p - 30) as u8),
                39 => fg = dfg,
                p @ 40..=47 => bg = color::from_ansi((p - 40) as u8),
                49 => bg = dbg,
                p @ 90..=97 => fg = color::from_ansi((p - 90) as u8) | 8,
                p @ 100..=107 => bg = color::from_ansi((p - 100) as u8) | 8,
                p @ (38 | 48) => {
                    let c = match self.vt.p(i + 1) {
                        5 => {
                            i += 2;
                            Some(color::index(self.vt.p(i).min(255) as u8))
                        }
                        2 => {
                            let rgb = (self.vt.p(i + 2).min(255) as u8, self.vt.p(i + 3).min(255) as u8, self.vt.p(i + 4).min(255) as u8);
                            i += 4;
                            Some(color::nearest(rgb.0, rgb.1, rgb.2))
                        }
                        _ => None,
                    };
                    if let Some(c) = c {
                        if p == 38 {
                            fg = c;
                        } else {
                            bg = c;
                        }
                    }
                }
                _ => {}
            }
            i += 1;
        }
        self.vt.fg = fg;
        self.vt.bold = bold;
        self.attr = flags | (u16::from(bg) << 4) | u16::from(fg | if bold { 8 } else { 0 });
        self.vt.sync = Some(self.attr);
    }

    // ---------------------------------------------- alternate screen ----

    fn enter_alternate(&mut self) {
        if self.alt.is_some() {
            return;
        }
        let (ww, wh) = (self.window.width(), self.window.height());
        let Ok(cells) = crate::blank_cells(ww, wh, self.attr) else { return };
        let saved = Saved {
            width: self.width,
            height: self.height,
            cells: core::mem::replace(&mut self.cells, cells),
            cursor: self.cursor,
            window: self.window,
            attr: self.attr,
        };
        self.alt = Some(Box::new(saved));
        self.width = ww;
        self.height = wh;
        let (cx, cy) = (self.cursor.0 - self.window.left, self.cursor.1 - self.window.top);
        self.cursor = (cx.clamp(0, ww - 1), cy.clamp(0, wh - 1));
        self.window = Rect::new(0, 0, ww - 1, wh - 1);
        self.vt.margins = None;
        self.pending_wrap = false;
        self.touch_all();
    }

    fn leave_alternate(&mut self) {
        let Some(s) = self.alt.take() else { return };
        let s = *s;
        self.width = s.width;
        self.height = s.height;
        self.cells = s.cells;
        self.cursor = s.cursor;
        self.window = s.window;
        self.attr = s.attr;
        self.vt.margins = None;
        self.pending_wrap = false;
        self.touch_all();
    }
}

fn push_str(out: &mut Vec<u16>, s: &str) {
    out.extend(s.bytes().map(u16::from));
}

fn push_num(out: &mut Vec<u16>, n: u32) {
    let mut buf = [0u8; 10];
    let mut k = buf.len();
    let mut v = n;
    loop {
        k -= 1;
        buf[k] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    out.extend(buf[k..].iter().map(|&b| u16::from(b)));
}
