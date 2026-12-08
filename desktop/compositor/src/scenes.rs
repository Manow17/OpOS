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
//!   moving window, a fading glass panel and a growing progress bar.
//!
//! All motion is computed from the frame's index, never from time, so
//! every screenshot is the same on every run.

use crate::display::Display;
use crate::{say, sys};
use alloc::vec::Vec;
use opos_gfx::pixel::premultiply;
use opos_gfx::{Content, Image, Rect, Scene};

const BACKGROUND: u32 = 0xFF0B_0F17;
const BODY: u32 = 0xFF1E_2430;
const TITLE: u32 = 0xFF26_2E3C;
const TEXT: u32 = 0xFF8B_95A7;
const ACCENT: u32 = 0xFF4C_8DFF;
const PINK: u32 = 0xFFF7_7AA2;
/// Frames of the frame-time test.
pub const FRAMES: u32 = 120;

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

/// `opcomp test`: the screenshot scenes and the frame-time test.
pub fn run_tests() -> u32 {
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

    failures += animation(&mut d, FRAMES, true);
    shot("animation");
    say!("OPOS-GUI-DONE failures={failures}");
    failures
}

/// `opcomp` alone: the animation for ten seconds.
pub fn demo() -> u32 {
    match Display::acquire() {
        Ok(mut d) => animation(&mut d, 600, false),
        Err(s) => {
            say!("opcomp: cannot own the display: {:#010x}", s as u32);
            1
        }
    }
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
/// composing the damage and presenting it. Prints OPOS-METRIC lines.
fn animation(d: &mut Display, frames: u32, report: bool) -> u32 {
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
