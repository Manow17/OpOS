//! The App Store's layout, in client coordinates, for any client size.
//!
//! The compositor's test scene includes this file too (`#[path]`): it
//! clicks the buttons where this puts them.

/// The client area's size when the window opens.
pub const CLIENT: (i32, i32) = (640, 460);
/// The smallest client area.
pub const MIN_CLIENT: (i32, i32) = (520, 380);
pub const MARGIN: i32 = 12;
/// The title line, with the search box at its right.
pub const TOP: i32 = 44;
pub const SEARCH_WIDTH: i32 = 220;
pub const SEARCH_HEIGHT: i32 = 24;
/// The list's column headings.
pub const HEADER_HEIGHT: i32 = 26;
/// A row of the list.
pub const ROW: i32 = 24;
/// The chosen app's details under the list.
pub const DETAILS: i32 = 58;
/// The buttons' row.
pub const BUTTONS: i32 = 44;
pub const BUTTON: (i32, i32) = (96, 28);
/// The bottom line: the progress bar and what the store says.
pub const BOTTOM: i32 = 40;
/// The progress bar's width.
pub const PROGRESS: i32 = 160;
/// The vertical scroll bar's width (SM_CXVSCROLL).
pub const SCROLL: i32 = 17;

/// The columns: heading, width (the name takes what is left).
pub const COLUMNS: [(&str, i32); 4] = [("Name", 0), ("Version", 84), ("Status", 132), ("Publisher", 128)];

/// The buttons, left to right.
pub const INSTALL: usize = 0;
pub const UPDATE: usize = 1;
pub const REMOVE: usize = 2;
pub const REFRESH: usize = 3;
pub const BUTTON_TEXT: [&str; 4] = ["Install", "Update", "Remove", "Refresh"];

/// Where everything is for a client area `w` by `h`.
pub struct Layout {
    /// The title's line.
    pub title: [i32; 4],
    pub search: [i32; 4],
    pub header: [i32; 4],
    /// The list control (its border included).
    pub list: [i32; 4],
    pub details: [i32; 4],
    pub buttons: [[i32; 4]; 4],
    pub progress: [i32; 4],
    pub status: [i32; 4],
}

impl Layout {
    pub fn of(w: i32, h: i32) -> Layout {
        let (w, h) = (w.max(MIN_CLIENT.0), h.max(MIN_CLIENT.1));
        let title = [MARGIN, 0, w - MARGIN - SEARCH_WIDTH - MARGIN, TOP];
        let sy = (TOP - SEARCH_HEIGHT) / 2;
        let search = [w - MARGIN - SEARCH_WIDTH, sy, w - MARGIN, sy + SEARCH_HEIGHT];
        let header = [MARGIN, TOP, w - MARGIN, TOP + HEADER_HEIGHT];
        let bottom = h - BOTTOM;
        let buttons_y = bottom - BUTTONS;
        let details = [MARGIN, buttons_y - DETAILS, w - MARGIN, buttons_y];
        let list = [MARGIN, header[3], w - MARGIN, details[1] - 4];
        let by = buttons_y + (BUTTONS - BUTTON.1) / 2;
        let mut buttons = [[0; 4]; 4];
        for (i, b) in buttons.iter_mut().enumerate() {
            let x = MARGIN + i as i32 * (BUTTON.0 + 8);
            *b = [x, by, x + BUTTON.0, by + BUTTON.1];
        }
        // Refresh at the right.
        buttons[REFRESH] = [w - MARGIN - BUTTON.0, by, w - MARGIN, by + BUTTON.1];
        let py = bottom + (BOTTOM - 14) / 2;
        let progress = [MARGIN, py, MARGIN + PROGRESS, py + 14];
        let status = [progress[2] + MARGIN, bottom, w - MARGIN, h];
        Layout { title, search, header, list, details, buttons, progress, status }
    }

    /// The columns' left and right edges, relative to the list's (and the
    /// headings') left edge, for a list `width` wide.
    pub fn columns(width: i32) -> [(i32, i32); 4] {
        let fixed: i32 = COLUMNS.iter().map(|c| c.1).sum();
        let inner = width - 2 - SCROLL;
        let mut out = [(0, 0); 4];
        let mut x = 1;
        for (i, c) in COLUMNS.iter().enumerate() {
            let cw = if c.1 == 0 { (inner - fixed).max(80) } else { c.1 };
            out[i] = (x, x + cw);
            x += cw;
        }
        out
    }
}
