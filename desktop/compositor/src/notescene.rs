//! The Notepad scene (after Task Manager's and Settings'): Notepad and
//! comdlg32's Open, Save As and Find dialogs, driven by keys.
//!
//! It works in the directory of the program it is given (`\ctests` on the
//! test disk, where the Terminal scene made `work`). Carets are made
//! steady first (SetCaretBlinkTime is the desktop's), so that the
//! screenshots do not depend on the blink. Then:
//!
//! * the shell starts; the launcher starts Notepad (`notepad-start`);
//! * two lines are typed: the title gets its unsaved-changes marker
//!   (`notepad-typed`);
//! * Ctrl+Shift+S opens Save As; the directory's path typed into its name
//!   box takes it there (`notepad-saveas`), "notes" and Enter save
//!   notes.txt (the default extension added): the scene reads the file
//!   and checks its bytes (UTF-8, no byte order mark, CR LF);
//! * Ctrl+N empties the window, Ctrl+O opens Open in the directory of the
//!   last file (`notepad-open`), "notes.txt" and Enter open it again;
//! * Ctrl+F opens Find; "second" and Enter select "Second" (no Match
//!   case) (`notepad-find`); Escape closes it;
//! * the first word is cut (Ctrl+Shift+Right, Ctrl+X) and pasted on a new
//!   last line (`notepad-edited`);
//! * Alt+F4 asks whether to save the changes (`notepad-prompt`); Escape
//!   (Cancel) keeps the window; Ctrl+S saves (the bytes are checked
//!   again);
//! * Format > Font opens comdlg32's Font dialog (`notepad-font`); two
//!   Tabs, "16" and Enter choose 16 points (`notepad-font-chosen`);
//! * File > Page Setup: there is no printer, and a box says so
//!   (`notepad-pagesetup`); N answers No; Alt+F4 closes Notepad without
//!   asking;
//! * `opsh /c notepad PATH` (a console with no Terminal): opsh ends at
//!   once, with 0, while Notepad shows the file; Alt+F4 closes it;
//! * `opsh /c notepad NAME` of a file that is not there: Notepad asks
//!   whether to make it (`notepad-create`); Y makes it, empty;
//! * the shell ends.

use crate::display::Display;
use crate::pointer::Pointer;
use crate::scenes::shot;
use crate::themescene::Run;
use crate::windows::Windows;
use crate::{say, sys};
use alloc::format;
use alloc::string::String;
use opos_gfx::{Rect, Scene};
use opos_winabi::theme as t;

const UNTITLED: &str = "Untitled - Notepad";
const NOTES: &str = "notes.txt - Notepad";
const NOTES_CHANGED: &str = "*notes.txt - Notepad";
/// The caption of Notepad's own questions.
const QUESTION: &str = "Notepad";
const STEADY: u32 = 0xFFFF_FFFF;

impl Run<'_> {
    /// A key with Ctrl held (`shift`: and Shift).
    pub(crate) fn ctrl(&mut self, key: &str, shift: bool) {
        if shift {
            self.keys(&format!("key:ctrl:down key:shift:down key:{key} key:shift:up key:ctrl:up"), 6);
        } else {
            self.keys(&format!("key:ctrl:down key:{key} key:ctrl:up"), 4);
        }
    }

    /// Frames until a window titled `title` shows, then until the scene
    /// is quiet.
    pub(crate) fn shows(&mut self, title: &str, what: &str) -> bool {
        let ok = self.until(what, |s| s.win.shown(title));
        self.settle();
        ok
    }

    /// Frames until no window titled `title` shows.
    fn gone(&mut self, title: &str, what: &str) -> bool {
        let ok = self.until(what, |s| !s.win.shown(title));
        self.settle();
        ok
    }

    /// Checks that file `path` holds `want`.
    fn file_holds(&mut self, path: &str, want: &[u8], what: &str) {
        match sys::read_file(path) {
            Some(b) if b == want => {}
            Some(b) => {
                say!("opcomp: notepad scene: {path} holds {:?}", String::from_utf8_lossy(&b));
                self.fail(what);
            }
            None => self.fail(&format!("{what}: {path} cannot be read")),
        }
    }
}

pub fn notepad_scene(d: &mut Display, program: &str) -> u32 {
    let (w, h) = (d.width() as i32, d.height() as i32);
    let mut s = Scene::new(w as u32, h as u32, t::DESKTOP);
    let win = Windows::new(d.handle, Rect::new(0, 0, w, h));
    let (_, c) = d.read_cursor(0, Some(0));
    let p = Pointer::new(&mut s, c.x, c.y);
    let mut r = Run { d, s, win, p, c, failures: 0, name: "notepad" };
    r.win.pointer(&mut r.s, c.x, c.y, c.buttons != 0);
    let dir = program.rsplit_once('\\').map_or(".", |x| x.0);
    say!("opcomp: notepad scene: working in {dir}");
    r.move_to(1200, 40);
    sys::set_caret_blink(STEADY);
    let shell = r.start_shell();
    if shell == 0 {
        return r.failures;
    }

    // The launcher starts Notepad; two lines typed.
    if !r.launch("notepad", UNTITLED) {
        return r.failures;
    }
    shot("notepad-start");
    r.type_text("Hello from Notepad.", true);
    r.type_text("Second line", false);
    r.shows(&format!("*{UNTITLED}"), "Notepad's title did not mark the unsaved changes");
    shot("notepad-typed");

    // Save As: the directory, then the name.
    r.ctrl("s", true);
    if r.shows("Save As", "Save As did not open") {
        r.type_text(dir, true);
        r.settle();
        shot("notepad-saveas");
        r.type_text("notes", true);
        r.gone("Save As", "Save As did not close");
    }
    r.shows(NOTES, "Notepad's title did not become the file's name");
    let path = format!("{dir}\\notes.txt");
    r.file_holds(&path, b"Hello from Notepad.\r\nSecond line", "Save As did not write the text");

    // New, then Open.
    r.ctrl("n", false);
    r.shows(UNTITLED, "New did not empty the window");
    r.ctrl("o", false);
    if r.shows("Open", "Open did not open") {
        shot("notepad-open");
        r.type_text("notes.txt", true);
        r.gone("Open", "Open did not close");
    }
    r.shows(NOTES, "Open did not open notes.txt");

    // Find, without Match case.
    r.ctrl("f", false);
    if r.shows("Find", "Find did not open") {
        r.type_text("second", true);
        r.settle();
        shot("notepad-find");
        r.keys("key:esc", 2);
        r.gone("Find", "Find did not close");
    }

    // The first word cut and pasted on a new last line.
    r.ctrl("home", false);
    r.ctrl("right", true);
    r.ctrl("x", false);
    r.ctrl("end", false);
    r.keys("key:ret", 2);
    r.ctrl("v", false);
    r.shows(NOTES_CHANGED, "Notepad's title did not mark the edit");
    shot("notepad-edited");

    // Closing asks first; Cancel keeps the window, Ctrl+S saves.
    r.keys("key:alt:down key:f4 key:alt:up", 4);
    if r.shows(QUESTION, "Notepad did not ask before closing with unsaved changes") {
        shot("notepad-prompt");
        r.keys("key:esc", 2);
        r.gone(QUESTION, "the question did not close");
    }
    if !r.win.shown(NOTES_CHANGED) {
        r.fail("Notepad closed although Cancel was chosen");
    }
    r.ctrl("s", false);
    r.shows(NOTES, "Save did not take the marker away");
    r.file_holds(&path, b"from Notepad.\r\nSecond line\r\nHello ", "Save did not write the edited text");

    // Format > Font: the size box (two Tabs on) takes 16.
    r.keys("key:alt:down key:o key:alt:up key:f", 6);
    if r.shows("Font", "Format > Font did not open the Font dialog") {
        shot("notepad-font");
        r.keys("key:tab key:tab", 4);
        r.type_text("16", true);
        r.gone("Font", "the Font dialog did not close");
        shot("notepad-font-chosen");
    }

    // File > Page Setup: no printer. The box's caption is Notepad's
    // title, so it is told by the number of windows.
    let before = r.win.count();
    r.keys("key:alt:down key:f key:alt:up key:u", 6);
    if r.until("Page Setup did not say that there is no printer", |s| s.win.count() > before) {
        r.settle();
        shot("notepad-pagesetup");
        r.keys("type:n", 2);
        r.until("the printer box did not close", |s| s.win.count() == before);
        r.settle();
    }
    r.close(NOTES);

    // opsh starts Notepad with a file and does not wait for it.
    let opsh = sys::spawn_hidden(&format!("opsh /c notepad {path}"));
    if opsh == 0 {
        r.fail("cannot start opsh");
    } else {
        r.until("opsh did not start Notepad with notes.txt and end", |s| sys::exit_code(opsh).is_some() && s.win.shown(NOTES));
        if sys::exit_code(opsh) != Some(0) {
            r.fail("opsh did not end with 0 after starting Notepad");
        }
        sys::close(opsh);
        r.settle();
        r.close(NOTES);
    }

    // A file that is not there: Notepad asks, and makes it.
    let opsh = sys::spawn_hidden(&format!("opsh /c notepad {dir}\\fresh"));
    if opsh == 0 {
        r.fail("cannot start opsh");
    } else {
        if r.shows(QUESTION, "Notepad did not ask whether to make fresh.txt") {
            shot("notepad-create");
            r.keys("type:y", 2);
            r.gone(QUESTION, "the question did not close");
        }
        r.shows("fresh.txt - Notepad", "Notepad did not open the file it made");
        r.file_holds(&format!("{dir}\\fresh.txt"), b"", "Notepad did not make fresh.txt empty");
        r.until("opsh did not end", |_| sys::exit_code(opsh).is_some());
        sys::close(opsh);
        r.close("fresh.txt - Notepad");
    }

    r.end_shell(shell);
    sys::set_caret_blink(opos_winabi::user::DEFAULT_CARET_BLINK);
    r.win.clear(&mut r.s);
    r.failures
}
