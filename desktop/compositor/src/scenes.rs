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
//!   step with an `OPOS-INJECT <spec>` line and waits for its events):
//!   at the centre, after three moves, pushed into the top-left corner and
//!   the bottom-right edge (where it stays on the screen), and pressing a
//!   button that lights up while the left button is down. The shot lines
//!   say where the hot spot is (`cursor=x,y`), which rectangle holds
//!   something other than the background (`exclude=`) and whether the
//!   cursor must be the only other thing on the screen (`bbox`).
//!
//! After the shots the compositor checks wheel turns and keys, then
//! measures input-to-present latency over 30 injected moves.
//!
//! All motion is computed from the frame's index or the injected input,
//! never from time, so every screenshot is the same on every run.

use crate::display::Display;
use crate::pointer::Pointer;
use crate::windows::Windows;
use crate::{say, sys};
use core::fmt;
use alloc::vec::Vec;
use opos_gfx::pixel::premultiply;
use opos_gfx::{Content, Image, Rect, Scene};
use opos_winabi::gui::{self as abi, InputEvent};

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

/// Prints the marker and waits for the harness's Enter.
fn shot(name: &str) {
    say!("OPOS-GUI-SHOT {name}");
    sys::read_line();
}

/// `opcomp test [program]`: the screenshot scenes and the frame-time
/// test; with a program, the windows scene after them.
pub fn run_tests(program: &str) -> u32 {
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
    let g = scene.compose(&mut d.target());
    d.present(&g);
    shot("layers");

    let mut drawn = 0u64;
    for i in 0..10 {
        d.wait_frame();
        damage_step(&mut scene, &ids, i);
        let g = scene.compose(&mut d.target());
        drawn += g.area();
        d.present(&g);
    }
    let incremental = d.back.clone();
    say!("opcomp: damage scene: 10 steps redrew {} pixels ({}% of 10 full frames)", drawn, drawn * 10 / (u64::from(d.width()) * u64::from(d.height())));
    shot("damage");
    d.wait_frame();
    let g = scene.compose_full(&mut d.target());
    d.present(&g);
    if d.back != incremental {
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
    say!("OPOS-GUI-DONE failures={failures}");
    failures
}

/// `opcomp` alone: the animation for ten seconds, with the pointer.
pub fn demo() -> u32 {
    match Display::acquire() {
        Ok(mut d) => {
            say!("opcomp: move the mouse; Esc ends the demo");
            animation(&mut d, 600, false, true)
        }
        Err(s) => {
            say!("opcomp: cannot own the display: {:#010x}", s as u32);
            1
        }
    }
}

/// What the injected events of a step added up to.
#[derive(Default)]
struct Got {
    dx: i32,
    dy: i32,
    transitions: u16,
    wheel: i32,
    /// (scan code, flags) of each key event.
    keys: Vec<(u16, u16)>,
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
    /// (event time, read returned, present done) of each event, for the
    /// latency test.
    times: Vec<(u64, u64, u64)>,
}

impl Cursor<'_> {
    /// Asks the harness to inject `spec` and handles input until `done`
    /// says the step's events have all come (10 s at most). Moves are
    /// drawn and presented as soon as they arrive.
    fn inject(&mut self, spec: fmt::Arguments, done: impl Fn(&Got) -> bool) -> Got {
        say!("OPOS-INJECT {spec}");
        let mut got = Got::default();
        let freq = sys::frequency();
        let end = sys::now() + 10 * freq;
        let mut buf = [InputEvent::default(); 16];
        while !done(&got) {
            let now = sys::now();
            if now >= end {
                say!("opcomp: FAILED: {spec}: the events did not come (got dx={} dy={} transitions={:#x} wheel={} keys={:?})", got.dx, got.dy, got.transitions, got.wheel, got.keys);
                self.failures += 1;
                return got;
            }
            let wait = ((u128::from(end - now) * 10_000_000) / u128::from(freq)) as i64;
            let (_, n) = self.d.read_input(&mut buf, Some(-wait.max(1)));
            let woke = sys::now();
            let mut changed = false;
            for e in &buf[..n] {
                if e.kind == abi::INPUT_KEYBOARD {
                    got.keys.push((e.code, e.flags));
                    continue;
                }
                got.dx += e.x;
                got.dy += e.y;
                got.transitions |= e.code;
                got.wheel += i32::from(e.wheel);
                changed |= self.p.apply(&mut self.s, e);
                if e.code & abi::MOUSE_LEFT_DOWN != 0 && self.button_rect.contains_point(self.p.x, self.p.y) {
                    self.s.set_content(self.button, Content::Solid(ACCENT));
                    self.pressed = true;
                    changed = true;
                }
                if e.code & abi::MOUSE_LEFT_UP != 0 && self.pressed {
                    self.s.set_content(self.button, Content::Solid(BODY));
                    self.pressed = false;
                    changed = true;
                }
            }
            if changed {
                let g = self.s.compose(&mut self.d.target());
                self.d.present_now(&g);
            }
            let presented = sys::now();
            for e in &buf[..n] {
                self.times.push((e.time, woke, presented));
            }
        }
        got
    }

    /// Injects a relative move and checks where the hot spot ends up.
    fn move_by(&mut self, dx: i32, dy: i32) {
        self.inject(format_args!("rel:{dx}:{dy}"), |g| (g.dx, g.dy) == (dx, dy));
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
            "OPOS-GUI-SHOT {name} cursor={},{} exclude={},{},{},{}{}",
            self.p.x,
            self.p.y,
            r.x0,
            r.y0,
            r.x1,
            r.y1,
            if bbox { " bbox" } else { "" }
        );
        sys::read_line();
    }
}

/// The cursor scenes, then wheel turns and keys, then input-to-present
/// latency.
fn cursor_tests(d: &mut Display) -> u32 {
    let (w, h) = (d.width() as i32, d.height() as i32);
    let mut s = Scene::new(w as u32, h as u32, CURSOR_BG);
    let button_rect = Rect::new(w / 2 + 200, h / 2 + 100, 200, 120);
    let button = s.add(button_rect, Content::Solid(BODY), 255, 12);
    let p = Pointer::new(&mut s, w / 2, h / 2);
    // Input from before the scene is not part of it.
    let mut buf = [InputEvent::default(); 16];
    while d.read_input(&mut buf, Some(0)).1 > 0 {}
    d.wait_frame();
    let g = s.compose_full(&mut d.target());
    d.present(&g);
    let model = (p.x, p.y);
    let mut c = Cursor { d, s, p, button, button_rect, pressed: false, model, failures: 0, times: Vec::new() };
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
    c.inject(format_args!("btn:left:down"), |g| g.transitions == abi::MOUSE_LEFT_DOWN);
    if !c.pressed || c.p.buttons != abi::BUTTON_LEFT {
        say!("opcomp: FAILED: the left button did not press the button (buttons {:#x})", c.p.buttons);
        c.failures += 1;
    }
    c.shot("cursor-press", false);
    c.inject(format_args!("btn:left:up"), |g| g.transitions == abi::MOUSE_LEFT_UP);
    if c.pressed || c.p.buttons != 0 {
        say!("opcomp: FAILED: the left button stayed down");
        c.failures += 1;
    }
    // Wheel turns and keys reach the compositor too.
    let g = c.inject(format_args!("wheel:up:2"), |g| g.wheel >= 240);
    let g2 = c.inject(format_args!("wheel:down"), |g| g.wheel <= -120);
    if (g.wheel, g.transitions, g2.wheel) != (240, abi::MOUSE_WHEEL, -120) {
        say!("opcomp: FAILED: wheel {} ({:#x}) and {} instead of 240 and -120", g.wheel, g.transitions, g2.wheel);
        c.failures += 1;
    }
    let k = c.inject(format_args!("key:esc"), |g| g.keys.len() >= 2);
    if k.keys != [(1, 0), (1, abi::KEY_BREAK)] {
        say!("opcomp: FAILED: Esc arrived as {:?}", k.keys);
        c.failures += 1;
    }

    // Input-to-present latency: one small move at a time, each presented
    // as soon as it arrives.
    c.times.clear();
    for i in 0..LATENCY_MOVES {
        let sign = if i % 2 == 0 { 1 } else { -1 };
        c.move_by(3 * sign, 2 * sign);
    }
    let us = |a: u64, b: u64| sys::us(b.saturating_sub(a));
    let total: Vec<u64> = c.times.iter().map(|t| us(t.0, t.2)).collect();
    let wake: Vec<u64> = c.times.iter().map(|t| us(t.0, t.1)).collect();
    let draw: Vec<u64> = c.times.iter().map(|t| us(t.1, t.2)).collect();
    if total.len() != LATENCY_MOVES as usize {
        say!("opcomp: FAILED: {} events for {} moves", total.len(), LATENCY_MOVES);
        c.failures += 1;
    }
    say!(
        "OPOS-METRIC gui_input_latency events={} us_avg={} us_p50={} us_max={} wake_us_avg={} draw_us_avg={}",
        total.len(),
        avg(&total),
        pct(&total, 50),
        pct(&total, 100),
        avg(&wake),
        avg(&draw)
    );
    c.failures
}

fn avg(v: &[u64]) -> u64 {
    if v.is_empty() { 0 } else { v.iter().sum::<u64>() / v.len() as u64 }
}

fn pct(v: &[u64], p: usize) -> u64 {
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
    let mut p = pointer.then(|| Pointer::new(&mut s, w as i32 / 2, h as i32 / 2));
    let mut events = [InputEvent::default(); 16];

    d.wait_frame();
    let g = s.compose(&mut d.target());
    d.present(&g);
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
            let (_, n) = d.read_input(&mut events, Some(-wait.max(1)));
            let mut moved = false;
            for e in &events[..n] {
                if e.kind == abi::INPUT_KEYBOARD && e.code == 1 && e.flags & abi::KEY_BREAK == 0 {
                    return 0;
                }
                moved |= p.apply(&mut s, e);
            }
            if moved {
                let g = s.compose(&mut d.target());
                d.present_now(&g);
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
        let g = s.compose(&mut d.target());
        let t1 = sys::now();
        d.present(&g);
        let t2 = sys::now();
        late.push(sys::us(t0.saturating_sub(f.start)));
        compose.push(sys::us(t1 - t0));
        present.push(sys::us(t2 - t1));
        damage.push(g.area());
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
        let t0 = sys::now();
        let mut px = 0;
        for _ in 0..reps {
            s.compose_full(&mut d.target());
            px += s.stats.pixels_drawn;
        }
        let t1 = sys::now();
        for _ in 0..reps {
            d.present_rects(&[[0, 0, w as i32, h as i32]]);
        }
        let t2 = sys::now();
        let cu = sys::us(t1 - t0) / reps;
        let pu = sys::us(t2 - t1) / reps;
        say!(
            "OPOS-METRIC gui_full_frame width={w} height={h} compose_us={cu} present_us={pu} layer_mpix_per_s={} overdraw_pct={}",
            px / sys::us(t1 - t0).max(1),
            px * 100 / (u64::from(w) * u64::from(h) * reps)
        );
    }
    0
}

/// Background of the windows scene.
const DESK: u32 = 0xFF20_3040;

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
    let mut win = Windows::new(d.handle);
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
    let g = s.compose_full(&mut d.target());
    d.present(&g);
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
        win.update(&mut s, None);
        let g = s.compose(&mut d.target());
        d.present(&g);
    }
    // Then until the scene stops changing (100 ms without a change).
    while win.update(&mut s, Some(-1_000_000)) {
        d.wait_frame();
        let g = s.compose(&mut d.target());
        d.present(&g);
    }
    d.wait_frame();
    let g = s.compose(&mut d.target());
    d.present(&g);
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
        let changed = win.update(&mut s, None);
        let g = s.compose(&mut d.target());
        let t1 = sys::now();
        d.present(&g);
        if changed && !g.is_empty() {
            compose.push(sys::us(t1 - t0));
            damage.push(g.area());
            layers.push(win.count() as u64);
            skipped += f.skipped;
        }
    }
    // The last changes, then the screen as damage-limited frames left it.
    while win.update(&mut s, Some(-1_000_000)) {
        d.wait_frame();
        let g = s.compose(&mut d.target());
        d.present(&g);
    }
    d.wait_frame();
    let g = s.compose(&mut d.target());
    d.present(&g);
    let incremental = d.back.clone();
    // The whole screen with the windows, composed (the worst case); it
    // must equal what the damage-limited frames left.
    let reps = 5;
    let t0 = sys::now();
    let mut g = s.compose_full(&mut d.target());
    for _ in 1..reps {
        g = s.compose_full(&mut d.target());
    }
    let full = sys::us(sys::now() - t0) / reps;
    d.present(&g);
    if d.back != incremental {
        let n = d.back.iter().zip(&incremental).filter(|(a, b)| a != b).count();
        say!("opcomp: FAILED: after the animation the damage-limited frame differs from the full redraw in {n} pixels");
        failures += 1;
    }
    shot("windows-moved");
    // The program closes its windows and ends.
    sys::set_event(close);
    let mut code = None;
    for _ in 0..60 * 30 {
        d.wait_frame();
        win.update(&mut s, None);
        let g = s.compose(&mut d.target());
        d.present(&g);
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
