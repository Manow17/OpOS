//! viewer.exe: the Image Viewer.
//!
//! `viewer [FILE]` shows a BMP, PNG or JPEG file, decoded by OpOS's own
//! decoders (`opos-image`), on a dark background (a light one in the
//! light mode: `AppsUseLightTheme`, read again on WM_SETTINGCHANGE);
//! transparent parts show a checkerboard.
//!
//! * **Zoom.** Fit to window (F, the default for each image) shows an
//!   image that fits at 100 % and shrinks a larger one to fit, never
//!   enlarging; Actual size (1) shows it pixel for pixel, with scroll
//!   bars when it is larger than the window, panned also by dragging it or
//!   with the wheel. Shrinking averages areas (`opos_applib::scale`: the
//!   quality is described there).
//! * **Next and previous** (Right or Left, Page Down or Page Up, Space or
//!   Backspace) step through the images of the file's folder in the File
//!   Manager's order (names in natural order), wrapping round at the ends;
//!   the folder is read again at each step.
//! * **Open** (File > Open, Ctrl+O): comdlg32's Open dialog, in the
//!   shown file's folder, offering all the pictures it shows, BMP, PNG,
//!   JPEG or all files.
//! * **Errors.** A file that cannot be read or decoded is named in a
//!   message box with the decoder's reason ("damaged file: ...", "the file
//!   is cut short"); the window says so in place of the image, and the
//!   other images can still be stepped to.
//! * The bar at the bottom gives the image's size, format, file size and
//!   zoom, and where it is among the folder's images; the caption its
//!   name.
//!
//! Logged for the desktop's tests: "viewer: showing NAME WxH (I of N)",
//! "viewer: cannot open NAME: REASON", "viewer: Open chose PATH" (or
//! "viewer: Open cancelled").

#![no_std]
#![no_main]

extern crate alloc;

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use opos_applib::{assoc, listing, paths, scale};
use opos_dllmem as _;
use opos_dllrt as _;
use opos_gfx::Rect;
use opos_winabi::theme as t;
use opos_winapp::app::{self, State};
use opos_winapp::canvas::{Canvas, opaque};
use opos_winapp::gdi::{self, Dc, Offscreen};
use opos_winapp::say;
use opos_winapp::sys::*;

/// The personality routine that the prebuilt `compiler_builtins` names in
/// the unwind data of its 128-bit division (it was built for unwinding).
/// The Image Viewer is built with panic=abort, so nothing ever unwinds and
/// this is never called (as in the compositor).
#[unsafe(no_mangle)]
pub extern "C" fn __CxxFrameHandler3() -> i32 {
    1 // ExceptionContinueSearch
}

const CLASS: &str = "OpOS Image Viewer";
const VIEW_CLASS: &str = "OpOS Image View";
const NAME: &str = "Image Viewer";
/// The client area when the window opens.
const CLIENT: (i32, i32) = (800, 500);
const MIN_CLIENT: (i32, i32) = (320, 240);
/// The bar at the bottom.
const BAR: i32 = 30;
/// The largest file read.
const MAX_FILE: u64 = 256 << 20;
/// How far a scroll bar's arrow and the wheel move.
const LINE: i32 = 32;
const ID_OPEN: u16 = 1;
const ID_NEXT: u16 = 10;
const ID_PREV: u16 = 11;
const ID_FIT: u16 = 20;
const ID_ACTUAL: u16 = 21;
const ID_CLOSE: u16 = 30;

// Colours (0xRRGGBB).
const CHECK: u32 = 8;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Zoom {
    Fit,
    Actual,
}

/// The image shown.
struct Shown {
    width: u32,
    height: u32,
    /// Premultiplied.
    pixels: Vec<u32>,
    alpha: bool,
    format: &'static str,
    bytes: u64,
}

struct Viewer {
    main: usize,
    view: usize,
    /// The file shown (or that could not be).
    path: Option<String>,
    /// Its position among the folder's images, and how many there are.
    place: (usize, usize),
    image: Option<Shown>,
    /// Why the file is not shown.
    error: Option<String>,
    zoom: Zoom,
    /// The image's pixel at the view's top-left corner (Actual size).
    scroll: (i32, i32),
    /// The image shrunk to fit: its size and pixels.
    fitted: Option<(u32, u32, Vec<u32>)>,
    canvas: Option<Canvas>,
    /// A drag that pans: where the mouse and the scroll were.
    drag: Option<(i32, i32, i32, i32)>,
    /// A message box to show once the handler is done.
    pending: Option<String>,
    /// The Open dialog to show once the handler is done.
    ask_open: bool,
    big: usize,
    /// The colours of the apps' mode (light or dark).
    colors: &'static t::Palette,
}

static STATE: State<Viewer> = State::new();

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    exit(run())
}

fn register(name: &str, proc_: WndProc, background: usize) -> bool {
    let n = wide(name);
    // SAFETY: a WNDCLASSW whose name lives through the call.
    unsafe {
        let c = WndClass {
            style: 0,
            wndproc: proc_,
            cls_extra: 0,
            wnd_extra: 0,
            instance: GetModuleHandleW(0),
            icon: 0,
            cursor: LoadCursorW(0, IDC_ARROW),
            background,
            menu_name: 0,
            class_name: n.as_ptr(),
        };
        RegisterClassW(&c) != 0
    }
}

fn run() -> u32 {
    if !register(CLASS, wndproc, 0) || !register(VIEW_CLASS, view_proc, 0) {
        say!("viewer: cannot register its window classes");
        return 1;
    }
    let menu = app::menu_bar(&[
        ("&File", &[("&Open...\tCtrl+O", ID_OPEN as usize), ("", 0), ("&Next image\tRight", ID_NEXT as usize), ("&Previous image\tLeft", ID_PREV as usize), ("", 0), ("&Close\tAlt+F4", ID_CLOSE as usize)]),
        ("&View", &[("&Fit to window\tF", ID_FIT as usize), ("&Actual size\t1", ID_ACTUAL as usize)]),
    ]);
    let main = app::create_main(CLASS, NAME, WS_OVERLAPPEDWINDOW, CLIENT.0, CLIENT.1 + menu_height());
    if main == 0 {
        say!("viewer: cannot create its window");
        return 1;
    }
    // SAFETY: plain calls.
    unsafe { SetMenu(main, menu) };
    let (w, h) = app::client_size(main);
    let class = wide(VIEW_CLASS);
    // SAFETY: a terminated class name; a child of our window.
    let view = unsafe { CreateWindowExW(0, class.as_ptr(), core::ptr::null(), WS_CHILD | WS_VISIBLE | WS_HSCROLL | WS_VSCROLL, 0, 0, w, (h - BAR).max(1), main, 1, GetModuleHandleW(0), 0) };
    if view == 0 {
        say!("viewer: cannot create its view");
        return 1;
    }
    STATE.set(Viewer {
        main,
        view,
        path: None,
        place: (0, 0),
        image: None,
        error: None,
        zoom: Zoom::Fit,
        scroll: (0, 0),
        fitted: None,
        canvas: None,
        drag: None,
        pending: None,
        ask_open: false,
        big: gdi::font(17, 400),
        colors: opos_winabi::user::apps_palette(desktop_settings()),
    });
    if let Some(p) = paths::first_argument(&arguments()) {
        let full = paths::normalize(&p, None).unwrap_or(p);
        STATE.with(|v| v.open(&full));
    }
    STATE.with(|v| {
        v.layout();
        v.update_menu();
    });
    // SAFETY: plain calls.
    unsafe {
        ShowWindow(main, SW_SHOW);
        UpdateWindow(main);
        SetFocus(view);
    }
    show_pending();
    let accel = app::accelerators(&[
        (FCONTROL, b'O' as u16, ID_OPEN),
        (0, VK_RIGHT as u16, ID_NEXT),
        (0, VK_NEXT as u16, ID_NEXT),
        (0, VK_SPACE as u16, ID_NEXT),
        (0, VK_LEFT as u16, ID_PREV),
        (0, VK_PRIOR as u16, ID_PREV),
        (0, VK_BACK as u16, ID_PREV),
        (0, b'F' as u16, ID_FIT),
        (FCONTROL, b'0' as u16, ID_FIT),
        (0, b'1' as u16, ID_ACTUAL),
        (FCONTROL, b'1' as u16, ID_ACTUAL),
    ]);
    app::run_loop_accel(main, accel, |_| false)
}

/// The height the menu bar adds (one row).
fn menu_height() -> i32 {
    // SAFETY: a plain call (SM_CYMENU).
    unsafe { GetSystemMetrics(15) }
}

/// The file types the Open dialog offers.
const OPEN_TYPES: &[(&str, &str)] = &[
    ("Pictures (*.bmp;*.png;*.jpg;*.jpeg)", "*.bmp;*.dib;*.png;*.jpg;*.jpeg;*.jpe;*.jfif"),
    ("BMP (*.bmp)", "*.bmp;*.dib"),
    ("PNG (*.png)", "*.png"),
    ("JPEG (*.jpg;*.jpeg)", "*.jpg;*.jpeg;*.jpe;*.jfif"),
    ("All files (*.*)", "*.*"),
];

/// Shows the message box or the Open dialog a handler left, outside the
/// state (both are modal: the window keeps painting under them).
fn show_pending() {
    if let Some(Some((owner, text))) = STATE.with(|v| v.pending.take().map(|t| (v.main, t))) {
        message_box(owner, &text, NAME, MB_OK | MB_ICONERROR);
    }
    let Some(Some((owner, folder))) = STATE.with(|v| core::mem::take(&mut v.ask_open).then(|| (v.main, v.path.as_deref().and_then(paths::parent)))) else {
        return;
    };
    match opos_winapp::comdlg::open_file(owner, OPEN_TYPES, folder.as_deref()) {
        Some(path) => {
            say!("viewer: Open chose {path}");
            STATE.with(|v| {
                v.open(&path);
                v.update_menu();
            });
            // (A file that cannot be shown leaves a message box.)
            show_pending();
        }
        None => say!("viewer: Open cancelled"),
    }
}

/// Reads and decodes `path`.
fn load(path: &str) -> Result<Shown, String> {
    let data = opos_winapp::fs::read(path, MAX_FILE).map_err(|e| match e {
        8 => String::from("the file is too large"),
        e => opos_winapp::fs::error_text(e),
    })?;
    let format = match opos_image::format(&data) {
        Some(opos_image::Format::Bmp) => "BMP",
        Some(opos_image::Format::Png) => "PNG",
        Some(opos_image::Format::Jpeg) => "JPEG",
        None => "",
    };
    let img = opos_image::decode(&data).map_err(|e| format!("{e}"))?;
    let alpha = img.alpha;
    let g = img.into_gfx();
    Ok(Shown { width: g.width, height: g.height, pixels: g.pixels, alpha, format, bytes: data.len() as u64 })
}

/// The images of folder `dir`, in the File Manager's order.
fn images_in(dir: &str) -> Vec<String> {
    let mut v: Vec<String> = opos_winapp::fs::list(dir).unwrap_or_default().into_iter().filter(|f| !f.dir && assoc::is_image(&f.name)).map(|f| f.name).collect();
    v.sort_by(|a, b| listing::natural_cmp(a, b));
    v
}

impl Viewer {
    /// Shows `path` (Fit to window); a failure leaves a message box to
    /// show.
    fn open(&mut self, path: &str) {
        let name = String::from(paths::file_name(path));
        self.path = Some(String::from(path));
        self.zoom = Zoom::Fit;
        self.scroll = (0, 0);
        self.fitted = None;
        self.drag = None;
        let folder = paths::parent(path);
        let list = folder.as_deref().map(images_in).unwrap_or_default();
        self.place = match list.iter().position(|n| n.eq_ignore_ascii_case(&name)) {
            Some(i) => (i, list.len()),
            None => (list.len(), list.len() + 1),
        };
        match load(path) {
            Ok(s) => {
                say!("viewer: showing {name} {}x{} ({} of {})", s.width, s.height, self.place.0 + 1, self.place.1);
                self.image = Some(s);
                self.error = None;
            }
            Err(why) => {
                say!("viewer: cannot open {name}: {why}");
                self.image = None;
                self.pending = Some(format!("Image Viewer cannot open {name}.\n\n{}", capital(&why)));
                self.error = Some(why);
            }
        }
        app::set_text(self.main, &format!("{name} - {NAME}"));
        self.layout();
    }

    /// The next (`step` 1) or previous (-1) image of the folder.
    fn step(&mut self, step: isize) {
        let Some(path) = self.path.clone() else { return };
        let Some(folder) = paths::parent(&path) else { return };
        let list = images_in(&folder);
        if list.is_empty() {
            return;
        }
        let name = paths::file_name(&path);
        let i = match list.iter().position(|n| n.eq_ignore_ascii_case(name)) {
            Some(i) => (i as isize + step).rem_euclid(list.len() as isize) as usize,
            // Gone: where it would be in the order.
            None => {
                let after = list.iter().position(|n| listing::natural_cmp(n, name).is_gt()).unwrap_or(list.len());
                if step > 0 { after % list.len() } else { (after + list.len() - 1) % list.len() }
            }
        };
        self.open(&paths::join(&folder, &list[i]));
    }

    /// The view's size without scroll bars (its window's).
    fn view_size(&self) -> (i32, i32) {
        let (w, h) = app::client_size(self.main);
        (w.max(1), (h - BAR).max(1))
    }

    /// What of the view the image is drawn in, given scroll bars where it
    /// needs them: (width, height, horizontal bar, vertical bar).
    fn room(&self) -> (i32, i32, bool, bool) {
        let (w, h) = self.view_size();
        let Some(img) = &self.image else { return (w, h, false, false) };
        if self.zoom == Zoom::Fit {
            return (w, h, false, false);
        }
        let (iw, ih) = (img.width as i32, img.height as i32);
        let bar = LIST_SCROLL;
        let vert = ih > h || (iw > w && ih > h - bar);
        let horz = iw > w - if vert { bar } else { 0 };
        let vert = vert || (horz && ih > h - bar);
        (w - if vert { bar } else { 0 }, h - if horz { bar } else { 0 }, horz, vert)
    }

    /// Places the view, sets its scroll bars, draws it again.
    fn layout(&mut self) {
        let (w, h) = app::client_size(self.main);
        app::place(self.view, [0, 0, w, (h - BAR).max(1)]);
        let (cw, ch, _, _) = self.room();
        let (iw, ih) = self.image.as_ref().map_or((0, 0), |i| (i.width as i32, i.height as i32));
        let actual = self.zoom == Zoom::Actual && self.image.is_some();
        self.scroll.0 = self.scroll.0.clamp(0, (iw - cw).max(0));
        self.scroll.1 = self.scroll.1.clamp(0, (ih - ch).max(0));
        for (bar, max, page, pos) in [(SB_HORZ, iw - 1, cw, self.scroll.0), (SB_VERT, ih - 1, ch, self.scroll.1)] {
            let si = ScrollInfo {
                size: size_of::<ScrollInfo>() as u32,
                mask: SIF_RANGE | SIF_PAGE | SIF_POS,
                min: 0,
                max: if actual { max.max(0) } else { 0 },
                page: if actual { page.max(0) as u32 } else { 1 },
                pos: if actual { pos } else { 0 },
                track: 0,
            };
            // SAFETY: a SCROLLINFO.
            unsafe { SetScrollInfo(self.view, bar, &si, 1) };
        }
        self.compose();
        // SAFETY: plain calls.
        unsafe {
            InvalidateRect(self.main, core::ptr::null(), 0);
        }
    }

    /// Draws the view into its canvas.
    fn compose(&mut self) {
        let (cw, ch) = app::client_size(self.view);
        let (cw, ch) = (cw.max(1), ch.max(1));
        if self.canvas.as_ref().is_none_or(|c| (c.width(), c.height()) != (cw as u32, ch as u32)) {
            self.canvas = None;
            self.canvas = Canvas::new(cw as u32, ch as u32);
        }
        let Some(mut canvas) = self.canvas.take() else { return };
        let p = self.colors;
        canvas.img.fill_rect(Rect::new(0, 0, cw, ch), opaque(p.surface & 0xFF_FFFF));
        let mut message: Option<(String, String)> = None;
        if let Some(img) = &self.image {
            let (dw, dh, pixels): (u32, u32, &[u32]) = match self.zoom {
                Zoom::Actual => (img.width, img.height, &img.pixels),
                Zoom::Fit => {
                    let (dw, dh) = scale::fit(img.width, img.height, cw as u32, ch as u32);
                    if (dw, dh) == (img.width, img.height) {
                        (dw, dh, &img.pixels)
                    } else {
                        if self.fitted.as_ref().is_none_or(|f| (f.0, f.1) != (dw, dh)) {
                            self.fitted = Some((dw, dh, scale::shrink(&img.pixels, img.width, img.height, dw, dh)));
                        }
                        let f = self.fitted.as_ref().map_or(&[][..], |f| &f.2[..]);
                        (dw, dh, f)
                    }
                }
            };
            let place = |d: u32, c: i32, s: i32| if (d as i32) <= c { (c - d as i32) / 2 } else { -s };
            let (x, y) = (place(dw, cw, self.scroll.0), place(dh, ch, self.scroll.1));
            if img.alpha {
                scale::checker(&mut canvas.img.pixels, cw as u32, ch as u32, [x, y, x + dw as i32, y + dh as i32], CHECK, p.check_light, p.check_dark);
            }
            scale::draw_over(&mut canvas.img.pixels, cw as u32, ch as u32, pixels, dw, dh, x, y);
        } else if let Some(why) = &self.error {
            let name = self.path.as_deref().map_or("", paths::file_name);
            message = Some((format!("{name} cannot be shown"), capital(why)));
        } else {
            message = Some((String::from("No image"), String::from("Open an image from the File Manager.")));
        }
        canvas.upload();
        if let Some((line1, line2)) = message {
            let d = canvas.dc();
            let old = d.font(self.big);
            let mid = ch / 2;
            d.text(&line1, [0, mid - 28, cw, mid], p.surface_text & 0xFF_FFFF, DT_CENTER);
            d.font(gdi::gui_font());
            d.text(&line2, [0, mid + 2, cw, mid + 24], p.surface_text_dim & 0xFF_FFFF, DT_CENTER);
            d.font(old);
        }
        self.canvas = Some(canvas);
        // SAFETY: a plain call.
        unsafe { InvalidateRect(self.view, core::ptr::null(), 0) };
    }

    /// The bar at the bottom of the main window.
    fn paint_bar(&self, dc: Dc) {
        let (w, h) = app::client_size(self.main);
        let r = [0, h - BAR, w, h];
        let Some(off) = Offscreen::new(dc.0, r) else { return };
        let d = off.dc;
        let local = [0, 0, w, BAR];
        let p = self.colors;
        d.fill(local, p.surface_raised & 0xFF_FFFF);
        d.hline(0, w, 0, p.surface_line & 0xFF_FFFF);
        let old = d.font(gdi::gui_font());
        let left = match &self.image {
            Some(img) => {
                let shown = match self.zoom {
                    Zoom::Actual => img.width,
                    Zoom::Fit => {
                        let (cw, ch) = self.view_size();
                        scale::fit(img.width, img.height, cw as u32, ch as u32).0
                    }
                };
                format!("{} \u{d7} {} pixels    {}    {}    {} %", img.width, img.height, img.format, listing::size_text(img.bytes), scale::percent(shown, img.width))
            }
            None if self.error.is_some() => String::from("Cannot show this file"),
            None => String::new(),
        };
        d.text(&left, [12, 0, w - 120, BAR], p.surface_text & 0xFF_FFFF, DT_LEFT);
        if self.path.is_some() {
            d.text(&format!("{} of {}", self.place.0 + 1, self.place.1), [w - 160, 0, w - 12, BAR], p.surface_text_dim & 0xFF_FFFF, DT_RIGHT);
        }
        d.font(old);
    }

    fn update_menu(&self) {
        // SAFETY: plain calls on our menu.
        unsafe {
            let menu = GetMenu(self.main);
            let id = if self.zoom == Zoom::Fit { ID_FIT } else { ID_ACTUAL };
            CheckMenuRadioItem(menu, u32::from(ID_FIT), u32::from(ID_ACTUAL), u32::from(id), MF_BYCOMMAND);
            let steps = if self.path.is_some() { MF_ENABLED } else { MF_GRAYED };
            EnableMenuItem(menu, u32::from(ID_NEXT), steps);
            EnableMenuItem(menu, u32::from(ID_PREV), steps);
        }
    }

    fn set_zoom(&mut self, z: Zoom) {
        if self.zoom != z {
            self.zoom = z;
            // Actual size starts at the middle of the image.
            if let (Zoom::Actual, Some(img)) = (z, &self.image) {
                let (w, h) = self.view_size();
                self.scroll = ((img.width as i32 - w) / 2, (img.height as i32 - h) / 2);
            }
            self.layout();
            self.update_menu();
            let name = self.path.as_deref().map_or("", paths::file_name);
            say!("viewer: {} {name}", if z == Zoom::Fit { "fit" } else { "actual size" });
        }
    }

    /// Moves the view to `to` (image pixels at its corner).
    fn scroll_to(&mut self, to: (i32, i32)) {
        let (cw, ch, _, _) = self.room();
        let (iw, ih) = self.image.as_ref().map_or((0, 0), |i| (i.width as i32, i.height as i32));
        let s = (to.0.clamp(0, (iw - cw).max(0)), to.1.clamp(0, (ih - ch).max(0)));
        if s != self.scroll {
            self.scroll = s;
            for (bar, pos) in [(SB_HORZ, s.0), (SB_VERT, s.1)] {
                let si = ScrollInfo { size: size_of::<ScrollInfo>() as u32, mask: SIF_POS, pos, ..Default::default() };
                // SAFETY: a SCROLLINFO.
                unsafe { SetScrollInfo(self.view, bar, &si, 1) };
            }
            self.compose();
        }
    }

    /// WM_HSCROLL / WM_VSCROLL of the view.
    fn scroll_bar(&mut self, bar: i32, code: u32) {
        let (cw, ch, _, _) = self.room();
        let (pos, page) = if bar == SB_HORZ { (self.scroll.0, cw) } else { (self.scroll.1, ch) };
        let to = match code {
            SB_LINEUP => pos - LINE,
            SB_LINEDOWN => pos + LINE,
            SB_PAGEUP => pos - (page - LINE).max(LINE),
            SB_PAGEDOWN => pos + (page - LINE).max(LINE),
            SB_TOP => 0,
            SB_BOTTOM => i32::MAX / 2,
            SB_THUMBTRACK | SB_THUMBPOSITION => {
                let mut si = ScrollInfo { size: size_of::<ScrollInfo>() as u32, mask: SIF_TRACKPOS, ..Default::default() };
                // SAFETY: a SCROLLINFO.
                unsafe { GetScrollInfo(self.view, bar, &mut si) };
                si.track
            }
            _ => return,
        };
        self.scroll_to(if bar == SB_HORZ { (to, self.scroll.1) } else { (self.scroll.0, to) });
    }

    fn command(&mut self, id: u16) {
        match id {
            ID_OPEN => self.ask_open = true,
            ID_NEXT => self.step(1),
            ID_PREV => self.step(-1),
            ID_FIT => self.set_zoom(Zoom::Fit),
            ID_ACTUAL => self.set_zoom(Zoom::Actual),
            ID_CLOSE => {
                // SAFETY: a plain call.
                unsafe { PostMessageW(self.main, WM_CLOSE, 0, 0) };
            }
            _ => {}
        }
        self.update_menu();
    }

    fn handle(&mut self, h: usize, m: u32, wp: usize, lp: isize) -> Option<isize> {
        match m {
            WM_PAINT => app::paint(h, |dc, _| self.paint_bar(dc)),
            WM_SIZE => {
                if loword(lp as usize) != 0 {
                    self.layout();
                }
            }
            WM_COMMAND => self.command(loword(wp) as u16),
            WM_SETTINGCHANGE => {
                // The light or dark mode may have changed.
                let colors = opos_winabi::user::apps_palette(desktop_settings());
                if colors != self.colors {
                    self.colors = colors;
                    self.compose();
                    // SAFETY: a plain call.
                    unsafe { InvalidateRect(self.main, core::ptr::null(), 0) };
                }
                return None;
            }
            WM_SETFOCUS => {
                // SAFETY: a plain call.
                unsafe { SetFocus(self.view) };
            }
            WM_DESTROY => {
                // SAFETY: a plain call.
                unsafe { PostQuitMessage(0) };
            }
            _ => return None,
        }
        Some(0)
    }

    fn handle_view(&mut self, h: usize, m: u32, wp: usize, lp: isize) -> Option<isize> {
        match m {
            WM_PAINT => app::paint(h, |dc, r| {
                if let Some(c) = &self.canvas {
                    c.show(dc.0, r);
                }
            }),
            WM_SIZE => self.compose(),
            WM_HSCROLL => self.scroll_bar(SB_HORZ, loword(wp)),
            WM_VSCROLL => self.scroll_bar(SB_VERT, loword(wp)),
            WM_MOUSEWHEEL => {
                let notches = (hiword(wp) as i16 as i32) / 120;
                self.scroll_to((self.scroll.0, self.scroll.1 - notches * 3 * LINE));
            }
            WM_LBUTTONDOWN => {
                let (x, y) = point(lp);
                if self.zoom == Zoom::Actual && self.image.is_some() {
                    self.drag = Some((x, y, self.scroll.0, self.scroll.1));
                    // SAFETY: a plain call.
                    unsafe { SetCapture(h) };
                }
                // SAFETY: a plain call.
                unsafe { SetFocus(h) };
            }
            WM_MOUSEMOVE => {
                if let Some((x0, y0, sx, sy)) = self.drag {
                    let (x, y) = point(lp);
                    self.scroll_to((sx - (x - x0), sy - (y - y0)));
                }
            }
            WM_LBUTTONUP => {
                if self.drag.take().is_some() {
                    // SAFETY: a plain call.
                    unsafe { ReleaseCapture() };
                }
            }
            WM_CAPTURECHANGED => self.drag = None,
            _ => return None,
        }
        Some(0)
    }
}

/// The view's scroll bars' width (SM_CXVSCROLL).
const LIST_SCROLL: i32 = 17;

/// `s` with its first letter in capitals, ended by a point.
fn capital(s: &str) -> String {
    let mut c = s.chars();
    let mut out: String = c.next().map(|f| f.to_uppercase().collect()).unwrap_or_default();
    out.push_str(c.as_str());
    if !out.ends_with(['.', ')']) {
        out.push('.');
    }
    out
}

unsafe extern "system" fn wndproc(h: usize, m: u32, wp: usize, lp: isize) -> isize {
    match m {
        WM_ERASEBKGND => return 1,
        WM_GETMINMAXINFO => {
            let mut r = [0, 0, MIN_CLIENT.0, MIN_CLIENT.1];
            // SAFETY: the MINMAXINFO of the message (ptMinTrackSize at
            // 24); a RECT.
            unsafe {
                AdjustWindowRectEx(&mut r, WS_OVERLAPPEDWINDOW, 1, 0);
                (lp as *mut u8).add(24).cast::<[i32; 2]>().write_unaligned([r[2] - r[0], r[3] - r[1]]);
            }
            return 0;
        }
        _ => {}
    }
    let r = STATE.with(|v| v.handle(h, m, wp, lp));
    show_pending();
    if let Some(Some(r)) = r {
        return r;
    }
    // SAFETY: forwarded.
    unsafe { DefWindowProcW(h, m, wp, lp) }
}

unsafe extern "system" fn view_proc(h: usize, m: u32, wp: usize, lp: isize) -> isize {
    if m == WM_ERASEBKGND {
        return 1;
    }
    if let Some(Some(r)) = STATE.with(|v| v.handle_view(h, m, wp, lp)) {
        return r;
    }
    // SAFETY: forwarded.
    unsafe { DefWindowProcW(h, m, wp, lp) }
}
