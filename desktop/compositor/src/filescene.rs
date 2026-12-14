//! The File Manager, Image Viewer and Calculator scenes (after Task
//! Manager's, Settings' and Notepad's).
//!
//! The harness puts five files in `\ctests\pictures` on the test disk
//! (desktop/tests/pictures: badge.png, canyon.jpg, mosaic.bmp, notes.txt
//! and torn.png, a PNG cut in half); the scene is given `\ctests`'s path.
//! Then, with the shell started again:
//!
//! * the launcher, given "file", starts the File Manager at the drives
//!   (`files-drives`); the test disk's letter typed and Enter, "ctests"
//!   and Enter, "p" and Enter go to the pictures (`files-pictures`);
//! * Ctrl+Shift+N makes a folder and opens its name for typing
//!   (`files-new-folder`: the carets are steady in these scenes); "Trips"
//!   and Enter name it; F2, "Holiday" and Enter rename it
//!   (`files-renamed`);
//! * badge.png is copied (Ctrl+C) and pasted (Ctrl+V) into Holiday, and
//!   notes.txt cut (Ctrl+X) and pasted there (`files-pasted`); Enter on
//!   notes.txt opens it in Notepad (`files-notepad`), Alt+F4 closes it;
//!   Backspace goes back each time;
//! * another new folder, "Old", is deleted: Delete asks first
//!   (`files-delete`), Y answers Yes;
//! * a double click on canyon.jpg opens it in the Image Viewer, shrunk to
//!   fit (`viewer-fit`); 1 shows it at 100% (`viewer-actual`); the Right
//!   arrow shows the next picture, mosaic.bmp, smaller than the window
//!   (`viewer-next`), then torn.png, which it cannot open: a message box
//!   says why (`viewer-error`); Enter closes the box, and Right wraps
//!   round to badge.png, transparent over a checkerboard
//!   (`viewer-alpha`), and in the light mode (`viewer-light`, switched
//!   with `opshell mode` while it runs); Ctrl+O shows the Open dialog in the pictures'
//!   folder (`viewer-open`), where "mosaic.bmp" and Enter open that
//!   picture; Alt+F4 closes the viewer, the close button the File
//!   Manager;
//! * the launcher starts the Calculator: "0.1+0.2*3=" typed shows 0.9
//!   (`calc-result`); 2, √ (@), x² (q) and = show sqr(sqrt(2)) = 2
//!   (`calc-functions`); Ctrl+C copies it, Escape clears, Ctrl+V pastes
//!   it back; Alt+F4 closes it and the shell ends.
//!
//! The programs log what they did; the harness checks the log and, once
//! OpOS has shut down, what is on the disk. The File Manager's dates
//! (when the test ran) are blanked in its screenshots (`mask=`), with
//! what a window over them blurs into its glass.

use crate::appscene::{BOX_INSET, minus};
use crate::display::Display;
use crate::pointer::Pointer;
use crate::scenes::shot_masked;
use crate::themescene::Run;
use crate::windows::Windows;
use crate::say;
use alloc::format;
use alloc::vec::Vec;
use opos_gfx::{Rect, Scene};
use opos_winabi::theme as t;

#[path = "../../files/src/layout.rs"]
#[allow(dead_code)]
mod fm;

const FILE_MANAGER: &str = " - File Manager";
const VIEWER: &str = " - Image Viewer";
/// The caption of the Image Viewer's message boxes.
const VIEWER_BOX: &str = "Image Viewer";
/// The caption of the File Manager's question before it deletes.
const DELETE: &str = "Delete";
const CALCULATOR: &str = "Calculator";
/// The caption of comdlg32's Open dialog.
const OPEN: &str = "Open";
/// The caret blink time the scene sets: steady carets.
const STEADY: u32 = 0xFFFF_FFFF;
/// Where the pointer waits, away from the windows.
const REST: (i32, i32) = (1200, 40);

impl Run<'_> {
    /// Frames until a window titled `title` shows, then until the scene
    /// is quiet.
    fn appears(&mut self, title: &str) -> bool {
        self.shows(title, &format!("{title} did not show"))
    }

    /// Frames until window `title` has drawn again (after keys it was
    /// given), then until the scene is quiet.
    fn redrawn(&mut self, title: &str, before: u32) {
        self.until(&format!("{title} did not draw again"), |s| s.win.updates_of(title).unwrap_or(0) > before);
        self.settle();
    }

    /// Keys `spec` (`n` key events) to window `title`, then frames until
    /// it has drawn again and the scene is quiet.
    fn keys_to(&mut self, title: &str, spec: &str, n: u64) {
        let before = self.win.updates_of(title).unwrap_or(0);
        self.keys(spec, n);
        self.redrawn(title, before);
    }

    /// The File Manager's date column on the screen (window `title`): when
    /// the test ran.
    fn date_masks(&self, title: &str) -> Vec<[i32; 4]> {
        let Some(c) = self.win.client_of(title) else { return Vec::new() };
        let l = fm::Layout::of(c[2] - c[0], c[3] - c[1]);
        let (x0, x1) = fm::Layout::columns(l.list[2] - l.list[0])[fm::MODIFIED];
        alloc::vec![[c[0] + l.list[0] + x0, c[1] + l.list[1] + 2, c[0] + l.list[0] + x1, c[1] + l.list[3] - 2]]
    }

    /// `masks` with window `title` over them: what of them its client
    /// area hides is left out, and what of its frame and glass caption is
    /// near them is masked too (the glass blurs what is under it, the rim
    /// blends with it).
    fn masks_under(&self, masks: Vec<[i32; 4]>, title: &str) -> Vec<[i32; 4]> {
        let (Some(v), Some(c)) = (self.win.visible_of(title), self.win.client_of(title)) else { return masks };
        let hole = [c[0] + BOX_INSET, c[1] + BOX_INSET, c[2] - BOX_INSET, c[3] - BOX_INSET];
        // Farther than the blur reaches.
        const NEAR: i32 = 16;
        let frame = minus([v.x0, v.y0, v.x1, v.y1], hole);
        let mut all = masks.clone();
        for m in &masks {
            let near = [m[0] - NEAR, m[1] - NEAR, m[2] + NEAR, m[3] + NEAR];
            for f in &frame {
                let r = [f[0].max(near[0]), f[1].max(near[1]), f[2].min(near[2]), f[3].min(near[3])];
                if r[0] < r[2] && r[1] < r[3] {
                    all.push(r);
                }
            }
        }
        all.iter().flat_map(|m| minus(*m, hole)).collect()
    }

    /// Double-clicks at (x, y) on the screen: the four button changes
    /// asked for at once (one at a time, waiting for each, they can take
    /// longer than the double-click time under emulation).
    pub(crate) fn double_click(&mut self, x: i32, y: i32) {
        self.move_to(x, y);
        let want = self.c.events + 4;
        for b in ["down", "up", "down", "up"] {
            say!("OPOS-INJECT btn:left:{b}");
        }
        self.until("the double click did not come", |s| s.c.events >= want && s.c.buttons == 0);
    }
}

pub fn files_scene(d: &mut Display, folder: &str) -> u32 {
    let (w, h) = (d.width() as i32, d.height() as i32);
    let mut s = Scene::new(w as u32, h as u32, t::DESKTOP);
    let win = Windows::new(d.handle, Rect::new(0, 0, w, h));
    let (_, c) = d.read_cursor(0, Some(0));
    let p = Pointer::new(&mut s, c.x, c.y);
    let mut r = Run { d, s, win, p, c, failures: 0, name: "files" };
    r.win.pointer(&mut r.s, c.x, c.y, c.buttons != 0);
    say!("opcomp: files scene: the pictures are in {folder}\\pictures");
    let Some(letter) = folder.chars().next().filter(|c| c.is_ascii_alphabetic()).map(|c| c.to_ascii_lowercase()) else {
        r.fail(&format!("no drive in the folder {folder:?}"));
        return r.failures;
    };
    r.move_to(REST.0, REST.1);
    crate::sys::set_caret_blink(STEADY);
    let shell = r.start_shell();
    if shell == 0 {
        crate::sys::set_caret_blink(opos_winabi::user::DEFAULT_CARET_BLINK);
        return r.failures;
    }

    // The File Manager, from the launcher: the drives, then the pictures.
    let drives = format!("Drives{FILE_MANAGER}");
    if !r.launch("file", &drives) {
        return r.end_files(shell);
    }
    shot_masked("files-drives", &[]);
    r.type_text(&format!("{letter}"), true);
    let root = format!("{}:\\{FILE_MANAGER}", letter.to_ascii_uppercase());
    r.appears(&root);
    r.type_text("ctests", true);
    r.appears(&format!("ctests{FILE_MANAGER}"));
    r.type_text("p", true);
    let pictures = format!("pictures{FILE_MANAGER}");
    if !r.appears(&pictures) {
        return r.end_files(shell);
    }
    let masks = r.date_masks(&pictures);
    shot_masked("files-pictures", &masks);

    // A new folder, named as it is made, then renamed.
    r.keys_to(&pictures, "key:ctrl:down key:shift:down key:n key:shift:up key:ctrl:up", 6);
    let masks = r.date_masks(&pictures);
    shot_masked("files-new-folder", &masks);
    r.type_text("Trips", false);
    r.keys_to(&pictures, "key:ret", 2);
    r.keys_to(&pictures, "key:f2", 2);
    r.type_text("Holiday", false);
    r.keys_to(&pictures, "key:ret", 2);
    let masks = r.date_masks(&pictures);
    shot_masked("files-renamed", &masks);

    // badge.png copied into Holiday (the rows: Holiday, badge.png,
    // canyon.jpg, mosaic.bmp, notes.txt, torn.png), notes.txt moved
    // there.
    let holiday = format!("Holiday{FILE_MANAGER}");
    r.keys_to(&pictures, "key:home key:down", 4);
    r.ctrl("c", false);
    r.keys("key:home key:ret", 4);
    r.appears(&holiday);
    r.keys_to(&holiday, "key:ctrl:down key:v key:ctrl:up", 4);
    r.keys("key:backspace", 2);
    r.appears(&pictures);
    r.keys_to(&pictures, "key:down key:down key:down key:down", 8);
    r.ctrl("x", false);
    r.keys("key:home key:ret", 4);
    r.appears(&holiday);
    r.keys_to(&holiday, "key:ctrl:down key:v key:ctrl:up", 4);
    let masks = r.date_masks(&holiday);
    shot_masked("files-pasted", &masks);

    // notes.txt (selected) opened in Notepad.
    r.keys("key:ret", 2);
    let notes = "notes.txt - Notepad";
    if r.appears(notes) {
        let masks = r.date_masks(&holiday);
        let masks = r.masks_under(masks, notes);
        shot_masked("files-notepad", &masks);
        r.close(notes);
    }
    // (When a window closes the foreground goes to nobody in OpOS: a
    // click on the status line gives it back to the File Manager, whose
    // list takes the focus.)
    if let Some(cl) = r.win.client_of(&holiday) {
        let l = fm::Layout::of(cl[2] - cl[0], cl[3] - cl[1]);
        r.click_in(&holiday, l.status);
        r.move_to(REST.0, REST.1);
        r.settle();
    }
    r.keys("key:backspace", 2);
    r.appears(&pictures);

    // A folder deleted, asked first.
    r.keys_to(&pictures, "key:ctrl:down key:shift:down key:n key:shift:up key:ctrl:up", 6);
    r.type_text("Old", false);
    r.keys_to(&pictures, "key:ret", 2);
    r.keys("key:delete", 2);
    if r.until("the File Manager did not ask before deleting", |s| s.win.shown(DELETE)) {
        r.settle();
        let masks = r.date_masks(&pictures);
        let masks = r.masks_under(masks, DELETE);
        shot_masked("files-delete", &masks);
        r.keys("type:y", 2);
        r.until("the Delete box did not close", |s| !s.win.shown(DELETE));
        r.settle();
    }

    // canyon.jpg (the third row) opened in the Image Viewer by a double
    // click.
    let Some(cl) = r.win.client_of(&pictures) else {
        r.fail("the File Manager has gone");
        return r.end_files(shell);
    };
    let l = fm::Layout::of(cl[2] - cl[0], cl[3] - cl[1]);
    let row = 2;
    r.double_click(cl[0] + l.list[0] + 120, cl[1] + l.list[1] + 2 + row * fm::ROW + fm::ROW / 2);
    let canyon = format!("canyon.jpg{VIEWER}");
    r.move_to(REST.0, REST.1);
    if r.appears(&canyon) {
        let masks = r.date_masks(&pictures);
        let masks = r.masks_under(masks, &canyon);
        shot_masked("viewer-fit", &masks);
        r.keys_to(&canyon, "key:1", 2);
        shot_masked("viewer-actual", &masks);
        r.keys("key:right", 2);
        let mosaic = format!("mosaic.bmp{VIEWER}");
        r.appears(&mosaic);
        let masks = r.date_masks(&pictures);
        let masks = r.masks_under(masks, &mosaic);
        shot_masked("viewer-next", &masks);
        r.keys("key:right", 2);
        let torn = format!("torn.png{VIEWER}");
        if r.until("the Image Viewer did not say it cannot open torn.png", |s| s.win.shown(VIEWER_BOX)) {
            r.settle();
            let masks = r.date_masks(&pictures);
            let masks = r.masks_under(masks, &torn);
            let masks = r.masks_under(masks, VIEWER_BOX);
            shot_masked("viewer-error", &masks);
            r.keys("key:ret", 2);
            r.until("the Image Viewer's box did not close", |s| !s.win.shown(VIEWER_BOX));
            r.settle();
        }
        r.keys("key:right", 2);
        let badge = format!("badge.png{VIEWER}");
        r.appears(&badge);
        let masks = r.date_masks(&pictures);
        let masks = r.masks_under(masks, &badge);
        shot_masked("viewer-alpha", &masks);
        // The Image Viewer in the light mode (switched while it and the
        // File Manager run), then dark again.
        r.mode(true);
        let masks = r.date_masks(&pictures);
        let masks = r.masks_under(masks, &badge);
        shot_masked("viewer-light", &masks);
        r.mode(false);

        // Open: the dialog starts in the pictures' folder.
        r.ctrl("o", false);
        if r.until("the Image Viewer's Open dialog did not open", |s| s.win.shown(OPEN)) {
            r.settle();
            let masks = r.date_masks(&pictures);
            let masks = r.masks_under(masks, &badge);
            let masks = r.masks_under(masks, OPEN);
            shot_masked("viewer-open", &masks);
            r.type_text("mosaic.bmp", true);
            r.until("the Open dialog did not close", |s| !s.win.shown(OPEN));
        }
        r.appears(&mosaic);
        r.close(&mosaic);
    }
    r.click(&pictures, crate::theme::HTCLOSE);
    r.until("the File Manager did not close", |s| s.win.style_of(&pictures).is_none());
    r.settle();

    // The Calculator: typed, with functions, copied and pasted.
    if r.launch("calc", CALCULATOR) {
        r.type_text("0.1+0.2*3=", false);
        r.settle();
        shot_masked("calc-result", &[]);
        r.keys_to(CALCULATOR, "key:esc", 2);
        r.type_text("2@q=", false);
        r.settle();
        shot_masked("calc-functions", &[]);
        r.ctrl("c", false);
        r.keys_to(CALCULATOR, "key:esc", 2);
        r.ctrl("v", false);
        r.settle();
        r.close(CALCULATOR);
    }
    r.end_files(shell)
}

impl Run<'_> {
    /// Ends the scene: the shell, the steady carets.
    fn end_files(&mut self, shell: usize) -> u32 {
        self.end_shell(shell);
        crate::sys::set_caret_blink(opos_winabi::user::DEFAULT_CARET_BLINK);
        self.win.clear(&mut self.s);
        self.failures
    }
}
