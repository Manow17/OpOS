//! Window frames: their widths and the caption buttons' places.
//!
//! user32 answers GetSystemMetrics, AdjustWindowRectEx, WM_NCCALCSIZE and
//! WM_NCHITTEST with these, and the compositor draws the frames with
//! them, so what is drawn and what is hit-tested agree. The sizes are
//! Windows 11's at 96 DPI (measured, not taken from code): a sizing frame
//! is 7 pixels, 8 with a border or dialog frame, and every window with a
//! caption has one (the part outside the 1-pixel border being the
//! invisible sizing area), except in programs made before Windows Vista
//! (a subsystem version below 6.0 in their header, as MinGW writes),
//! whose captions bring no sizing frame.

pub const WS_MAXIMIZE: u32 = 0x0100_0000;
pub const WS_MINIMIZE: u32 = 0x2000_0000;
pub const WS_CAPTION: u32 = 0x00C0_0000;
pub const WS_BORDER: u32 = 0x0080_0000;
pub const WS_DLGFRAME: u32 = 0x0040_0000;
pub const WS_VSCROLL: u32 = 0x0020_0000;
pub const WS_HSCROLL: u32 = 0x0010_0000;
pub const WS_SYSMENU: u32 = 0x0008_0000;
pub const WS_THICKFRAME: u32 = 0x0004_0000;
pub const WS_MINIMIZEBOX: u32 = 0x0002_0000;
pub const WS_MAXIMIZEBOX: u32 = 0x0001_0000;
pub const WS_EX_DLGMODALFRAME: u32 = 0x1;
pub const WS_EX_CLIENTEDGE: u32 = 0x200;
pub const WS_EX_STATICEDGE: u32 = 0x2_0000;
pub const WS_EX_TOOLWINDOW: u32 = 0x80;

pub const CX_SIZEFRAME: i32 = 4;
pub const CX_PADDEDBORDER: i32 = 4;
pub const CX_DLGFRAME: i32 = 3;
pub const CX_BORDER: i32 = 1;
pub const CX_EDGE: i32 = 2;
/// The caption bar with the line under it (SM_CYCAPTION).
pub const CY_CAPTION: i32 = 23;
/// A caption button (SM_CXSIZE, SM_CYSIZE; NONCLIENTMETRICS's
/// iCaptionWidth and iCaptionHeight).
pub const CX_SIZE: i32 = 36;
pub const CY_SIZE: i32 = 22;

/// Whether a window with this style has a sizing frame.
pub const fn sizing(style: u32, legacy: bool) -> bool {
    style & WS_THICKFRAME != 0 || (style & WS_CAPTION == WS_CAPTION && !legacy)
}

/// The frame around the client area of a window with these styles: (sides
/// and bottom, top). A dialog frame alone is 3, a border 1; a static edge
/// is 1 when there is no other frame and takes one pixel off a sizing
/// frame; a client edge adds 2; a caption adds its height at the top.
pub const fn size(style: u32, ex: u32, legacy: bool) -> (i32, i32) {
    let caption = style & WS_CAPTION == WS_CAPTION;
    let sizing = sizing(style, legacy);
    let modal = ex & WS_EX_DLGMODALFRAME != 0;
    let mut b = if ex & WS_EX_STATICEDGE != 0 && !modal {
        CX_BORDER
    } else if modal || sizing || style & WS_DLGFRAME != 0 {
        CX_EDGE
    } else {
        0
    };
    if sizing {
        b += CX_SIZEFRAME + CX_PADDEDBORDER - CX_DLGFRAME;
    }
    if style & (WS_BORDER | WS_DLGFRAME) != 0 || modal {
        b += CX_BORDER;
    }
    if ex & WS_EX_CLIENTEDGE != 0 {
        b += CX_EDGE;
    }
    (b, b + if caption { CY_CAPTION } else { 0 })
}

/// How much of the frame's outside is the invisible sizing area (OpOS's
/// theme, as Windows 11: a sizing frame shows a 1-pixel border; the rest
/// of it is invisible and only sizes). Not along the top, where the
/// caption reaches the window's edge.
pub const fn invisible(style: u32, ex: u32, legacy: bool) -> i32 {
    if !sizing(style, legacy) {
        return 0;
    }
    let (b, _) = size(style, ex, legacy);
    let inner = if ex & WS_EX_CLIENTEDGE != 0 { CX_EDGE } else { 0 };
    let v = b - inner - 1;
    if v < 0 { 0 } else { v }
}

/// The caption buttons of a window (rectangles in the window rectangle's
/// coordinates, `[left, top, right, bottom)`; None where there is none),
/// as DefWindowProc's hit test finds them (Windows 11's, measured): on
/// rows `[b, b + 22)` below the frame's top, the close button 35 wide at
/// the frame's inner edge, maximize and minimize 33 wide (both are there
/// when either box style is), 2 pixels apart, and the system menu 19 wide
/// on the left. Windows with WS_SYSMENU have them.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Buttons {
    pub sysmenu: Option<[i32; 4]>,
    pub minimize: Option<[i32; 4]>,
    pub maximize: Option<[i32; 4]>,
    pub close: Option<[i32; 4]>,
}

/// The buttons of a `w` pixels wide window with these styles.
pub const fn buttons(w: i32, style: u32, ex: u32, legacy: bool) -> Buttons {
    let mut out = Buttons { sysmenu: None, minimize: None, maximize: None, close: None };
    if style & WS_CAPTION != WS_CAPTION || style & WS_SYSMENU == 0 {
        return out;
    }
    let (b, _) = size(style, ex, legacy);
    let (t, bt) = (b, b + CY_SIZE);
    out.sysmenu = Some([b, t, b + 19, bt]);
    out.close = Some([w - b - 35, t, w - b, bt]);
    if style & (WS_MINIMIZEBOX | WS_MAXIMIZEBOX) != 0 {
        out.maximize = Some([w - b - 68, t, w - b - 35, bt]);
        out.minimize = Some([w - b - 103, t, w - b - 70, bt]);
    }
    out
}
