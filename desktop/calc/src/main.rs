//! calc.exe: the Calculator.
//!
//! Standard mode: the digits, + – × ÷, %, ±, 1/x, x², √x, C, CE and ⌫
//! (OpOS's own arrangement, `layout.rs`). The arithmetic is exact decimal
//! (`opos_applib::decimal`: 32 significant digits inside, 16 shown) and
//! what each key does is `opos_applib::calc`'s; this file is the window.
//!
//! * The window is drawn whole into a picture in memory
//!   (`opos_winapp::canvas`): smooth rounded keys with `opos_gfx::paint`,
//!   the √ and ⌫ symbols as anti-aliased strokes, text with gdi32. The
//!   number shown takes the largest of a few sizes it fits in. A key lights
//!   under the mouse and darkens while pressed; the = key is the desktop's
//!   accent colour, as are the operators' symbols.
//! * Keys: digits, `.` or `,`, `+ - * /` (and `x`), Enter or `=`, `%`,
//!   Backspace, Escape (C), Delete (CE), F9 (±), `r` (1/x), `q` (x²), `@`
//!   (√x). Ctrl+C copies the number shown, Ctrl+V pastes a number; so do
//!   the two items of the menu a right click opens.
//! * Each result is logged ("calc: 0.3 * 3 = 0.9"), and so are copying
//!   and pasting, for the desktop's tests.

#![no_std]
#![no_main]

extern crate alloc;

mod layout;

use alloc::collections::BTreeMap;
use alloc::string::String;
use layout::{KEYS, Kind};
use opos_applib::calc::{self, Calc, Key, Op};
use opos_dllmem as _;
use opos_dllrt as _;
use opos_gfx::Rect;
use opos_gfx::paint::{self, Mask, UNIT};
use opos_winapp::app::{self, State};
use opos_winapp::canvas::{Canvas, opaque, strokes};
use opos_winapp::gdi::{self, mix};
use opos_winapp::sys::*;
use opos_winapp::{clip, say};

/// The personality routine that the prebuilt `compiler_builtins` names in
/// the unwind data of its 128-bit division (it was built for unwinding).
/// The Calculator is built with panic=abort, so nothing ever unwinds and
/// this is never called (as in the compositor).
#[unsafe(no_mangle)]
pub extern "C" fn __CxxFrameHandler3() -> i32 {
    1 // ExceptionContinueSearch
}

const CLASS: &str = "OpOS Calculator";
/// Not resizable: no thick frame, no maximize box.
const STYLE: u32 = WS_OVERLAPPEDWINDOW & !WS_THICKFRAME & !WS_MAXIMIZEBOX;
const ID_COPY: usize = 1;
const ID_PASTE: usize = 2;

// Colours (0xRRGGBB).
const BACKGROUND: u32 = 0xF3F4F6;
const TEXT: u32 = 0x1B1F26;
const TEXT_DIM: u32 = 0x5F6875;
const DIGIT_FACE: u32 = 0xFFFFFF;
const DIGIT_EDGE: u32 = 0xDCE0E6;
const FUNCTION_FACE: u32 = 0xE7EAEE;
const FUNCTION_EDGE: u32 = 0xD5D9DF;
const BLACK: u32 = 0x000000;
const WHITE: u32 = 0xFFFFFF;
/// The sizes the number is drawn at, the largest that fits.
const NUMBER_SIZES: [i32; 6] = [44, 38, 32, 27, 23, 19];

/// The key each of `layout::KEYS` presses.
const KEY_OF: [Key; 24] = [
    Key::Root,
    Key::Clear,
    Key::ClearEntry,
    Key::Back,
    Key::Op(Op::Div),
    Key::Square,
    Key::Digit(7),
    Key::Digit(8),
    Key::Digit(9),
    Key::Op(Op::Mul),
    Key::Reciprocal,
    Key::Digit(4),
    Key::Digit(5),
    Key::Digit(6),
    Key::Op(Op::Sub),
    Key::Percent,
    Key::Digit(1),
    Key::Digit(2),
    Key::Digit(3),
    Key::Op(Op::Add),
    Key::Negate,
    Key::Digit(0),
    Key::Point,
    Key::Equals,
];

struct Calculator {
    main: usize,
    calc: Calc,
    canvas: Option<Canvas>,
    /// Rounded-rectangle masks by size.
    masks: BTreeMap<(i32, i32, u32), Mask>,
    root: Mask,
    back: Mask,
    hover: Option<usize>,
    pressed: Option<usize>,
    tracking: bool,
    accent: u32,
    digit_font: usize,
    function_font: usize,
    operator_font: usize,
    expression_font: usize,
    number_fonts: [usize; 6],
}

static STATE: State<Calculator> = State::new();

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    exit(run())
}

/// The √ symbol's strokes (16 × 18 pixels): a tick, the long stroke up
/// and the bar the x goes under.
fn root_mask() -> Mask {
    let u = UNIT;
    let p = |x: i64, y: i64| (x * u / 2, y * u / 2);
    strokes(16, 18, &[&[p(2, 21), p(6, 19), p(11, 32), p(17, 4), p(30, 4)]], 2)
}

/// The ⌫ symbol: a key pointing left with a cross in it.
fn back_mask() -> Mask {
    let u = UNIT;
    let p = |x: i64, y: i64| (x * u / 2, y * u / 2);
    let outline: &[(i64, i64)] = &[p(10, 3), p(38, 3), p(38, 29), p(10, 29), p(2, 16), p(10, 3)];
    strokes(20, 16, &[outline, &[p(18, 10), p(30, 22)], &[p(30, 10), p(18, 22)]], 2)
}

/// Where a symbol's mask goes to be centred in key rectangle `r`.
fn symbol_at(r: [i32; 4], m: &Mask) -> (i32, i32) {
    ((r[0] + r[2] - m.width as i32) / 2, (r[1] + r[3] - m.height as i32) / 2)
}

fn run() -> u32 {
    if !app::register(CLASS, wndproc) {
        say!("calc: cannot register its window class");
        return 1;
    }
    let main = app::create_main(CLASS, "Calculator", STYLE, layout::CLIENT.0, layout::CLIENT.1);
    if main == 0 {
        say!("calc: cannot create its window");
        return 1;
    }
    let c = Calculator {
        main,
        calc: Calc::new(),
        canvas: None,
        masks: BTreeMap::new(),
        root: root_mask(),
        back: back_mask(),
        hover: None,
        pressed: None,
        tracking: false,
        accent: opos_winabi::user::accent_of(desktop_settings()),
        digit_font: gdi::font(21, 400),
        function_font: gdi::font(16, 400),
        operator_font: gdi::font(23, 400),
        expression_font: gdi::font(15, 400),
        number_fonts: NUMBER_SIZES.map(|s| gdi::font(s, 400)),
    };
    STATE.set(c);
    STATE.with(|c| c.draw());
    // SAFETY: plain calls.
    unsafe {
        ShowWindow(main, SW_SHOW);
        UpdateWindow(main);
    }
    say!("calc: ready");
    app::run_loop()
}

/// The expression line and the number with ASCII operators, for the log.
fn ascii(s: &str) -> String {
    s.replace('\u{d7}', "*").replace('\u{f7}', "/").replace('\u{2013}', "-")
}

impl Calculator {
    /// Presses `k`, logs a result, redraws.
    fn press(&mut self, k: Key) {
        self.calc.press(k);
        if matches!(k, Key::Equals) {
            say!("calc: {} {}", ascii(self.calc.expression()), ascii(&self.calc.display()));
        }
        self.draw();
    }

    fn copy(&mut self) {
        match self.calc.copy_text() {
            Some(t) if clip::set_text(self.main, &t) => say!("calc: copied {t}"),
            Some(_) => say!("calc: cannot copy"),
            None => {}
        }
    }

    fn paste(&mut self) {
        let t = clip::text(self.main).unwrap_or_default();
        if self.calc.paste(&t) {
            say!("calc: pasted {}", ascii(&self.calc.display()));
        } else {
            say!("calc: paste refused");
            // SAFETY: a plain call.
            unsafe { MessageBeep(0) };
        }
        self.draw();
    }

    fn mask(&mut self, w: i32, h: i32, radius: u32) -> &Mask {
        self.masks.entry((w, h, radius)).or_insert_with(|| paint::round_rect(w as u32, h as u32, radius))
    }

    /// The faces of key `i`: its edge, its face, its label's colour.
    fn colours(&self, i: usize) -> (u32, u32, u32) {
        let (edge, face, label) = match KEYS[i].4 {
            Kind::Digit => (DIGIT_EDGE, DIGIT_FACE, TEXT),
            Kind::Function => (FUNCTION_EDGE, FUNCTION_FACE, TEXT),
            Kind::Operator => (FUNCTION_EDGE, FUNCTION_FACE, mix(self.accent, BLACK, 40)),
            Kind::Equals => (mix(self.accent, BLACK, 40), self.accent, WHITE),
        };
        let darken = if self.pressed == Some(i) && self.hover == Some(i) {
            34
        } else if self.hover == Some(i) && self.pressed.is_none() {
            12
        } else {
            0
        };
        (edge, mix(face, BLACK, darken), label)
    }

    /// Draws the whole window into the canvas and asks for it to be
    /// shown.
    fn draw(&mut self) {
        let (w, h) = layout::CLIENT;
        if self.canvas.is_none() {
            self.canvas = Canvas::new(w as u32, h as u32);
        }
        let Some(mut canvas) = self.canvas.take() else { return };
        // Shapes.
        canvas.img.fill_rect(Rect::new(0, 0, w, h), opaque(BACKGROUND));
        for i in 0..KEYS.len() {
            let r = layout::key_rect(i);
            let (edge, face, label) = self.colours(i);
            let (kw, kh) = (r[2] - r[0], r[3] - r[1]);
            let outer = self.mask(kw, kh, layout::RADIUS).clone();
            paint::blend_mask(&mut canvas.img, r[0], r[1], &outer, opaque(edge));
            let inner = self.mask(kw - 2, kh - 2, layout::RADIUS - 1).clone();
            paint::blend_mask(&mut canvas.img, r[0] + 1, r[1] + 1, &inner, opaque(face));
            let symbol = match KEYS[i].0 {
                "root" => Some(&self.root),
                "back" => Some(&self.back),
                _ => None,
            };
            if let Some(m) = symbol {
                let (x, y) = symbol_at(r, m);
                paint::blend_mask(&mut canvas.img, x, y, m, opaque(label));
            }
        }
        canvas.upload();
        // Text.
        let d = canvas.dc();
        let old = d.font(self.digit_font);
        for i in 0..KEYS.len() {
            let (label, _, _, _, kind) = KEYS[i];
            let r = layout::key_rect(i);
            let (_, _, colour) = self.colours(i);
            match label {
                "back" => {}
                "root" => {
                    // The x under the bar of the √.
                    d.font(self.function_font);
                    let (x, y) = symbol_at(r, &self.root);
                    d.text("x", [x + 8, y + 4, x + 17, y + 18], colour, DT_CENTER);
                }
                _ => {
                    // % and ± are small glyphs: the digits' size.
                    d.font(match (kind, label) {
                        (Kind::Digit, _) | (_, "%" | "\u{b1}") => self.digit_font,
                        (Kind::Function, _) => self.function_font,
                        _ => self.operator_font,
                    });
                    d.text(label, r, colour, DT_CENTER);
                }
            }
        }
        d.font(self.expression_font);
        d.text(self.calc.expression(), layout::EXPRESSION, TEXT_DIM, DT_RIGHT);
        let number = self.calc.display();
        let room = layout::DISPLAY[2] - layout::DISPLAY[0];
        let error = self.calc.error().is_some();
        let font = self
            .number_fonts
            .iter()
            .enumerate()
            .find(|&(k, &f)| {
                // An error's message is drawn smaller.
                if error && k < 3 {
                    return false;
                }
                d.font(f);
                d.text_width(&number) <= room
            })
            .map_or(self.number_fonts[NUMBER_SIZES.len() - 1], |(_, &f)| f);
        d.font(font);
        d.text(&number, layout::DISPLAY, TEXT, DT_RIGHT);
        d.font(old);
        self.canvas = Some(canvas);
        // SAFETY: a plain call.
        unsafe { InvalidateRect(self.main, core::ptr::null(), 0) };
    }

    fn mouse_move(&mut self, x: i32, y: i32) {
        let k = layout::key_at(x, y);
        if !self.tracking {
            let mut t = TrackMouse { size: size_of::<TrackMouse>() as u32, flags: TME_LEAVE, hwnd: self.main, hover_time: 0 };
            // SAFETY: a TRACKMOUSEEVENT.
            self.tracking = unsafe { TrackMouseEvent(&mut t) } != 0;
        }
        if k != self.hover {
            self.hover = k;
            self.draw();
        }
    }

    fn handle(&mut self, h: usize, m: u32, wp: usize, lp: isize) -> Option<isize> {
        match m {
            WM_PAINT => app::paint(h, |dc, r| {
                if let Some(c) = &self.canvas {
                    c.show(dc.0, r);
                }
            }),
            WM_CHAR => match char::from_u32(wp as u32) {
                Some('\u{3}') => self.copy(),
                Some('\u{16}') => self.paste(),
                Some(c) => {
                    if let Some(k) = calc::key_for_char(c) {
                        self.press(k);
                    }
                }
                None => {}
            },
            WM_KEYDOWN => match wp as u32 {
                VK_DELETE => self.press(Key::ClearEntry),
                VK_F9 => self.press(Key::Negate),
                _ => return None,
            },
            WM_MOUSEMOVE => {
                let (x, y) = point(lp);
                self.mouse_move(x, y);
            }
            WM_MOUSELEAVE => {
                self.tracking = false;
                if self.hover.take().is_some() {
                    self.draw();
                }
            }
            WM_LBUTTONDOWN => {
                let (x, y) = point(lp);
                self.hover = layout::key_at(x, y);
                self.pressed = self.hover;
                if self.pressed.is_some() {
                    // SAFETY: a plain call.
                    unsafe { SetCapture(h) };
                }
                self.draw();
            }
            WM_LBUTTONUP => {
                let (x, y) = point(lp);
                let at = layout::key_at(x, y);
                if let Some(i) = self.pressed.take() {
                    // SAFETY: a plain call.
                    unsafe { ReleaseCapture() };
                    if at == Some(i) {
                        self.calc.press(KEY_OF[i]);
                        if KEY_OF[i] == Key::Equals {
                            say!("calc: {} {}", ascii(self.calc.expression()), ascii(&self.calc.display()));
                        }
                    }
                }
                self.hover = at;
                self.draw();
            }
            WM_CAPTURECHANGED => {
                if self.pressed.take().is_some() {
                    self.draw();
                }
            }
            WM_SETTINGCHANGE => {
                self.accent = opos_winabi::user::accent_of(desktop_settings());
                self.draw();
                return None;
            }
            WM_DESTROY => {
                // SAFETY: a plain call.
                unsafe { PostQuitMessage(0) };
            }
            _ => return None,
        }
        Some(0)
    }
}

/// The menu a right click opens: Copy and Paste (Paste greyed when the
/// clipboard has no text). The command chosen, or 0.
fn context_menu(h: usize, lp: isize) -> usize {
    let (mut x, mut y) = point(lp);
    if lp == -1 {
        // From the keyboard: under the number.
        let mut p = [layout::DISPLAY[2] - 80, layout::DISPLAY[3]];
        // SAFETY: a POINT.
        unsafe { ClientToScreen(h, &mut p) };
        (x, y) = (p[0], p[1]);
    }
    // SAFETY: plain calls; the menu is destroyed after use.
    unsafe {
        let menu = CreatePopupMenu();
        if menu == 0 {
            return 0;
        }
        let (c, p) = (wide("&Copy\tCtrl+C"), wide("&Paste\tCtrl+V"));
        AppendMenuW(menu, MF_STRING, ID_COPY, c.as_ptr());
        let paste = if IsClipboardFormatAvailable(clip::CF_UNICODETEXT) != 0 { MF_STRING } else { MF_STRING | MF_GRAYED };
        AppendMenuW(menu, paste, ID_PASTE, p.as_ptr());
        let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, x, y, 0, h, core::ptr::null()) as usize;
        DestroyMenu(menu);
        cmd
    }
}

unsafe extern "system" fn wndproc(h: usize, m: u32, wp: usize, lp: isize) -> isize {
    match m {
        WM_ERASEBKGND => return 1,
        // The menu runs its own loop: outside the state, so that the
        // window paints meanwhile.
        WM_CONTEXTMENU => {
            match context_menu(h, lp) {
                ID_COPY => {
                    STATE.with(|c| c.copy());
                }
                ID_PASTE => {
                    STATE.with(|c| c.paste());
                }
                _ => {}
            }
            return 0;
        }
        _ => {}
    }
    if let Some(Some(r)) = STATE.with(|c| c.handle(h, m, wp, lp)) {
        return r;
    }
    // SAFETY: forwarded.
    unsafe { DefWindowProcW(h, m, wp, lp) }
}
