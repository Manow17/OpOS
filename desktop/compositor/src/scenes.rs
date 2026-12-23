//! The compositor's test scenes and its frame-time test.
//!
//! `opcomp test` shows each scene, prints `OPOS-GUI-SHOT <name>` and waits
//! for a line on standard input (the test harness takes a screenshot in
//! between and then presses Enter):
//!
//! * `layers`: a desktop of layers: a gradient background, opaque windows
//!   with rounded corners, a translucent glass panel, an image with alpha,
//!   a disc, a hidden layer and one partly off the screen;
//! * `damage`: the same after ten changes (move, raise, lower, opacity,
//!   resize, hide, remove, content, radius, add), each drawn by damage
//!   only, one per frame;
//! * `damage-full`: that final state drawn whole (must equal `damage`);
//! * `animation`: the last frame of the frame-time test, 120 frames of a
//!   moving window, a fading glass panel and a growing progress bar;
//! * `cursor-start`, `cursor-moved`, `cursor-corner`, `cursor-edge`,
//!   `cursor-press`: the pointer on a flat background, moved by input the
//!   harness injects into QEMU's PS/2 mouse (the compositor asks for each
//!   step with an `OPOS-INJECT <spec>` line and follows the kernel's
//!   cursor until the step's events are routed):
//!   at the centre, after three moves, pushed into the top-left corner and
//!   the bottom-right edge (where it stays on the screen), and pressing a
//!   button that lights up while the left button is down. The shot lines
//!   say where the hot spot is (`cursor=x,y`), which rectangle holds
//!   something other than the background (`exclude=`) and whether the
//!   cursor must be the only other thing on the screen (`bbox`).
//!
//! With programs (`opcomp test painter input text theme snap controls`),
//! the windows scene (`windows`, `windows-moved`), the input scene
//! (`input-start`, `input-moved`, `input-sized`, `input-typed`), the text
//! scene (`text`), the controls scene (`controls`, `controls-light`,
//! `controls-dropped`),
//! the menus and dialogs scene (`menus`, `menus-light`, `menus-system`,
//! `dialog`, `dialog-light`, `msgbox-info`, `msgbox-question`,
//! `msgbox-error`, `comdlg-color`, `comdlg-font`, `comdlg-open-several`,
//! `comdlg-print`), the theme scene (`theme`, `theme-light`,
//! `theme-light-hover`, `theme-hover`, `theme-pressed`,
//! `theme-maximized`) and the shell scene (`shell`, `shell-launcher`,
//! `shell-launched`, `shell-snap-preview`, `shell-snap-left`,
//! `shell-snap-corner`, `shell-key-down`, `shell-key-left`,
//! `shell-key-right`, `shell-key-up`, `shell-toast`, `shell-toast-gone`,
//! `shell-minimized`, `shell-restored`, `shell-light`,
//! `shell-light-launcher`, `shell-light-toast`, `shell-light-restarted`),
//! the Terminal scene and the Task
//! Manager and Settings scene (`taskmgr`, `taskmgr-ended`,
//! `settings-wallpaper`, `settings-accent`, `settings-restarted`,
//! `settings-light`) follow;
//! see [`windows_scene`], [`input_scene`], [`text_scene`],
//! [`controls_scene`], [`dialogs_scene`], `themescene.rs`,
//! `shellscene.rs`, `termscene.rs` and `appscene.rs`.
//!
//! After the shots the compositor checks wheel turns, then measures
//! input-to-present latency over 30 injected moves (from the driver's
//! time stamp to the present, through the kernel's raw input thread).
//!
//! All motion is computed from the frame's index or the injected input,
//! never from time, so every screenshot is the same on every run.

use crate::display::Display;
use crate::pointer::Pointer;
use crate::render::When;
use crate::windows::Windows;
use crate::{say, sys};
use core::fmt;
use alloc::vec::Vec;
use opos_gfx::pixel::premultiply;
use opos_gfx::{Content, Image, Rect, Scene};
use opos_winabi::gui::{self as abi, CursorInfo};

const BACKGROUND: u32 = 0xFF0B_0F17;
const BODY: u32 = 0xFF1E_2430;
const TITLE: u32 = 0xFF26_2E3C;
const TEXT: u32 = 0xFF8B_95A7;
const ACCENT: u32 = 0xFF4C_8DFF;
const PINK: u32 = 0xFFF7_7AA2;
/// Frames of the frame-time test.
pub const FRAMES: u32 = 120;
/// Background of the cursor scenes: one flat colour, so that the harness
/// can find the cursor in a screenshot.
const CURSOR_BG: u32 = 0xFF14_1A24;
/// Injected moves of the input-latency test.
const LATENCY_MOVES: u32 = 30;

/// A vertical gradient from `top` to `bottom` (opaque colours).
fn gradient(w: u32, h: u32, top: u32, bottom: u32) -> Image {
    let mut img = Image::new(w, h, 0xFF00_0000);
    for y in 0..h {
        let mut p = 0xFF00_0000;
        for shift in [0, 8, 16] {
            let (a, b) = ((top >> shift) & 0xFF, (bottom >> shift) & 0xFF);
            let v = (a * (h - 1 - y) + b * y) / (h - 1).max(1);
            p |= v << shift;
        }
        img.row_mut(y).fill(p);
    }
    img
}

/// A window: a title bar, lines standing in for text, an accent button.
fn window(w: u32, h: u32, accent: u32, seed: u32) -> Image {
    let mut img = Image::new(w, h, BODY);
    img.fill_rect(Rect::new(0, 0, w as i32, 34), TITLE);
    for (i, c) in [0xFFFF_5F57u32, 0xFFFE_BC2E, 0xFF28_C840].iter().enumerate() {
        img.fill_rect(Rect::new(14 + 20 * i as i32, 12, 10, 10), *c);
    }
    let mut y = 54;
    let mut k = seed;
    while y + 10 < h as i32 - 50 {
        k = k.wrapping_mul(1_103_515_245).wrapping_add(12345);
        let len = 80 + (k >> 16) % (w - 120).max(1);
        img.fill_rect(Rect::new(20, y, len as i32, 8), TEXT);
        y += 20;
    }
    img.fill_rect(Rect::new(w as i32 - 120, h as i32 - 44, 100, 28), accent);
    img
}

/// An image whose alpha grows from left to right.
fn fade(w: u32, h: u32, rgb: u32) -> Image {
    let mut img = Image::new(w, h, 0);
    for y in 0..h {
        for x in 0..w {
            img.put(x, y, premultiply(((x * 255 / (w - 1).max(1)) << 24) | (rgb & 0xFF_FFFF)));
        }
    }
    img
}

fn tri(t: u32, amp: u32) -> u32 {
    let p = t % (2 * amp);
    if p < amp { p } else { 2 * amp - p }
}

/// Layer ids of the `layers` scene.
struct Ids {
    win_a: u32,
    win_b: u32,
    glass: u32,
    toast: u32,
    disc: u32,
}

fn layers_scene(w: u32, h: u32) -> (Scene, Ids) {
    let mut s = Scene::new(w, h, BACKGROUND);
    s.add(Rect::new(0, 0, w as i32, h as i32), Content::Image(gradient(w, h, 0xFF1B_2333, 0xFF0B_0F17)), 255, 0);
    // Hidden layers must not show at all.
    let hidden = s.add(Rect::new(300, 300, 400, 300), Content::Solid(0xFFFF_0000), 255, 0);
    s.set_visible(hidden, false);
    s.add(Rect::new(40, 40, 200, 200), Content::Solid(0xFF00_FF00), 0, 0);
    let win_a = s.add(Rect::new(120, 110, 520, 340), Content::Image(window(520, 340, ACCENT, 1)), 255, 14);
    let win_b = s.add(Rect::new(520, 260, 420, 300), Content::Image(window(420, 300, PINK, 2)), 255, 14);
    let toast = s.add(Rect::new(w as i32 - 340, 30, 300, 90), Content::Image(fade(300, 90, 0x5D_7BFF)), 255, 18);
    let disc = s.add(Rect::new(980, 420, 120, 120), Content::Solid(ACCENT), 255, 60);
    // Partly off the screen.
    s.add(Rect::new(w as i32 - 100, h as i32 - 60, 200, 200), Content::Solid(premultiply(0xA0FF_B86C)), 255, 30);
    // A glass panel (translucent white) where the dock will be.
    let glass = s.add(Rect::new(w as i32 / 2 - 320, h as i32 - 100, 640, 72), Content::Solid(premultiply(0x40FF_FFFF)), 255, 24);
    (s, Ids { win_a, win_b, glass, toast, disc })
}

/// Step `i` of the `damage` scene.
fn damage_step(s: &mut Scene, ids: &Ids, i: u32) {
    match i {
        0 => {
            s.move_to(ids.win_a, 180, 150);
        }
        1 => {
            s.raise(ids.win_a);
        }
        2 => {
            s.set_opacity(ids.glass, 150);
        }
        3 => {
            s.set_rect(ids.win_b, Rect::new(560, 240, 380, 360));
            s.set_content(ids.win_b, Content::Image(window(380, 360, PINK, 3)));
        }
        4 => {
            s.set_visible(ids.toast, false);
        }
        5 => {
            s.remove(ids.disc);
        }
        6 => {
            if let Some(img) = s.image_mut(ids.win_a) {
                img.fill_rect(Rect::new(20, 260, 300, 24), PINK);
            }
            s.damage_content(ids.win_a, Rect::new(20, 260, 300, 24));
        }
        7 => {
            s.set_radius(ids.win_a, 40);
        }
        8 => {
            s.add(Rect::new(60, 520, 260, 160), Content::Solid(premultiply(0x80_4C8DFF)), 200, 20);
        }
        _ => {
            s.raise(ids.glass);
        }
    }
}

/// Prints the marker (with the cursor plane, if it shows) and waits for
/// the harness's Enter.
pub(crate) fn shot(name: &str) {
    say!("OPOS-GUI-SHOT {name}{}", crate::display::plane_note());
    sys::read_line();
}

/// [`shot`] with rectangles (screen, `[left, top, right, bottom]`) whose
/// pixels change from run to run: the harness paints them over in one
/// grey before it compares the screenshot (or writes the reference).
pub(crate) fn shot_masked(name: &str, masks: &[[i32; 4]]) {
    let mut m = alloc::string::String::new();
    for r in masks {
        use core::fmt::Write as _;
        let _ = write!(m, "{}{},{},{},{}", if m.is_empty() { " mask=" } else { "," }, r[0], r[1], r[2], r[3]);
    }
    say!("OPOS-GUI-SHOT {name}{}{m}", crate::display::plane_note());
    sys::read_line();
}

/// `opcomp test [painter [input [text [theme [snap [controls [termtest
/// [dialogs [tmtest [store]]]]]]]]]]`: the screenshot scenes and the frame-time
/// test; with programs, the windows scene, the input scene, the text
/// scene, the controls scene, the menus and dialogs scene, the theme scene
/// (themescene.rs), the shell scene (shellscene.rs), the Terminal scene
/// (termscene.rs), the Task Manager and Settings scene (appscene.rs), the
/// Notepad scene (notescene.rs) and the File Manager, Image Viewer and
/// Calculator scene (filescene.rs) after them, and the App Store's scene
/// (storescene.rs) when given its repositories' base URL.
pub fn run_tests(programs: &str) -> u32 {
    let mut programs = programs.split_whitespace();
    let (program, input) = (programs.next().unwrap_or(""), programs.next().unwrap_or(""));
    let text = programs.next().unwrap_or("");
    let theme = programs.next().unwrap_or("");
    let snap = programs.next().unwrap_or("");
    let controls = programs.next().unwrap_or("");
    let term = programs.next().unwrap_or("");
    let dialogs = programs.next().unwrap_or("");
    let apps = programs.next().unwrap_or("");
    let store = programs.next().unwrap_or("");
    let mut d = match Display::acquire() {
        Ok(d) => d,
        Err(s) => {
            say!("opcomp: cannot own the display: {:#010x}", s as u32);
            return 1;
        }
    };
    let mut failures = 0;
    say!("OPOS-GUI-BEGIN width={} height={}", d.width(), d.height());

    let (mut scene, ids) = layers_scene(d.width(), d.height());
    d.wait_frame();
    d.draw(&mut scene, When::Tick);
    shot("layers");

    let mut drawn = 0u64;
    for i in 0..10 {
        d.wait_frame();
        damage_step(&mut scene, &ids, i);
        drawn += d.draw(&mut scene, When::Tick).region.area();
    }
    let incremental = d.picture();
    say!("opcomp: damage scene: 10 steps redrew {} pixels ({}% of 10 full frames)", drawn, drawn * 10 / (u64::from(d.width()) * u64::from(d.height())));
    shot("damage");
    d.wait_frame();
    scene.damage_all();
    d.draw(&mut scene, When::Tick);
    if d.picture() != incremental {
        say!("opcomp: FAILED: the damage-limited frame differs from the full redraw in memory");
        failures += 1;
    }
    shot("damage-full");

    failures += animation(&mut d, FRAMES, true, false);
    shot("animation");
    failures += cursor_tests(&mut d);
    if !program.is_empty() {
        failures += windows_scene(&mut d, program);
    }
    if !input.is_empty() {
        failures += input_scene(&mut d, input);
    }
    if !text.is_empty() {
        failures += text_scene(&mut d, text);
    }
    if !controls.is_empty() {
        failures += controls_scene(&mut d, controls);
    }
    if !dialogs.is_empty() {
        failures += dialogs_scene(&mut d, dialogs);
    }
    if !theme.is_empty() {
        failures += crate::themescene::theme_scene(&mut d, theme);
    }
    if !snap.is_empty() {
        failures += crate::shellscene::shell_scene(&mut d, snap);
    }
    if !term.is_empty() {
        failures += crate::termscene::terminal_scene(&mut d, term);
    }
    if !apps.is_empty() {
        failures += crate::appscene::apps_scene(&mut d, apps);
        failures += crate::notescene::notepad_scene(&mut d, apps);
        // The File Manager's, Image Viewer's and Calculator's scenes use
        // the pictures beside tmtest.
        let folder = apps.rsplit_once('\\').map_or("", |x| x.0);
        failures += crate::filescene::files_scene(&mut d, folder);
        // The real programs (and the frame-time tests), beside tmtest.
        failures += crate::realscene::programs_scene(&mut d, folder);
    }
    if !store.is_empty() {
        // The App Store (the repositories' base URL).
        failures += crate::storescene::store_scene(&mut d, store);
    }
    if !apps.is_empty() {
        // The volume, last: a player beside tmtest.
        let folder = apps.rsplit_once('\\').map_or("", |x| x.0);
        failures += crate::soundscene::sound_scene(&mut d, folder);
    }
    say!("OPOS-GUI-DONE failures={failures}");
    failures
}

/// `opcomp frames THEME SNAP FOLDER`: the scenes that measure frames, alone
/// (`cargo xtask frames`): the animation, the theme scene with the program
/// THEME, the shell scene with SNAP, and the real programs in FOLDER.
pub fn run_frames(programs: &str) -> u32 {
    let mut programs = programs.split_whitespace();
    let (Some(theme), Some(snap), Some(folder)) = (programs.next(), programs.next(), programs.next()) else {
        say!("opcomp: frames needs THEME SNAP FOLDER");
        return 1;
    };
    let mut d = match Display::acquire() {
        Ok(d) => d,
        Err(s) => {
            say!("opcomp: cannot own the display: {:#010x}", s as u32);
            return 1;
        }
    };
    say!("OPOS-GUI-BEGIN width={} height={}", d.width(), d.height());
    let mut failures = animation(&mut d, FRAMES, true, false);
    failures += crate::themescene::theme_scene(&mut d, theme);
    failures += crate::shellscene::shell_scene(&mut d, snap);
    failures += crate::realscene::programs_scene(&mut d, folder);
    say!("OPOS-GUI-DONE failures={failures}");
    failures
}

/// `opcomp` alone: the animation for ten seconds, with the pointer.
pub fn demo() -> u32 {
    match Display::acquire() {
        Ok(mut d) => {
            say!("opcomp: move the mouse");
            animation(&mut d, 600, false, true)
        }
        Err(s) => {
            say!("opcomp: cannot own the display: {:#010x}", s as u32);
            1
        }
    }
}

/// What the cursor did during a step: the relative motion and wheel
/// units since it began (the kernel's sums), and the buttons held.
#[derive(Default)]
struct Got {
    dx: i64,
    dy: i64,
    wheel: i64,
    buttons: u32,
}

/// The cursor scenes: the pointer over a flat background and a button.
struct Cursor<'a> {
    d: &'a mut Display,
    s: Scene,
    p: Pointer,
    button: u32,
    button_rect: Rect,
    pressed: bool,
    /// Where the hot spot must be after the moves injected so far.
    model: (i32, i32),
    failures: u32,
    /// The kernel's cursor as last read.
    c: CursorInfo,
    /// (event time, routed, read returned, present done) of the last
    /// change, and of each step of the latency test.
    last: (u64, u64, u64, u64),
    times: Vec<(u64, u64, u64, u64)>,
}

impl Cursor<'_> {
    /// Asks the harness to inject `spec` and follows the kernel's cursor
    /// until `done` says the step's events have all been routed (10 s at
    /// most). The cursor is drawn and presented as soon as it moves.
    fn inject(&mut self, spec: fmt::Arguments, done: impl Fn(&Got) -> bool) -> Got {
        say!("OPOS-INJECT {spec}");
        let start = self.c;
        let mut got = Got { buttons: start.buttons, ..Got::default() };
        let freq = sys::frequency();
        let end = sys::now() + 10 * freq;
        while !done(&got) {
            let now = sys::now();
            if now >= end {
                say!("opcomp: FAILED: {spec}: the events did not come (got dx={} dy={} wheel={} buttons={:#x})", got.dx, got.dy, got.wheel, got.buttons);
                self.failures += 1;
                return got;
            }
            let wait = ((u128::from(end - now) * 10_000_000) / u128::from(freq)) as i64;
            let (_, c) = self.d.read_cursor(self.c.serial, Some(-wait.max(1)));
            let woke = sys::now();
            if c.serial == self.c.serial {
                continue;
            }
            self.c = c;
            got = Got { dx: c.motion_x - start.motion_x, dy: c.motion_y - start.motion_y, wheel: c.wheel - start.wheel, buttons: c.buttons };
            let mut changed = self.p.follow(&mut self.s, &c);
            let left = c.buttons & abi::BUTTON_LEFT != 0;
            if left && !self.pressed && self.button_rect.contains_point(self.p.x, self.p.y) {
                self.s.set_content(self.button, Content::Solid(ACCENT));
                self.pressed = true;
                changed = true;
            }
            if !left && self.pressed {
                self.s.set_content(self.button, Content::Solid(BODY));
                self.pressed = false;
                changed = true;
            }
            if changed {
                self.d.draw(&mut self.s, When::Now);
            }
            self.last = (c.time, c.routed, woke, sys::now());
        }
        got
    }

    /// Injects a relative move and checks where the hot spot ends up.
    fn move_by(&mut self, dx: i32, dy: i32) {
        self.inject(format_args!("rel:{dx}:{dy}"), |g| (g.dx, g.dy) == (i64::from(dx), i64::from(dy)));
        let b = self.s.bounds();
        self.model = ((self.model.0 + dx).clamp(0, b.x1 - 1), (self.model.1 + dy).clamp(0, b.y1 - 1));
        if (self.p.x, self.p.y) != self.model {
            say!("opcomp: FAILED: after rel:{dx}:{dy} the hot spot is at ({},{}), expected {:?}", self.p.x, self.p.y, self.model);
            self.failures += 1;
        }
    }

    fn shot(&self, name: &str, bbox: bool) {
        let r = self.button_rect;
        say!(
            "OPOS-GUI-SHOT {name} cursor={},{} exclude={},{},{},{}{}{}",
            self.p.x,
            self.p.y,
            r.x0,
            r.y0,
            r.x1,
            r.y1,
            if bbox { " bbox" } else { "" },
            crate::display::plane_note()
        );
        sys::read_line();
    }
}

/// The cursor scenes, then wheel turns, then input-to-present latency.
fn cursor_tests(d: &mut Display) -> u32 {
    let (w, h) = (d.width() as i32, d.height() as i32);
    let mut s = Scene::new(w as u32, h as u32, CURSOR_BG);
    let button_rect = Rect::new(w / 2 + 200, h / 2 + 100, 200, 120);
    let button = s.add(button_rect, Content::Solid(BODY), 255, 12);
    // The kernel's cursor, where it is now (the screen's centre: nothing
    // has moved it since boot).
    let (_, c) = d.read_cursor(0, Some(0));
    let p = Pointer::new(&mut s, c.x, c.y);
    d.wait_frame();
    s.damage_all();
    d.draw(&mut s, When::Tick);
    let model = (p.x, p.y);
    let mut c = Cursor { d, s, p, button, button_rect, pressed: false, model, failures: 0, c, last: (0, 0, 0, 0), times: Vec::new() };
    c.shot("cursor-start", true);
    for (dx, dy) in [(120, -80), (-35, 60), (200, 0)] {
        c.move_by(dx, dy);
    }
    c.shot("cursor-moved", true);
    for _ in 0..4 {
        c.move_by(-300, -300);
    }
    c.shot("cursor-corner", true);
    for _ in 0..5 {
        c.move_by(300, 200);
    }
    c.shot("cursor-edge", true);
    // Onto the button, which lights up while the left button is down.
    let target = (button_rect.x0 + 99, button_rect.y0 + 59);
    let (dx, dy) = (target.0 - c.p.x, target.1 - c.p.y);
    c.move_by(dx / 2, dy / 2);
    c.move_by(dx - dx / 2, dy - dy / 2);
    c.inject(format_args!("btn:left:down"), |g| g.buttons == abi::BUTTON_LEFT);
    if !c.pressed || c.p.buttons != abi::BUTTON_LEFT {
        say!("opcomp: FAILED: the left button did not press the button (buttons {:#x})", c.p.buttons);
        c.failures += 1;
    }
    c.shot("cursor-press", false);
    c.inject(format_args!("btn:left:up"), |g| g.buttons == 0);
    if c.pressed || c.p.buttons != 0 {
        say!("opcomp: FAILED: the left button stayed down");
        c.failures += 1;
    }
    // Wheel turns reach the kernel's cursor too.
    let g = c.inject(format_args!("wheel:up:2"), |g| g.wheel >= 240);
    let g2 = c.inject(format_args!("wheel:down"), |g| g.wheel <= -120);
    if (g.wheel, g2.wheel) != (240, -120) {
        say!("opcomp: FAILED: wheel {} and {} instead of 240 and -120", g.wheel, g2.wheel);
        c.failures += 1;
    }

    // Input-to-present latency: one small move at a time, routed by the
    // kernel's raw input thread and presented as soon as the cursor moves.
    c.times.clear();
    for i in 0..LATENCY_MOVES {
        let sign = if i % 2 == 0 { 1 } else { -1 };
        c.move_by(3 * sign, 2 * sign);
        c.times.push(c.last);
    }
    let us = |a: u64, b: u64| sys::us(b.saturating_sub(a));
    let total: Vec<u64> = c.times.iter().map(|t| us(t.0, t.3)).collect();
    let route: Vec<u64> = c.times.iter().map(|t| us(t.0, t.1)).collect();
    let wake: Vec<u64> = c.times.iter().map(|t| us(t.0, t.2)).collect();
    let draw: Vec<u64> = c.times.iter().map(|t| us(t.2, t.3)).collect();
    say!(
        "OPOS-METRIC gui_input_latency events={} us_avg={} us_p50={} us_max={} route_us_avg={} wake_us_avg={} draw_us_avg={}",
        total.len(),
        avg(&total),
        pct(&total, 50),
        pct(&total, 100),
        avg(&route),
        avg(&wake),
        avg(&draw)
    );
    c.failures
}

pub(crate) fn avg(v: &[u64]) -> u64 {
    if v.is_empty() { 0 } else { v.iter().sum::<u64>() / v.len() as u64 }
}

pub(crate) fn pct(v: &[u64], p: usize) -> u64 {
    let mut s = v.to_vec();
    s.sort_unstable();
    s.get((s.len() * p / 100).min(s.len().saturating_sub(1))).copied().unwrap_or(0)
}

/// The frame-time test: `frames` frames, each waiting for its tick, then
/// composing the damage and presenting it. Prints OPOS-METRIC lines. With
/// `pointer`, the cursor follows the mouse between the ticks and Esc
/// ends the animation.
fn animation(d: &mut Display, frames: u32, report: bool, pointer: bool) -> u32 {
    let (w, h) = (d.width(), d.height());
    let mut s = Scene::new(w, h, BACKGROUND);
    s.add(Rect::new(0, 0, w as i32, h as i32), Content::Image(gradient(w, h, 0xFF1B_2333, 0xFF0B_0F17)), 255, 0);
    s.add(Rect::new(80, 60, 460, 300), Content::Image(window(460, 300, ACCENT, 4)), 255, 14);
    s.add(Rect::new(700, 90, 480, 320), Content::Image(window(480, 320, PINK, 5)), 255, 14);
    let mover = s.add(Rect::new(40, 300, 360, 240), Content::Image(window(360, 240, ACCENT, 6)), 255, 16);
    let glass = s.add(Rect::new(w as i32 / 2 - 320, h as i32 - 100, 640, 72), Content::Solid(premultiply(0x40FF_FFFF)), 255, 24);
    let mut track = Image::new(400, 12, 0xFF2A_3242);
    track.opaque = true;
    let bar = s.add(Rect::new(w as i32 / 2 - 200, h as i32 - 130, 400, 12), Content::Image(track), 255, 6);
    let (_, mut cursor) = d.read_cursor(0, Some(0));
    let mut p = pointer.then(|| Pointer::new(&mut s, cursor.x, cursor.y));

    d.wait_frame();
    d.draw(&mut s, When::Tick);
    // The scene's first frame is drawn whole and may take longer than a
    // frame; the measured frames start from the tick after it, so the
    // figures count only ticks missed between animation frames.
    d.wait_frame();

    let (mut late, mut compose, mut present, mut damage) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut skipped = 0;
    let (mut first_start, mut last_start) = (0, 0);
    let span = (w - 420).max(1);
    for i in 0..frames {
        // Until the tick: the pointer moves as soon as the mouse does.
        while let Some(p) = p.as_mut() {
            let (now, next) = (sys::now(), d.next_frame_start());
            if now >= next {
                break;
            }
            let wait = ((u128::from(next - now) * 10_000_000) / u128::from(sys::frequency())) as i64;
            let (_, c) = d.read_cursor(cursor.serial, Some(-wait.max(1)));
            cursor = c;
            if p.follow(&mut s, &c) {
                d.draw(&mut s, When::Now);
            }
        }
        let f = d.wait_frame();
        if i == 0 {
            first_start = f.start;
        }
        last_start = f.start;
        let t0 = sys::now();
        s.move_to(mover, 30 + tri(i * 7, span) as i32, 300 + tri(i * 3, 120) as i32);
        s.set_opacity(glass, (140 + tri(i * 4, 115)) as u8);
        let fill = (i + 1) * 400 / frames.max(1);
        if let Some(img) = s.image_mut(bar) {
            img.fill_rect(Rect::new(0, 0, fill as i32, 12), ACCENT);
        }
        s.damage_content(bar, Rect::new(0, 0, fill as i32, 12));
        let changed = sys::now() - t0;
        let g = d.draw(&mut s, When::Tick);
        late.push(sys::us(t0.saturating_sub(f.start)));
        compose.push(sys::us(changed + g.compose));
        present.push(sys::us(g.present));
        damage.push(g.region.area());
        skipped += f.skipped;
    }
    if report {
        // Frames shown per second of frame ticks: 60 when no tick is missed.
        let fps = f64::from(frames.saturating_sub(1)) * sys::frequency() as f64 / (last_start - first_start).max(1) as f64;
        say!(
            "OPOS-METRIC gui_animation frames={frames} skipped={skipped} fps={fps:.1} late_us_avg={} late_us_max={} compose_us_avg={} compose_us_p99={} compose_us_max={} present_us_avg={} present_us_max={} damage_kpx_avg={}",
            avg(&late),
            pct(&late, 100),
            avg(&compose),
            pct(&compose, 99),
            pct(&compose, 100),
            avg(&present),
            pct(&present, 100),
            avg(&damage) / 1000
        );
        // The whole screen, composed and presented (the worst case).
        let reps = 5;
        let (mut px, mut compose, mut present) = (0, 0, 0);
        for _ in 0..reps {
            s.damage_all();
            let g = d.draw(&mut s, When::Tick);
            px += s.stats.pixels_drawn;
            compose += g.compose;
            present += g.present;
        }
        let cu = sys::us(compose) / reps;
        let pu = sys::us(present) / reps;
        say!(
            "OPOS-METRIC gui_full_frame width={w} height={h} compose_us={cu} present_us={pu} layer_mpix_per_s={} overdraw_pct={}",
            px / sys::us(compose).max(1),
            px * 100 / (u64::from(w) * u64::from(h) * reps)
        );
    }
    0
}

/// Background of the windows scene.
const DESK: u32 = 0xFF20_3040;

/// Applies the kernel's scene, a frame per tick, until it has not changed
/// for 100 ms and no window is animating.
fn settle(d: &mut Display, s: &mut Scene, win: &mut Windows) {
    loop {
        let wait = if win.animating() { None } else { Some(-1_000_000) };
        if !win.update(s, wait, d.current_frame()) && !win.animating() {
            break;
        }
        d.wait_frame();
        d.draw(s, When::Tick);
    }
}

/// The windows scene: real windows of a Windows program (`program`, a
/// command line), composed from the kernel's scene. The program draws its
/// windows, pumps its messages and sets the event `OpGuiPainted`; the
/// compositor applies the scene until it stops changing and shows it
/// (`OPOS-GUI-SHOT windows`); then it sets `OpGuiAnimate`, and the program
/// moves a window and repaints part of another each step until it exits,
/// while the compositor measures its frames (OPOS-METRIC gui_windows).
pub fn windows_scene(d: &mut Display, program: &str) -> u32 {
    let (w, h) = (d.width(), d.height());
    let mut s = Scene::new(w, h, DESK);
    let mut win = Windows::new(d.handle, Rect::new(0, 0, w as i32, h as i32));
    let painted = sys::named_event("OpGuiPainted");
    let animate = sys::named_event("OpGuiAnimate");
    let animated = sys::named_event("OpGuiAnimated");
    let close = sys::named_event("OpGuiClose");
    if painted == 0 || animate == 0 || animated == 0 || close == 0 {
        say!("opcomp: FAILED: cannot make the windows scene's events");
        return 1;
    }
    let proc_ = sys::spawn(program);
    if proc_ == 0 {
        say!("opcomp: FAILED: cannot start {program}");
        return 1;
    }
    d.wait_frame();
    s.damage_all();
    d.draw(&mut s, When::Tick);
    // Until the program has drawn its windows: one frame per tick.
    let mut frames = 0;
    while !sys::signalled(painted) {
        if let Some(code) = sys::exit_code(proc_) {
            say!("opcomp: FAILED: {program} ended before drawing its windows (exit {code:#x})");
            return 1;
        }
        frames += 1;
        if frames > 60 * 120 {
            say!("opcomp: FAILED: {program} did not draw its windows in two minutes");
            return 1;
        }
        d.wait_frame();
        win.update(&mut s, None, d.frame);
        d.draw(&mut s, When::Tick);
    }
    // Then until the scene stops changing (100 ms without a change) and
    // the windows have opened.
    settle(d, &mut s, &mut win);
    d.wait_frame();
    d.draw(&mut s, When::Tick);
    say!("opcomp: windows scene: {} windows", win.count());
    shot("windows");

    // The program animates (a window moves over another, a progress bar
    // fills); every frame applies what changed.
    sys::set_event(animate);
    let (mut compose, mut damage, mut layers) = (Vec::new(), Vec::new(), Vec::new());
    let mut skipped = 0;
    let mut ticks = 0;
    let mut failures = 0;
    while !sys::signalled(animated) {
        if let Some(c) = sys::exit_code(proc_) {
            say!("opcomp: FAILED: {program} ended while animating (exit {c:#x})");
            return 1;
        }
        ticks += 1;
        if ticks > 60 * 120 {
            say!("opcomp: FAILED: {program} did not finish animating in two minutes");
            return 1;
        }
        let f = d.wait_frame();
        let t0 = sys::now();
        let changed = win.update(&mut s, None, d.frame);
        let applied = sys::now() - t0;
        let g = d.draw(&mut s, When::Tick);
        if changed && !g.region.is_empty() {
            compose.push(sys::us(applied + g.compose));
            damage.push(g.region.area());
            layers.push(win.count() as u64);
            skipped += f.skipped;
        }
    }
    // The last changes, then the screen as damage-limited frames left it.
    settle(d, &mut s, &mut win);
    d.wait_frame();
    d.draw(&mut s, When::Tick);
    let incremental = d.picture();
    // The whole screen with the windows, composed (the worst case); it
    // must equal what the damage-limited frames left.
    let reps = 5;
    let mut full = 0;
    for _ in 0..reps {
        s.damage_all();
        full += d.draw(&mut s, When::Tick).compose;
    }
    let full = sys::us(full) / reps;
    let whole = d.picture();
    if whole != incremental {
        let n = whole.iter().zip(&incremental).filter(|(a, b)| a != b).count();
        say!("opcomp: FAILED: after the animation the damage-limited frame differs from the full redraw in {n} pixels");
        failures += 1;
    }
    shot("windows-moved");
    // The program closes its windows and ends.
    sys::set_event(close);
    let mut code = None;
    for _ in 0..60 * 30 {
        d.wait_frame();
        win.update(&mut s, None, d.frame);
        d.draw(&mut s, When::Tick);
        code = sys::exit_code(proc_);
        if code.is_some() {
            break;
        }
    }
    say!(
        "OPOS-METRIC gui_windows frames={} skipped={skipped} compose_us_avg={} compose_us_p99={} compose_us_max={} damage_kpx_avg={} full_compose_us={full} windows={}",
        compose.len(),
        avg(&compose),
        pct(&compose, 99),
        pct(&compose, 100),
        avg(&damage) / 1000,
        layers.first().copied().unwrap_or(0)
    );
    win.clear(&mut s);
    sys::close(proc_);
    failures
        + match code {
            Some(0) => 0,
            Some(c) => {
                say!("opcomp: FAILED: {program} exited with {c:#x}");
                1
            }
            None => {
                say!("opcomp: FAILED: {program} did not end");
                1
            }
        }
}

/// Moves of a drag in the input scene; each is a tenth of the whole.
const DRAG_STEPS: i32 = 10;

/// The input scene's state: a program's window and the pointer, driven by
/// input the harness injects.
struct Driven<'a> {
    d: &'a mut Display,
    s: Scene,
    win: Windows,
    p: Pointer,
    c: CursorInfo,
    failures: u32,
    /// When a change of the windows was last seen.
    seen: u64,
}

impl Driven<'_> {
    /// Waits up to `wait` (100 ns units) for the cursor to change, then
    /// applies what changed (the cursor, the windows, the cursor kept on
    /// top of them) and presents it. Returns whether anything changed.
    fn step(&mut self, wait: i64) -> bool {
        // While a window animates, a look at least twice a frame.
        let wait = if self.win.animating() { wait.min(80_000) } else { wait };
        let (_, c) = self.d.read_cursor(self.c.serial, Some(-wait.max(1)));
        let mut changed = false;
        if c.serial != self.c.serial {
            self.c = c;
            changed |= self.p.follow(&mut self.s, &c);
            changed |= self.win.pointer(&mut self.s, c.x, c.y, c.buttons != 0);
        }
        if self.win.update(&mut self.s, None, self.d.current_frame()) {
            self.seen = sys::now();
            self.p.keep_on_top(&mut self.s);
            changed = true;
        }
        if changed {
            self.d.draw(&mut self.s, When::Now);
        }
        changed
    }

    /// Steps until `done` (10 s at most: then a failure).
    fn until(&mut self, what: &str, done: impl Fn(&Self) -> bool) -> bool {
        let end = sys::now() + 10 * sys::frequency();
        while !done(self) {
            if sys::now() >= end {
                say!("opcomp: FAILED: input scene: {what} (cursor at {},{} buttons {:#x}, window {:?})", self.c.x, self.c.y, self.c.buttons, self.win.first_rect());
                self.failures += 1;
                return false;
            }
            self.step(20_000);
        }
        true
    }

    /// Steps until nothing has changed for 150 ms (10 s at most).
    fn quiet(&mut self) {
        let freq = sys::frequency();
        let end = sys::now() + 10 * freq;
        let mut last = sys::now();
        while sys::now() < end && sys::now() - last < freq * 150 / 1000 {
            if self.step(20_000) {
                last = sys::now();
            }
        }
    }

    fn rect(&self) -> [i32; 4] {
        self.win.first_rect().unwrap_or([0; 4])
    }

    /// The pixel at (x, y) of the last frame (0 off the screen).
    fn pixel(&self, x: i32, y: i32) -> u32 {
        let (w, h) = (self.d.width() as i32, self.d.height() as i32);
        if x < 0 || y < 0 || x >= w || y >= h {
            return 0;
        }
        self.d.picture()[(y * w + x) as usize]
    }

    /// Moves the cursor to (x, y) with relative moves of at most 200
    /// pixels each way (QEMU's PS/2 mouse sends a few packets per event
    /// and keeps the rest of a longer move for the next one).
    fn move_to(&mut self, x: i32, y: i32) {
        while (self.c.x, self.c.y) != (x, y) {
            let (dx, dy) = ((x - self.c.x).clamp(-200, 200), (y - self.c.y).clamp(-200, 200));
            let want = (self.c.x + dx, self.c.y + dy);
            say!("OPOS-INJECT rel:{dx}:{dy}");
            if !self.until("the cursor did not get where it was sent", |s| (s.c.x, s.c.y) == want) {
                return;
            }
        }
    }

    /// Presses the left button at (x, y), moves it by (dx, dy) in
    /// DRAG_STEPS moves, each until the window's rectangle is `want(i)`
    /// for the i-th, and lets go. Returns, for each move, the time from
    /// its time stamp to the raw input thread's routing, to the scene
    /// showing the window where it went, and to the present (µs).
    fn drag(&mut self, what: &str, x: i32, y: i32, dx: i32, dy: i32, want: impl Fn(i32) -> [i32; 4]) -> Vec<(u64, u64, u64)> {
        self.move_to(x, y);
        say!("OPOS-INJECT btn:left:down");
        self.until("the left button did not go down", |s| s.c.buttons == abi::BUTTON_LEFT);
        let mut times = Vec::new();
        for i in 1..=DRAG_STEPS {
            say!("OPOS-INJECT rel:{}:{}", dx / DRAG_STEPS, dy / DRAG_STEPS);
            let target = want(i);
            if !self.until(what, |s| s.rect() == target) {
                break;
            }
            let us = |t: u64| sys::us(t.saturating_sub(self.c.time));
            times.push((us(self.c.routed), us(self.seen), us(sys::now())));
        }
        say!("OPOS-INJECT btn:left:up");
        self.until("the left button did not go up", |s| s.c.buttons == 0);
        self.quiet();
        times
    }
}

/// The input scene: a Windows program's window (`program`, a command
/// line: desktop/tests/programs/wininput.c) driven by input the harness
/// injects into QEMU's PS/2 mouse and keyboard. The compositor moves the
/// cursor onto the caption and drags the window by (80, 60) in ten moves
/// (`input-moved`), sizes it by its bottom-right corner by (60, 40)
/// (`input-sized`), clicks the program's pad and types "Hello1"
/// (`input-typed`), then closes the window with Alt+F4 and waits for the
/// program to end. The window's rectangle is waited for after each move;
/// the time from each move's time stamp to the present that shows the
/// window there is OPOS-METRIC gui_drag_latency. The program prints what
/// it got, which the harness checks.
pub fn input_scene(d: &mut Display, program: &str) -> u32 {
    let (w, h) = (d.width(), d.height());
    let mut s = Scene::new(w, h, DESK);
    let mut win = Windows::new(d.handle, Rect::new(0, 0, w as i32, h as i32));
    let painted = sys::named_event("OpGuiInputPainted");
    if painted == 0 {
        say!("opcomp: FAILED: cannot make the input scene's event");
        return 1;
    }
    let proc_ = sys::spawn(program);
    if proc_ == 0 {
        say!("opcomp: FAILED: cannot start {program}");
        return 1;
    }
    let (_, c) = d.read_cursor(0, Some(0));
    let p = Pointer::new(&mut s, c.x, c.y);
    win.pointer(&mut s, c.x, c.y, c.buttons != 0);
    d.wait_frame();
    s.damage_all();
    d.draw(&mut s, When::Tick);
    let mut r = Driven { d, s, win, p, c, failures: 0, seen: 0 };
    let end = sys::now() + 120 * sys::frequency();
    while !sys::signalled(painted) {
        if sys::exit_code(proc_).is_some() || sys::now() >= end {
            say!("opcomp: FAILED: {program} did not draw its window");
            sys::close(proc_);
            return 1;
        }
        r.step(160_000);
    }
    r.quiet();
    let r0 = r.rect();
    say!("opcomp: input scene: window at {r0:?}");
    shot("input-start");

    // A drag of the caption: the window follows each move.
    let mut lat = r.drag("the window did not follow the drag", r0[0] + 120, r0[1] + 15, 80, 60, |i| {
        [r0[0] + 8 * i, r0[1] + 6 * i, r0[2] + 8 * i, r0[3] + 6 * i]
    });
    shot("input-moved");
    // The bottom-right corner: the window grows with each move.
    let r1 = r.rect();
    lat.extend(r.drag("the window did not follow the size", r1[2] - 4, r1[3] - 4, 60, 40, |i| [r1[0], r1[1], r1[2] + 6 * i, r1[3] + 4 * i]));
    shot("input-sized");
    // A click on the pad (client 60, 60), then keys.
    let r2 = r.rect();
    // A point of the pad away from the cursor, whose colour the click
    // changes.
    let (px, py) = (r2[0] + 8 + 110, r2[1] + 31 + 30);
    let before = r.pixel(px, py);
    r.move_to(r2[0] + 8 + 60, r2[1] + 31 + 60);
    // (Down and up in one injection would reach the PS/2 mouse as one
    // packet with the button up.)
    say!("OPOS-INJECT btn:left:down");
    r.until("the left button did not go down", |s| s.c.buttons == abi::BUTTON_LEFT);
    say!("OPOS-INJECT btn:left:up");
    r.until("the left button did not go up", |s| s.c.buttons == 0);
    // Until the program's repaint after the click is on the screen (on a
    // busy host it can take longer than a quiet spell), then quiet.
    r.until("the click's repaint did not reach the screen", |s| s.pixel(px, py) != before);
    r.quiet();
    let keys = r.c.keys;
    say!("OPOS-INJECT key:shift:down key:h key:shift:up type:ello1");
    r.until("the keys did not come", |s| s.c.keys >= keys + 14);
    r.quiet();
    shot("input-typed");
    // Alt+F4 closes the window; the program ends.
    say!("OPOS-INJECT key:alt:down key:f4 key:alt:up");
    let end = sys::now() + 10 * sys::frequency();
    let mut code = None;
    while sys::now() < end {
        r.step(160_000);
        code = sys::exit_code(proc_);
        if code.is_some() {
            break;
        }
    }
    r.quiet();
    sys::close(proc_);
    match code {
        Some(0) => {}
        Some(c) => {
            say!("opcomp: FAILED: {program} exited with {c:#x}");
            r.failures += 1;
        }
        None => {
            say!("opcomp: FAILED: Alt+F4 did not end {program}");
            r.failures += 1;
        }
    }
    let total: Vec<u64> = lat.iter().map(|t| t.2).collect();
    let route: Vec<u64> = lat.iter().map(|t| t.0).collect();
    let seen: Vec<u64> = lat.iter().map(|t| t.1).collect();
    say!(
        "OPOS-METRIC gui_drag_latency moves={} us_avg={} us_p50={} us_max={} route_us_avg={} scene_us_avg={}",
        total.len(),
        avg(&total),
        pct(&total, 50),
        pct(&total, 100),
        avg(&route),
        avg(&seen)
    );
    r.win.clear(&mut r.s);
    r.failures
}

/// The text scene: a Windows program's window of text (`program`, a
/// command line; desktop/tests/programs/wintext.c), shown once the
/// program has drawn it and the scene has stopped changing (`OPOS-GUI-SHOT
/// text`). The program measures its text drawing itself (OPOS-METRIC
/// text_glyphs and text_textout); it sets `OpGuiTextPainted` when its
/// window is drawn and closes it at `OpGuiTextClose`.
pub fn text_scene(d: &mut Display, program: &str) -> u32 {
    let (w, h) = (d.width(), d.height());
    let mut s = Scene::new(w, h, DESK);
    let mut win = Windows::new(d.handle, Rect::new(0, 0, w as i32, h as i32));
    let painted = sys::named_event("OpGuiTextPainted");
    let close = sys::named_event("OpGuiTextClose");
    if painted == 0 || close == 0 {
        say!("opcomp: FAILED: cannot make the text scene's events");
        return 1;
    }
    let proc_ = sys::spawn(program);
    if proc_ == 0 {
        say!("opcomp: FAILED: cannot start {program}");
        return 1;
    }
    d.wait_frame();
    s.damage_all();
    d.draw(&mut s, When::Tick);
    let mut frames = 0;
    while !sys::signalled(painted) {
        if let Some(code) = sys::exit_code(proc_) {
            say!("opcomp: FAILED: {program} ended before drawing its window (exit {code:#x})");
            return 1;
        }
        frames += 1;
        if frames > 60 * 120 {
            say!("opcomp: FAILED: {program} did not draw its window in two minutes");
            return 1;
        }
        d.wait_frame();
        win.update(&mut s, None, d.frame);
        d.draw(&mut s, When::Tick);
    }
    settle(d, &mut s, &mut win);
    d.wait_frame();
    d.draw(&mut s, When::Tick);
    shot("text");
    sys::set_event(close);
    let mut code = None;
    for _ in 0..60 * 30 {
        d.wait_frame();
        win.update(&mut s, None, d.frame);
        d.draw(&mut s, When::Tick);
        code = sys::exit_code(proc_);
        if code.is_some() {
            break;
        }
    }
    win.clear(&mut s);
    sys::close(proc_);
    match code {
        Some(0) => 0,
        Some(c) => {
            say!("opcomp: FAILED: {program} exited with {c:#x}");
            1
        }
        None => {
            say!("opcomp: FAILED: {program} did not end");
            1
        }
    }
}

/// Puts programs and the shell in the light or the dark mode
/// (`opshell mode`, as `Run::mode`), applying the scene meanwhile: until
/// it has ended and the compositor has the mode, then until the scene is
/// quiet. Whether it went well.
fn switch_mode(d: &mut Display, s: &mut Scene, win: &mut Windows, light: bool) -> bool {
    let modes = opos_winabi::user::DS_LIGHT_APPS | opos_winabi::user::DS_LIGHT_SYSTEM;
    let want = if light { modes } else { 0 };
    let p = sys::spawn(if light { "opshell mode light" } else { "opshell mode dark" });
    if p == 0 {
        say!("opcomp: FAILED: cannot start opshell mode");
        return false;
    }
    let mut code = None;
    for _ in 0..60 * 30 {
        d.wait_frame();
        win.update(s, None, d.frame);
        d.draw(s, When::Tick);
        code = sys::exit_code(p);
        if code.is_some() && win.desktop() & modes == want {
            break;
        }
    }
    sys::close(p);
    if code != Some(0) || win.desktop() & modes != want {
        say!("opcomp: FAILED: opshell mode {} (exit {code:?}): the compositor has desktop settings {:#x}", if light { "light" } else { "dark" }, win.desktop());
        return false;
    }
    settle(d, s, win);
    true
}

/// Shows shot `name` of the scene as it is now.
fn shot_now(d: &mut Display, s: &mut Scene, name: &str) {
    d.wait_frame();
    d.draw(s, When::Tick);
    shot(name);
}

/// Applies the scene until `e` is set (a program's sign), failing after
/// two minutes or if the program ends first.
fn until_set(d: &mut Display, s: &mut Scene, win: &mut Windows, e: usize, proc_: usize, program: &str, what: &str) -> bool {
    let mut frames = 0;
    while !sys::signalled(e) {
        if let Some(code) = sys::exit_code(proc_) {
            say!("opcomp: FAILED: {program} ended before {what} (exit {code:#x})");
            return false;
        }
        frames += 1;
        if frames > 60 * 120 {
            say!("opcomp: FAILED: {program} did not {what} in two minutes");
            return false;
        }
        d.wait_frame();
        win.update(s, None, d.frame);
        d.draw(s, When::Tick);
    }
    true
}

/// The menus and dialogs scenes, in order.
const DIALOG_SCENES: [&str; 10] = [
    "menus",
    "menus-system",
    "dialog",
    "msgbox-info",
    "msgbox-question",
    "msgbox-error",
    "comdlg-color",
    "comdlg-font",
    "comdlg-open-several",
    "comdlg-print",
];

/// The menus and dialogs scenes: a Windows program's window (`program`, a
/// command line; desktop/tests/programs/windlg.c) with its menu bar's
/// File menu and the Recent submenu open (`menus`), its system menu open
/// (`menus-system`), a dialog from a resource template (`dialog`) and
/// three message boxes (`msgbox-info`, `msgbox-question`,
/// `msgbox-error`), and comdlg32's Color, Font and Open (several files
/// chosen) dialogs and PrintDlg's box with no printer (`comdlg-color`,
/// `comdlg-font`, `comdlg-open-several`, `comdlg-print`). The program sets `OpGuiDlgReady<n>` when state n is
/// drawn, closes it at `OpGuiDlgNext<n>`, and ends after the last. The
/// open menus and the dialog are shown in the light mode too
/// (`menus-light`, `dialog-light`: `opshell mode light` while they are
/// open, then dark again).
pub fn dialogs_scene(d: &mut Display, program: &str) -> u32 {
    let (w, h) = (d.width(), d.height());
    let mut s = Scene::new(w, h, DESK);
    let mut win = Windows::new(d.handle, Rect::new(0, 0, w as i32, h as i32));
    let mut ready = Vec::new();
    let mut next = Vec::new();
    for n in 1..=DIALOG_SCENES.len() {
        ready.push(sys::named_event(&alloc::format!("OpGuiDlgReady{n}")));
        next.push(sys::named_event(&alloc::format!("OpGuiDlgNext{n}")));
    }
    if ready.iter().chain(&next).any(|&e| e == 0) {
        say!("opcomp: FAILED: cannot make the dialogs scene's events");
        return 1;
    }
    let proc_ = sys::spawn(program);
    if proc_ == 0 {
        say!("opcomp: FAILED: cannot start {program}");
        return 1;
    }
    d.wait_frame();
    s.damage_all();
    d.draw(&mut s, When::Tick);
    for (k, name) in DIALOG_SCENES.iter().enumerate() {
        if !until_set(d, &mut s, &mut win, ready[k], proc_, program, &alloc::format!("show its {name} state")) {
            return 1;
        }
        settle(d, &mut s, &mut win);
        d.wait_frame();
        d.draw(&mut s, When::Tick);
        shot(name);
        // The menus and the dialog in the light mode too, switched while
        // they are open.
        if matches!(*name, "menus" | "dialog") {
            if !switch_mode(d, &mut s, &mut win, true) {
                return 1;
            }
            shot_now(d, &mut s, &alloc::format!("{name}-light"));
            if !switch_mode(d, &mut s, &mut win, false) {
                return 1;
            }
        }
        sys::set_event(next[k]);
    }
    let mut code = None;
    for _ in 0..60 * 30 {
        d.wait_frame();
        win.update(&mut s, None, d.frame);
        d.draw(&mut s, When::Tick);
        code = sys::exit_code(proc_);
        if code.is_some() {
            break;
        }
    }
    win.clear(&mut s);
    sys::close(proc_);
    for e in ready.into_iter().chain(next) {
        sys::close(e);
    }
    match code {
        Some(0) => 0,
        Some(c) => {
            say!("opcomp: FAILED: {program} exited with {c:#x}");
            1
        }
        None => {
            say!("opcomp: FAILED: {program} did not end");
            1
        }
    }
}

/// The controls scene: a Windows program's window of user32's standard
/// controls (`program`, a command line; desktop/tests/programs/winctl.c)
/// in their main states, shown once it is drawn (`OPOS-GUI-SHOT
/// controls`); then the program drops a combo box's list, a window of its
/// own over the others (`controls-dropped`); in between, the controls in
/// the light mode (`controls-light`). The program sets
/// `OpGuiCtlPainted` and `OpGuiCtlDropped` when it has drawn each, drops
/// the list at `OpGuiCtlDrop` and closes its window at `OpGuiCtlClose`.
pub fn controls_scene(d: &mut Display, program: &str) -> u32 {
    let (w, h) = (d.width(), d.height());
    let mut s = Scene::new(w, h, DESK);
    let mut win = Windows::new(d.handle, Rect::new(0, 0, w as i32, h as i32));
    let painted = sys::named_event("OpGuiCtlPainted");
    let drop = sys::named_event("OpGuiCtlDrop");
    let dropped = sys::named_event("OpGuiCtlDropped");
    let close = sys::named_event("OpGuiCtlClose");
    if painted == 0 || drop == 0 || dropped == 0 || close == 0 {
        say!("opcomp: FAILED: cannot make the controls scene's events");
        return 1;
    }
    let proc_ = sys::spawn(program);
    if proc_ == 0 {
        say!("opcomp: FAILED: cannot start {program}");
        return 1;
    }
    d.wait_frame();
    s.damage_all();
    d.draw(&mut s, When::Tick);
    if !until_set(d, &mut s, &mut win, painted, proc_, program, "draw its window") {
        return 1;
    }
    settle(d, &mut s, &mut win);
    d.wait_frame();
    d.draw(&mut s, When::Tick);
    shot("controls");
    // The light mode, switched while the program runs; then dark again.
    if !switch_mode(d, &mut s, &mut win, true) {
        return 1;
    }
    shot_now(d, &mut s, "controls-light");
    if !switch_mode(d, &mut s, &mut win, false) {
        return 1;
    }
    sys::set_event(drop);
    if !until_set(d, &mut s, &mut win, dropped, proc_, program, "drop its combo box's list") {
        return 1;
    }
    settle(d, &mut s, &mut win);
    d.wait_frame();
    d.draw(&mut s, When::Tick);
    shot("controls-dropped");
    sys::set_event(close);
    let mut code = None;
    for _ in 0..60 * 30 {
        d.wait_frame();
        win.update(&mut s, None, d.frame);
        d.draw(&mut s, When::Tick);
        code = sys::exit_code(proc_);
        if code.is_some() {
            break;
        }
    }
    win.clear(&mut s);
    sys::close(proc_);
    match code {
        Some(0) => 0,
        Some(c) => {
            say!("opcomp: FAILED: {program} exited with {c:#x}");
            1
        }
        None => {
            say!("opcomp: FAILED: {program} did not end");
            1
        }
    }
}
