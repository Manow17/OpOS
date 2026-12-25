//! Task Manager's layout, in client coordinates, for any client size.
//!
//! The compositor's test scene includes this file too (`#[path]`): it
//! blanks in its screenshots what changes from run to run (the graphs,
//! and the list's numbers), and it finds the rows it clicks.

/// The client area's size when the window opens.
pub const CLIENT: (i32, i32) = (740, 520);
/// The smallest client area.
pub const MIN_CLIENT: (i32, i32) = (590, 380);
pub const MARGIN: i32 = 12;
/// The row of tabs at the top (the processes, then the GPUs), and a tab's
/// width.
pub const TABS_HEIGHT: i32 = 34;
pub const TAB: i32 = 96;
/// On a GPU's page: its name and what kind it is.
pub const GPU_TITLE: i32 = 44;
/// The graphs' height (their title line and the plot below it).
pub const GRAPH_HEIGHT: i32 = 110;
/// The title line of a graph.
pub const GRAPH_TITLE: i32 = 22;
/// The list's column headings.
pub const HEADER_HEIGHT: i32 = 26;
/// A row of the list.
pub const ROW: i32 = 22;
/// The mark of the program in Game Mode, in its row after the name.
pub const MARK: (i32, i32) = (44, 16);
/// Room between a cell's edges and its text (the list view's).
const PAD: i32 = 6;
/// The bottom line: the status and the End task button.
pub const BOTTOM: i32 = 44;
pub const BUTTON: (i32, i32) = (104, 28);
/// The vertical scroll bar's width (SM_CXVSCROLL).
pub const SCROLL: i32 = 17;

/// The columns: heading, width (the name takes what is left), whether
/// numbers (right-aligned).
pub const COLUMNS: [(&str, i32, bool); 7] =
    [("Name", 0, false), ("PID", 60, true), ("CPU", 60, true), ("Memory", 96, true), ("GPU", 60, true), ("GPU memory", 106, true), ("Threads", 72, true)];
pub const NAME: usize = 0;
pub const PID: usize = 1;
pub const CPU: usize = 2;
pub const MEMORY: usize = 3;
pub const GPU: usize = 4;
pub const GPU_MEMORY: usize = 5;
pub const THREADS: usize = 6;

/// Where everything is for a client area `w` by `h`.
pub struct Layout {
    pub cpu_graph: [i32; 4],
    pub memory_graph: [i32; 4],
    /// The headings (client coordinates; the list's columns line up with
    /// them).
    pub header: [i32; 4],
    /// The list control (its border included).
    pub list: [i32; 4],
    pub status: [i32; 4],
    pub end_task: [i32; 4],
    /// A GPU's page: its name, and its graphs: graphics, compute, copies,
    /// memory. (One without engines has the memory's alone, over all four.)
    pub gpu_title: [i32; 4],
    pub gpu_graphs: [[i32; 4]; 4],
}

impl Layout {
    pub fn of(w: i32, h: i32) -> Layout {
        let (w, h) = (w.max(MIN_CLIENT.0), h.max(MIN_CLIENT.1));
        let half = (w - 3 * MARGIN) / 2;
        let gy = TABS_HEIGHT + MARGIN;
        let cpu_graph = [MARGIN, gy, MARGIN + half, gy + GRAPH_HEIGHT];
        let memory_graph = [2 * MARGIN + half, gy, w - MARGIN, gy + GRAPH_HEIGHT];
        let hy = gy + GRAPH_HEIGHT + MARGIN;
        let header = [MARGIN, hy, w - MARGIN, hy + HEADER_HEIGHT];
        let list = [MARGIN, header[3], w - MARGIN, h - BOTTOM];
        let by = h - BOTTOM + (BOTTOM - BUTTON.1) / 2;
        let end_task = [w - MARGIN - BUTTON.0, by, w - MARGIN, by + BUTTON.1];
        let status = [MARGIN, by, end_task[0] - MARGIN, by + BUTTON.1];
        let gpu_title = [MARGIN + 2, gy, w - MARGIN, gy + GPU_TITLE];
        let (top, bottom) = (gpu_title[3] + MARGIN, h - BOTTOM);
        let tall = (bottom - top - MARGIN) / 2;
        let gpu_graphs = core::array::from_fn(|i| {
            let (x, y) = (MARGIN + (i as i32 % 2) * (half + MARGIN), top + (i as i32 / 2) * (tall + MARGIN));
            [x, y, x + half, y + tall]
        });
        Layout { cpu_graph, memory_graph, header, list, status, end_task, gpu_title, gpu_graphs }
    }

    /// The tab of page `i`.
    pub fn tab(i: usize) -> [i32; 4] {
        let x = MARGIN + i as i32 * TAB;
        [x, 0, x + TAB, TABS_HEIGHT]
    }

    /// The columns' left and right edges, relative to the list's (and the
    /// headings') left edge, for a list `width` wide (a scroll bar's room
    /// kept on the right).
    pub fn columns(width: i32) -> [(i32, i32); COLUMNS.len()] {
        let fixed: i32 = COLUMNS.iter().map(|c| c.1).sum();
        let inner = width - 2 - SCROLL;
        let mut out = [(0, 0); COLUMNS.len()];
        let mut x = 1;
        for (i, c) in COLUMNS.iter().enumerate() {
            let cw = if i == NAME { (inner - fixed).max(80) } else { c.1 };
            out[i] = (x, x + cw);
            x += cw;
        }
        out
    }

    /// The mark in row `row` whose name column goes from `x0` to `x1`: after
    /// the name, `name` wide, or at the column's end, where it cuts the name.
    pub fn mark(row: [i32; 4], (x0, x1): (i32, i32), name: i32) -> [i32; 4] {
        let x = (x0 + PAD + name + 8).min(x1 - PAD - MARK.0);
        let y = (row[1] + row[3] - MARK.1) / 2;
        [x, y, x + MARK.0, y + MARK.1]
    }
}
