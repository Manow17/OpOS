//! EDIT: single-line and multi-line text, the selection and caret,
//! scrolling, undo, and the EM_* messages.
//!
//! Measured on Windows 11 (win/tests/c/ctledit.c):
//!
//! * WS_BORDER is taken off the style and the control draws its border
//!   inside its client area; the text is inset 2 pixels from it (1 inside
//!   WS_EX_CLIENTEDGE). A single line's formatting rectangle is a line
//!   high, inset from the top only when the client has room for the inset
//!   on both sides; a multi-line one holds a whole number of lines.
//! * WM_SETFONT sets the margins from the font's average character width
//!   (`(ave + 1) / 3` left, `ave / 2` right); EM_SETMARGINS with
//!   EC_USEFONTINFO sets them to 0.
//! * WM_SETTEXT (and the text at creation) clears the undo and the
//!   modified flag and puts the caret at 0; a single-line control then
//!   sends EN_UPDATE and EN_CHANGE, a multi-line one nothing.
//! * EM_SETSEL with -1 as the start takes the selection away (at the
//!   caret); the other values are unsigned and stop at the end. A
//!   multi-line control does not scroll to the new caret.
//! * Each change sends EN_UPDATE, then EN_HSCROLL or EN_VSCROLL if the
//!   caret is scrolled into view, then EN_CHANGE. Past the limit,
//!   EN_MAXTEXT (EM_REPLACESEL: see `replace_sel`).
//! * Undo is one level: undoing selects what it put back; undoing again
//!   redoes. Typing at the end of what was typed adds to the same undo.
//! * The clipboard (win/tests/c/ctlclip.c): WM_COPY puts the selection
//!   there as CF_TEXT from an ANSI control (one made ANSI, or the field of
//!   an ANSI combo box), else CF_UNICODETEXT, owned by the control, and
//!   answers the bytes copied; nothing from a password control or an
//!   empty selection. WM_CUT does nothing in a read-only control or
//!   without a selection, else sends WM_COPY and deletes what it copied.
//!   WM_PASTE answers 1, does nothing in a read-only control, and else
//!   replaces the selection as typing would (cased, but not checked
//!   against ES_NUMBER, and also in a password control) with the text up
//!   to a NUL, in a single-line control up to the first CR; past the
//!   limit what fits, with EN_MAXTEXT (before the change in a single-line
//!   control, after it in a multi-line one); EN_UPDATE and EN_CHANGE come
//!   even when there was nothing to paste. WM_CLEAR answers 0.
//! * A multi-line control asked WM_GETDLGCODE with a message (as a dialog
//!   does) ignores Tab characters, and Return ones without ES_WANTRETURN,
//!   from then on; its Tab key moves the dialog's focus and its Return key
//!   presses the default button.
//! * Up and Down in a multi-line control take and let go of the capture
//!   (WM_CAPTURECHANGED). Ctrl+Backspace (0x7F) is typed as a character;
//!   Ctrl+Z sends EM_UNDO.
//! * EM_POSFROMCHAR of the end is -1 in a single-line control (whose y is
//!   0); EM_CHARFROMPOS outside the client area is -1. The caret, when its
//!   place is outside the formatting rectangle, is put at (-20000, -20000).
//! * Tab stops are every 32 dialog units (of the font's average width),
//!   or as EM_SETTABSTOPS sets them.
//! * Scrolling a page moves the visible lines less one (or the
//!   formatting rectangle's width less one pixel); EM_SCROLL and WM_VSCROLL
//!   answer MAKELONG(lines, TRUE), WM_HSCROLL MAKELONG(pixels, TRUE). A
//!   multi-line control's scroll bars show the lines (0 to count - 1, a
//!   page of the visible lines) and the widest line's pixels (a page of
//!   the rectangle's width); bringing the caret into view from the side
//!   leaves a quarter of the width beyond it.
//! * The mouse wheel scrolls a multi-line control that has a vertical
//!   scroll bar three lines a notch (40 units a line; what is short of a
//!   line is kept, for every edit control, until the wheel turns the
//!   other way), up at most a page at a time; with Ctrl or Shift, and in
//!   a single-line control, it goes to the parent (piece 15: Notepad did
//!   not scroll by the wheel).

use super::draw::{self, Canvas, Measure};
use super::*;
use alloc::vec::Vec;

const EM_GETSEL: u32 = 0x00B0;
const EM_SETSEL: u32 = 0x00B1;
const EM_GETRECT: u32 = 0x00B2;
const EM_SETRECT: u32 = 0x00B3;
const EM_SETRECTNP: u32 = 0x00B4;
const EM_SCROLL: u32 = 0x00B5;
const EM_LINESCROLL: u32 = 0x00B6;
const EM_SCROLLCARET: u32 = 0x00B7;
const EM_GETMODIFY: u32 = 0x00B8;
const EM_SETMODIFY: u32 = 0x00B9;
const EM_GETLINECOUNT: u32 = 0x00BA;
const EM_LINEINDEX: u32 = 0x00BB;
const EM_GETTHUMB: u32 = 0x00BE;
const EM_LINELENGTH: u32 = 0x00C1;
const EM_REPLACESEL: u32 = 0x00C2;
const EM_GETLINE: u32 = 0x00C4;
const EM_LIMITTEXT: u32 = 0x00C5;
const EM_CANUNDO: u32 = 0x00C6;
const EM_UNDO: u32 = 0x00C7;
const EM_FMTLINES: u32 = 0x00C8;
const EM_LINEFROMCHAR: u32 = 0x00C9;
const EM_SETTABSTOPS: u32 = 0x00CB;
const EM_SETPASSWORDCHAR: u32 = 0x00CC;
const EM_EMPTYUNDOBUFFER: u32 = 0x00CD;
const EM_GETFIRSTVISIBLELINE: u32 = 0x00CE;
const EM_SETREADONLY: u32 = 0x00CF;
const EM_GETPASSWORDCHAR: u32 = 0x00D2;
const EM_SETMARGINS: u32 = 0x00D3;
const EM_GETMARGINS: u32 = 0x00D4;
const EM_GETLIMITTEXT: u32 = 0x00D5;
const EM_POSFROMCHAR: u32 = 0x00D6;
const EM_CHARFROMPOS: u32 = 0x00D7;

const ES_CENTER: u32 = 0x1;
const ES_RIGHT: u32 = 0x2;
const ES_MULTILINE: u32 = 0x4;
const ES_UPPERCASE: u32 = 0x8;
const ES_LOWERCASE: u32 = 0x10;
const ES_PASSWORD: u32 = 0x20;
const ES_AUTOHSCROLL: u32 = 0x80;
const ES_NOHIDESEL: u32 = 0x100;
const ES_READONLY: u32 = 0x800;
const ES_WANTRETURN: u32 = 0x1000;
const ES_NUMBER: u32 = 0x2000;
/// A combo box's edit field (an undocumented style the combo box gives it).
pub const ES_COMBO: u32 = 0x200;

const EN_SETFOCUS: u32 = 0x100;
const EN_KILLFOCUS: u32 = 0x200;
const EN_CHANGE: u32 = 0x300;
const EN_UPDATE: u32 = 0x400;
const EN_MAXTEXT: u32 = 0x501;
const EN_HSCROLL: u32 = 0x601;
const EN_VSCROLL: u32 = 0x602;

const EC_LEFTMARGIN: usize = 1;
const EC_RIGHTMARGIN: usize = 2;
const EC_USEFONTINFO: usize = 0xFFFF;

const SB_LINEUP: u32 = 0;
const SB_LINEDOWN: u32 = 1;
const SB_PAGEUP: u32 = 2;
const SB_PAGEDOWN: u32 = 3;
const SB_THUMBPOSITION: u32 = 4;
const SB_THUMBTRACK: u32 = 5;
const SB_TOP: u32 = 6;
const SB_BOTTOM: u32 = 7;

const VK_PRIOR: usize = 0x21;
const VK_NEXT: usize = 0x22;
const VK_END: usize = 0x23;
const VK_HOME: usize = 0x24;
const VK_LEFT: usize = 0x25;
const VK_UP: usize = 0x26;
const VK_RIGHT: usize = 0x27;
const VK_DOWN: usize = 0x28;
const VK_INSERT: usize = 0x2D;
const VK_DELETE: usize = 0x2E;

const CR: u16 = 13;
const LF: u16 = 10;
const TAB: u16 = 9;

/// Where the caret goes when its place is not shown (measured).
const HIDDEN: i32 = -20000;

#[derive(Clone, Copy)]
struct Line {
    start: usize,
    len: usize,
    /// Ends in a soft break (word wrap), not a CR LF.
    soft: bool,
}

struct Undo {
    at: usize,
    removed: Vec<u16>,
    inserted: usize,
}

struct Edit {
    text: Vec<u16>,
    anchor: usize,
    caret: usize,
    font: usize,
    line_h: i32,
    ave: i32,
    margins: (i32, i32),
    rect: [i32; 4],
    /// EM_SETRECT set the rectangle (sizing leaves it).
    rect_set: bool,
    border: bool,
    limit: usize,
    password: u16,
    modified: bool,
    undo: Option<Undo>,
    /// The last change was typing that more typing may join.
    typing: bool,
    first: usize,
    xoff: i32,
    lines: Vec<Line>,
    widest: i32,
    tabs: Vec<i32>,
    focused: bool,
    /// Asked WM_GETDLGCODE with a message: in a dialog.
    dialog: bool,
    fmt: bool,
    thumb: i32,
    dragging: bool,
    /// Made as an ANSI window (or the field of an ANSI combo box): its
    /// clipboard text is CF_TEXT, else CF_UNICODETEXT.
    ansi: bool,
}

fn ed(h: usize) -> Option<&'static mut Edit> {
    state::<Edit>(h)
}

fn multi(style: u32) -> bool {
    style & ES_MULTILINE != 0
}

fn is_space(c: u16) -> bool {
    matches!(c, 0x20 | 9 | 10 | 13)
}

impl Edit {
    fn sel(&self) -> (usize, usize) {
        (self.anchor.min(self.caret), self.anchor.max(self.caret))
    }

    fn visible_lines(&self) -> usize {
        (((self.rect[3] - self.rect[1]) / self.line_h.max(1)).max(1)) as usize
    }

    fn width(&self) -> i32 {
        self.rect[2] - self.rect[0]
    }

    /// The tab stops in pixels (from the line's start).
    fn stops(&self) -> (Vec<i32>, i32) {
        let px = |dlu: i32| ((i64::from(dlu) * i64::from(self.ave) + 2) / 4) as i32;
        match self.tabs.len() {
            0 => (Vec::new(), px(32).max(1)),
            1 => (Vec::new(), px(self.tabs[0]).max(1)),
            n => {
                let v: Vec<i32> = self.tabs.iter().map(|&d| px(d)).collect();
                let step = (v[n - 1] - v[n - 2]).max(1);
                (v, step)
            }
        }
    }

    /// The x after each of `s`'s characters (from 0 at its start).
    fn advances(&self, m: &Measure, s: &[u16], style: u32) -> Vec<i32> {
        let mut out = Vec::with_capacity(s.len());
        if self.password != 0 && !multi(style) {
            let w = m.width(&[self.password]);
            for i in 0..s.len() {
                out.push(w * (i as i32 + 1));
            }
            return out;
        }
        let (stops, step) = self.stops();
        let mut x = 0;
        let mut i = 0;
        while i < s.len() {
            if s[i] == TAB && multi(style) {
                let next = stops.iter().copied().find(|&t| t > x).unwrap_or_else(|| {
                    let last = stops.last().copied().unwrap_or(0);
                    if x < last { last } else { last + ((x - last) / step + 1) * step }
                });
                x = next;
                out.push(x);
                i += 1;
                continue;
            }
            let mut j = i;
            while j < s.len() && !(s[j] == TAB && multi(style)) {
                j += 1;
            }
            let base = x;
            for e in m.ends(&s[i..j]) {
                out.push(base + e);
                x = base + e;
            }
            i = j;
        }
        out
    }

    fn line_of(&self, i: usize) -> usize {
        match self.lines.binary_search_by(|l| l.start.cmp(&i)) {
            Ok(k) => k,
            Err(k) => k.saturating_sub(1),
        }
    }

    fn line_text(&self, k: usize) -> &[u16] {
        let l = self.lines[k];
        &self.text[l.start..l.start + l.len]
    }

    fn line_end(&self, k: usize) -> usize {
        let l = self.lines[k];
        l.start + l.len
    }
}

/// Works out the lines (word wrap in a multi-line control without
/// ES_AUTOHSCROLL) and the widest.
fn layout(s: &mut Edit, style: u32) {
    let m = Measure::new(s.font);
    let mut lines = Vec::new();
    let mut widest = 0;
    if !multi(style) {
        let w = s.advances(&m, &s.text, style).last().copied().unwrap_or(0);
        lines.push(Line { start: 0, len: s.text.len(), soft: false });
        widest = w;
    } else {
        let wrap = style & ES_AUTOHSCROLL == 0;
        let width = s.width();
        let mut at = 0;
        loop {
            // The hard line from `at`.
            let mut end = at;
            while end < s.text.len() && !(s.text[end] == CR && s.text.get(end + 1) == Some(&LF)) {
                end += 1;
            }
            let hard = &s.text[at..end];
            if !wrap {
                let w = s.advances(&m, hard, style).last().copied().unwrap_or(0);
                widest = widest.max(w);
                lines.push(Line { start: at, len: end - at, soft: false });
            } else {
                let mut start = 0;
                loop {
                    let rest = &hard[start..];
                    let xs = s.advances(&m, rest, style);
                    let fit = xs.iter().take_while(|&&x| x <= width).count();
                    if fit == rest.len() {
                        widest = widest.max(xs.last().copied().unwrap_or(0));
                        lines.push(Line { start: at + start, len: rest.len(), soft: false });
                        break;
                    }
                    let mut e = if rest[fit] == 0x20 {
                        fit
                    } else {
                        match rest[..fit].iter().rposition(|&c| c == 0x20) {
                            Some(j) => j + 1,
                            None => fit.max(1),
                        }
                    };
                    while e < rest.len() && rest[e] == 0x20 {
                        e += 1;
                    }
                    if e >= rest.len() {
                        lines.push(Line { start: at + start, len: rest.len(), soft: false });
                        widest = widest.max(width);
                        break;
                    }
                    widest = widest.max(xs[e - 1].min(width));
                    lines.push(Line { start: at + start, len: e, soft: true });
                    start += e;
                }
            }
            if end >= s.text.len() {
                break;
            }
            at = end + 2;
        }
    }
    s.lines = lines;
    s.widest = widest;
    let max_first = s.lines.len().saturating_sub(s.visible_lines());
    if s.first > max_first {
        s.first = max_first;
    }
}

/// The formatting rectangle from the client size, margins and font.
fn format_rect(h: usize, s: &mut Edit) {
    if s.rect_set {
        return;
    }
    let style = style(h);
    let (cw, ch) = client_size(h);
    let ins = if s.border {
        2
    } else if ex_style(h) & WS_EX_CLIENTEDGE != 0 {
        1
    } else {
        0
    };
    let lh = s.line_h;
    let left = ins + s.margins.0;
    let right = (cw - ins - s.margins.1).max(left);
    if multi(style) {
        let n = ((ch - 2 * ins) / lh.max(1)).max(1);
        s.rect = [left, ins, right, ins + n * lh];
    } else {
        let top = if ch >= lh + 2 * ins { ins } else { 0 };
        s.rect = [left, top, right, top + lh];
    }
}

fn set_font_metrics(s: &mut Edit) {
    let tm = draw::metrics(s.font);
    s.line_h = tm.height.max(1);
    s.ave = tm.ave_char_width.max(1);
}

/// The x of index `i` within its line, from the line's start.
fn x_in_line(s: &Edit, m: &Measure, k: usize, i: usize, style: u32) -> i32 {
    let l = s.lines[k];
    let n = i.saturating_sub(l.start).min(l.len);
    if n == 0 {
        return 0;
    }
    s.advances(m, &s.text[l.start..l.start + n], style)[n - 1]
}

/// Where the line's text starts (ES_CENTER, ES_RIGHT).
fn align_off(s: &Edit, m: &Measure, k: usize, style: u32) -> i32 {
    if style & (ES_CENTER | ES_RIGHT) == 0 {
        return 0;
    }
    let w = s.advances(m, s.line_text(k), style).last().copied().unwrap_or(0);
    let room = s.width() - w;
    if room <= 0 {
        return 0;
    }
    if style & ES_CENTER != 0 { room / 2 } else { room }
}

/// The client point of index `i` (top of its line).
fn point_of(s: &Edit, i: usize, style: u32) -> (i32, i32) {
    let m = Measure::new(s.font);
    let k = s.line_of(i);
    let x = s.rect[0] + align_off(s, &m, k, style) + x_in_line(s, &m, k, i, style) - s.xoff;
    let y = s.rect[1] + (k as i32 - s.first as i32) * s.line_h;
    (x, y)
}

/// The index nearest client x in line `k`.
fn index_in_line(s: &Edit, m: &Measure, k: usize, x: i32, style: u32) -> usize {
    let l = s.lines[k];
    let t = x - s.rect[0] - align_off(s, m, k, style) + s.xoff;
    let xs = s.advances(m, s.line_text(k), style);
    let mut prev = 0;
    for (j, &e) in xs.iter().enumerate() {
        if t * 2 < prev + e {
            return l.start + j;
        }
        prev = e;
    }
    l.start + l.len
}

/// The index nearest client point (x, y).
fn index_at(s: &Edit, x: i32, y: i32, style: u32) -> usize {
    let m = Measure::new(s.font);
    let k = if multi(style) {
        let row = (y - s.rect[1]).div_euclid(s.line_h.max(1));
        (s.first as i32 + row).clamp(0, s.lines.len() as i32 - 1) as usize
    } else {
        0
    };
    index_in_line(s, &m, k, x, style)
}

// ------------------------------------------------------------- caret ----

fn place_caret(h: usize, s: &Edit) {
    if !s.focused {
        return;
    }
    let style = style(h);
    let (x, y) = point_of(s, s.caret, style);
    let k = s.line_of(s.caret);
    let shown = x >= s.rect[0] && x <= s.rect[2] && (!multi(style) || (k >= s.first && k < s.first + s.visible_lines()));
    if shown {
        crate::caret::SetCaretPos(x, y);
    } else {
        crate::caret::SetCaretPos(HIDDEN, HIDDEN);
    }
}

/// Scrolls so the caret is in view; whether anything moved (and the
/// notification sent).
fn scroll_to_caret(h: usize, s: &mut Edit) -> bool {
    let style = style(h);
    let mut moved_v = false;
    let mut moved_h = false;
    if multi(style) {
        let k = s.line_of(s.caret);
        let vis = s.visible_lines();
        if k < s.first {
            s.first = k;
            moved_v = true;
        } else if k >= s.first + vis {
            s.first = k + 1 - vis;
            moved_v = true;
        }
    }
    if !multi(style) && style & ES_AUTOHSCROLL != 0 || multi(style) && style & ES_AUTOHSCROLL != 0 {
        let m = Measure::new(s.font);
        let k = s.line_of(s.caret);
        let cx = x_in_line(s, &m, k, s.caret, style);
        let w = s.width();
        let old = s.xoff;
        if cx < s.xoff {
            let want = (cx - w / 4).max(0);
            // Back to a character's edge at or before it.
            let xs = s.advances(&m, s.line_text(k), style);
            s.xoff = core::iter::once(0).chain(xs.iter().copied()).filter(|&e| e <= want).max().unwrap_or(0);
        } else if cx > s.xoff + w {
            let want = cx - w * 3 / 4;
            let xs = s.advances(&m, s.line_text(k), style);
            s.xoff = core::iter::once(0).chain(xs.iter().copied()).find(|&e| e >= want).unwrap_or(want);
        }
        moved_h = s.xoff != old;
    }
    if moved_v {
        notify(h, EN_VSCROLL);
    }
    if moved_h {
        notify(h, EN_HSCROLL);
    }
    if moved_v || moved_h {
        update_bars(h, s);
        invalidate(h, false);
    }
    moved_v || moved_h
}

fn update_bars(h: usize, s: &Edit) {
    let style = style(h);
    if !multi(style) {
        return;
    }
    if style & WS_VSCROLL != 0 {
        super::scrollbar::set_own_bar(h, 1, s.lines.len() as i32 - 1, s.visible_lines() as u32, s.first as i32);
    }
    if style & WS_HSCROLL != 0 {
        super::scrollbar::set_own_bar(h, 0, s.widest, s.width().max(0) as u32, s.xoff);
    }
}

// ----------------------------------------------------------- changes ----

/// Applies ES_UPPERCASE and ES_LOWERCASE.
fn cased(style: u32, t: &mut [u16]) {
    for c in t.iter_mut() {
        if style & ES_UPPERCASE != 0 {
            *c = upper(*c);
        } else if style & ES_LOWERCASE != 0 {
            *c = lower(*c);
        }
    }
}

fn lower(c: u16) -> u16 {
    match c {
        0x41..=0x5A => c + 0x20,
        0xC0..=0xDE if c != 0xD7 => c + 0x20,
        _ => c,
    }
}

/// Replaces `a..b` with `new`; the caret after it. `typing` lets it join
/// the last undo; `undoable` false empties the undo.
fn replace(h: usize, s: &mut Edit, a: usize, b: usize, new: &[u16], undoable: bool, typing: bool) {
    let removed: Vec<u16> = s.text[a..b].to_vec();
    s.text.splice(a..b, new.iter().copied());
    if !undoable {
        s.undo = None;
        s.typing = false;
    } else if typing && s.typing && removed.is_empty() && s.undo.as_ref().is_some_and(|u| u.at + u.inserted == a) {
        if let Some(u) = s.undo.as_mut() {
            u.inserted += new.len();
        }
    } else {
        s.undo = Some(Undo { at: a, removed, inserted: new.len() });
        s.typing = typing;
    }
    s.modified = true;
    s.anchor = a + new.len();
    s.caret = a + new.len();
    changed(h, s);
}

/// After a change: the lines again, EN_UPDATE, the caret into view, the
/// painting, EN_CHANGE.
fn changed(h: usize, s: &mut Edit) {
    let style = style(h);
    layout(s, style);
    notify(h, EN_UPDATE);
    if !scroll_to_caret(h, s) {
        update_bars(h, s);
    }
    invalidate(h, false);
    place_caret(h, s);
    notify(h, EN_CHANGE);
}

/// What more text fits: how much of `want` units (with `taken` going).
fn room(s: &Edit, taken: usize) -> usize {
    (s.limit).saturating_sub(s.text.len() - taken)
}

/// Sends EN_MAXTEXT; false if the parent changed the text meanwhile (as
/// SetWindowText in its handler does). Windows then leaves the parent's
/// text as it is, with nothing inserted (measured); going on would use
/// positions in the text that was there before.
fn maxtext_keeps(h: usize, s: &Edit) -> bool {
    let before = s.text.clone();
    notify(h, EN_MAXTEXT);
    ed(h).is_some_and(|s| s.text == before)
}

/// EM_REPLACESEL (measured): past the limit what fits goes in, with
/// EN_MAXTEXT before the change in a single-line edit (the parent may
/// change the text then: nothing is inserted) and after it in a multi-line
/// one; when nothing fits there is only EN_MAXTEXT, the text, selection
/// and modified flag stay, and the undo goes; but a single-line edit whose
/// text is past the limit already deletes a selection then, with no
/// undo, keeping the selection's numbers (a single-line edit after a
/// second EN_MAXTEXT, a multi-line one before two). A multi-line edit deletes
/// the selection first, as a change of its own (EN_UPDATE and EN_CHANGE),
/// and then inserts, so undoing takes back the insertion only.
fn replace_sel(h: usize, s: &mut Edit, style: u32, mut t: Vec<u16>, undoable: bool) {
    let (a, b) = s.sel();
    let fit = room(s, b - a);
    let over = t.len() > fit;
    let mut s = s;
    if over {
        if !multi(style) {
            if !maxtext_keeps(h, s) {
                return;
            }
            let Some(again) = ed(h) else { return };
            s = again;
        }
        t.truncate(fit);
        if t.is_empty() && a < b {
            // The text is past the limit already: the selection goes, with
            // no undo, and keeps its numbers.
            if !multi(style) {
                if !maxtext_keeps(h, s) {
                    return;
                }
                let Some(again) = ed(h) else { return };
                s = again;
            }
            replace(h, s, a, b, &[], false, false);
            let Some(again) = ed(h) else { return };
            let len = again.text.len();
            again.anchor = a.min(len);
            again.caret = b.min(len);
            place_caret(h, again);
            if multi(style) {
                notify(h, EN_MAXTEXT);
                notify(h, EN_MAXTEXT);
            }
            return;
        }
        if t.is_empty() && a == b {
            s.undo = None;
            s.typing = false;
            if multi(style) {
                notify(h, EN_MAXTEXT);
            }
            return;
        }
    }
    if multi(style) && a < b {
        replace(h, s, a, b, &[], false, false);
        let Some(again) = ed(h) else { return };
        s = again;
        if !t.is_empty() {
            replace(h, s, a, a, &t, undoable, false);
        }
    } else {
        replace(h, s, a, b, &t, undoable, false);
    }
    if over && multi(style) {
        notify(h, EN_MAXTEXT);
    }
}

/// Types `t` over the selection (WM_CHAR).
fn type_text(h: usize, s: &mut Edit, t: &[u16]) {
    let (a, b) = s.sel();
    if t.len() > room(s, b - a) {
        notify(h, EN_MAXTEXT);
        return;
    }
    let style = style(h);
    if !multi(style) && style & ES_AUTOHSCROLL == 0 {
        // Without ES_AUTOHSCROLL the text has to fit the rectangle.
        let mut next = s.text.clone();
        next.splice(a..b, t.iter().copied());
        let m = Measure::new(s.font);
        if s.advances(&m, &next, style).last().copied().unwrap_or(0) > s.width() {
            notify(h, EN_MAXTEXT);
            return;
        }
    }
    replace(h, s, a, b, t, true, true);
}

/// WM_COPY: the selection onto the clipboard (not from a password edit);
/// the bytes copied.
fn copy(h: usize, s: &Edit) -> isize {
    let (a, b) = s.sel();
    if a == b || s.password != 0 {
        return 0;
    }
    let t = s.text[a..b].to_vec();
    crate::clipboard::put_text(h, s.ansi, &t) as isize
}

/// WM_PASTE (measured): the clipboard's text over the selection, up to a
/// NUL (and in a single-line edit up to the first CR), cased as typing
/// is but not checked against ES_NUMBER; past the limit it is cut to fit
/// with EN_MAXTEXT (before the change in a single-line edit, after it in
/// a multi-line one). EN_UPDATE and EN_CHANGE come even when nothing was
/// there to paste.
fn paste(h: usize, s: &mut Edit, style: u32) {
    let ansi = s.ansi;
    let mut t = crate::clipboard::get_text(h, ansi);
    let Some(s) = ed(h) else { return };
    if !multi(style) {
        if let Some(i) = t.iter().position(|&c| c == CR) {
            t.truncate(i);
        }
    }
    cased(style, &mut t);
    let (a, b) = s.sel();
    let fit = room(s, b - a);
    let over = t.len() > fit;
    if over {
        t.truncate(fit);
        if !multi(style) && !maxtext_keeps(h, s) {
            return;
        }
    }
    let Some(s) = ed(h) else { return };
    replace(h, s, a, b, &t, true, false);
    if over && multi(style) {
        notify(h, EN_MAXTEXT);
    }
}

fn delete_range(h: usize, s: &mut Edit, a: usize, b: usize) {
    if a < b {
        replace(h, s, a, b, &[], true, false);
    }
}

fn set_text(h: usize, s: &mut Edit, t: &[u16], notify_change: bool) {
    let style = style(h);
    let mut t = t.to_vec();
    cased(style, &mut t);
    s.text = t;
    s.anchor = 0;
    s.caret = 0;
    s.first = 0;
    s.xoff = 0;
    s.undo = None;
    s.typing = false;
    s.modified = false;
    layout(s, style);
    if notify_change {
        notify(h, EN_UPDATE);
    }
    update_bars(h, s);
    invalidate(h, false);
    place_caret(h, s);
    if notify_change {
        notify(h, EN_CHANGE);
    }
}

/// Moves the caret (extending the selection with `extend`).
fn move_to(h: usize, s: &mut Edit, i: usize, extend: bool) {
    s.caret = i.min(s.text.len());
    if !extend {
        s.anchor = s.caret;
    }
    s.typing = false;
    scroll_to_caret(h, s);
    invalidate(h, false);
    place_caret(h, s);
}

fn word_right(s: &Edit, mut i: usize) -> usize {
    let t = &s.text;
    while i < t.len() && !is_space(t[i]) {
        i += 1;
    }
    while i < t.len() && is_space(t[i]) {
        i += 1;
    }
    i
}

fn word_left(s: &Edit, mut i: usize) -> usize {
    let t = &s.text;
    while i > 0 && is_space(t[i - 1]) {
        i -= 1;
    }
    while i > 0 && !is_space(t[i - 1]) {
        i -= 1;
    }
    i
}

/// One character left or right of `i` (a CR LF is one step).
fn step(s: &Edit, i: usize, right: bool) -> usize {
    let t = &s.text;
    if right {
        if i + 1 < t.len() && t[i] == CR && t[i + 1] == LF {
            i + 2
        } else {
            (i + 1).min(t.len())
        }
    } else if i >= 2 && t[i - 2] == CR && t[i - 1] == LF {
        i - 2
    } else {
        i.saturating_sub(1)
    }
}

fn undo(h: usize, s: &mut Edit) {
    let Some(u) = s.undo.take() else { return };
    let end = (u.at + u.inserted).min(s.text.len());
    let cur: Vec<u16> = s.text[u.at..end].to_vec();
    s.text.splice(u.at..end, u.removed.iter().copied());
    s.anchor = u.at;
    s.caret = u.at + u.removed.len();
    s.undo = Some(Undo { at: u.at, removed: cur, inserted: u.removed.len() });
    s.typing = false;
    s.modified = true;
    changed(h, s);
}

// --------------------------------------------------------- scrolling ----

/// Scrolls the lines by `d` (clamped); the lines moved.
fn scroll_lines(h: usize, s: &mut Edit, d: isize) -> isize {
    let max = s.lines.len().saturating_sub(s.visible_lines()) as isize;
    let new = (s.first as isize + d).clamp(0, max);
    let moved = new - s.first as isize;
    if moved != 0 {
        s.first = new as usize;
        notify(h, EN_VSCROLL);
        update_bars(h, s);
        invalidate(h, false);
        place_caret(h, s);
    }
    moved
}

/// What the wheel has turned short of a line, kept for the next turn:
/// one for all edit controls (measured: part of a notch on one counts on
/// the next), dropped when the wheel turns the other way.
static WHEEL_REST: core::sync::atomic::AtomicI32 = core::sync::atomic::AtomicI32::new(0);

/// The wheel turned by `delta` (WHEEL_DELTA, 120, a notch): three lines
/// a notch, 40 units a line, the rest kept; up, at most a page (the
/// visible lines less one) at a time, down as far as it goes (measured on
/// Windows 11 with the classic edit control, `ctledit.c`). Only a
/// multi-line edit with a vertical scroll bar scrolls.
fn wheel(h: usize, s: &mut Edit, delta: i32) {
    use core::sync::atomic::Ordering::Relaxed;
    const PER_LINE: i32 = 120 / 3;
    let mut rest = WHEEL_REST.load(Relaxed);
    if rest != 0 && (rest < 0) != (delta < 0) {
        rest = 0;
    }
    rest += delta;
    let mut lines = rest / PER_LINE;
    WHEEL_REST.store(rest - lines * PER_LINE, Relaxed);
    if lines > 0 {
        lines = lines.min(s.visible_lines().saturating_sub(1).max(1) as i32);
    }
    if lines != 0 {
        scroll_lines(h, s, -lines as isize);
    }
}

fn scroll_px(h: usize, s: &mut Edit, d: i32) -> i32 {
    let new = (s.xoff + d).clamp(0, s.widest.max(0));
    let moved = new - s.xoff;
    if moved != 0 {
        s.xoff = new;
        notify(h, EN_HSCROLL);
        update_bars(h, s);
        invalidate(h, false);
        place_caret(h, s);
    }
    moved
}

fn vscroll(h: usize, s: &mut Edit, code: u32, pos: i32) -> isize {
    let page = s.visible_lines().saturating_sub(1).max(1) as isize;
    let d = match code {
        SB_LINEUP => -1,
        SB_LINEDOWN => 1,
        SB_PAGEUP => -page,
        SB_PAGEDOWN => page,
        SB_TOP => -(s.first as isize),
        SB_BOTTOM => s.lines.len() as isize,
        SB_THUMBPOSITION | SB_THUMBTRACK => {
            if code == SB_THUMBTRACK {
                s.thumb = pos;
            }
            pos as isize - s.first as isize
        }
        _ => return 0,
    };
    let moved = scroll_lines(h, s, d);
    makelong(moved as i32, 1)
}

fn hscroll(h: usize, s: &mut Edit, code: u32, pos: i32) -> isize {
    let page = (s.width() - 1).max(1);
    let d = match code {
        SB_LINEUP => -s.ave,
        SB_LINEDOWN => s.ave,
        SB_PAGEUP => -page,
        SB_PAGEDOWN => page,
        SB_TOP => -s.xoff,
        SB_BOTTOM => s.widest - s.xoff,
        SB_THUMBPOSITION | SB_THUMBTRACK => pos - s.xoff,
        _ => return 0,
    };
    let moved = scroll_px(h, s, d);
    makelong(moved, 1)
}

// ------------------------------------------------------------- input ----

/// Tab and Return in a multi-line control of a dialog (measured,
/// dlgkeys.c): Tab moves the focus on (WM_NEXTDLGCTL to the parent);
/// Return without ES_WANTRETURN goes to the default button (DM_GETDEFID,
/// WM_NEXTDLGCTL to it, and a WM_KEYDOWN of Return posted to it).
fn dialog_key(h: usize, s: &Edit, vk: usize) -> bool {
    use crate::dialog::{DC_HASDEFID, DM_GETDEFID, WM_NEXTDLGCTL};
    let style = style(h);
    if !multi(style) || !s.dialog {
        return false;
    }
    let p = parent(h);
    match vk {
        0x09 => {
            send(p, WM_NEXTDLGCTL, usize::from(key_down(VK_SHIFT)), 0);
            true
        }
        0x0D if style & ES_WANTRETURN == 0 => {
            let d = send(p, DM_GETDEFID, 0, 0) as usize;
            if (d >> 16) & 0xFFFF == DC_HASDEFID {
                let b = crate::window::GetDlgItem(p, (d & 0xFFFF) as i32);
                if b != 0 {
                    send(p, WM_NEXTDLGCTL, b, 1);
                    crate::message::PostMessageW(b, WM_KEYDOWN, 0x0D, 0);
                }
            }
            true
        }
        _ => false,
    }
}

fn key(h: usize, s: &mut Edit, vk: usize) -> bool {
    let style = style(h);
    let shift = key_down(VK_SHIFT);
    let ctrl = key_down(VK_CONTROL);
    let ro = style & ES_READONLY != 0;
    let ml = multi(style);
    match vk {
        VK_LEFT | VK_RIGHT => {
            let right = vk == VK_RIGHT;
            let i = if ctrl {
                if right { word_right(s, s.caret) } else { word_left(s, s.caret) }
            } else {
                step(s, s.caret, right)
            };
            move_to(h, s, i, shift);
        }
        VK_UP | VK_DOWN | VK_PRIOR | VK_NEXT => {
            if !ml {
                let i = step(s, s.caret, vk == VK_DOWN || vk == VK_NEXT);
                move_to(h, s, i, shift);
                return true;
            }
            // (Measured: Windows takes and lets go of the capture here.)
            grab(h);
            release();
            let k = s.line_of(s.caret) as isize;
            let page = s.visible_lines().saturating_sub(1).max(1) as isize;
            let d = match vk {
                VK_UP => -1,
                VK_DOWN => 1,
                VK_PRIOR => -page,
                _ => page,
            };
            let nk = (k + d).clamp(0, s.lines.len() as isize - 1) as usize;
            if vk == VK_PRIOR || vk == VK_NEXT {
                scroll_lines(h, s, d);
            }
            let (x, _) = point_of(s, s.caret, style);
            let m = Measure::new(s.font);
            let i = if nk as isize == k { s.caret } else { index_in_line(s, &m, nk, x, style) };
            move_to(h, s, i, shift);
        }
        VK_HOME | VK_END => {
            let i = if ctrl || !ml {
                if vk == VK_HOME { 0 } else { s.text.len() }
            } else {
                let k = s.line_of(s.caret);
                if vk == VK_HOME { s.lines[k].start } else { s.line_end(k) }
            };
            move_to(h, s, i, shift);
        }
        VK_DELETE => {
            if shift {
                send(h, WM_CUT, 0, 0);
            } else if !ro {
                let (a, b) = s.sel();
                if a < b {
                    delete_range(h, s, a, b);
                } else if a < s.text.len() {
                    let e = step(s, a, true);
                    delete_range(h, s, a, e);
                }
            }
        }
        VK_INSERT => {
            if shift {
                send(h, WM_PASTE, 0, 0);
            } else if ctrl {
                send(h, WM_COPY, 0, 0);
            }
        }
        _ => return false,
    }
    true
}

fn char_in(h: usize, s: &mut Edit, c: u16) {
    let style = style(h);
    let ml = multi(style);
    match c {
        0x1A => {
            send(h, EM_UNDO, 0, 0);
            return;
        }
        0x03 => {
            send(h, WM_COPY, 0, 0);
            return;
        }
        0x16 => {
            send(h, WM_PASTE, 0, 0);
            return;
        }
        0x18 => {
            send(h, WM_CUT, 0, 0);
            return;
        }
        _ => {}
    }
    if style & ES_READONLY != 0 {
        return;
    }
    match c {
        8 => {
            let (a, b) = s.sel();
            if a < b {
                delete_range(h, s, a, b);
            } else if a > 0 {
                let p = step(s, a, false);
                delete_range(h, s, p, a);
            }
        }
        13 | 10 => {
            if ml && !(s.dialog && style & ES_WANTRETURN == 0) {
                type_text(h, s, &[CR, LF]);
            }
        }
        9 => {
            if ml && !s.dialog {
                type_text(h, s, &[TAB]);
            }
        }
        c if c < 0x20 => {}
        c => {
            if style & ES_NUMBER != 0 && !(0x30..=0x39).contains(&c) {
                return;
            }
            let mut t = [c];
            cased(style, &mut t);
            type_text(h, s, &t);
        }
    }
}

// ---------------------------------------------------------- painting ----

fn paint(h: usize, hdc: usize) {
    let Some(s) = ed(h) else { return };
    let style = style(h);
    let (w, ht) = client_size(h);
    if w <= 0 || ht <= 0 {
        return;
    }
    let Some(mut c) = Canvas::new(w, ht) else { return };
    let disabled = style & WS_DISABLED != 0;
    let msg = if disabled || style & ES_READONLY != 0 { WM_CTLCOLORSTATIC } else { WM_CTLCOLOREDIT };
    let brush = ctlcolor(h, c.dc, msg);
    c.brush([0, 0, w, ht], brush);
    // SAFETY: our canvas's DC.
    let fg = if disabled { draw::cref(draw::DISABLED_TEXT) } else { unsafe { draw::GetTextColor(c.dc) } };
    if s.border {
        c.frame([0, 0, w, ht], if disabled { draw::DISABLED_BORDER } else { draw::BORDER });
        if s.focused && !disabled {
            c.fill([0, ht - 2, w, ht], draw::accent());
        }
    }
    let (sa, sb) = s.sel();
    let show_sel = sa < sb && (s.focused || style & ES_NOHIDESEL != 0);
    let m = Measure::new(s.font);
    let font = draw::font_or_system(s.font);
    // SAFETY: our canvas's DC and font, restored after.
    unsafe {
        let saved = draw::SaveDC(c.dc);
        draw::IntersectClipRect(c.dc, s.rect[0], s.rect[1], s.rect[2], s.rect[3]);
        draw::SelectObject(c.dc, font);
        draw::SetBkMode(c.dc, draw::TRANSPARENT);
        let last = if multi(style) { (s.first + s.visible_lines() + 1).min(s.lines.len()) } else { s.lines.len() };
        for k in s.first.min(last)..last {
            let l = s.lines[k];
            let y = s.rect[1] + (k as i32 - s.first as i32) * s.line_h;
            let shown: Vec<u16> = if s.password != 0 && !multi(style) { alloc::vec![s.password; l.len] } else { s.text[l.start..l.start + l.len].to_vec() };
            let xs = s.advances(&m, &shown, style);
            let x0 = s.rect[0] + align_off(s, &m, k, style) - s.xoff;
            let at = |j: usize| if j == 0 { 0 } else { xs[j - 1] };
            // The selection's part of this line.
            let (la, lb) = (sa.clamp(l.start, l.start + l.len) - l.start, sb.clamp(l.start, l.start + l.len) - l.start);
            if show_sel && la < lb {
                let col = if s.focused { draw::selection() } else { draw::SELECTION_INACTIVE };
                c.fill([x0 + at(la), y, x0 + at(lb), y + s.line_h], col);
            }
            let sel_fg = if s.focused { draw::cref(draw::SELECTION_TEXT) } else { fg };
            let mut j = 0;
            while j < shown.len() {
                if shown[j] == TAB && multi(style) {
                    j += 1;
                    continue;
                }
                let in_sel = show_sel && j >= la && j < lb;
                let mut e = j;
                while e < shown.len() && !(shown[e] == TAB && multi(style)) && (show_sel && e >= la && e < lb) == in_sel {
                    e += 1;
                }
                draw::SetTextColor(c.dc, if in_sel { sel_fg } else { fg });
                draw::ExtTextOutW(c.dc, x0 + at(j), y, 0, core::ptr::null(), shown[j..e].as_ptr(), (e - j) as u32, core::ptr::null());
                j = e;
            }
        }
        draw::RestoreDC(c.dc, saved);
    }
    c.blit(hdc, 0, 0);
}

// ----------------------------------------------------------- the proc ----

/// The edit control's procedure.
///
/// # Safety
/// The message's pointers are valid.
pub unsafe fn proc_(h: usize, msg: u32, wp: usize, lp: isize, ansi: bool) -> isize {
    if msg == WM_NCCREATE {
        let st = style(h);
        let border = st & WS_BORDER != 0;
        if border {
            set_style(h, st & !WS_BORDER);
        }
        let mut e = Edit {
            text: Vec::new(),
            anchor: 0,
            caret: 0,
            font: 0,
            line_h: 16,
            ave: 7,
            margins: (0, 0),
            rect: [0; 4],
            rect_set: false,
            border,
            limit: 30000,
            password: if st & ES_PASSWORD != 0 && !multi(st) { u16::from(b'*') } else { 0 },
            modified: false,
            undo: None,
            typing: false,
            first: 0,
            xoff: 0,
            lines: alloc::vec![Line { start: 0, len: 0, soft: false }],
            widest: 0,
            tabs: Vec::new(),
            focused: false,
            dialog: false,
            fmt: false,
            thumb: 0,
            dragging: false,
            ansi: ansi || (st & ES_COMBO != 0 && query(parent(h)).is_some_and(|i| i.flags & opos_winabi::user::UNICODE == 0)),
        };
        set_font_metrics(&mut e);
        if !attach(h, e) {
            return 0;
        }
        // SAFETY: forwarded.
        return unsafe { crate::window::def_proc(h, msg, wp, lp, ansi) };
    }
    let Some(s) = ed(h) else {
        // SAFETY: forwarded.
        return unsafe { crate::window::def_proc(h, msg, wp, lp, ansi) };
    };
    let style = style(h);
    match msg {
        WM_CREATE => {
            format_rect(h, s);
            let t = window_text(h);
            set_text(h, s, &t, !t.is_empty() && !multi(style));
            0
        }
        WM_NCDESTROY => {
            detach::<Edit>(h);
            // SAFETY: forwarded.
            unsafe { crate::window::def_proc(h, msg, wp, lp, ansi) }
        }
        WM_SIZE => {
            format_rect(h, s);
            layout(s, style);
            update_bars(h, s);
            invalidate(h, false);
            place_caret(h, s);
            0
        }
        WM_GETDLGCODE => {
            if lp != 0 {
                s.dialog = true;
            }
            let mut code = DLGC_WANTCHARS | DLGC_HASSETSEL | DLGC_WANTARROWS;
            if multi(style) {
                code |= DLGC_WANTALLKEYS;
            }
            code
        }
        WM_ERASEBKGND => 1,
        WM_PAINT | WM_PRINTCLIENT => {
            if msg == WM_PRINTCLIENT {
                paint(h, wp);
            } else {
                let mut ps = [0u8; 72];
                // SAFETY: a PAINTSTRUCT's room.
                let hdc = unsafe { crate::paint::BeginPaint(h, ps.as_mut_ptr() as *mut _) };
                if hdc != 0 {
                    paint(h, hdc);
                }
                // SAFETY: the structure BeginPaint filled.
                unsafe { crate::paint::EndPaint(h, ps.as_ptr() as *const _) };
            }
            0
        }
        WM_SETFONT => {
            s.font = wp;
            set_font_metrics(s);
            if wp != 0 {
                s.margins = ((s.ave + 1) / 3, s.ave / 2);
            }
            format_rect(h, s);
            layout(s, style);
            if s.focused {
                crate::caret::DestroyCaret();
                crate::caret::CreateCaret(h, 0, 1, s.line_h);
                place_caret(h, s);
                crate::caret::ShowCaret(h);
            }
            update_bars(h, s);
            if lp != 0 {
                invalidate(h, false);
            }
            0
        }
        WM_GETFONT => s.font as isize,
        WM_SETTEXT => {
            // SAFETY: the message's string.
            let t = unsafe { text_arg(lp, ansi) };
            // SAFETY: forwarded (the window's own copy of the text).
            unsafe { crate::window::def_proc(h, msg, wp, lp, ansi) };
            // (Measured: a combo box's edit field does not tell.)
            set_text(h, s, &t, !multi(style) && style & ES_COMBO == 0);
            1
        }
        WM_GETTEXTLENGTH => text_len(&shown_text(s), ansi),
        WM_GETTEXT => {
            let t = shown_text(s);
            if wp == 0 || lp == 0 {
                return 0;
            }
            // SAFETY: the caller's buffer of `wp` units.
            unsafe { copy_text(lp, wp, &t, ansi) }
        }
        WM_SETFOCUS => {
            s.focused = true;
            crate::caret::CreateCaret(h, 0, 1, s.line_h);
            place_caret(h, s);
            crate::caret::ShowCaret(h);
            invalidate(h, false);
            notify(h, EN_SETFOCUS);
            0
        }
        WM_KILLFOCUS => {
            s.focused = false;
            crate::caret::DestroyCaret();
            invalidate(h, false);
            if style & ES_COMBO != 0 {
                // (Measured: a combo box's edit field tells its combo box
                // with message 0x167 instead; not when the focus goes to
                // the combo box, which gives it straight back.)
                if wp != parent(h) {
                    send(parent(h), super::combo::CB_EDIT_KILLFOCUS, 0, 0);
                }
            } else {
                notify(h, EN_KILLFOCUS);
            }
            0
        }
        WM_ENABLE => {
            invalidate(h, false);
            0
        }
        WM_KEYDOWN | WM_SYSKEYDOWN if style & ES_COMBO != 0 && super::combo::edit_key(parent(h), msg, wp, lp) => 0,
        WM_KEYDOWN => {
            if dialog_key(h, s, wp) || key(h, s, wp) {
                return 0;
            }
            // SAFETY: forwarded.
            unsafe { crate::window::def_proc(h, msg, wp, lp, ansi) }
        }
        WM_CHAR => {
            let c = if ansi { to_wide(&[wp as u8]).first().copied().unwrap_or(0) } else { wp as u16 };
            char_in(h, s, c);
            0
        }
        WM_LBUTTONDOWN => {
            if focus() != h {
                set_focus(h);
            }
            let Some(s) = ed(h) else { return 0 };
            let i = index_at(s, lo(lp), hi(lp), style);
            let extend = wp & MK_SHIFT != 0;
            move_to(h, s, i, extend);
            s.dragging = true;
            grab(h);
            0
        }
        WM_LBUTTONDBLCLK => {
            if focus() != h {
                set_focus(h);
            }
            let Some(s) = ed(h) else { return 0 };
            let i = index_at(s, lo(lp), hi(lp), style);
            let a = word_left(s, (i + 1).min(s.text.len()));
            let a = if a > i { i } else { a };
            let mut b = i;
            while b < s.text.len() && !is_space(s.text[b]) {
                b += 1;
            }
            while b < s.text.len() && s.text[b] == 0x20 {
                b += 1;
            }
            s.anchor = a;
            s.caret = b;
            s.typing = false;
            scroll_to_caret(h, s);
            invalidate(h, false);
            place_caret(h, s);
            s.dragging = false;
            grab(h);
            0
        }
        WM_MOUSEMOVE => {
            if s.dragging && has_capture(h) {
                let i = index_at(s, lo(lp), hi(lp), style);
                if i != s.caret {
                    move_to(h, s, i, true);
                }
            }
            0
        }
        WM_LBUTTONUP => {
            s.dragging = false;
            if has_capture(h) {
                release();
            }
            0
        }
        WM_CAPTURECHANGED => {
            s.dragging = false;
            0
        }
        WM_VSCROLL => {
            if !multi(style) {
                return 0;
            }
            vscroll(h, s, lo(wp as isize) as u16 as u32, hi(wp as isize))
        }
        WM_MOUSEWHEEL => {
            // With Ctrl or Shift, and in one line, the parent's (passed up).
            if !multi(style) || wp & (MK_CONTROL | MK_SHIFT) != 0 {
                // SAFETY: forwarded.
                return unsafe { crate::window::def_proc(h, msg, wp, lp, ansi) };
            }
            if style & WS_VSCROLL != 0 {
                wheel(h, s, (wp >> 16) as i16 as i32);
            }
            1
        }
        WM_HSCROLL => hscroll(h, s, lo(wp as isize) as u16 as u32, hi(wp as isize)),
        WM_UNDO | EM_UNDO => {
            // A multi-line edit with nothing to undo answers 0 (measured).
            let had = s.undo.is_some();
            undo(h, s);
            isize::from(had || !multi(style))
        }
        WM_CLEAR => {
            if style & ES_READONLY == 0 {
                let (a, b) = s.sel();
                delete_range(h, s, a, b);
            }
            0
        }
        WM_COPY => copy(h, s),
        WM_CUT => {
            // Nothing for a read-only edit or an empty selection; else
            // WM_COPY, and what it copied goes (a password edit copies
            // nothing, so keeps it).
            let (a, b) = s.sel();
            if style & ES_READONLY != 0 || a == b || send(h, WM_COPY, 0, 0) == 0 {
                return 0;
            }
            let Some(s) = ed(h) else { return 0 };
            let (a, b) = s.sel();
            delete_range(h, s, a, b);
            0
        }
        WM_PASTE => {
            if style & ES_READONLY == 0 {
                paste(h, s, style);
            }
            1
        }
        EM_GETSEL => {
            let (a, b) = s.sel();
            // SAFETY: the caller's DWORDs (either may be null).
            unsafe {
                if wp != 0 {
                    (wp as *mut u32).write_unaligned(a as u32);
                }
                if lp != 0 {
                    (lp as *mut u32).write_unaligned(b as u32);
                }
            }
            if a > 0xFFFF || b > 0xFFFF { -1 } else { makelong(a as i32, b as i32) }
        }
        EM_SETSEL => {
            let len = s.text.len();
            if wp as i32 == -1 {
                s.anchor = s.caret;
            } else {
                let a = (wp as u32 as usize).min(len);
                let b = (lp as u32 as usize).min(len);
                s.anchor = a;
                s.caret = b;
            }
            s.typing = false;
            if !multi(style) {
                scroll_to_caret(h, s);
            }
            invalidate(h, false);
            place_caret(h, s);
            1
        }
        EM_REPLACESEL => {
            // SAFETY: the message's string.
            let mut t = unsafe { text_arg(lp, ansi) };
            cased(style, &mut t);
            replace_sel(h, s, style, t, wp != 0);
            1
        }
        EM_GETRECT => {
            if lp != 0 {
                // SAFETY: the caller's RECT.
                unsafe { (lp as *mut [i32; 4]).write_unaligned(s.rect) };
            }
            1
        }
        EM_SETRECT | EM_SETRECTNP => {
            if !multi(style) {
                return 0;
            }
            if lp == 0 {
                s.rect_set = false;
                format_rect(h, s);
            } else {
                // SAFETY: the caller's RECT.
                let r = unsafe { (lp as *const [i32; 4]).read_unaligned() };
                // (As many whole lines as fit.)
                let lh = s.line_h.max(1);
                s.rect = [r[0], r[1], r[2], r[1].saturating_add((r[3].saturating_sub(r[1]) / lh).max(1) * lh)];
                s.rect_set = true;
            }
            layout(s, style);
            update_bars(h, s);
            if msg == EM_SETRECT {
                invalidate(h, false);
            }
            place_caret(h, s);
            1
        }
        EM_SCROLL => {
            if !multi(style) {
                return 0;
            }
            vscroll(h, s, wp as u32, 0)
        }
        EM_LINESCROLL => {
            if !multi(style) {
                return 0;
            }
            if wp as isize != 0 {
                scroll_px(h, s, (wp as isize as i32) * s.ave);
            }
            if lp != 0 {
                scroll_lines(h, s, lp);
            }
            1
        }
        EM_SCROLLCARET => {
            scroll_to_caret(h, s);
            place_caret(h, s);
            1
        }
        EM_GETMODIFY => isize::from(s.modified),
        EM_SETMODIFY => {
            s.modified = wp != 0;
            1
        }
        EM_GETLINECOUNT => s.lines.len() as isize,
        EM_LINEINDEX => {
            let k = if wp as isize == -1 { s.line_of(s.caret) } else { wp };
            if k >= s.lines.len() { -1 } else { s.lines[k].start as isize }
        }
        EM_LINELENGTH => {
            if wp as isize == -1 {
                let (a, b) = s.sel();
                if a == b {
                    let k = s.line_of(s.caret);
                    return s.lines[k].len as isize;
                }
                let (ka, kb) = (s.line_of(a), s.line_of(b));
                return ((a - s.lines[ka].start) + s.line_end(kb).saturating_sub(b)) as isize;
            }
            if !multi(style) {
                return s.text.len() as isize;
            }
            let i = wp.min(s.text.len());
            s.lines[s.line_of(i)].len as isize
        }
        EM_GETLINE => {
            if lp == 0 {
                return 0;
            }
            let k = if multi(style) { wp } else { 0 };
            if k >= s.lines.len() {
                return 0;
            }
            // SAFETY: the caller's buffer starts with its size.
            let cap = unsafe { (lp as *const u16).read_unaligned() } as usize;
            let line: Vec<u16> = s.line_text(k).to_vec();
            // SAFETY: the caller's buffer of `cap` units.
            unsafe {
                if ansi {
                    let a = crate::sys::to_ansi(&line);
                    let n = a.len().min(cap);
                    core::ptr::copy_nonoverlapping(a.as_ptr(), lp as *mut u8, n);
                    n as isize
                } else {
                    let n = line.len().min(cap);
                    core::ptr::copy_nonoverlapping(line.as_ptr(), lp as *mut u16, n);
                    n as isize
                }
            }
        }
        EM_LIMITTEXT => {
            s.limit = if wp == 0 {
                if multi(style) { 0xFFFF_FFFF } else { 0x7FFF_FFFE }
            } else {
                wp
            };
            1
        }
        EM_GETLIMITTEXT => s.limit as isize,
        EM_CANUNDO => isize::from(s.undo.is_some()),
        EM_EMPTYUNDOBUFFER => {
            s.undo = None;
            s.typing = false;
            1
        }
        EM_FMTLINES => {
            s.fmt = wp != 0;
            isize::from(s.fmt)
        }
        EM_LINEFROMCHAR => {
            if !multi(style) {
                return 0;
            }
            let i = if wp as isize == -1 { s.sel().0 } else { wp.min(s.text.len()) };
            s.line_of(i) as isize
        }
        EM_SETTABSTOPS => {
            if !multi(style) {
                return 0;
            }
            s.tabs.clear();
            if wp > 0 && lp != 0 {
                for j in 0..wp {
                    // SAFETY: the caller's array of `wp` ints.
                    s.tabs.push(unsafe { (lp as *const i32).add(j).read_unaligned() });
                }
            }
            layout(s, style);
            update_bars(h, s);
            place_caret(h, s);
            1
        }
        EM_SETPASSWORDCHAR => {
            if multi(style) {
                return 0;
            }
            s.password = wp as u16;
            set_style(h, if wp != 0 { style | ES_PASSWORD } else { style & !ES_PASSWORD });
            layout(s, style);
            invalidate(h, false);
            place_caret(h, s);
            1
        }
        EM_GETPASSWORDCHAR => s.password as isize,
        EM_GETFIRSTVISIBLELINE => {
            if multi(style) {
                s.first as isize
            } else {
                let m = Measure::new(s.font);
                let xs = s.advances(&m, &s.text, style);
                xs.iter().take_while(|&&x| x <= s.xoff).count() as isize
            }
        }
        EM_GETTHUMB => s.thumb as isize,
        EM_SETREADONLY => {
            set_style(h, if wp != 0 { style | ES_READONLY } else { style & !ES_READONLY });
            invalidate(h, false);
            1
        }
        EM_SETMARGINS => {
            if wp == EC_USEFONTINFO {
                s.margins = (0, 0);
            } else {
                if wp & EC_LEFTMARGIN != 0 {
                    s.margins.0 = lo(lp);
                }
                if wp & EC_RIGHTMARGIN != 0 {
                    s.margins.1 = hi(lp);
                }
            }
            format_rect(h, s);
            layout(s, style);
            update_bars(h, s);
            invalidate(h, false);
            place_caret(h, s);
            0
        }
        EM_GETMARGINS => makelong(s.margins.0, s.margins.1),
        EM_POSFROMCHAR => {
            let len = s.text.len();
            if wp > len || (!multi(style) && wp == len) {
                return -1;
            }
            let (x, y) = point_of(s, wp, style);
            makelong(x, if multi(style) { y } else { 0 })
        }
        EM_CHARFROMPOS => {
            let (x, y) = (lo(lp), hi(lp));
            let (cw, ch) = client_size(h);
            if x < 0 || y < 0 || x >= cw || y >= ch {
                return -1;
            }
            let i = index_at(s, x, y, style);
            let k = if multi(style) { s.line_of(i) } else { 0 };
            makelong(i as i32, k as i32)
        }
        // SAFETY: forwarded.
        _ => unsafe { crate::window::def_proc(h, msg, wp, lp, ansi) },
    }
}

/// The text as WM_GETTEXT gives it: with EM_FMTLINES, a CR CR LF at each
/// soft break.
fn shown_text(s: &Edit) -> Vec<u16> {
    if !s.fmt || !s.lines.iter().any(|l| l.soft) {
        return s.text.clone();
    }
    let mut out = Vec::with_capacity(s.text.len() + 16);
    let mut at = 0;
    for l in &s.lines {
        if l.soft {
            let end = l.start + l.len;
            out.extend_from_slice(&s.text[at..end]);
            out.extend_from_slice(&[CR, CR, LF]);
            at = end;
        }
    }
    out.extend_from_slice(&s.text[at..]);
    out
}

/// WM_GETTEXT's copy: as much as fits with a NUL; the units copied.
///
/// # Safety
/// `lp` has room for `cap` units of the caller's kind.
pub unsafe fn copy_text(lp: isize, cap: usize, t: &[u16], ansi: bool) -> isize {
    // SAFETY: as for the caller.
    unsafe {
        if ansi {
            let a = crate::sys::to_ansi(t);
            let n = a.len().min(cap - 1);
            core::ptr::copy_nonoverlapping(a.as_ptr(), lp as *mut u8, n);
            (lp as *mut u8).add(n).write(0);
            n as isize
        } else {
            let n = t.len().min(cap - 1);
            core::ptr::copy_nonoverlapping(t.as_ptr(), lp as *mut u16, n);
            (lp as *mut u16).add(n).write(0);
            n as isize
        }
    }
}
