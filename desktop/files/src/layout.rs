//! The File Manager's layout, in client coordinates, for any client size.
//!
//! The compositor's test scene includes this file too (`#[path]`): it
//! blanks the dates in its screenshots (they are when the test ran) and
//! finds the rows it clicks.

/// The client area when the window opens.
pub const CLIENT: (i32, i32) = (760, 460);
/// The smallest client area.
pub const MIN_CLIENT: (i32, i32) = (480, 300);
pub const MARGIN: i32 = 10;
/// The row of Back, Up and the address box.
pub const TOOL_HEIGHT: i32 = 28;
pub const BUTTON_WIDTH: i32 = 64;
/// The headings.
pub const HEADER_HEIGHT: i32 = 26;
/// A row of the list.
pub const ROW: i32 = 22;
/// The status line.
pub const STATUS_HEIGHT: i32 = 28;
/// The vertical scroll bar's width (SM_CXVSCROLL).
pub const SCROLL: i32 = 17;
/// Room before a name for its icon.
pub const ICON_ROOM: i32 = 22;

/// The columns: heading, width (the name takes what is left), whether
/// numbers (right-aligned).
pub const COLUMNS: [(&str, i32, bool); 4] = [("Name", 0, false), ("Size", 92, true), ("Type", 150, false), ("Date modified", 136, false)];
pub const NAME: usize = 0;
#[allow(dead_code)] // the compositor's test scene uses it
pub const MODIFIED: usize = 3;

/// Where everything is for a client area `w` by `h`.
pub struct Layout {
    pub back: [i32; 4],
    pub up: [i32; 4],
    pub address: [i32; 4],
    /// The headings (the list's columns line up with them).
    pub header: [i32; 4],
    /// The list control (its border included).
    pub list: [i32; 4],
    pub status: [i32; 4],
}

impl Layout {
    pub fn of(w: i32, h: i32) -> Layout {
        let (w, h) = (w.max(MIN_CLIENT.0), h.max(MIN_CLIENT.1));
        let y = MARGIN;
        let back = [MARGIN, y, MARGIN + BUTTON_WIDTH, y + TOOL_HEIGHT];
        let up = [back[2] + 6, y, back[2] + 6 + BUTTON_WIDTH, y + TOOL_HEIGHT];
        let address = [up[2] + 10, y + 1, w - MARGIN, y + TOOL_HEIGHT - 1];
        let hy = y + TOOL_HEIGHT + 8;
        let header = [MARGIN, hy, w - MARGIN, hy + HEADER_HEIGHT];
        let list = [MARGIN, header[3], w - MARGIN, h - STATUS_HEIGHT];
        let status = [MARGIN + 2, h - STATUS_HEIGHT, w - MARGIN, h];
        Layout { back, up, address, header, list, status }
    }

    /// The columns' left and right edges, relative to the list's (and the
    /// headings') left edge, for a list `width` wide (a scroll bar's room
    /// kept on the right); as `opos_winapp::listview::edges`.
    pub fn columns(width: i32) -> [(i32, i32); 4] {
        let fixed: i32 = COLUMNS.iter().map(|c| c.1).sum();
        let inner = width - 2 - SCROLL;
        let mut out = [(0, 0); 4];
        let mut x = 1;
        for (i, c) in COLUMNS.iter().enumerate() {
            let cw = if i == NAME { (inner - fixed).max(80) } else { c.1 };
            out[i] = (x, x + cw);
            x += cw;
        }
        out
    }
}
