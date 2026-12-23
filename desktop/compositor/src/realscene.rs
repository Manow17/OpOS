//! The real programs' scene (after the File Manager's): three ordinary
//! Win32 GUI programs (`desktop/tests/apps`) started the ways a person
//! starts them, driven by keys and the mouse, and the frame-time tests of
//! Phase 5's exit.
//!
//! The harness registers Orbits and Swatches for the launcher and puts
//! them, Order and a long text file (`long.txt`) in the directory the
//! scene is given. Every frame-time test prints OPOS-METRIC frame_time
//! (`Timing`): the frames composed, the ticks missed between them,
//! frames a second, the time to compose one; and where the test is about
//! a program's picture or a window's place, how many frames showed a new
//! one (`updates`, `update_fps`). Then:
//!
//! * the launcher starts Orbits, a GDI animation (timed: `open`); Space
//!   pauses it, Home starts it again from frame 0, still paused
//!   (`orbits`); Space lets it run: four seconds measured from the
//!   compositor (`gdi-animation`: the updates are the frames the program
//!   drew), and the program measures itself (its "frames ... fps" lines,
//!   which the harness reports); Alt+F4 closes it (timed: `close`);
//! * the launcher starts Swatches, a window with a menu (timed:
//!   `open-swatches`); Insert twice (two swatches added), Left (another
//!   chosen: the one before the last) and Ctrl+3 (large tiles) from its
//!   accelerators (`swatches`);
//!   F1 its About box (`swatches-about`), Enter closes it;
//! * its caption dragged by 300 x 120 pixels in 60 moves 16 ms apart
//!   (`drag`: the updates are the frames that showed the window moved),
//!   and its bottom-right corner by 180 x 120 (`resize`: the updates are
//!   the frames with a new picture from the program, which repaints
//!   itself at each size);
//! * minimized by its caption button (timed: `minimize`) and restored
//!   from its dock icon (timed: `restore`); Alt+F4 asks whether to save
//!   the changes (`swatches-save`), N answers No and the window goes
//!   (timed: `close-swatches`);
//! * `opsh /c order.exe` starts Order, a dialog; Enter with no name is
//!   refused in a message box (`order-invalid`); Enter closes it; then
//!   from its mnemonics: "Ada", Alt+Q and 3, Alt+L (Large), Alt+T and
//!   Space (Cheese), Alt+D and Down (Courier), Alt+G (gift wrap)
//!   (`order`); Enter orders, and the program ends;
//! * `opsh /c notepad long.txt` shows 2000 lines; 40 wheel notches 16
//!   ms apart scroll it (`scroll`: the updates are the frames with a new
//!   picture from Notepad); Alt+F4 closes it;
//! * the shell ends.
//!
//! The launcher's pop is timed in the shell scene (`launcher-open`,
//! `launcher-close`), the theme's animations in the theme scene.

use crate::display::Display;
use crate::pointer::Pointer;
use crate::scenes::shot;
use crate::theme::HTMINBUTTON;
use crate::themescene::{MAX_FRAMES, Run, Timing};
use crate::windows::Windows;
use crate::{say, sys};
use alloc::format;
use opos_gfx::{Rect, Scene};
use opos_winabi::theme as t;

const ORBITS: &str = "Orbits";
const SWATCHES: &str = "Swatches";
const ORDER: &str = "Order";
const LONG: &str = "long.txt - Notepad";
const WS_MINIMIZE: u32 = 0x2000_0000;
const STEADY: u32 = 0xFFFF_FFFF;

impl Run<'_> {
    /// Frames until the window titled `title` has shown `n` more pictures
    /// from its program than `since`, then until the scene is quiet.
    fn updated(&mut self, title: &str, since: u32, what: &str) {
        self.until(what, |s| s.win.updates_of(title).unwrap_or(0) > since);
        self.settle();
    }

    /// Asks the harness for `count` injections of `spec`, `gap_ms` apart
    /// (OPOS-INJECT-PACED), and measures the frames until `done`; `seen`
    /// says whether a frame showed what the test is about.
    fn paced(&mut self, test: &str, count: u32, gap_ms: u32, spec: &str, done: impl Fn(&Self) -> bool, mut seen: impl FnMut(&Self) -> bool) {
        say!("OPOS-INJECT-PACED {count} {gap_ms} {spec}");
        let mut timing = Timing::default();
        let mut n = 0;
        while !done(self) {
            n += 1;
            if n > 4 * MAX_FRAMES {
                self.fail(&format!("the {test} test's input did not all come"));
                return;
            }
            let f = self.frame();
            timing.add(&f);
            if seen(self) {
                timing.updates += 1;
            }
        }
        timing.report(test, true);
    }

    /// FNV-1a of what the screen shows of the client area of the window
    /// whose text starts with `title` (0: no such window).
    fn client_hash(&self, title: &str) -> u64 {
        let Some(c) = self.win.client_of(title) else { return 0 };
        let w = self.d.width() as i32;
        let picture = self.d.picture();
        let mut h: u64 = 0xCBF2_9CE4_8422_2325;
        for y in c[1].max(0)..c[3].min(self.d.height() as i32) {
            for x in c[0].max(0)..c[2].min(w) {
                h = (h ^ u64::from(picture[(y * w + x) as usize])).wrapping_mul(0x0100_0000_01B3);
            }
        }
        h
    }

    /// Whether there are more than `n` windows (a message box has opened,
    /// captioned like its program, so not to be told apart by its text).
    fn more_than(&self, n: usize) -> bool {
        self.win.count() > n
    }
}

pub fn programs_scene(d: &mut Display, folder: &str) -> u32 {
    let (w, h) = (d.width() as i32, d.height() as i32);
    let mut s = Scene::new(w as u32, h as u32, t::DESKTOP);
    let win = Windows::new(d.handle, Rect::new(0, 0, w, h));
    let (_, c) = d.read_cursor(0, Some(0));
    let p = Pointer::new(&mut s, c.x, c.y);
    let mut r = Run { d, s, win, p, c, failures: 0, name: "programs" };
    r.win.pointer(&mut r.s, c.x, c.y, c.buttons != 0);
    say!("opcomp: programs scene: working in {folder}");
    r.move_to(1200, 40);
    sys::set_caret_blink(STEADY);
    let shell = r.start_shell();
    if shell == 0 {
        return r.failures;
    }

    // Orbits from the launcher: paused, from frame 0, then running.
    if r.find("orbits") {
        r.timed("open", |r| {
            r.keys("key:ret", 2);
        });
        r.until("Orbits did not open", |s| s.win.shown(ORBITS));
        // (It animates: the scene does not settle until it is paused.)
        for _ in 0..30 {
            r.frame();
        }
        r.keys("key:spc", 2);
        r.until("Orbits did not pause", |s| s.win.title_of(ORBITS).as_deref() == Some("Orbits - paused"));
        let before = r.win.updates_of(ORBITS).unwrap_or(0);
        r.keys("key:home", 2);
        r.updated(ORBITS, before, "Orbits did not draw frame 0");
        shot("orbits");
        // Running: four seconds measured; the program reports its own
        // frame rate every 120 frames (in its title too).
        r.keys("key:spc", 2);
        r.until("Orbits did not start again", |s| s.win.title_of(ORBITS).as_deref() == Some("Orbits"));
        let mut timing = Timing::default();
        let mut last = r.win.updates_of(ORBITS).unwrap_or(0);
        for _ in 0..240 {
            let f = r.frame();
            timing.add(&f);
            let now = r.win.updates_of(ORBITS).unwrap_or(0);
            if now != last {
                timing.updates += 1;
                last = now;
            }
        }
        timing.report("gdi-animation", true);
        let mut n = 0;
        while !r.win.title_of(ORBITS).is_some_and(|t| t.ends_with(" fps")) {
            n += 1;
            if n > 6 * MAX_FRAMES {
                r.fail("Orbits did not report its frame rate");
                break;
            }
            r.frame();
        }
        r.timed("close", |r| r.keys("key:alt:down key:f4 key:alt:up", 4));
        r.until("Orbits did not close", |s| s.win.style_of(ORBITS).is_none());
        r.settle();
    }

    // Swatches from the launcher: its accelerators, its About box.
    if r.find("swatches") {
        r.timed("open-swatches", |r| {
            r.keys("key:ret", 2);
        });
        r.until("Swatches did not open", |s| s.win.shown(SWATCHES));
        r.settle();
        for (spec, n) in [("key:insert", 2), ("key:insert", 2), ("key:left", 2), ("key:ctrl:down key:3 key:ctrl:up", 4)] {
            let before = r.win.updates_of(SWATCHES).unwrap_or(0);
            r.keys(spec, n);
            r.updated(SWATCHES, before, "Swatches did not repaint after a command");
        }
        shot("swatches");
        let windows = r.win.count();
        r.keys("key:f1", 2);
        if r.until("Swatches' About box did not open", |s| s.more_than(windows)) {
            r.settle();
            shot("swatches-about");
            r.keys("key:ret", 2);
            r.until("the About box did not close", |s| s.win.count() == windows);
            r.settle();
        }

        // The drag: 60 moves of (5, 2), 16 ms apart, the button held on
        // the caption.
        let v = r.win.visible_of(SWATCHES).unwrap_or(Rect::new(0, 0, 0, 0));
        let (gx, gy) = (v.x0 + 160, v.y0 + 14);
        r.move_to(gx, gy);
        r.button(true);
        let mut at = r.win.visible_of(SWATCHES);
        r.paced("drag", 60, 16, "rel:5:2", |s| (s.c.x, s.c.y) == (gx + 300, gy + 120), |s| {
            let now = s.win.visible_of(SWATCHES);
            let moved = now != at;
            at = now;
            moved
        });
        r.button(false);
        r.settle();
        let v2 = r.win.visible_of(SWATCHES).unwrap_or(v);
        if (v2.x0 - v.x0, v2.y0 - v.y0) != (300, 120) {
            r.fail(&format!("the drag moved Swatches by ({}, {}), not (300, 120)", v2.x0 - v.x0, v2.y0 - v.y0));
        }

        // The size: 60 moves of (3, 1) on the bottom-right corner (of the
        // window's rectangle, where its sizing border is).
        let wr = r.win.rect_of(SWATCHES).unwrap_or([0; 4]);
        let (cx, cy) = (wr[2] - 4, wr[3] - 4);
        r.move_to(cx, cy);
        r.button(true);
        let mut seen = r.win.updates_of(SWATCHES).unwrap_or(0);
        r.paced("resize", 60, 16, "rel:3:1", |s| (s.c.x, s.c.y) == (cx + 180, cy + 60), |s| {
            let now = s.win.updates_of(SWATCHES).unwrap_or(0);
            let new = now != seen;
            seen = now;
            new
        });
        r.button(false);
        r.settle();
        let wr2 = r.win.rect_of(SWATCHES).unwrap_or(wr);
        if (wr2[2] - wr[2], wr2[3] - wr[3]) != (180, 60) {
            r.fail(&format!("the size grew Swatches by ({}, {}), not (180, 60)", wr2[2] - wr[2], wr2[3] - wr[3]));
        }

        // Minimized into the dock, restored from it.
        r.timed("minimize", |r| r.click(SWATCHES, HTMINBUTTON));
        r.until("Swatches did not minimize", |s| s.win.style_of(SWATCHES).unwrap_or(0) & WS_MINIMIZE != 0);
        r.settle();
        let icon = r.win.min_rect_of(SWATCHES).unwrap_or([0; 4]);
        if icon[2] <= icon[0] {
            r.fail("the dock did not say where Swatches' icon is");
        }
        r.move_to((icon[0] + icon[2]) / 2, (icon[1] + icon[3]) / 2);
        r.timed("restore", |r| {
            r.button(true);
            r.button(false);
        });
        r.until("the dock did not restore Swatches", |s| s.win.shown(SWATCHES));
        r.settle();
        r.move_to(1200, 40);
        r.settle();

        // Closed: it asks first; No.
        let windows = r.win.count();
        r.keys("key:alt:down key:f4 key:alt:up", 4);
        if r.until("Swatches did not ask whether to save", |s| s.more_than(windows)) {
            r.settle();
            shot("swatches-save");
            r.timed("close-swatches", |r| r.keys("type:n", 2));
        }
        r.until("Swatches did not close", |s| s.win.style_of(SWATCHES).is_none());
        r.settle();
    }

    // Order from opsh: refused, then filled in from the keyboard.
    let opsh = sys::spawn(&format!("opsh /c {folder}\\order.exe"));
    if opsh == 0 {
        r.fail("cannot start opsh for Order");
    } else if r.until("Order did not open", |s| s.win.shown(ORDER)) {
        r.settle();
        let windows = r.win.count();
        r.keys("key:ret", 2);
        if r.until("Order did not refuse an order with no name", |s| s.more_than(windows)) {
            r.settle();
            shot("order-invalid");
            r.keys("key:ret", 2);
            r.until("Order's message box did not close", |s| s.win.count() == windows);
            r.settle();
        }
        r.type_text("Ada", false);
        for (spec, n) in [
            ("key:alt:down key:q key:alt:up type:3", 6),
            ("key:alt:down key:l key:alt:up", 4),
            ("key:alt:down key:t key:alt:up key:spc", 6),
            ("key:alt:down key:d key:alt:up key:down", 6),
            ("key:alt:down key:g key:alt:up", 4),
        ] {
            r.keys(spec, n);
            r.settle();
        }
        shot("order");
        r.keys("key:ret", 2);
        r.until("Order did not end", |s| s.win.style_of(ORDER).is_none());
        r.settle();
        sys::close(opsh);
    }

    // Notepad scrolled by the wheel.
    let opsh = sys::spawn(&format!("opsh /c notepad {folder}\\long.txt"));
    if opsh == 0 {
        r.fail("cannot start opsh for Notepad");
    } else if r.until("Notepad did not open long.txt", |s| s.win.shown(LONG)) {
        r.settle();
        if let Some(cl) = r.win.client_of(LONG) {
            r.move_to((cl[0] + cl[2]) / 2, (cl[1] + cl[3]) / 2);
        }
        r.settle();
        let before = r.client_hash(LONG);
        let wheel = r.c.wheel;
        let mut seen = r.win.updates_of(LONG).unwrap_or(0);
        r.paced("scroll", 40, 16, "wheel:down", |s| s.c.wheel <= wheel - 40 * 120, |s| {
            let now = s.win.updates_of(LONG).unwrap_or(0);
            let new = now != seen;
            seen = now;
            new
        });
        r.settle();
        if r.client_hash(LONG) == before {
            r.fail("Notepad's text did not scroll");
        }
        r.close(LONG);
        sys::close(opsh);
    }

    r.end_shell(shell);
    r.win.clear(&mut r.s);
    r.failures
}
