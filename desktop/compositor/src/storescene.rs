//! The App Store's scene (after the real programs').
//!
//! The harness serves three repositories over HTTP on the host (signed
//! with the test key, which it has made this system trust for the run),
//! reached through QEMU's user-mode network: `main` (Hello App 1.0, and
//! Tampered App 1.0 whose package was changed after it was signed),
//! `update` (Hello App 1.1 and the same Tampered App) and `badkey` (signed
//! by a key nothing trusts). The registry names `main`; the scene is given
//! the repositories' base URL. With the shell started again:
//!
//! * the launcher, given "store", starts the App Store, which lists
//!   `main`'s two apps, Hello App chosen (`store-browse`); Install
//!   downloads, checks and installs it into `C:\Program Files\Hello`
//!   (`store-installed`: the scene waits for the manifest on the disk);
//! * the launcher, given "hello", starts it: it shows version 1.0
//!   (`store-app`);
//! * `store.exe /repo <base>update/` offers 1.1 as an update
//!   (`store-update`); Update installs it (`store-updated`); the Tampered
//!   App's row chosen, Install is refused with a message box
//!   (`store-tampered`); the launcher starts Hello App again (1.1 now,
//!   in the log);
//! * `store.exe /repo <base>badkey/` refuses the catalogue and says why
//!   (`store-badkey`);
//! * the App Store from the launcher again: Remove asks first
//!   (`store-remove`), Y answers Yes, and the app is gone
//!   (`store-removed`), from the launcher too (`store-launcher-gone`,
//!   "hello" typed and nothing found).
//!
//! The store and the app log what they did; the harness checks the log
//! and, once OpOS has shut down, that `\Program Files` on the disk holds
//! nothing.

use crate::display::Display;
use crate::pointer::Pointer;
use crate::scenes::shot;
use crate::themescene::{MAX_FRAMES, Run};
use crate::windows::Windows;
use crate::{say, sys};
use alloc::format;
use opos_gfx::{Rect, Scene};
use opos_winabi::theme as t;

#[path = "../../store/src/layout.rs"]
#[allow(dead_code)]
mod sl;

/// The store's window, its boxes' captions, the test app's window.
const STORE: &str = "App Store";
const NOT_INSTALLED: &str = "Not installed";
const REMOVE: &str = "Remove app";
const HELLO: &str = "Hello App";
/// What the installed app's manifest is.
const MANIFEST: &str = "C:\\Program Files\\Hello\\opos-package.txt";
const STEADY: u32 = 0xFFFF_FFFF;
const REST: (i32, i32) = (1200, 40);

impl Run<'_> {
    /// Frames until `done`, a minute at most (downloads and installs run
    /// on the store's worker thread, which posts its progress).
    fn wait_long(&mut self, what: &str, done: impl Fn(&Self) -> bool) -> bool {
        for _ in 0..6 * MAX_FRAMES {
            if done(self) {
                return true;
            }
            self.frame();
        }
        self.fail(what);
        false
    }

    /// Clicks store button `i`.
    fn store_button(&mut self, i: usize) {
        let Some(c) = self.win.client_of(STORE) else {
            self.fail("the App Store has no window");
            return;
        };
        let l = sl::Layout::of(c[2] - c[0], c[3] - c[1]);
        self.click_in(STORE, l.buttons[i]);
    }

    /// Clicks row `i` of the store's list.
    fn store_row(&mut self, i: i32) {
        let Some(c) = self.win.client_of(STORE) else { return };
        let l = sl::Layout::of(c[2] - c[0], c[3] - c[1]);
        let y = l.list[1] + 2 + i * sl::ROW;
        self.click_in(STORE, [l.list[0] + 40, y, l.list[0] + 200, y + sl::ROW]);
    }

    /// Frames until the store has drawn again since `before`, then until
    /// the scene is quiet.
    fn store_drawn(&mut self, before: u32, what: &str) {
        self.wait_long(what, |s| s.win.updates_of(STORE).unwrap_or(0) > before);
        self.settle();
    }

    /// Whether the installed app's manifest says `version`.
    fn installed_is(version: &str) -> bool {
        sys::read_file(MANIFEST).is_some_and(|b| alloc::string::String::from_utf8_lossy(&b).contains(&format!("version={version}\n")))
    }

    /// Starts `store.exe` with `args`; frames until its window shows.
    fn open_store(&mut self, args: &str) -> usize {
        let p = sys::spawn(&format!("store.exe {args}"));
        if p == 0 {
            self.fail("cannot start store.exe");
            return 0;
        }
        self.until("the App Store did not open", |s| s.win.shown(STORE));
        self.settle();
        p
    }

    /// Alt+F4 to the store started as `p`; frames until it has gone and
    /// ended.
    fn close_store(&mut self, p: usize) {
        self.close(STORE);
        if p != 0 {
            self.until("store.exe did not end", |_| sys::exit_code(p).is_some());
            sys::close(p);
        }
    }

    fn end_store(&mut self, shell: usize) -> u32 {
        self.end_shell(shell);
        sys::set_caret_blink(opos_winabi::user::DEFAULT_CARET_BLINK);
        self.win.clear(&mut self.s);
        self.failures
    }
}

pub fn store_scene(d: &mut Display, base: &str) -> u32 {
    let (w, h) = (d.width() as i32, d.height() as i32);
    let mut s = Scene::new(w as u32, h as u32, t::DESKTOP);
    let win = Windows::new(d.handle, Rect::new(0, 0, w, h));
    let (_, c) = d.read_cursor(0, Some(0));
    let p = Pointer::new(&mut s, c.x, c.y);
    let mut r = Run { d, s, win, p, c, failures: 0, name: "store" };
    r.win.pointer(&mut r.s, c.x, c.y, c.buttons != 0);
    say!("opcomp: store scene: the repositories are at {base}");
    r.move_to(REST.0, REST.1);
    sys::set_caret_blink(STEADY);
    let shell = r.start_shell();
    if shell == 0 {
        sys::set_caret_blink(opos_winabi::user::DEFAULT_CARET_BLINK);
        return r.failures;
    }

    // Browse and install, from the launcher.
    if !r.launch("store", STORE) {
        return r.end_store(shell);
    }
    shot("store-browse");
    let before = r.win.updates_of(STORE).unwrap_or(0);
    r.store_button(sl::INSTALL);
    r.wait_long("Hello App 1.0 was not installed", |_| Run::installed_is("1.0"));
    r.store_drawn(before, "the App Store did not draw after installing");
    r.move_to(REST.0, REST.1);
    r.settle();
    shot("store-installed");
    r.close(STORE);

    // The launcher starts what was installed.
    if r.launch("hello", HELLO) {
        shot("store-app");
        r.close(HELLO);
    }

    // The update, from another repository; the tampered package refused.
    let p = r.open_store(&format!("/repo {base}update/"));
    shot("store-update");
    let before = r.win.updates_of(STORE).unwrap_or(0);
    r.store_button(sl::UPDATE);
    r.wait_long("Hello App 1.1 was not installed", |_| Run::installed_is("1.1"));
    r.store_drawn(before, "the App Store did not draw after updating");
    r.move_to(REST.0, REST.1);
    r.settle();
    shot("store-updated");
    r.store_row(1);
    r.settle();
    r.store_button(sl::INSTALL);
    if r.wait_long("the tampered package was not refused", |s| s.win.shown(NOT_INSTALLED)) {
        r.move_to(REST.0, REST.1);
        r.settle();
        shot("store-tampered");
        r.keys("key:ret", 2);
        r.until("the message box did not close", |s| !s.win.shown(NOT_INSTALLED));
        r.settle();
    }
    r.close_store(p);
    if sys::read_file("C:\\Program Files\\Tampered\\opos-package.txt").is_some() {
        r.fail("the tampered package was installed");
    }
    if r.launch("hello", HELLO) {
        r.close(HELLO);
    }

    // A catalogue signed by a key the system does not trust.
    let p = r.open_store(&format!("/repo {base}badkey/"));
    shot("store-badkey");
    r.close_store(p);

    // Remove, from the launcher's store: asked first, then gone.
    if r.launch("store", STORE) {
        r.store_button(sl::REMOVE);
        if r.until("the App Store did not ask before removing", |s| s.win.shown(REMOVE)) {
            r.move_to(REST.0, REST.1);
            r.settle();
            shot("store-remove");
            r.keys("type:y", 2);
            r.until("the Remove box did not close", |s| !s.win.shown(REMOVE));
        }
        r.wait_long("Hello App was not removed", |_| sys::read_file(MANIFEST).is_none());
        r.settle();
        shot("store-removed");
        r.close(STORE);
    }
    if r.find("hello") {
        shot("store-launcher-gone");
        r.keys("key:esc", 2);
        r.until("the launcher did not close", |s| !s.win.shown("Launcher"));
        r.settle();
    }
    r.end_store(shell)
}
