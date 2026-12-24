//! The theme scene: the dark glass theme's frames over a busy wallpaper,
//! driven by injected input, and the frame times of its animations and of
//! the backdrop blur.
//!
//! A Windows program (desktop/tests/programs/wintheme.c) shows two
//! windows, "Back" and "Front" (active), partly over each other. The
//! compositor draws a busy wallpaper under them, so that the shadows and
//! the blurred glass of the captions show. Each step waits for the frame
//! clock and applies the cursor and the kernel's scene:
//!
//! * `theme`: both windows once they have opened (the open animation is
//!   timed);
//! * `theme-light`, `theme-light-hover`: the same in the light mode
//!   (`opshell mode light`, as the programs run), the cursor away and then
//!   over Front's close button; then the dark mode again;
//! * `theme-hover`: the cursor over Front's close button, which lights up
//!   (the compositor's own hover);
//! * `theme-pressed`: the left button held on Front's maximize button,
//!   drawn pushed (user32's caption-button tracking tells the kernel,
//!   which tells the compositor);
//! * `theme-maximized`: the button let go: Front maximized (SC_MAXIMIZE).
//!
//! Then Front's restore button puts it back; its minimize button
//! minimizes it (timed); the program restores it when told to (timed);
//! its close button closes it, and the program ends (timed). Each
//! animation is OPOS-METRIC gui_anim: the frames it took, the ticks the
//! compositor missed, and the time to compose a frame. Last, a glass
//! panel moves over the wallpaper for 120 frames, its backdrop blurred
//! anew each frame: OPOS-METRIC gui_blur.

use crate::display::Display;
use crate::pointer::Pointer;
use crate::render::When;
use crate::scenes::{avg, pct, shot};
use crate::theme::{HTCLOSE, HTMAXBUTTON, HTMINBUTTON};
use crate::windows::Windows;
use crate::{say, sys};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use opos_gfx::{Content, Image, Rect, Scene};
use opos_winabi::frame::WS_MAXIMIZE;
use opos_winabi::gui::{self as abi, CursorInfo};
use opos_winabi::user as ua;

const FRONT: &str = "Front";
const BACK: &str = "Back";
/// At most this many frames for one step (ten seconds).
pub const MAX_FRAMES: u32 = 600;
const WS_MINIMIZE: u32 = 0x2000_0000;

/// A busy wallpaper: diagonal bands of six colours with rings over them,
/// darker towards the bottom.
pub fn wallpaper(w: u32, h: u32) -> Image {
    const BANDS: [u32; 6] = [0x2B4C7E, 0x3FA796, 0xF2C14E, 0xF78154, 0x5D2E8C, 0x4D9DE0];
    let mut img = Image::new(w, h, 0xFF00_0000);
    for y in 0..h {
        let row = img.row_mut(y);
        for (x, p) in row.iter_mut().enumerate() {
            let x = x as u32;
            let mut c = BANDS[(((x + y) / 28) % 6) as usize];
            // Rings around a grid of centres every 160 pixels.
            let (dx, dy) = ((x % 160) as i32 - 80, (y % 160) as i32 - 80);
            let d2 = (dx * dx + dy * dy) as u32;
            if d2 < 64 * 64 && (d2 / 320) % 2 == 0 {
                c = 0xF4F1E8;
            }
            // Darker towards the bottom (to 60 %).
            let k = 255 - 102 * y / h.max(1);
            let ch = |s: u32| (((c >> s) & 0xFF) * k / 255) << s;
            *p = 0xFF00_0000 | ch(16) | ch(8) | ch(0);
        }
    }
    img
}

/// One frame's work.
#[derive(Clone, Copy)]
pub struct Frame {
    pub changed: bool,
    /// Bringing the windows up to date in the scene.
    pub build_us: u64,
    pub compose_us: u64,
    pub present_us: u64,
    pub skipped: u64,
    /// When its tick began (performance counter).
    pub start: u64,
}

/// The frame times of one frame-time test: OPOS-METRIC frame_time, the
/// figures every such test reports on both display back ends.
#[derive(Default)]
pub struct Timing {
    first: u64,
    last: u64,
    frames: u32,
    missed: u64,
    build: Vec<u64>,
    compose: Vec<u64>,
    present: Vec<u64>,
    /// Frames that showed what the test is about (the program's new
    /// picture, the window where the drag put it), when it counts them.
    pub updates: u32,
}

impl Timing {
    pub fn add(&mut self, f: &Frame) {
        if self.frames == 0 {
            self.first = f.start;
        } else {
            // Ticks missed between the first frame and this one.
            self.missed += f.skipped;
        }
        self.last = f.start;
        self.frames += 1;
        self.build.push(f.build_us);
        self.compose.push(f.compose_us);
        self.present.push(f.present_us);
    }

    /// Frames a second between the first frame's tick and the last's.
    fn rate(&self, n: u32) -> f64 {
        let span = self.last.saturating_sub(self.first);
        if self.frames < 2 || span == 0 { 0.0 } else { f64::from(n.saturating_sub(1)) * sys::frequency() as f64 / span as f64 }
    }

    /// Prints OPOS-METRIC frame_time test=`test`: the frames composed,
    /// the ticks missed between them, frames a second, the time to
    /// compose one, with `counted` the frames that showed something new
    /// (`updates`, `update_fps`), and the times to bring the windows up to
    /// date and to present.
    pub fn report(&self, test: &str, counted: bool) {
        let extra = if counted { format!(" updates={} update_fps={:.1}", self.updates, self.rate(self.updates)) } else { String::new() };
        say!(
            "OPOS-METRIC frame_time test={test} frames={} missed={} fps={:.1} compose_us_avg={} compose_us_p99={} compose_us_max={}{extra} build_us_avg={} build_us_max={} present_us_avg={} present_us_max={}",
            self.frames,
            self.missed,
            self.rate(self.frames),
            avg(&self.compose),
            pct(&self.compose, 99),
            pct(&self.compose, 100),
            avg(&self.build),
            pct(&self.build, 100),
            avg(&self.present),
            pct(&self.present, 100)
        );
    }
}

/// A scene of windows driven by injected input, one frame at a time (the
/// theme scene's, and the shell scene's in `shellscene.rs`).
pub struct Run<'a> {
    pub d: &'a mut Display,
    pub s: Scene,
    pub win: Windows,
    pub p: Pointer,
    pub c: CursorInfo,
    pub failures: u32,
    /// The scene's name, for failures.
    pub name: &'static str,
}

impl Run<'_> {
    /// Waits for the next tick, applies the cursor and the windows,
    /// composes what changed and presents it.
    pub fn frame(&mut self) -> Frame {
        let f = self.d.wait_frame();
        let (_, c) = self.d.read_cursor(self.c.serial, Some(0));
        let mut changed = false;
        if c.serial != self.c.serial {
            self.c = c;
            changed |= self.p.follow(&mut self.s, &c);
            changed |= self.win.pointer(&mut self.s, c.x, c.y, c.buttons != 0);
        }
        let begun = sys::now();
        let updated = self.win.update(&mut self.s, None, self.d.frame);
        let build = sys::now() - begun;
        if updated {
            self.p.keep_on_top(&mut self.s);
            changed = true;
        }
        let g = self.d.draw(&mut self.s, When::Tick);
        self.win.release(self.d);
        Frame {
            changed: changed || !g.region.is_empty(),
            build_us: sys::us(build),
            compose_us: sys::us(g.compose),
            present_us: sys::us(g.present),
            skipped: f.skipped,
            start: f.start,
        }
    }

    pub fn fail(&mut self, what: &str) {
        say!("opcomp: FAILED: {} scene: {what} (cursor at {},{} buttons {:#x})", self.name, self.c.x, self.c.y, self.c.buttons);
        self.failures += 1;
    }

    /// Frames until `done` (ten seconds at most: then a failure).
    pub fn until(&mut self, what: &str, done: impl Fn(&Self) -> bool) -> bool {
        let mut n = 0;
        while !done(self) {
            n += 1;
            if n > MAX_FRAMES {
                self.fail(what);
                return false;
            }
            self.frame();
        }
        true
    }

    /// Frames until nothing has changed for six of them and nothing
    /// animates.
    /// Frames for `ms` milliseconds, for what the scene cannot see
    /// change (a program's state that comes in time).
    pub fn wait_ms(&mut self, ms: u64) {
        let end = sys::now() + ms * sys::frequency() / 1000;
        while sys::now() < end {
            self.frame();
        }
    }

    pub fn settle(&mut self) {
        let mut quiet = 0;
        for _ in 0..MAX_FRAMES {
            let f = self.frame();
            quiet = if f.changed || self.win.animating() { 0 } else { quiet + 1 };
            if quiet >= 6 {
                return;
            }
        }
        self.fail("the scene did not settle");
    }

    /// Moves the cursor to (x, y), at most 200 pixels each way per
    /// injection.
    pub fn move_to(&mut self, x: i32, y: i32) {
        while (self.c.x, self.c.y) != (x, y) {
            let (dx, dy) = ((x - self.c.x).clamp(-200, 200), (y - self.c.y).clamp(-200, 200));
            let want = (self.c.x + dx, self.c.y + dy);
            say!("OPOS-INJECT rel:{dx}:{dy}");
            if !self.until("the cursor did not get where it was sent", |s| (s.c.x, s.c.y) == want) {
                return;
            }
        }
    }

    pub fn button(&mut self, down: bool) {
        say!("OPOS-INJECT btn:left:{}", if down { "down" } else { "up" });
        let want = if down { abi::BUTTON_LEFT } else { 0 };
        self.until("the left button did not change", |s| s.c.buttons == want);
    }

    /// Puts programs and the shell in the light or the dark mode as a
    /// user could from a command line (`opshell mode`: the registry, the
    /// kernel's desktop settings, WM_SETTINGCHANGE "ImmersiveColorSet" to
    /// every top-level window): frames until it has ended and the
    /// compositor has the mode, then until the scene is quiet.
    pub fn mode(&mut self, light: bool) {
        let modes = ua::DS_LIGHT_APPS | ua::DS_LIGHT_SYSTEM;
        let want = if light { modes } else { 0 };
        let p = sys::spawn(if light { "opshell mode light" } else { "opshell mode dark" });
        if p == 0 {
            self.fail("cannot start opshell mode");
            return;
        }
        self.until("opshell mode did not end", |_| sys::exit_code(p).is_some());
        if sys::exit_code(p) != Some(0) {
            self.fail("opshell mode failed");
        }
        sys::close(p);
        self.until("the compositor did not get the mode", |s| s.win.desktop() & modes == want);
        self.settle();
    }

    /// Clicks caption button `code` of window `title`.
    pub fn click(&mut self, title: &str, code: u8) {
        let Some((x, y)) = self.win.button_center(title, code) else {
            self.fail("no such caption button");
            return;
        };
        self.move_to(x, y);
        self.button(true);
        self.button(false);
    }

    /// Times an animation that `start` sets off: frames until one begins
    /// (ten seconds at most), then until none is left; prints
    /// OPOS-METRIC gui_anim and frame_time (test=`kind`).
    pub fn timed(&mut self, kind: &str, start: impl FnOnce(&mut Self)) {
        start(self);
        let mut n = 0;
        let mut first = None;
        while !self.win.animating() {
            n += 1;
            if n > MAX_FRAMES {
                self.fail("the animation did not begin");
                return;
            }
            let f = self.frame();
            if self.win.animating() {
                first = Some(f);
            }
        }
        let (mut us, mut skipped) = (Vec::new(), 0);
        let mut timing = Timing::default();
        if let Some(f) = first {
            us.push(f.compose_us);
            skipped += f.skipped;
            timing.add(&f);
        }
        while self.win.animating() {
            if us.len() as u32 > MAX_FRAMES {
                self.fail("the animation did not end");
                return;
            }
            let f = self.frame();
            us.push(f.compose_us);
            skipped += f.skipped;
            timing.add(&f);
        }
        timing.report(kind, false);
        say!(
            "OPOS-METRIC gui_anim kind={kind} frames={} skipped={skipped} compose_us_avg={} compose_us_p50={} compose_us_max={}",
            us.len(),
            avg(&us),
            pct(&us, 50),
            pct(&us, 100)
        );
    }
}

pub fn theme_scene(d: &mut Display, program: &str) -> u32 {
    let (w, h) = (d.width(), d.height());
    let mut s = Scene::new(w, h, 0xFF20_3040);
    s.add(Rect::new(0, 0, w as i32, h as i32), Content::Image(wallpaper(w, h)), 255, 0);
    let win = Windows::new(d.handle, Rect::new(0, 0, w as i32, h as i32));
    let painted = sys::named_event("OpGuiThemePainted");
    let restore = sys::named_event("OpGuiThemeRestore");
    if painted == 0 || restore == 0 {
        say!("opcomp: FAILED: cannot make the theme scene's events");
        return 1;
    }
    let (_, c) = d.read_cursor(0, Some(0));
    let p = Pointer::new(&mut s, c.x, c.y);
    let mut r = Run { d, s, win, p, c, failures: 0, name: "theme" };
    r.win.pointer(&mut r.s, c.x, c.y, c.buttons != 0);
    // The cursor out of the way (over the wallpaper, left of the windows).
    r.move_to(100, 700);

    // Not before: where a frame takes long, the windows would have opened
    // while the cursor was still moving.
    let proc_ = sys::spawn(program);
    if proc_ == 0 {
        say!("opcomp: FAILED: cannot start {program}");
        return 1;
    }

    // The windows open (timed from the first one).
    r.timed("open", |r| {
        let mut n = 0;
        while !sys::signalled(painted) && !r.win.animating() {
            n += 1;
            if sys::exit_code(proc_).is_some() || n > 60 * 120 {
                r.fail("the program did not draw its windows");
                return;
            }
            r.frame();
        }
    });
    r.settle();
    if r.win.count() != 2 {
        r.fail("the program's two windows are not both shown");
    }
    shot("theme");

    // The light mode, switched while the program runs.
    r.mode(true);
    shot("theme-light");
    if let Some((x, y)) = r.win.button_center(FRONT, HTCLOSE) {
        r.move_to(x, y);
    }
    r.until("the close button did not light up", |s| s.win.look_of(FRONT) == Some((HTCLOSE, 0)));
    r.settle();
    shot("theme-light-hover");
    r.mode(false);

    // Hover: Front's close button lights up.
    if let Some((x, y)) = r.win.button_center(FRONT, HTCLOSE) {
        r.move_to(x, y);
    }
    r.until("the close button did not light up", |s| s.win.look_of(FRONT) == Some((HTCLOSE, 0)));
    r.settle();
    shot("theme-hover");

    // Pressed: the maximize button held down.
    if let Some((x, y)) = r.win.button_center(FRONT, HTMAXBUTTON) {
        r.move_to(x, y);
    }
    r.button(true);
    r.until("the maximize button was not drawn pressed", |s| s.win.look_of(FRONT).is_some_and(|l| l.1 == HTMAXBUTTON));
    r.settle();
    shot("theme-pressed");

    // Let go: Front maximizes.
    r.button(false);
    r.until("Front did not maximize", |s| s.win.style_of(FRONT).is_some_and(|st| st & WS_MAXIMIZE != 0));
    r.settle();
    shot("theme-maximized");

    // The restore button (the maximize button's place).
    r.click(FRONT, HTMAXBUTTON);
    r.until("Front was not restored", |s| s.win.style_of(FRONT).is_some_and(|st| st & WS_MAXIMIZE == 0));
    r.settle();

    // Minimize, then restore (the program does: no taskbar yet).
    r.timed("minimize", |r| r.click(FRONT, HTMINBUTTON));
    if !r.win.style_of(FRONT).is_some_and(|st| st & WS_MINIMIZE != 0) {
        r.fail("Front did not minimize");
    }
    r.settle();
    r.timed("restore", |_| sys::set_event(restore));
    r.settle();
    if !r.win.style_of(FRONT).is_some_and(|st| st & (WS_MINIMIZE | WS_MAXIMIZE) == 0) {
        r.fail("Front was not restored from minimized");
    }

    // Close: the program ends.
    if let Some((x, y)) = r.win.button_center(FRONT, HTCLOSE) {
        r.move_to(x, y);
    }
    r.timed("close", |r| {
        r.button(true);
        r.button(false);
    });
    let mut code = None;
    for _ in 0..MAX_FRAMES {
        r.frame();
        code = sys::exit_code(proc_);
        if code.is_some() && !r.win.animating() {
            break;
        }
    }
    r.settle();
    sys::close(proc_);
    match code {
        Some(0) => {}
        Some(c) => r.fail(&alloc::format!("{program} exited with {c:#x}")),
        None => r.fail("the program did not end"),
    }
    if r.win.style_of(BACK).is_some() {
        r.fail("Back is still shown");
    }
    r.win.clear(&mut r.s);
    blur_metric(&mut r);
    r.failures
}

/// A glass panel (rounded, a translucent tint over its blurred backdrop)
/// moving over the wallpaper, one step a frame: OPOS-METRIC gui_blur.
fn blur_metric(r: &mut Run) {
    const FRAMES: i32 = 120;
    let (pw, ph) = (560, 360);
    let panel = r.s.add(Rect::new(40, 60, pw, ph), Content::Solid(opos_gfx::pixel::premultiply(0x9018_1C26)), 255, 8);
    r.s.set_glass(panel, Rect::new(0, 0, pw, ph));
    let (mut us, mut blur, mut skipped) = (Vec::new(), Vec::new(), 0);
    for i in 0..FRAMES {
        let f = r.d.wait_frame();
        r.s.move_to(panel, 40 + i * 5, 60 + i * 2);
        us.push(sys::us(r.d.draw(&mut r.s, When::Tick).compose));
        blur.push(r.s.stats.blur_pixels);
        if i > 0 {
            skipped += f.skipped;
        }
    }
    let kpx = avg(&blur) / 1000;
    say!(
        "OPOS-METRIC gui_blur frames={FRAMES} panel={pw}x{ph} radius={} skipped={skipped} compose_us_avg={} compose_us_p99={} compose_us_max={} blur_kpx_avg={kpx} blur_mpix_per_s={}",
        r.s.blur_radius(),
        avg(&us),
        pct(&us, 99),
        pct(&us, 100),
        avg(&blur) / avg(&us).max(1)
    );
    r.s.remove(panel);
}
