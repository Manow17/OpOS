//! The App Store's scene (after the real programs').
//!
//! The harness serves its repositories over HTTP on the host (signed
//! with the test key, which it has made this system trust for the run),
//! reached through QEMU's user-mode network: `main` (Hello App 1.0, and
//! Tampered App 1.0 whose package was changed after it was signed),
//! `update` (Hello App 1.1 and the same Tampered App), `badkey` (signed
//! by a key nothing trusts), `replay` (which goes back to an older
//! catalogue once its newer one has been read) and `slow` (which never
//! gets to the end of its answer). The registry names `main`; the scene is
//! given the repositories' base URL. With the shell started again:
//!
//! * the launcher, given "store", starts the App Store, which lists
//!   `main`'s two apps, Hello App chosen (`store-browse`); Install
//!   downloads, checks and installs it into `C:\Program Files\Hello`
//!   (`store-installed`: the scene waits for the manifest on the disk);
//! * the launcher, given "hello", starts it: it shows version 1.0
//!   (`store-app`); while it runs, `oppkg` is refused its update and its
//!   removal, and leaves version 1.0 as it was;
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
//!   "hello" typed and nothing found);
//! * `oppkg /repo <base>replay/ list` takes the newer catalogue; then
//!   `store.exe` and `oppkg` both refuse the older one served there (in
//!   the log);
//! * `store.exe /repo <base>slow/` shows its window, loading, with
//!   nothing to press (`store-loading`), and closes when told to: the
//!   window's thread does not wait for the server.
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
/// Its caption while a catalogue loads.
const LOADING: &str = "App Store - Loading";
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

    /// Frames until the store has its catalogue, or knows it cannot (its
    /// caption stops saying that it loads).
    fn store_loaded(&mut self) {
        self.wait_long("the App Store did not end loading", |s| s.win.title_of(STORE).as_deref() == Some(STORE));
        self.settle();
    }

    /// Starts `store.exe` with `args`; frames until its window shows.
    fn open_store(&mut self, args: &str) -> usize {
        let p = sys::spawn(&format!("store.exe {args}"));
        if p == 0 {
            self.fail("cannot start store.exe");
            return 0;
        }
        self.until("the App Store did not open", |s| s.win.shown(STORE));
        p
    }

    /// Runs `oppkg` with `args` to its end, which must be exit code
    /// `want`.
    fn oppkg(&mut self, args: &str, want: u32) {
        let p = sys::spawn_hidden(&format!("oppkg.exe {args}"));
        if p == 0 {
            self.fail("cannot start oppkg.exe");
            return;
        }
        if self.wait_long(&format!("oppkg {args} did not end"), |_| sys::exit_code(p).is_some()) {
            let code = sys::exit_code(p);
            if code != Some(want) {
                self.fail(&format!("oppkg {args} ended with {code:?}, not {want}"));
            }
        }
        sys::close(p);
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
    r.store_loaded();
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
        // Neither updated nor removed while it runs, and nothing is left
        // of the attempts.
        r.oppkg(&format!("/repo {base}update/ update Hello"), 1);
        if sys::read_file("C:\\Program Files\\.opos-staging\\Hello\\opos-package.txt").is_some() {
            r.fail("the refused update left its unpacked files");
        }
        r.oppkg("remove Hello", 1);
        if !Run::installed_is("1.0") {
            r.fail("Hello App 1.0 is not whole after the refused update and removal");
        }
        r.close(HELLO);
    }

    // The update, from another repository; the tampered package refused.
    let p = r.open_store(&format!("/repo {base}update/"));
    r.store_loaded();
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
    r.store_loaded();
    shot("store-badkey");
    r.close_store(p);

    // Remove, from the launcher's store: asked first, then gone.
    if r.launch("store", STORE) {
        r.store_loaded();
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

    // An old catalogue served again, after oppkg took the newer one.
    r.oppkg(&format!("/repo {base}replay/ list"), 0);
    let p = r.open_store(&format!("/repo {base}replay/"));
    r.store_loaded();
    r.close_store(p);
    r.oppkg(&format!("/repo {base}replay/ list"), 1);

    // A server that never ends its answer: the window is there, says so,
    // and closes at once (its thread is not the one that waits).
    let p = r.open_store(&format!("/repo {base}slow/"));
    r.until("the App Store does not say that it loads", |s| s.win.title_of(STORE).as_deref() == Some(LOADING));
    r.settle();
    shot("store-loading");
    r.close_store(p);
    r.end_store(shell)
}
