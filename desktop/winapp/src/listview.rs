//! Rows under column headings: how Task Manager shows its processes and
//! the File Manager its files. There is no list view control (comctl32
//! is not built); this is the small part of one they need, on standard
//! controls:
//!
//! * the rows are an owner-drawn LISTBOX (LBS_OWNERDRAWFIXED, items
//!   without strings, so WM_CHARTOITEM lets the program find a row by
//!   what is typed), its items only a count ([`set_count`]): the program
//!   keeps the rows and draws each one ([`cells`]) in WM_DRAWITEM;
//! * the headings are drawn by the parent in its own client area just
//!   above the list ([`headings`]), the sorted column's darker with a
//!   triangle (up: ascending, down: descending); a click on one
//!   ([`heading_at`]) is the program's to sort by;
//! * the columns ([`edges`]) have fixed widths but one, which takes the
//!   rest, and leave room for the list's scroll bar, so rows and headings
//!   line up whether or not it shows.
//!
//! Left out: resizing or moving columns, icons other than the program's
//! own drawing, groups, several views.

use crate::gdi::{self, Dc};
use crate::sys::*;
use alloc::vec::Vec;

/// A column: its heading, its width (0: what the others leave), whether
/// its cells are numbers (right-aligned).
#[derive(Clone, Copy)]
pub struct Column {
    pub title: &'static str,
    pub width: i32,
    pub right: bool,
}

// Colours (0xRRGGBB), the light client area's.
pub const TEXT: u32 = 0x1B1F26;
pub const TEXT_DIM: u32 = 0x5F6875;
pub const LINE: u32 = 0xD8DCE2;
pub const HEADER: u32 = 0xF3F4F6;
pub const WINDOW: u32 = 0xFFFFFF;
/// The heading row's height.
pub const HEADER_HEIGHT: i32 = 26;
/// The vertical scroll bar's width (SM_CXVSCROLL).
pub const SCROLL: i32 = 17;
/// The narrowest the flexible column gets.
pub const MIN_FLEX: i32 = 80;
/// Room between a cell's edges and its text.
const PAD: i32 = 6;

/// The columns' left and right edges, relative to the list's (and the
/// headings') left edge, for a list `width` wide (its border included; a
/// scroll bar's room kept on the right).
pub fn edges(cols: &[Column], width: i32) -> Vec<(i32, i32)> {
    let fixed: i32 = cols.iter().map(|c| c.width).sum();
    let inner = width - 2 - SCROLL;
    let mut out = Vec::with_capacity(cols.len());
    let mut x = 1;
    for c in cols {
        let cw = if c.width == 0 { (inner - fixed).max(MIN_FLEX) } else { c.width };
        out.push((x, x + cw));
        x += cw;
    }
    out
}

/// Draws the headings in `hr` (the parent's client coordinates, as wide
/// as the list), `sort` the sorted column and whether descending.
pub fn headings(d: Dc, hr: [i32; 4], cols: &[Column], edges: &[(i32, i32)], sort: (usize, bool)) {
    d.fill(hr, HEADER);
    d.frame(hr, LINE);
    let old = d.font(gdi::gui_font());
    for (i, &(x0, x1)) in edges.iter().enumerate() {
        let c = cols[i];
        let r = [hr[0] + x0 + PAD, hr[1], hr[0] + x1 - PAD, hr[3]];
        let sorted = sort.0 == i;
        d.text(c.title, r, if sorted { TEXT } else { TEXT_DIM }, if c.right { DT_RIGHT } else { DT_LEFT });
        if i > 0 {
            d.fill([hr[0] + x0, hr[1] + 5, hr[0] + x0 + 1, hr[3] - 5], LINE);
        }
        if sorted {
            // A small triangle: pointing up for ascending, down for
            // descending; left of a number's heading, right of a text's.
            let cx = if c.right { r[0] + 4 } else { r[2] - 4 };
            let cy = (hr[1] + hr[3]) / 2;
            let pts = if sort.1 { [[cx - 4, cy - 2], [cx + 5, cy - 2], [cx, cy + 3]] } else { [[cx - 4, cy + 3], [cx + 5, cy + 3], [cx, cy - 2]] };
            d.polygon(&pts, TEXT_DIM);
        }
    }
    d.font(old);
}

/// The column whose heading holds (x, y) (the parent's client
/// coordinates), if any.
pub fn heading_at(hr: [i32; 4], edges: &[(i32, i32)], x: i32, y: i32) -> Option<usize> {
    if y < hr[1] || y >= hr[3] {
        return None;
    }
    edges.iter().position(|&(x0, x1)| x >= hr[0] + x0 && x < hr[0] + x1)
}

/// The width of the list's border on the left: its outer width less its
/// client area and scroll bar (if `scrolls`), halved.
pub fn border(list: usize, outer: i32, scrolls: bool) -> i32 {
    let (inner, _) = crate::app::client_size(list);
    let bar = if scrolls { SCROLL } else { 0 };
    ((outer - inner - bar) / 2).max(0)
}

/// Draws a row's cells in `r` (the item's rectangle in the list), lined
/// up with the headings: `border` the list's left border, `indent` room
/// left before the first cell's text (for an icon). The caller has
/// selected the font.
pub fn cells(d: Dc, r: [i32; 4], cols: &[Column], edges: &[(i32, i32)], border: i32, texts: &[&str], colour: u32, indent: i32) {
    for (i, &(x0, x1)) in edges.iter().enumerate() {
        let left = r[0] + x0 - border + PAD + if i == 0 { indent } else { 0 };
        let cr = [left, r[1], r[0] + x1 - border - PAD, r[3]];
        if let Some(t) = texts.get(i) {
            d.text(t, cr, colour, if cols[i].right { DT_RIGHT } else { DT_LEFT });
        }
    }
}

/// Makes list box `list` hold `n` items (without strings).
pub fn set_count(list: usize, n: usize) {
    // SAFETY: plain messages to the caller's list box.
    unsafe {
        let mut have = SendMessageW(list, LB_GETCOUNT, 0, 0).max(0) as usize;
        while have < n {
            SendMessageW(list, LB_ADDSTRING, 0, 0);
            have += 1;
        }
        while have > n {
            have -= 1;
            SendMessageW(list, LB_DELETESTRING, have, 0);
        }
    }
}
