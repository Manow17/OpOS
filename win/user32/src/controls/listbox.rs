//! LISTBOX (and ComboLBox, a combo box's drop-down list): items, single,
//! multiple and extended selection, owner-drawn items, several columns,
//! scrolling, finding by prefix.
//!
//! Measured on Windows 11 (win/tests/c/ctllist.c):
//!
//! * The height is cut to a whole number of items (not with
//!   LBS_NOINTEGRALHEIGHT or LBS_OWNERDRAWVARIABLE), at creation and when
//!   the font changes. An item is the font's height; an owner-drawn fixed
//!   list box asks WM_MEASUREITEM once at creation, a variable one for
//!   each item as it is added.
//! * The scroll bar the style asks for shows only while there is more than
//!   fits (a page of the whole items that fit); showing it, the list box
//!   takes WS_VSCROLL off and on again while working out its frame.
//!   Several columns (each as wide as the client area was at creation)
//!   scroll sideways by columns.
//! * A sorted list puts an item before the ones equal to it (without case;
//!   owner-drawn items without strings by WM_COMPAREITEM, in a binary
//!   search). LB_FINDSTRING finds a prefix, LB_FINDSTRINGEXACT the whole
//!   text, both without case and from after the start, wrapping; an empty
//!   string finds nothing.
//! * WM_DELETEITEM goes to the parent for each LB_DELETESTRING, and for
//!   owner-drawn items (not LBS_NODATA) on LB_RESETCONTENT (from the last)
//!   and when the list box goes.
//! * The messages for many selections answer LB_ERR in a single-selection
//!   list box, and LB_SETCURSEL and LB_SETCARETINDEX the other way round.
//!   LB_SETSEL moves the caret and the anchor to its item, and scrolls it
//!   into view.
//! * A press selects (with Shift and Ctrl in an extended list, toggles in
//!   a multiple one), takes the capture and follows the mouse; the release
//!   lets it go and sends LBN_SELCHANGE (LBN_DBLCLK after a double click,
//!   which selects nothing). A press outside the client area does
//!   nothing. Keys move the caret and send LBN_SELCHANGE at once;
//!   LBS_WANTKEYBOARDINPUT asks the parent first (WM_VKEYTOITEM, and
//!   WM_CHARTOITEM for owner-drawn items without strings). Typed
//!   characters find the next item starting with them (in a sorted list,
//!   all typed so far).
//! * Owner-drawn items get WM_DRAWITEM at once for the focus (ODA_FOCUS)
//!   and selection (ODA_SELECT) changes; painting takes the focus off the
//!   caret item, draws each item, and puts it back.

use super::draw::{self, Canvas};
use super::*;
use alloc::vec::Vec;

pub const LB_ADDSTRING: u32 = 0x0180;
pub const LB_INSERTSTRING: u32 = 0x0181;
pub const LB_DELETESTRING: u32 = 0x0182;
const LB_SELITEMRANGEEX: u32 = 0x0183;
pub const LB_RESETCONTENT: u32 = 0x0184;
const LB_SETSEL: u32 = 0x0185;
pub const LB_SETCURSEL: u32 = 0x0186;
const LB_GETSEL: u32 = 0x0187;
pub const LB_GETCURSEL: u32 = 0x0188;
pub const LB_GETTEXT: u32 = 0x0189;
pub const LB_GETTEXTLEN: u32 = 0x018A;
pub const LB_GETCOUNT: u32 = 0x018B;
pub const LB_SELECTSTRING: u32 = 0x018C;
const LB_DIR: u32 = 0x018D;
pub const LB_GETTOPINDEX: u32 = 0x018E;
pub const LB_FINDSTRING: u32 = 0x018F;
const LB_GETSELCOUNT: u32 = 0x0190;
const LB_GETSELITEMS: u32 = 0x0191;
const LB_SETTABSTOPS: u32 = 0x0192;
const LB_GETHORIZONTALEXTENT: u32 = 0x0193;
const LB_SETHORIZONTALEXTENT: u32 = 0x0194;
const LB_SETCOLUMNWIDTH: u32 = 0x0195;
pub const LB_SETTOPINDEX: u32 = 0x0197;
const LB_GETITEMRECT: u32 = 0x0198;
pub const LB_GETITEMDATA: u32 = 0x0199;
pub const LB_SETITEMDATA: u32 = 0x019A;
const LB_SELITEMRANGE: u32 = 0x019B;
const LB_SETANCHORINDEX: u32 = 0x019C;
const LB_GETANCHORINDEX: u32 = 0x019D;
const LB_SETCARETINDEX: u32 = 0x019E;
const LB_GETCARETINDEX: u32 = 0x019F;
pub const LB_SETITEMHEIGHT: u32 = 0x01A0;
pub const LB_GETITEMHEIGHT: u32 = 0x01A1;
pub const LB_FINDSTRINGEXACT: u32 = 0x01A2;
const LB_SETLOCALE: u32 = 0x01A5;
const LB_GETLOCALE: u32 = 0x01A6;
const LB_SETCOUNT: u32 = 0x01A7;
pub const LB_INITSTORAGE: u32 = 0x01A8;
const LB_ITEMFROMPOINT: u32 = 0x01A9;
const LB_GETLISTBOXINFO: u32 = 0x01B2;

const LBS_NOTIFY: u32 = 0x1;
const LBS_SORT: u32 = 0x2;
const LBS_MULTIPLESEL: u32 = 0x8;
const LBS_OWNERDRAWFIXED: u32 = 0x10;
const LBS_OWNERDRAWVARIABLE: u32 = 0x20;
const LBS_HASSTRINGS: u32 = 0x40;
const LBS_NOINTEGRALHEIGHT: u32 = 0x100;
const LBS_MULTICOLUMN: u32 = 0x200;
const LBS_WANTKEYBOARDINPUT: u32 = 0x400;
const LBS_EXTENDEDSEL: u32 = 0x800;
const LBS_DISABLENOSCROLL: u32 = 0x1000;
const LBS_NODATA: u32 = 0x2000;
pub const LBS_COMBOBOX: u32 = 0x8000;

const LBN_SELCHANGE: u32 = 1;
const LBN_DBLCLK: u32 = 2;
const LBN_SETFOCUS: u32 = 4;
const LBN_KILLFOCUS: u32 = 5;

const LB_ERR: isize = -1;
const WM_LBTRACKPOINT: u32 = 0x0131;
const WM_NCLBUTTONDOWN: u32 = 0x00A1;
const HTHSCROLL: isize = 6;
const HTVSCROLL: isize = 7;

const ODT_LISTBOX: u32 = 2;
const ODA_DRAWENTIRE: u32 = 1;
const ODA_SELECT: u32 = 2;
const ODA_FOCUS: u32 = 4;
const ODS_SELECTED: u32 = 1;
const ODS_DISABLED: u32 = 4;
const ODS_FOCUS: u32 = 0x10;

const WM_NCCALCSIZE: u32 = 0x0083;
const WM_LBUTTONDBLCLK_: u32 = WM_LBUTTONDBLCLK;
const VK_SPACE: usize = 0x20;
const VK_PRIOR: usize = 0x21;
const VK_NEXT: usize = 0x22;
const VK_END: usize = 0x23;
const VK_HOME: usize = 0x24;
const VK_LEFT: usize = 0x25;
const VK_UP: usize = 0x26;
const VK_RIGHT: usize = 0x27;
const VK_DOWN: usize = 0x28;

/// How long typed characters add up to one prefix (ms).
const TYPE_AHEAD_MS: u32 = 1000;

#[derive(Clone, Default)]
pub struct Item {
    pub text: Vec<u16>,
    pub data: usize,
    sel: bool,
    height: i32,
}

/// The items. A no-data list box (LBS_NODATA, given its count by
/// LB_SETCOUNT) keeps only how many there are and which are selected:
/// nothing an item with a single selection, a bit an item with several
/// (Windows keeps nothing and a byte, measured), so that counts of
/// millions cost little.
#[derive(Default)]
pub struct Items {
    list: Vec<Item>,
    /// The no-data count (`list` is then empty).
    count: Option<usize>,
    /// The no-data selection: the one item, or a bit an item.
    one: Option<usize>,
    bits: Vec<u64>,
    many: bool,
}

impl Items {
    pub fn len(&self) -> usize {
        self.count.unwrap_or(self.list.len())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// A no-data list of `n` items, none selected; `many` for several
    /// selections.
    fn set_count(&mut self, n: usize, many: bool) {
        self.list = Vec::new();
        self.count = Some(n);
        self.one = None;
        self.bits = if many { alloc::vec![0; n.div_ceil(64)] } else { Vec::new() };
        self.many = many;
    }

    fn clear(&mut self) {
        *self = Items::default();
    }

    /// Inserts an item; in a no-data list, one more item (the selection
    /// after it moves along).
    fn insert(&mut self, i: usize, it: Item) {
        let Some(n) = self.count else {
            self.list.insert(i.min(self.list.len()), it);
            return;
        };
        let i = i.min(n);
        self.count = Some(n + 1);
        if self.many {
            self.bits.resize((n + 1).div_ceil(64), 0);
            for k in (i + 1..=n).rev() {
                let b = self.sel(k - 1);
                self.set_sel(k, b);
            }
            self.set_sel(i, false);
        } else if let Some(j) = self.one
            && j >= i
        {
            self.one = Some(j + 1);
        }
    }

    fn remove(&mut self, i: usize) {
        let Some(n) = self.count else {
            self.list.remove(i);
            return;
        };
        if self.many {
            for k in i..n - 1 {
                let b = self.sel(k + 1);
                self.set_sel(k, b);
            }
            self.set_sel(n - 1, false);
            self.bits.truncate((n - 1).div_ceil(64));
        } else {
            self.one = match self.one {
                Some(j) if j == i => None,
                Some(j) if j > i => Some(j - 1),
                o => o,
            };
        }
        self.count = Some(n - 1);
    }

    pub fn sel(&self, i: usize) -> bool {
        if self.count.is_none() {
            return self.list.get(i).is_some_and(|it| it.sel);
        }
        if self.many { self.bits.get(i / 64).is_some_and(|w| w >> (i % 64) & 1 != 0) } else { self.one == Some(i) }
    }

    fn set_sel(&mut self, i: usize, on: bool) {
        if self.count.is_none() {
            if let Some(it) = self.list.get_mut(i) {
                it.sel = on;
            }
        } else if self.many {
            if let Some(w) = self.bits.get_mut(i / 64) {
                if on {
                    *w |= 1 << (i % 64);
                } else {
                    *w &= !(1 << (i % 64));
                }
            }
        } else if on {
            self.one = Some(i);
        } else if self.one == Some(i) {
            self.one = None;
        }
    }

    /// The first selected item from `i` on.
    fn next_sel(&self, i: usize) -> Option<usize> {
        if self.count.is_none() {
            return self.list.iter().skip(i).position(|it| it.sel).map(|k| k + i);
        }
        if !self.many {
            return self.one.filter(|&j| j >= i);
        }
        let mut w = i / 64;
        let mut word = self.bits.get(w)? & (!0u64 << (i % 64));
        loop {
            if word != 0 {
                return Some(w * 64 + word.trailing_zeros() as usize);
            }
            w += 1;
            word = *self.bits.get(w)?;
        }
    }

    fn sel_count(&self) -> usize {
        if self.count.is_none() {
            return self.list.iter().filter(|it| it.sel).count();
        }
        if self.many { self.bits.iter().map(|w| w.count_ones() as usize).sum() } else { usize::from(self.one.is_some()) }
    }

    pub fn data(&self, i: usize) -> usize {
        self.list.get(i).map_or(0, |it| it.data)
    }

    fn set_data(&mut self, i: usize, v: usize) {
        if let Some(it) = self.list.get_mut(i) {
            it.data = v;
        }
    }

    pub fn text(&self, i: usize) -> &[u16] {
        self.list.get(i).map_or(&[], |it| &it.text[..])
    }

    fn height(&self, i: usize) -> Option<i32> {
        self.list.get(i).map(|it| it.height)
    }

    fn set_height(&mut self, i: usize, h: i32) {
        if let Some(it) = self.list.get_mut(i) {
            it.height = h;
        }
    }

    fn iter_mut(&mut self) -> core::slice::IterMut<'_, Item> {
        self.list.iter_mut()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Track {
    None,
    Select,
    Double,
}

pub struct List {
    pub items: Items,
    font: usize,
    pub item_h: i32,
    pub top: usize,
    pub caret: usize,
    anchor: isize,
    focused: bool,
    colw: i32,
    hext: i32,
    had_v: bool,
    had_h: bool,
    track: Track,
    /// The selection at the press (extended selection with Ctrl).
    press_sel: bool,
    search: Vec<u16>,
    search_at: u32,
    /// The combo box this is the drop-down list of.
    pub combo: usize,
    /// LBS_NODATA as the list box was made (Windows keeps to it whatever
    /// the style says later: measured).
    nodata: bool,
}

pub fn list(h: usize) -> Option<&'static mut List> {
    state::<List>(h)
}

/// The window's style, with LBS_NODATA as the list box was made.
fn style(h: usize) -> u32 {
    let st = super::style(h) & !LBS_NODATA;
    if list(h).is_some_and(|s| s.nodata) { st | LBS_NODATA } else { st }
}

fn single(style: u32) -> bool {
    style & (LBS_MULTIPLESEL | LBS_EXTENDEDSEL) == 0
}

fn owner(style: u32) -> bool {
    style & (LBS_OWNERDRAWFIXED | LBS_OWNERDRAWVARIABLE) != 0
}

pub fn strings(style: u32) -> bool {
    (!owner(style) || style & LBS_HASSTRINGS != 0) && style & LBS_NODATA == 0
}

fn variable(style: u32) -> bool {
    style & LBS_OWNERDRAWVARIABLE != 0
}

fn columns(style: u32) -> bool {
    style & LBS_MULTICOLUMN != 0
}

impl List {
    fn height_of(&self, style: u32, i: usize) -> i32 {
        if variable(style) { self.items.height(i).unwrap_or(self.item_h) } else { self.item_h }
    }

    /// Items per column (several columns).
    fn per_col(&self, ch: i32) -> usize {
        ((ch / self.item_h.max(1)).max(1)) as usize
    }

    /// The whole items that fit from `top` (single column).
    fn fit_from(&self, style: u32, top: usize, ch: i32) -> usize {
        if !variable(style) {
            return ((ch / self.item_h.max(1)).max(1)) as usize;
        }
        let mut y = 0;
        let mut n = 0;
        let mut i = top;
        while i < self.items.len() {
            y += self.height_of(style, i);
            if y > ch {
                break;
            }
            n += 1;
            i += 1;
        }
        n.max(1)
    }

    fn max_top(&self, style: u32, ch: i32) -> usize {
        let n = self.items.len();
        if !variable(style) {
            return n.saturating_sub(self.fit_from(style, 0, ch));
        }
        // From the end: the first top whose items to the end fit.
        let mut y = 0;
        let mut i = n;
        while i > 0 {
            y += self.height_of(style, i - 1);
            if y > ch {
                break;
            }
            i -= 1;
        }
        i.min(n.saturating_sub(1))
    }

    fn selected(&self) -> isize {
        self.items.next_sel(0).map_or(-1, |i| i as isize)
    }
}

// ------------------------------------------------------------ helpers ----

#[repr(C)]
struct MeasureItem {
    ctl_type: u32,
    ctl_id: u32,
    item_id: u32,
    width: u32,
    height: u32,
    data: usize,
}

#[repr(C)]
struct DeleteItem {
    ctl_type: u32,
    ctl_id: u32,
    item_id: u32,
    hwnd: usize,
    data: usize,
}

#[repr(C)]
struct CompareItem {
    ctl_type: u32,
    ctl_id: u32,
    hwnd: usize,
    item1: u32,
    data1: usize,
    item2: u32,
    data2: usize,
    locale: u32,
}

#[repr(C)]
struct DrawItem {
    ctl_type: u32,
    ctl_id: u32,
    item_id: u32,
    action: u32,
    state: u32,
    hwnd: usize,
    hdc: usize,
    rect: [i32; 4],
    data: usize,
}

/// Where WM_COMMAND notifications and owner-draw messages go: the parent,
/// or a combo box's list's combo box (which passes them on as its own,
/// measured: the combo box gets them with the list's identifier).
fn owner_of(h: usize, s: &List) -> usize {
    if s.combo != 0 { s.combo } else { parent(h) }
}

fn ctl_id(h: usize, _s: &List) -> u32 {
    id(h)
}

fn measure(h: usize, s: &List, item: u32, data: usize) -> i32 {
    let mut m = MeasureItem { ctl_type: ODT_LISTBOX, ctl_id: ctl_id(h, s), item_id: item, width: 0, height: s.item_h as u32, data };
    send(owner_of(h, s), WM_MEASUREITEM, ctl_id(h, s) as usize, &mut m as *mut MeasureItem as isize);
    m.height as i32
}

fn delete_item(h: usize, s: &List, i: usize, data: usize) {
    let d = DeleteItem { ctl_type: ODT_LISTBOX, ctl_id: ctl_id(h, s), item_id: i as u32, hwnd: h, data };
    send(owner_of(h, s), WM_DELETEITEM, ctl_id(h, s) as usize, &d as *const DeleteItem as isize);
}

fn compare(h: usize, s: &List, i1: u32, d1: usize, i2: u32, d2: usize) -> isize {
    let c = CompareItem { ctl_type: ODT_LISTBOX, ctl_id: ctl_id(h, s), hwnd: h, item1: i1, data1: d1, item2: i2, data2: d2, locale: 0x0400 };
    send(owner_of(h, s), WM_COMPAREITEM, ctl_id(h, s) as usize, &c as *const CompareItem as isize)
}

fn tell(h: usize, s: &List, code: u32) {
    if s.combo != 0 {
        // The combo box turns its list's notifications into its own.
        notify_to(s.combo, h, code);
        return;
    }
    if style(h) & LBS_NOTIFY != 0 {
        notify(h, code);
    }
}

fn tell_focus(h: usize, s: &List, code: u32) {
    if s.combo != 0 {
        return;
    }
    // (Measured: sent without LBS_NOTIFY too.)
    notify(h, code);
}

/// The rectangle of item `i` and whether it shows.
fn item_rect(h: usize, s: &List, i: usize) -> ([i32; 4], bool) {
    let style = style(h);
    let (cw, ch) = client_size(h);
    if columns(style) {
        let per = s.per_col(ch);
        let col = i as isize / per as isize - (s.top / per) as isize;
        let row = (i % per) as i32;
        let x = col as i32 * s.colw;
        let r = [x, row * s.item_h, x + s.colw, (row + 1) * s.item_h];
        let vis_cols = (cw / s.colw.max(1)).max(1) as isize;
        return (r, col >= 0 && col <= vis_cols);
    }
    let mut y = 0;
    if i >= s.top {
        for k in s.top..i {
            y += s.height_of(style, k);
        }
    } else {
        for k in i..s.top {
            y -= s.height_of(style, k);
        }
    }
    let r = [0, y, cw, y + s.height_of(style, i)];
    (r, i >= s.top && y < ch)
}

/// The item at a client point, and whether the point is outside the
/// items.
fn item_at(h: usize, s: &List, x: i32, y: i32) -> (usize, bool) {
    let style = style(h);
    let (cw, ch) = client_size(h);
    let n = s.items.len();
    if n == 0 {
        return (0, true);
    }
    if columns(style) {
        let per = s.per_col(ch);
        let col = (x.max(0) / s.colw.max(1)) as usize;
        let row = (y.max(0) / s.item_h.max(1)) as usize;
        let i = (s.top / per + col) * per + row.min(per - 1);
        let out = x < 0 || y < 0 || x >= cw || y >= ch || i >= n;
        return (i.min(n - 1), out);
    }
    if y >= ch || y < 0 {
        let i = if y < 0 { s.top } else { s.top + s.fit_from(style, s.top, ch) };
        return (i.min(n - 1), true);
    }
    let mut yy = 0;
    let mut i = s.top;
    while i < n {
        yy += s.height_of(style, i);
        if y < yy {
            return (i, x < 0 || x >= cw);
        }
        i += 1;
    }
    (n - 1, true)
}

// ---------------------------------------------------------- the bars ----

fn update_bars(h: usize) {
    let Some(s) = list(h) else { return };
    let style = style(h);
    let (cw, ch) = client_size(h);
    let keep = style & LBS_DISABLENOSCROLL != 0;
    if columns(style) {
        if s.had_h {
            let per = s.per_col(ch);
            let cols = s.items.len().div_ceil(per);
            let vis = (cw / s.colw.max(1)).max(1);
            super::scrollbar::set_list_bar(h, 0, cols as i32 - 1, vis as u32, (s.top / per) as i32, keep);
        }
        return;
    }
    if s.had_v {
        let page = s.fit_from(style, s.top, ch);
        super::scrollbar::set_list_bar(h, 1, s.items.len() as i32 - 1, page as u32, s.top as i32, keep);
    }
    if s.had_h && s.hext > 0 {
        super::scrollbar::set_list_bar(h, 0, s.hext - 1, cw.max(0) as u32, 0, keep);
    }
}

/// Cuts the height to whole items.
fn fit_height(h: usize) {
    let style = style(h);
    if style & (LBS_NOINTEGRALHEIGHT | LBS_OWNERDRAWVARIABLE) != 0 || style & LBS_COMBOBOX != 0 {
        return;
    }
    let Some(s) = list(h) else { return };
    let (_, ch) = client_size(h);
    let ih = s.item_h.max(1);
    let want = (ch / ih) * ih;
    if want == ch || want <= 0 {
        return;
    }
    let Some(i) = info(h) else { return };
    let (w, wh) = (i.window[2] - i.window[0], i.window[3] - i.window[1]);
    use crate::window::{SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER};
    crate::window::set_pos(h, 0, 0, 0, w, wh - (ch - want), SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
}

fn set_top(h: usize, s: &mut List, top: usize) {
    let style = style(h);
    let (_, ch) = client_size(h);
    let top = if columns(style) {
        let per = s.per_col(ch);
        (top / per) * per
    } else {
        top.min(s.max_top(style, ch))
    };
    if top != s.top {
        s.top = top;
        update_bars(h);
        redraw(h);
    }
}

/// Scrolls so item `i` shows.
fn show_item(h: usize, s: &mut List, i: usize) {
    let style = style(h);
    let (cw, ch) = client_size(h);
    if columns(style) {
        let per = s.per_col(ch);
        let vis = ((cw / s.colw.max(1)).max(1)) as usize;
        let col = i / per;
        let top_col = s.top / per;
        if col < top_col {
            set_top(h, s, col * per);
        } else if col >= top_col + vis {
            set_top(h, s, (col + 1 - vis) * per);
        }
        return;
    }
    if i < s.top {
        set_top(h, s, i);
        return;
    }
    let fit = s.fit_from(style, s.top, ch);
    if i >= s.top + fit {
        // The top that puts `i` last.
        let mut t = i;
        let mut y = s.height_of(style, i);
        while t > 0 && y + s.height_of(style, t - 1) <= ch {
            t -= 1;
            y += s.height_of(style, t);
        }
        set_top(h, s, t);
    }
}

// ---------------------------------------------------------- drawing ----

fn draw_owner(h: usize, s: &List, hdc: usize, i: usize, action: u32, state: u32) {
    let (r, _) = item_rect(h, s, i);
    let data = s.items.data(i);
    let d = DrawItem { ctl_type: ODT_LISTBOX, ctl_id: ctl_id(h, s), item_id: i as u32, action, state, hwnd: h, hdc, rect: r, data };
    send(owner_of(h, s), WM_DRAWITEM, ctl_id(h, s) as usize, &d as *const DrawItem as isize);
}

fn item_state(h: usize, s: &List, i: usize, focus: bool) -> u32 {
    let mut st = 0;
    if s.items.sel(i) {
        st |= ODS_SELECTED;
    }
    if focus {
        st |= ODS_FOCUS;
    }
    if style(h) & WS_DISABLED != 0 {
        st |= ODS_DISABLED;
    }
    st
}

/// Draws one owner-drawn change now (ODA_FOCUS or ODA_SELECT) if it
/// shows.
fn owner_now(h: usize, s: &List, i: usize, action: u32, focus: bool) {
    let style = style(h);
    if !owner(style) || !visible(h) || i >= s.items.len() || !item_rect(h, s, i).1 {
        return;
    }
    let hdc = crate::paint::GetDC(h);
    if hdc == 0 {
        return;
    }
    let brush = ctlcolor_from(owner_of(h, s), h, hdc, WM_CTLCOLORLISTBOX);
    let _ = brush;
    draw_owner(h, s, hdc, i, action, item_state(h, s, i, focus));
    crate::paint::ReleaseDC(h, hdc);
}

fn focus_off(h: usize, s: &List) {
    if s.focused {
        owner_now(h, s, s.caret, ODA_FOCUS, false);
    }
}

fn focus_on(h: usize, s: &List) {
    if s.focused {
        owner_now(h, s, s.caret, ODA_FOCUS, true);
    }
}

/// Repaints an ordinary list box now (owner-drawn ones change item by
/// item).
fn redraw(h: usize) {
    if owner(style(h)) {
        invalidate(h, true);
        return;
    }
    if !visible(h) {
        return;
    }
    let hdc = crate::paint::GetDC(h);
    if hdc != 0 {
        paint(h, hdc);
        crate::paint::ReleaseDC(h, hdc);
    }
}

fn paint(h: usize, hdc: usize) {
    let Some(s) = list(h) else { return };
    let style = style(h);
    let (cw, ch) = client_size(h);
    if owner(style) {
        let brush = ctlcolor_from(owner_of(h, s), h, hdc, WM_CTLCOLORLISTBOX);
        // SAFETY: the caller's DC.
        unsafe { crate::paint::FillRect(hdc, &[0, 0, cw, ch], brush) };
        let caret_shows = s.focused && s.caret < s.items.len();
        if caret_shows {
            draw_owner(h, s, hdc, s.caret, ODA_FOCUS, item_state(h, s, s.caret, false));
        }
        for i in s.top..s.items.len() {
            let (r, shows) = item_rect(h, s, i);
            if !shows || r[1] >= ch {
                if columns(style) && shows {
                    continue;
                }
                break;
            }
            draw_owner(h, s, hdc, i, ODA_DRAWENTIRE, item_state(h, s, i, false));
        }
        if caret_shows {
            draw_owner(h, s, hdc, s.caret, ODA_FOCUS, item_state(h, s, s.caret, true));
        }
        return;
    }
    if cw <= 0 || ch <= 0 {
        return;
    }
    let Some(mut c) = Canvas::new(cw, ch) else { return };
    let brush = ctlcolor_from(owner_of(h, s), h, c.dc, WM_CTLCOLORLISTBOX);
    c.brush([0, 0, cw, ch], brush);
    let disabled = style & WS_DISABLED != 0;
    // SAFETY: our canvas's DC.
    let fg = if disabled { draw::cref(draw::DISABLED_TEXT) } else { unsafe { draw::GetTextColor(c.dc) } };
    let font = draw::font_or_system(s.font);
    let show_sel = style & 0x4000 == 0;
    for i in s.top..s.items.len() {
        let (r, shows) = item_rect(h, s, i);
        if !shows || r[1] >= ch {
            if columns(style) && shows {
                continue;
            }
            break;
        }
        let sel = s.items.sel(i) && show_sel;
        if sel {
            let col = if s.focused || s.combo != 0 { draw::selection() } else { draw::SELECTION_INACTIVE };
            c.fill([r[0], r[1], r[2], r[3]], col);
        }
        let color = if sel && (s.focused || s.combo != 0) { draw::cref(draw::SELECTION_TEXT) } else { fg };
        let text: Vec<u16> = if strings(style) { s.items.text(i).to_vec() } else { Vec::new() };
        c.text(font, color, [r[0] + 3, r[1], r[2] - 2, r[3]], &text, draw::DT_SINGLELINE | draw::DT_VCENTER | draw::DT_NOPREFIX | draw::DT_EXPANDTABS);
        if s.focused && i == s.caret && !single(style) {
            c.frame([r[0], r[1], r[2], r[3]], draw::accent());
        }
    }
    c.blit(hdc, 0, 0);
}

// -------------------------------------------------------- selection ----

/// Selects only `i` (or nothing for None) in a single-selection list; the
/// owner-drawn items that change are drawn now.
fn select_only(h: usize, s: &mut List, i: Option<usize>) -> bool {
    let mut changed = Vec::new();
    let mut k = 0;
    while let Some(j) = s.items.next_sel(k) {
        if Some(j) != i {
            changed.push(j);
        }
        k = j + 1;
    }
    for &j in &changed {
        s.items.set_sel(j, false);
    }
    if let Some(i) = i {
        if !s.items.sel(i) {
            s.items.set_sel(i, true);
            changed.push(i);
        }
    }
    for &k in &changed {
        owner_now(h, s, k, ODA_SELECT, false);
    }
    !changed.is_empty()
}

fn set_range(h: usize, s: &mut List, a: usize, b: usize, on: bool) {
    let n = s.items.len();
    if n == 0 {
        return;
    }
    let (a, b) = (a.min(b), a.max(b).min(n - 1));
    for k in a..=b {
        if s.items.sel(k) != on {
            s.items.set_sel(k, on);
            owner_now(h, s, k, ODA_SELECT, false);
        }
    }
}

/// Moves the caret to `i` (focus drawn off and on).
fn set_caret(h: usize, s: &mut List, i: usize) {
    focus_off(h, s);
    s.caret = i;
    focus_on(h, s);
}

/// A selection by the keyboard of item `i`.
fn key_select(h: usize, s: &mut List, i: usize) {
    let style = style(h);
    let shift = key_down(VK_SHIFT);
    let ctrl = key_down(VK_CONTROL);
    set_caret(h, s, i);
    show_item(h, s, i);
    focus_off(h, s);
    if single(style) {
        select_only(h, s, Some(i));
        s.anchor = i as isize;
    } else if style & LBS_EXTENDEDSEL != 0 {
        if shift {
            let a = if s.anchor < 0 { i } else { s.anchor as usize };
            for k in 0..s.items.len() {
                let want = k >= a.min(i) && k <= a.max(i);
                if s.items.sel(k) != want {
                    s.items.set_sel(k, want);
                    owner_now(h, s, k, ODA_SELECT, false);
                }
            }
        } else if !ctrl {
            let len = s.items.len();
            for k in 0..len {
                let want = k == i;
                if s.items.sel(k) != want {
                    s.items.set_sel(k, want);
                    owner_now(h, s, k, ODA_SELECT, false);
                }
            }
            s.anchor = i as isize;
        }
    }
    focus_on(h, s);
    redraw(h);
    tell(h, s, LBN_SELCHANGE);
}

/// Selects item `i` of a single-selection list without telling (a dropped
/// combo box list following the mouse).
pub fn hover(h: usize, i: usize) {
    let Some(s) = list(h) else { return };
    if i < s.items.len() && (s.caret != i || !s.items.sel(i)) {
        click_select(h, s, i, 0, true);
    }
}

/// Moves the caret of a single-selection list (a combo box's list, to the
/// item its edit field's text starts; LB_SETCARETINDEX refuses these).
pub fn set_caret_only(h: usize, i: usize) {
    let Some(s) = list(h) else { return };
    if i < s.items.len() {
        set_caret(h, s, i);
    }
}

/// A press at item `i`.
fn click_select(h: usize, s: &mut List, i: usize, keys: usize, first: bool) {
    let style = style(h);
    focus_off(h, s);
    if single(style) {
        select_only(h, s, Some(i));
        s.anchor = i as isize;
    } else if style & LBS_MULTIPLESEL != 0 {
        if first {
            s.items.set_sel(i, !s.items.sel(i));
            owner_now(h, s, i, ODA_SELECT, false);
            s.anchor = i as isize;
        }
    } else if keys & MK_SHIFT != 0 {
        let a = if s.anchor < 0 { i } else { s.anchor as usize };
        let keep = keys & MK_CONTROL != 0;
        for k in 0..s.items.len() {
            let inside = k >= a.min(i) && k <= a.max(i);
            let want = if inside { true } else if keep { s.items.sel(k) } else { false };
            if s.items.sel(k) != want {
                s.items.set_sel(k, want);
                owner_now(h, s, k, ODA_SELECT, false);
            }
        }
    } else if keys & MK_CONTROL != 0 {
        if first {
            s.items.set_sel(i, !s.items.sel(i));
            s.press_sel = s.items.sel(i);
            owner_now(h, s, i, ODA_SELECT, false);
            s.anchor = i as isize;
        } else if s.items.sel(i) != s.press_sel {
            s.items.set_sel(i, s.press_sel);
            owner_now(h, s, i, ODA_SELECT, false);
        }
    } else {
        if first {
            s.anchor = i as isize;
        }
        let a = s.anchor.max(0) as usize;
        for k in 0..s.items.len() {
            let want = k >= a.min(i) && k <= a.max(i);
            if s.items.sel(k) != want {
                s.items.set_sel(k, want);
                owner_now(h, s, k, ODA_SELECT, false);
            }
        }
    }
    s.caret = i;
    focus_on(h, s);
    redraw(h);
}

// ------------------------------------------------------------- items ----

/// Inserts an item at `at` (None: in order, or at the end); its index.
fn insert(h: usize, s: &mut List, at: Option<usize>, text: Vec<u16>, data: usize) -> usize {
    let style = style(h);
    let i = match at {
        Some(i) => i,
        None if style & LBS_SORT != 0 => {
            // A binary search; an item goes before those equal to it.
            let (mut lo, mut hi) = (0isize, s.items.len() as isize - 1);
            while lo <= hi {
                let mid = (lo + hi) / 2;
                let m = mid as usize;
                let less = if strings(style) {
                    compare_nocase(s.items.text(m), &text) == core::cmp::Ordering::Less
                } else {
                    compare(h, s, m as u32, s.items.data(m), u32::MAX, data) < 0
                };
                if less {
                    lo = mid + 1;
                } else {
                    hi = mid - 1;
                }
            }
            lo as usize
        }
        None => s.items.len(),
    };
    let item = Item { text: if strings(style) { text } else { Vec::new() }, data, sel: false, height: s.item_h };
    s.items.insert(i, item);
    if variable(style) {
        let ht = measure(h, s, i as u32, data);
        s.items.set_height(i, ht);
    }
    update_bars(h);
    redraw(h);
    i
}

fn remove(h: usize, s: &mut List, i: usize) {
    let data = s.items.data(i);
    delete_item(h, s, i, data);
    let Some(s) = list(h) else { return };
    if i < s.items.len() {
        s.items.remove(i);
    }
    // A caret past the end goes to the last item; the anchor goes
    // (measured).
    let n = s.items.len();
    if s.caret >= n {
        s.caret = n.saturating_sub(1);
    }
    s.anchor = -1;
    let style = style(h);
    let (_, ch) = client_size(h);
    s.top = s.top.min(s.max_top(style, ch));
    update_bars(h);
    redraw(h);
}

fn reset(h: usize, s: &mut List) {
    let style = style(h);
    if owner(style) && style & LBS_NODATA == 0 {
        for i in (0..s.items.len()).rev() {
            let data = s.items.data(i);
            delete_item(h, s, i, data);
        }
    }
    let Some(s) = list(h) else { return };
    s.items.clear();
    s.top = 0;
    s.caret = 0;
    update_bars(h);
    redraw(h);
}

/// LB_FINDSTRING and LB_FINDSTRINGEXACT.
fn find(h: usize, s: &List, start: isize, text: &[u16], exact: bool, data: usize) -> isize {
    let style = style(h);
    let n = s.items.len();
    if n == 0 {
        return LB_ERR;
    }
    if strings(style) && text.is_empty() {
        return LB_ERR;
    }
    let first = if start < 0 || start as usize >= n { 0 } else { start as usize + 1 };
    for k in 0..n {
        let i = (first + k) % n;
        let hit = if strings(style) {
            if exact { eq_nocase(s.items.text(i), text) } else { starts_nocase(s.items.text(i), text) }
        } else if style & LBS_SORT != 0 {
            compare(h, s, u32::MAX, data, i as u32, s.items.data(i)) == 0
        } else {
            s.items.data(i) == data
        };
        if hit {
            return i as isize;
        }
    }
    LB_ERR
}

// ---------------------------------------------------------- the proc ----

fn new_list(h: usize) -> List {
    let st = super::style(h);
    let (cw, _) = client_size(h);
    let tm = draw::metrics(0);
    List {
        items: Items::default(),
        font: 0,
        item_h: tm.height.max(1),
        top: 0,
        caret: 0,
        anchor: -1,
        focused: false,
        colw: cw.max(1),
        hext: 0,
        had_v: st & WS_VSCROLL != 0,
        had_h: st & WS_HSCROLL != 0,
        track: Track::None,
        press_sel: false,
        search: Vec::new(),
        search_at: 0,
        combo: 0,
        nodata: st & LBS_NODATA != 0,
    }
}

/// The list box's procedure (and ComboLBox's).
///
/// # Safety
/// The message's pointers are valid.
pub unsafe fn proc_(h: usize, msg: u32, wp: usize, lp: isize, ansi: bool) -> isize {
    if msg == WM_NCCREATE {
        let mut l = new_list(h);
        if style(h) & LBS_COMBOBOX != 0 {
            // CREATESTRUCT's lpCreateParams: the combo box.
            // SAFETY: the message's CREATESTRUCT.
            l.combo = unsafe { (lp as *const usize).read_unaligned() };
        }
        if !attach(h, l) {
            return 0;
        }
        // SAFETY: forwarded.
        return unsafe { crate::window::def_proc(h, msg, wp, lp, ansi) };
    }
    let Some(s) = list(h) else {
        // SAFETY: forwarded.
        return unsafe { crate::window::def_proc(h, msg, wp, lp, ansi) };
    };
    let style = style(h);
    let n = s.items.len();
    match msg {
        WM_CREATE => {
            let (cw, _) = client_size(h);
            s.colw = cw.max(1);
            if style & LBS_OWNERDRAWFIXED != 0 {
                let ht = measure(h, s, 0, 0);
                if let Some(s) = list(h) {
                    s.item_h = ht.max(1);
                }
            }
            update_bars(h);
            fit_height(h);
            0
        }
        WM_NCDESTROY => {
            if owner(style) && style & LBS_NODATA == 0 {
                for i in (0..n).rev() {
                    let data = s.items.data(i);
                    delete_item(h, s, i, data);
                }
            }
            detach::<List>(h);
            // SAFETY: forwarded.
            unsafe { crate::window::def_proc(h, msg, wp, lp, ansi) }
        }
        WM_NCCALCSIZE => {
            if wp != 0 && style & WS_VSCROLL != 0 {
                // (Measured: the list box takes WS_VSCROLL off and puts it
                // back while its frame is worked out.)
                crate::window::SetWindowLongW(h, -16, (style & !WS_VSCROLL) as i32);
                crate::window::SetWindowLongW(h, -16, style as i32);
                crate::window::SetWindowLongW(h, -16, style as i32);
            }
            // SAFETY: forwarded.
            unsafe { crate::window::def_proc(h, msg, wp, lp, ansi) }
        }
        WM_SIZE => {
            let (_, ch) = client_size(h);
            s.top = if columns(style) { s.top } else { s.top.min(s.max_top(style, ch)) };
            update_bars(h);
            invalidate(h, true);
            0
        }
        WM_GETDLGCODE => DLGC_WANTARROWS | DLGC_WANTCHARS,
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
            if !owner(style) {
                s.item_h = draw::metrics(wp).height.max(1);
                for it in s.items.iter_mut() {
                    it.height = s.item_h;
                }
            }
            fit_height(h);
            update_bars(h);
            if lp != 0 {
                invalidate(h, true);
            }
            0
        }
        WM_GETFONT => s.font as isize,
        WM_SETFOCUS => {
            s.focused = true;
            focus_on(h, s);
            redraw(h);
            tell_focus(h, s, LBN_SETFOCUS);
            0
        }
        WM_KILLFOCUS => {
            focus_off(h, s);
            s.focused = false;
            redraw(h);
            tell_focus(h, s, LBN_KILLFOCUS);
            0
        }
        WM_ENABLE => {
            invalidate(h, true);
            0
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK_ => {
            let (x, y) = (lo(lp), hi(lp));
            let (cw, ch) = client_size(h);
            let inside = x >= 0 && y >= 0 && x < cw && y < ch;
            if s.combo != 0 {
                let c = s.combo;
                if super::combo::dropped(c) && !inside {
                    // A press outside the dropped list: on its scroll bar,
                    // the bar's; elsewhere it closes the list.
                    let mut p = [x, y];
                    // SAFETY: a valid point.
                    unsafe { crate::window::ClientToScreen(h, &mut p) };
                    let pt = makelong(p[0], p[1]);
                    let hit = send(h, crate::input::WM_NCHITTEST, 0, pt);
                    if hit == HTVSCROLL || hit == HTHSCROLL {
                        send(h, WM_NCLBUTTONDOWN, hit as usize, pt);
                        if super::combo::dropped(c) && alive(h) {
                            crate::input::set_capture(h);
                        }
                    } else {
                        super::combo::list_outside(c);
                    }
                    return 0;
                }
                super::combo::take_focus(c);
            } else if focus() != h {
                set_focus(h);
            }
            let Some(s) = list(h) else { return 0 };
            if !inside || s.items.is_empty() {
                return 0;
            }
            let (i, out) = item_at(h, s, x, y);
            if out {
                return 0;
            }
            if msg == WM_LBUTTONDBLCLK {
                s.track = Track::Double;
                grab(h);
                return 0;
            }
            if s.combo != 0 {
                // (Measured: WM_LBTRACKPOINT to the combo box, with the
                // item and the point.)
                send(s.combo, WM_LBTRACKPOINT, i, lp);
            }
            let Some(s) = list(h) else { return 0 };
            click_select(h, s, i, wp, true);
            s.track = Track::Select;
            grab(h);
            0
        }
        WM_MOUSEMOVE => {
            if s.combo != 0 && s.track == Track::None && has_capture(h) && super::combo::dropped(s.combo) {
                // A dropped list follows the mouse without telling.
                let (x, y) = (lo(lp), hi(lp));
                let (cw, ch) = client_size(h);
                if x >= 0 && y >= 0 && x < cw && y < ch && !s.items.is_empty() {
                    let (i, out) = item_at(h, s, x, y);
                    if !out {
                        hover(h, i);
                    }
                }
                return 0;
            }
            if s.track == Track::Select && has_capture(h) && !s.items.is_empty() {
                let (x, y) = (lo(lp), hi(lp));
                let (i, _) = item_at(h, s, x, y);
                if i != s.caret && style & LBS_MULTIPLESEL == 0 {
                    show_item(h, s, i);
                    click_select(h, s, i, wp, false);
                }
            }
            0
        }
        WM_LBUTTONUP => {
            let t = s.track;
            s.track = Track::None;
            if t != Track::None {
                if has_capture(h) {
                    release();
                }
                let Some(s) = list(h) else { return 0 };
                if s.combo != 0 && t == Track::Select {
                    super::combo::list_released(s.combo);
                }
                tell(h, s, if t == Track::Double { LBN_DBLCLK } else { LBN_SELCHANGE });
            }
            0
        }
        WM_CAPTURECHANGED => {
            0
        }
        WM_KEYDOWN => {
            if style & LBS_WANTKEYBOARDINPUT != 0 && s.combo == 0 {
                let r = send(parent(h), WM_VKEYTOITEM, makewparam(wp as u32, s.caret as u32), h as isize);
                if r == -2 {
                    return 0;
                }
                if r >= 0 {
                    let Some(s) = list(h) else { return 0 };
                    if (r as usize) < s.items.len() {
                        key_select(h, s, r as usize);
                    }
                    return 0;
                }
            }
            let Some(s) = list(h) else { return 0 };
            let n = s.items.len();
            if n == 0 {
                return 0;
            }
            let (cw, ch) = client_size(h);
            let page = if columns(style) {
                s.per_col(ch) * ((cw / s.colw.max(1)).max(1) as usize)
            } else {
                s.fit_from(style, s.top, ch).saturating_sub(1).max(1)
            };
            let per = if columns(style) { s.per_col(ch) } else { 1 };
            let cur = if single(style) && s.selected() < 0 { None } else { Some(s.caret) };
            let c = s.caret;
            let target = match wp {
                VK_UP => Some(cur.map_or(c, |c| c.saturating_sub(1))),
                VK_DOWN => Some(cur.map_or(c, |c| (c + 1).min(n - 1))),
                VK_LEFT if columns(style) => Some(c.saturating_sub(per)),
                VK_RIGHT if columns(style) => Some((c + per).min(n - 1)),
                VK_LEFT => Some(c.saturating_sub(1)),
                VK_RIGHT => Some((c + 1).min(n - 1)),
                VK_PRIOR => Some(c.saturating_sub(page)),
                VK_NEXT => Some((c + page).min(n - 1)),
                VK_HOME => Some(0),
                VK_END => Some(n - 1),
                VK_SPACE => {
                    if style & LBS_MULTIPLESEL != 0 {
                        focus_off(h, s);
                        s.items.set_sel(c, !s.items.sel(c));
                        owner_now(h, s, c, ODA_SELECT, false);
                        s.anchor = c as isize;
                        focus_on(h, s);
                        redraw(h);
                        tell(h, s, LBN_SELCHANGE);
                    } else if style & LBS_EXTENDEDSEL != 0 {
                        key_select(h, s, c);
                    }
                    None
                }
                // SAFETY: forwarded.
                _ => return unsafe { crate::window::def_proc(h, msg, wp, lp, ansi) },
            };
            if let Some(t) = target {
                if style & LBS_MULTIPLESEL != 0 {
                    set_caret(h, s, t);
                    show_item(h, s, t);
                    redraw(h);
                    tell(h, s, LBN_SELCHANGE);
                } else {
                    key_select(h, s, t);
                }
            }
            0
        }
        WM_CHAR => {
            let ch = if ansi { to_wide(&[wp as u8]).first().copied().unwrap_or(0) } else { wp as u16 };
            if style & LBS_WANTKEYBOARDINPUT != 0 && !strings(style) && s.combo == 0 {
                let r = send(parent(h), WM_CHARTOITEM, makewparam(u32::from(ch), s.caret as u32), h as isize);
                if r == -2 {
                    return 0;
                }
                if r >= 0 {
                    let Some(s) = list(h) else { return 0 };
                    if (r as usize) < s.items.len() {
                        key_select(h, s, r as usize);
                    }
                    return 0;
                }
            }
            let Some(s) = list(h) else { return 0 };
            if ch < 0x20 || !strings(style) || s.items.is_empty() {
                return 0;
            }
            // SAFETY: a plain call.
            let now = unsafe { crate::sys::GetTickCount() };
            let found = if style & LBS_SORT != 0 {
                if now.wrapping_sub(s.search_at) > TYPE_AHEAD_MS {
                    s.search.clear();
                }
                s.search_at = now;
                s.search.push(ch);
                let p = s.search.clone();
                let start = if s.search.len() == 1 { s.caret as isize } else { s.caret as isize - 1 };
                find(h, s, start, &p, false, 0)
            } else {
                find(h, s, s.caret as isize, &[ch], false, 0)
            };
            if found >= 0 {
                key_select(h, s, found as usize);
            }
            0
        }
        WM_VSCROLL | WM_HSCROLL => {
            let (_, ch) = client_size(h);
            let step = if columns(style) { s.per_col(ch) } else { 1 };
            let page = if columns(style) { step } else { s.fit_from(style, s.top, ch).saturating_sub(1).max(1) };
            let code = (wp & 0xFFFF) as u32;
            let pos = (wp >> 16) as u16 as usize;
            let t = match code {
                0 => s.top.saturating_sub(step),
                1 => s.top + step,
                2 => s.top.saturating_sub(page),
                3 => s.top + page,
                4 | 5 => pos * step,
                6 => 0,
                7 => n,
                _ => return 0,
            };
            set_top(h, s, t);
            0
        }
        WM_MOUSEWHEEL => {
            let d = (wp >> 16) as i16 as i32;
            let lines = -(d / 120) * 3;
            let t = (s.top as i32 + lines).max(0) as usize;
            set_top(h, s, t);
            0
        }
        LB_ADDSTRING | LB_INSERTSTRING => {
            let at = if msg == LB_INSERTSTRING {
                if wp as isize == -1 {
                    Some(n)
                } else if wp > n {
                    return LB_ERR;
                } else {
                    Some(wp)
                }
            } else {
                None
            };
            if style & LBS_NODATA != 0 {
                // Measured: on a no-data list box whose style still says
                // so, the list becomes one item; once the style no longer
                // does, an item with no data is added at the end or
                // inserted.
                if super::style(h) & LBS_NODATA != 0 {
                    s.items.set_count(1, !single(style));
                    redraw(h);
                    return 0;
                }
                if s.items.count.is_none() {
                    s.items.set_count(0, !single(style));
                }
                let i = at.unwrap_or(n);
                s.items.insert(i, Item::default());
                update_bars(h);
                redraw(h);
                return i as isize;
            }
            let (text, data) = if strings(style) {
                // SAFETY: the message's string.
                (unsafe { text_arg(lp, ansi) }, 0)
            } else {
                (Vec::new(), lp as usize)
            };
            insert(h, s, at, text, data) as isize
        }
        LB_DELETESTRING => {
            if wp >= n {
                return LB_ERR;
            }
            remove(h, s, wp);
            list(h).map_or(0, |s| s.items.len() as isize)
        }
        LB_RESETCONTENT => {
            reset(h, s);
            0
        }
        LB_SETCOUNT => {
            if style & LBS_NODATA == 0 {
                return LB_ERR;
            }
            // The count is a 32-bit number (measured: 2^32 + 5 makes 5);
            // past 2^31 - 1 Windows's own list box breaks, so it is
            // refused.
            let count = wp as u32;
            if count > i32::MAX as u32 {
                return LB_ERR;
            }
            s.items.set_count(count as usize, !single(style));
            // The caret goes to the first item, the anchor goes (measured).
            s.caret = 0;
            s.anchor = -1;
            let (_, ch) = client_size(h);
            s.top = s.top.min(s.max_top(style, ch));
            update_bars(h);
            redraw(h);
            0
        }
        LB_GETCOUNT => n as isize,
        LB_GETTEXT => {
            if wp >= n {
                return LB_ERR;
            }
            if !strings(style) {
                if lp != 0 {
                    // SAFETY: the caller's buffer holds the data.
                    unsafe { (lp as *mut usize).write_unaligned(s.items.data(wp)) };
                }
                return size_of::<usize>() as isize;
            }
            let t = s.items.text(wp).to_vec();
            // SAFETY: the caller's buffer has room for the text.
            unsafe { text_out(lp, ansi, &t) }
        }
        LB_GETTEXTLEN => {
            if wp >= n {
                return LB_ERR;
            }
            if !strings(style) {
                return size_of::<usize>() as isize;
            }
            text_len(s.items.text(wp), ansi)
        }
        LB_GETITEMDATA => {
            if wp >= n {
                return LB_ERR;
            }
            s.items.data(wp) as isize
        }
        LB_SETITEMDATA => {
            if wp as isize == -1 {
                for it in s.items.iter_mut() {
                    it.data = lp as usize;
                }
                return 1;
            }
            if wp >= n {
                return LB_ERR;
            }
            s.items.set_data(wp, lp as usize);
            1
        }
        LB_FINDSTRING | LB_FINDSTRINGEXACT => {
            // SAFETY: the message's string (for lists of strings).
            let t = if strings(style) { unsafe { text_arg(lp, ansi) } } else { Vec::new() };
            find(h, s, wp as isize, &t, msg == LB_FINDSTRINGEXACT, lp as usize)
        }
        LB_SELECTSTRING => {
            // SAFETY: as above.
            let t = if strings(style) { unsafe { text_arg(lp, ansi) } } else { Vec::new() };
            let i = find(h, s, wp as isize, &t, false, lp as usize);
            if i < 0 {
                return LB_ERR;
            }
            let i = i as usize;
            if single(style) {
                focus_off(h, s);
                select_only(h, s, Some(i));
                s.caret = i;
                focus_on(h, s);
            } else {
                s.items.set_sel(i, true);
                set_caret(h, s, i);
            }
            show_item(h, s, i);
            redraw(h);
            i as isize
        }
        LB_SETCURSEL => {
            if !single(style) {
                return LB_ERR;
            }
            if wp as isize == -1 {
                focus_off(h, s);
                select_only(h, s, None);
                focus_on(h, s);
                redraw(h);
                return LB_ERR;
            }
            if wp >= n {
                return LB_ERR;
            }
            focus_off(h, s);
            select_only(h, s, Some(wp));
            s.caret = wp;
            focus_on(h, s);
            show_item(h, s, wp);
            redraw(h);
            wp as isize
        }
        LB_GETCURSEL => {
            if single(style) {
                s.selected()
            } else {
                s.caret as isize
            }
        }
        LB_SETSEL => {
            if single(style) {
                return LB_ERR;
            }
            let on = wp != 0;
            if lp == -1 || lp as u32 == u32::MAX {
                for k in 0..n {
                    if s.items.sel(k) != on {
                        s.items.set_sel(k, on);
                        owner_now(h, s, k, ODA_SELECT, false);
                    }
                }
                redraw(h);
                return 0;
            }
            let i = lp as usize;
            if i >= n {
                return LB_ERR;
            }
            focus_off(h, s);
            if s.items.sel(i) != on {
                s.items.set_sel(i, on);
                owner_now(h, s, i, ODA_SELECT, false);
            }
            s.caret = i;
            s.anchor = i as isize;
            // Its item comes into view (measured: the top index follows).
            show_item(h, s, i);
            focus_on(h, s);
            redraw(h);
            0
        }
        LB_GETSEL => {
            if wp >= n {
                return LB_ERR;
            }
            isize::from(s.items.sel(wp))
        }
        LB_GETSELCOUNT => {
            if single(style) {
                return LB_ERR;
            }
            s.items.sel_count() as isize
        }
        LB_GETSELITEMS => {
            if single(style) {
                return LB_ERR;
            }
            let mut k = 0;
            let mut from = 0;
            while k < wp {
                let Some(i) = s.items.next_sel(from) else { break };
                // SAFETY: the caller's array of `wp` ints.
                unsafe { (lp as *mut i32).add(k).write_unaligned(i as i32) };
                k += 1;
                from = i + 1;
            }
            k as isize
        }
        LB_SELITEMRANGE => {
            if single(style) {
                return LB_ERR;
            }
            let (a, b) = (lo(lp) as u16 as usize, hi(lp) as u16 as usize);
            set_range(h, s, a, b, wp != 0);
            redraw(h);
            0
        }
        LB_SELITEMRANGEEX => {
            if single(style) {
                return LB_ERR;
            }
            let (a, b) = (wp, lp as usize);
            if a <= b {
                set_range(h, s, a, b, true);
            } else {
                set_range(h, s, b, a, false);
            }
            redraw(h);
            0
        }
        LB_SETANCHORINDEX => {
            if wp >= n && !(n == 0 && wp == 0) {
                return LB_ERR;
            }
            s.anchor = wp as isize;
            0
        }
        LB_GETANCHORINDEX => s.anchor,
        LB_SETCARETINDEX => {
            if single(style) || wp >= n {
                return LB_ERR;
            }
            set_caret(h, s, wp);
            if lp == 0 {
                show_item(h, s, wp);
            }
            redraw(h);
            0
        }
        LB_GETCARETINDEX => s.caret as isize,
        LB_SETTOPINDEX => {
            if wp >= n && n > 0 || n == 0 && wp > 0 {
                return LB_ERR;
            }
            set_top(h, s, wp);
            0
        }
        LB_GETTOPINDEX => s.top as isize,
        LB_GETITEMRECT => {
            if wp >= n.max(1) || (n == 0) {
                return LB_ERR;
            }
            let (r, shows) = item_rect(h, s, wp);
            if lp != 0 {
                // SAFETY: the caller's RECT.
                unsafe { (lp as *mut [i32; 4]).write_unaligned(r) };
            }
            isize::from(shows)
        }
        LB_GETITEMHEIGHT => {
            if variable(style) && wp < n {
                s.items.height(wp).unwrap_or(s.item_h) as isize
            } else {
                s.item_h as isize
            }
        }
        LB_SETITEMHEIGHT => {
            let ht = (lp & 0xFFFF) as i32;
            if ht <= 0 || ht > 255 {
                return LB_ERR;
            }
            if variable(style) {
                if wp >= n {
                    return LB_ERR;
                }
                s.items.set_height(wp, ht);
            } else {
                s.item_h = ht;
                for it in s.items.iter_mut() {
                    it.height = ht;
                }
            }
            update_bars(h);
            invalidate(h, true);
            0
        }
        LB_ITEMFROMPOINT => {
            if n == 0 {
                return makelong(0, 1);
            }
            let (i, out) = item_at(h, s, lo(lp), hi(lp));
            makelong(i as i32, i32::from(out))
        }
        LB_SETCOLUMNWIDTH => {
            s.colw = (wp as i32).max(1);
            update_bars(h);
            invalidate(h, true);
            0
        }
        LB_SETHORIZONTALEXTENT => {
            s.hext = wp as i32;
            update_bars(h);
            0
        }
        LB_GETHORIZONTALEXTENT => s.hext as isize,
        LB_SETTABSTOPS => 1,
        LB_INITSTORAGE => wp as isize,
        LB_SETLOCALE | LB_GETLOCALE => 0x0409,
        LB_GETLISTBOXINFO => {
            let (_, ch) = client_size(h);
            if columns(style) { s.per_col(ch) as isize } else { 0 }
        }
        LB_DIR => LB_ERR,
        // SAFETY: forwarded.
        _ => unsafe { crate::window::def_proc(h, msg, wp, lp, ansi) },
    }
}
