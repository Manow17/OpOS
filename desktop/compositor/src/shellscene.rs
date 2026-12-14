//! The shell scene: the desktop shell (opshell.exe) over the compositor,
//! driven by injected input, and the frame times of its animations.
//!
//! The harness registers the program "SnapTest" (desktop/tests/programs/
//! winsnap.c, a resizable window "Snap Test") in the registry, pinned to
//! the dock, before the compositor runs. The compositor starts the shell
//! by its bare name (it is in the initrd) and then:
//!
//! * `shell`: the wallpaper and the dock, risen (timed: `dock`): the
//!   launcher's button, SnapTest pinned, the bell;
//! * the Win key alone opens the launcher (timed: `launcher-open`) and Esc
//!   closes it (timed: `launcher-close`); the Win key opens it again and
//!   "snap" is typed: `shell-launcher` (the shell names its launcher
//!   window after what was typed, so the scene knows when the keys are
//!   in); Enter starts SnapTest: `shell-launched`;
//! * the window's caption is dragged to the left edge of the screen: the
//!   compositor shows the snap preview (`shell-snap-preview`, the button
//!   still held), and the window takes the left half of the work area when
//!   the button goes up (`shell-snap-left`);
//! * dragged by its caption from there to the top-right corner, it comes
//!   out of the left half at its normal size and snaps to the top-right
//!   quarter (`shell-snap-corner`);
//! * Win+Down (the right half: `shell-key-down`), Win+Down (the
//!   bottom-right quarter), Win+Left (bottom-left: `shell-key-left`),
//!   Win+Right (bottom-right again: `shell-key-right`), Win+Left, Win+Up
//!   (the left half), Win+Right (back to its normal place) and Win+Up
//!   (maximized in the work area, above the dock: `shell-key-up`), then
//!   Win+Down (restored);
//! * `opshell notify` raises a toast, which slides in at the top right
//!   (timed: `toast-in`; `shell-toast`) and out four seconds later (timed:
//!   `toast-out`; `shell-toast-gone`: the bell now has a dot);
//! * the window's minimize button sends it into its dock icon (timed:
//!   `minimize-dock`; `shell-minimized`), and a click on the icon brings
//!   it back (timed: `restore-dock`; `shell-restored`);
//! * the light mode (`opshell mode light`, while the shell and the window
//!   run): the window's frame and the dock light (`shell-light`), the
//!   launcher with "snap" typed (`shell-light-launcher`) and a toast
//!   (`shell-light-toast`);
//! * Alt+F4 closes the window and `opshell exit` ends the shell, which
//!   gives the work area back; with the kernel's settings cleared, a new
//!   shell must find the light mode in the registry
//!   (`shell-light-restarted`: the wallpaper and the dock); `opshell mode
//!   dark` and `opshell exit` end the scene.
//!
//! Every rectangle a snap must give is checked against
//! `opos_winabi::snap` with the work area the dock leaves. gdi32 reports
//! what a program drew only when its painting ends, so before each
//! screenshot the scene waits until the program's caption names the size
//! it has painted ("Snap Test - 544x341") and that is its client size.

use crate::display::Display;
use crate::pointer::Pointer;
use crate::scenes::shot;
use crate::theme::HTMINBUTTON;
use crate::themescene::Run;
use crate::windows::Windows;
use crate::{say, sys};
use opos_gfx::{Rect, Scene};
use opos_winabi::frame::WS_MAXIMIZE;
use opos_winabi::snap::{self, Zone};
use opos_winabi::theme as t;
use opos_winabi::user as ua;

const WINDOW: &str = "Snap Test";
const WS_MINIMIZE: u32 = 0x2000_0000;

fn rect4(r: [i32; 4]) -> Rect {
    Rect::from_edges(r[0], r[1], r[2], r[3])
}

impl Run<'_> {
    /// Injects key spec `spec` (`n` key events) and waits until the
    /// kernel has routed them all.
    pub fn keys(&mut self, spec: &str, n: u64) {
        let want = self.c.keys + n;
        say!("OPOS-INJECT {spec}");
        self.until("the keys did not come", |s| s.c.keys >= want);
    }

    /// Win and an arrow key.
    fn win_arrow(&mut self, arrow: &str) {
        self.keys(&alloc::format!("key:meta_l:down key:{arrow} key:meta_l:up"), 4);
    }

    /// Whether the program has painted its window at the size it has
    /// (its caption says so once it has).
    fn painted(&self) -> bool {
        let Some((w, h)) = self.win.client_size_of(WINDOW) else { return false };
        self.win.title_of(WINDOW).is_some_and(|t| t == alloc::format!("{WINDOW} - {w}x{h}"))
    }

    /// Frames until the program has painted its window, then until the
    /// scene is quiet.
    fn settle_painted(&mut self) {
        self.until("the program did not paint its window", |s| s.painted());
        self.settle();
    }

    /// Frames until the window is where zone `z` of `work` puts it.
    fn snapped(&mut self, what: &str, z: Zone, work: [i32; 4]) {
        let want = rect4(snap::rect(z, work));
        if !self.until(what, |s| s.win.visible_of(WINDOW) == Some(want) && s.win.preview_of(WINDOW).is_none()) {
            say!("opcomp: shell scene: the window is at {:?}, not {want:?}", self.win.visible_of(WINDOW));
        }
        self.settle_painted();
    }

    fn style(&self) -> u32 {
        self.win.style_of(WINDOW).unwrap_or(0)
    }
}

pub fn shell_scene(d: &mut Display, program: &str) -> u32 {
    let (w, h) = (d.width() as i32, d.height() as i32);
    let mut s = Scene::new(w as u32, h as u32, t::DESKTOP);
    let win = Windows::new(d.handle, Rect::new(0, 0, w, h));
    let (_, c) = d.read_cursor(0, Some(0));
    let p = Pointer::new(&mut s, c.x, c.y);
    let mut r = Run { d, s, win, p, c, failures: 0, name: "shell" };
    r.win.pointer(&mut r.s, c.x, c.y, c.buttons != 0);
    say!("opcomp: shell scene: SnapTest is {program}");
    // The cursor where nothing will be.
    r.move_to(420, 300);
    let work = [0, 0, w, h - t::DOCK_RESERVE];

    // The shell: the wallpaper at once, the dock rising.
    let shell = sys::spawn("opshell");
    if shell == 0 {
        r.fail("cannot start opshell");
        return r.failures;
    }
    r.timed("dock", |r| {
        let mut n = 0;
        while !r.win.shown("Dock") && n < 60 * 30 {
            if sys::exit_code(shell).is_some() {
                break;
            }
            n += 1;
            r.frame();
        }
    });
    if !r.win.shown("Dock") || !r.win.shown("Desktop") {
        r.fail("the shell did not show its wallpaper and dock");
        sys::close(shell);
        return r.failures;
    }
    r.settle();
    shot("shell");

    // The launcher: the Win key alone opens it, Esc closes it.
    r.timed("launcher-open", |r| {
        r.keys("key:meta_l", 2);
        r.until("the launcher did not open", |s| s.win.shown("Launcher"));
    });
    r.settle();
    r.timed("launcher-close", |r| {
        r.keys("key:esc", 2);
        r.until("the launcher did not close", |s| !s.win.shown("Launcher"));
    });
    r.settle();
    r.keys("key:meta_l", 2);
    r.until("the launcher did not open again", |s| s.win.shown("Launcher"));
    r.settle();
    r.keys("type:snap", 8);
    r.until("the launcher did not take what was typed", |s| s.win.title_of("Launcher").as_deref() == Some("Launcher - snap"));
    r.settle();
    shot("shell-launcher");
    r.keys("key:ret", 2);
    r.until("the launcher did not start SnapTest", |s| s.win.shown(WINDOW));
    r.settle_painted();
    if r.win.shown("Launcher") {
        r.fail("the launcher is still open");
    }
    shot("shell-launched");

    // A drag of the caption to the left edge: the preview, then the
    // left half.
    let Some(v) = r.win.visible_of(WINDOW) else {
        r.fail("no Snap Test window");
        return r.failures;
    };
    let normal = v;
    r.move_to(v.x0 + 200, v.y0 + 15);
    r.button(true);
    r.move_to(0, v.y0 + 15);
    let left = snap::rect(Zone::Left, work);
    r.until("no snap preview at the left edge", |s| s.win.preview_of(WINDOW) == Some(left));
    r.settle();
    shot("shell-snap-preview");
    r.button(false);
    r.snapped("the window did not snap to the left half", Zone::Left, work);
    shot("shell-snap-left");

    // From the left half to the top-right corner: out of the half at
    // its normal size, then into the top-right quarter.
    let v = r.win.visible_of(WINDOW).unwrap_or(normal);
    r.move_to(v.x0 + 300, v.y0 + 15);
    r.button(true);
    r.move_to(w - 1, v.y0 + 15);
    let tr = snap::rect(Zone::TopRight, work);
    r.until("no snap preview at the top-right corner", |s| s.win.preview_of(WINDOW) == Some(tr));
    r.button(false);
    r.snapped("the window did not snap to the top-right quarter", Zone::TopRight, work);
    shot("shell-snap-corner");
    // The cursor away from the caption buttons the keys will bring under
    // it.
    r.move_to(420, 300);
    r.settle();

    // Win and the arrows.
    r.win_arrow("down");
    r.snapped("Win+Down did not take the top-right quarter to the right half", Zone::Right, work);
    shot("shell-key-down");
    r.win_arrow("down");
    r.snapped("Win+Down did not take the right half to the bottom-right quarter", Zone::BottomRight, work);
    r.win_arrow("left");
    r.snapped("Win+Left did not take the bottom-right quarter to the bottom-left", Zone::BottomLeft, work);
    shot("shell-key-left");
    r.win_arrow("right");
    r.snapped("Win+Right did not take the bottom-left quarter to the bottom-right", Zone::BottomRight, work);
    shot("shell-key-right");
    r.win_arrow("left");
    r.snapped("Win+Left did not take the bottom-right quarter to the bottom-left", Zone::BottomLeft, work);
    r.win_arrow("up");
    r.snapped("Win+Up did not take the bottom-left quarter to the left half", Zone::Left, work);
    r.win_arrow("right");
    r.until("Win+Right did not restore the window from the left half", |s| {
        s.win.visible_of(WINDOW).is_some_and(|v| v.width() == normal.width() && v.height() == normal.height())
    });
    r.settle_painted();
    r.win_arrow("up");
    r.until("Win+Up did not maximize the window", |s| s.style() & WS_MAXIMIZE != 0);
    r.settle_painted();
    if r.win.visible_of(WINDOW) != Some(rect4(work)) {
        say!("opcomp: shell scene: maximized at {:?}, the work area is {work:?}", r.win.visible_of(WINDOW));
        r.fail("the maximized window does not fill the work area");
    }
    shot("shell-key-up");
    r.win_arrow("down");
    r.until("Win+Down did not restore the maximized window", |s| s.style() & WS_MAXIMIZE == 0);
    r.settle_painted();

    // A toast: in, and out four seconds later.
    r.move_to(420, 300);
    let notify = sys::spawn("opshell notify \"Backup complete\" \"2,418 files were copied to the USB drive.\"");
    r.timed("toast-in", |r| {
        r.until("no toast", |s| s.win.shown("Notification"));
    });
    r.settle();
    shot("shell-toast");
    if notify != 0 {
        if sys::exit_code(notify) != Some(0) {
            r.fail("opshell notify did not end well");
        }
        sys::close(notify);
    }
    r.timed("toast-out", |_| {});
    r.settle();
    if r.win.shown("Notification") {
        r.fail("the toast did not go");
    }
    shot("shell-toast-gone");

    // Minimized into the dock, restored from it.
    r.timed("minimize-dock", |r| r.click(WINDOW, HTMINBUTTON));
    r.until("the window did not minimize", |s| s.style() & WS_MINIMIZE != 0);
    r.settle();
    shot("shell-minimized");
    let icon = r.win.min_rect_of(WINDOW).unwrap_or([0; 4]);
    if icon[2] <= icon[0] {
        r.fail("the dock did not say where the window's icon is");
    }
    r.move_to((icon[0] + icon[2]) / 2, (icon[1] + icon[3]) / 2);
    r.timed("restore-dock", |r| {
        r.button(true);
        r.button(false);
    });
    r.until("the dock did not restore the window", |s| s.style() & (WS_MINIMIZE | WS_MAXIMIZE) == 0 && s.win.shown(WINDOW));
    r.settle_painted();
    shot("shell-restored");

    // The light mode while the shell and the window run: the dock, the
    // window's frame, the launcher, a toast.
    r.move_to(420, 300);
    r.mode(true);
    shot("shell-light");
    r.keys("key:meta_l", 2);
    r.until("the launcher did not open in the light mode", |s| s.win.shown("Launcher"));
    r.settle();
    r.keys("type:snap", 8);
    r.until("the launcher did not take what was typed", |s| s.win.title_of("Launcher").as_deref() == Some("Launcher - snap"));
    r.settle();
    shot("shell-light-launcher");
    r.keys("key:esc", 2);
    r.until("the launcher did not close", |s| !s.win.shown("Launcher"));
    r.settle();
    let notify = sys::spawn("opshell notify \"Backup complete\" \"2,418 files were copied to the USB drive.\"");
    r.until("no toast in the light mode", |s| s.win.shown("Notification"));
    r.settle();
    shot("shell-light-toast");
    if notify != 0 {
        sys::close(notify);
    }
    r.until("the toast did not go", |s| !s.win.shown("Notification"));
    r.settle();

    // The end: the window closes, the shell ends.
    r.keys("key:alt:down key:f4 key:alt:up", 4);
    r.until("Alt+F4 did not close the window", |s| s.win.style_of(WINDOW).is_none());
    r.end_shell(shell);

    // The mode is kept: with the kernel's settings cleared, a new shell
    // finds it in the registry (AppsUseLightTheme, SystemUsesLightTheme).
    if !sys::set_desktop_settings(0) {
        r.fail("cannot clear the desktop's settings");
    }
    r.frame();
    let shell = r.start_shell();
    if shell == 0 {
        return r.failures;
    }
    let modes = ua::DS_LIGHT_APPS | ua::DS_LIGHT_SYSTEM;
    r.until("the new shell did not give the kernel the mode kept in the registry", |s| s.win.desktop() & modes == modes);
    r.settle();
    shot("shell-light-restarted");
    r.mode(false);
    r.end_shell(shell);
    r.win.clear(&mut r.s);
    r.failures
}
