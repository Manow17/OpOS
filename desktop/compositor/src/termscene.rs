//! The Terminal scene: the desktop shell's launcher starts the Terminal,
//! whose console runs opsh, and keys typed into its window run commands.
//!
//! The harness puts `termtest.exe` (desktop/tests/programs/termtest.c) in
//! `\ctests` on the test disk; the scene is given its path. Then:
//!
//! * the shell starts; the Win key opens the launcher, "terminal" is
//!   typed and Enter starts the Terminal (terminal.exe starts opsh in a
//!   new console, and kernel32 a Terminal to show it): the window with
//!   opsh's greeting and prompt (`terminal-start`);
//! * typed commands make a directory on the test disk and go into it,
//!   write a file with a redirection (`echo ... > greeting.txt`), pipe it
//!   through `termtest upper` into another (`... | termtest upper >
//!   shout.txt`), show it (`type`) and list the directory (`dir`): the
//!   scene reads shout.txt itself and checks it holds the line in
//!   capitals (`terminal-files`);
//! * selecting (`cls` and three `echo` lines first; the caption shows
//!   "Select - " or "Mark - " while selecting, as Windows's console does):
//!   the left button dragged over "title pasted" selects it
//!   (`terminal-select`) and Enter copies it; `notepad` starts Notepad,
//!   Ctrl+V pastes it there and Save As writes `pasted.txt`, which the
//!   scene reads back; Notepad closes, and Ctrl+V in the Terminal types
//!   the line, which opsh runs (the caption becomes "pasted"). Ctrl+Shift+M
//!   starts mark mode at the cursor; Up, Home and Shift+End select the
//!   line "title marked" (`terminal-mark`), Ctrl+C copies it, the right
//!   button pastes it and opsh runs it. A double click selects the word
//!   "copied", Ctrl+Shift+C copies it, "title " and Ctrl+V run it;
//! * `cls` and `termtest`: colours, VT renditions, a box drawn by moving
//!   the cursor, lines moved by ScrollConsoleScreenBuffer
//!   (`terminal-colors`);
//! * the network tools on the test network (QEMU's user-mode network:
//!   10.0.2.15 from DHCP, gateway 10.0.2.2, IPv6 addresses from a fixed
//!   secret): `ping` to 127.0.0.1 and ::1, the round-trip times blanked
//!   (`terminal-ping`); `ipconfig /all`, the lease's times blanked
//!   (`terminal-ipconfig`); `netstat -rn`, the routing table
//!   (`terminal-netstat`);
//! * `termtest lines 300`: the Terminal scrolls 300 lines through its
//!   window; the frames from Enter until it shows the end are timed,
//!   OPOS-METRIC terminal_scroll (`terminal-scrolled`);
//! * `exit` ends opsh, and so the console, and the Terminal's window
//!   closes; `opshell exit` ends the shell.
//!
//! Typed keys queue up in the console's input and opsh takes them a line
//! at a time, so each step's commands are typed at once, ending with
//! `title NAME`: opsh writes its prompt and then sets the console's title
//! to NAME, and the Terminal sets its window's caption to the console's
//! title once it has painted what goes with it. The scene waits for that
//! caption.

use crate::display::Display;
use crate::pointer::Pointer;
use crate::scenes::{avg, pct, shot, shot_masked};
use crate::themescene::{MAX_FRAMES, Run};
use crate::windows::Windows;
use crate::{say, sys};
use alloc::format;
use alloc::string::String;
use opos_gfx::{Rect, Scene};
use opos_winabi::theme as t;

/// The lines `termtest lines` writes for the scrolling figure.
const SCROLL_LINES: u32 = 300;

/// The QEMU key for character `c` and whether Shift goes with it (a US
/// keyboard).
pub(crate) fn qcode(c: char) -> Option<(String, bool)> {
    let plain = |s: &str| Some((String::from(s), false));
    let shifted = |s: &str| Some((String::from(s), true));
    match c {
        'a'..='z' | '0'..='9' => Some((String::from(c), false)),
        'A'..='Z' => Some((String::from(c.to_ascii_lowercase()), true)),
        ' ' => plain("spc"),
        '.' => plain("dot"),
        ',' => plain("comma"),
        '\\' => plain("backslash"),
        '/' => plain("slash"),
        '-' => plain("minus"),
        '=' => plain("equal"),
        ';' => plain("semicolon"),
        '\'' => plain("apostrophe"),
        '|' => shifted("backslash"),
        '>' => shifted("dot"),
        '<' => shifted("comma"),
        ':' => shifted("semicolon"),
        '_' => shifted("minus"),
        '"' => shifted("apostrophe"),
        '%' => shifted("5"),
        '+' => shifted("equal"),
        '*' => shifted("8"),
        '@' => shifted("2"),
        _ => None,
    }
}

impl Run<'_> {
    /// Types `line` and Enter, a few keys at a time.
    fn type_line(&mut self, line: &str) {
        self.type_text(line, true);
    }

    /// Types `text` (and Enter if `enter`), a few keys at a time.
    pub fn type_text(&mut self, text: &str, enter: bool) {
        let mut spec = String::new();
        let mut n = 0;
        let end = if enter { Some(None) } else { None };
        for c in text.chars().map(Some).chain(end) {
            let (q, shift) = match c {
                Some(c) => match qcode(c) {
                    Some(k) => k,
                    None => {
                        self.fail(&format!("cannot type {c:?}"));
                        continue;
                    }
                },
                None => (String::from("ret"), false),
            };
            if shift {
                spec.push_str(&format!("key:shift:down key:{q} key:shift:up "));
                n += 4;
            } else {
                spec.push_str(&format!("key:{q} "));
                n += 2;
            }
            // At most 16 key events at a time: QEMU's PS/2 keyboard
            // keeps only so many scan codes waiting.
            if n >= 12 || c.is_none() {
                self.keys(spec.trim_end(), n);
                spec.clear();
                n = 0;
            }
        }
        if n > 0 {
            self.keys(spec.trim_end(), n);
        }
    }

    /// Frames until the Terminal's caption is `title` (what the last
    /// `title` command set), then until the scene is quiet.
    fn titled(&mut self, title: &str) -> bool {
        let ok = self.until(&format!("the Terminal's caption did not become {title:?}"), |s| s.win.title_of(title).as_deref() == Some(title));
        self.settle();
        ok
    }
}

/// The Terminal's cells, in pixels (Op Mono at 16 pixels), and the room
/// around them (`grid.rs`).
const CELL: (i32, i32) = (9, 19);
const PAD: i32 = 8;

impl Run<'_> {
    /// The middle of cell (`x`, `y`) of the Terminal titled `title`, on
    /// the screen.
    fn cell(&mut self, title: &str, x: i32, y: i32) -> (i32, i32) {
        match self.win.client_of(title) {
            Some(c) => (c[0] + PAD + x * CELL.0 + CELL.0 / 2, c[1] + PAD + y * CELL.1 + CELL.1 / 2),
            None => {
                self.fail(&format!("no window titled {title:?}"));
                (0, 0)
            }
        }
    }

    /// Cells `x0..x1` of row `y` of the Terminal titled `title`, on the
    /// screen (a mask).
    fn cells(&mut self, title: &str, x0: i32, x1: i32, y: i32) -> [i32; 4] {
        match self.win.client_of(title) {
            Some(c) => [c[0] + PAD + x0 * CELL.0, c[1] + PAD + y * CELL.1, c[0] + PAD + x1 * CELL.0, c[1] + PAD + (y + 1) * CELL.1],
            None => [0; 4],
        }
    }

    /// The network tools (after `colours`): each run after `cls`, so
    /// their lines start at the top.
    fn network_tools(&mut self) {
        // ping: rows 3 and 4 and 14 hold the replies' times, 9 and 19 the
        // statistics' (a round trip through loopback may take a
        // millisecond).
        for l in ["cls", "ping -n 2 127.0.0.1", "ping -n 1 ::1", "title ping"] {
            self.type_line(l);
        }
        if !self.titled("ping") {
            return;
        }
        let masks = [
            self.cells("ping", 31, 60, 3),
            self.cells("ping", 31, 60, 4),
            self.cells("ping", 4, 60, 9),
            self.cells("ping", 16, 60, 14),
            self.cells("ping", 4, 60, 19),
        ];
        shot_masked("terminal-ping", &masks);
        // ipconfig /all: rows 19 and 20 hold the lease's times.
        for l in ["cls", "ipconfig /all", "title ipconfig"] {
            self.type_line(l);
        }
        if !self.titled("ipconfig") {
            return;
        }
        let masks = [self.cells("ipconfig", 39, 90, 19), self.cells("ipconfig", 39, 90, 20)];
        shot_masked("terminal-ipconfig", &masks);
        for l in ["cls", "netstat -rn", "title netstat"] {
            self.type_line(l);
        }
        if self.titled("netstat") {
            shot("terminal-netstat");
        }
    }

    /// Frames until the caption of the Terminal is `title` exactly.
    fn captioned(&mut self, title: &str) -> bool {
        let ok = self.until(&format!("the Terminal's caption did not become {title:?}"), |s| s.win.title_of(title).as_deref() == Some(title));
        self.settle();
        ok
    }

    /// The selection steps (after `cls`, the three `echo` lines and
    /// `title sel`): the screen's rows are the prompt with each command,
    /// its output and an empty line.
    fn selecting(&mut self, dir: &str) {
        // The mouse: "title pasted" (row 1, 12 characters), Enter copies.
        let from = self.cell("sel", 0, 1);
        let to = self.cell("sel", 11, 1);
        self.move_to(from.0, from.1);
        self.button(true);
        self.move_to(to.0, to.1);
        self.button(false);
        if !self.captioned("Select - sel") {
            return;
        }
        shot("terminal-select");
        self.keys("key:ret", 2);
        self.captioned("sel");

        // Into Notepad, saved and read back.
        self.type_line("notepad");
        if !self.shows("Untitled - Notepad", "notepad from opsh did not open Notepad") {
            return;
        }
        self.ctrl("v", false);
        self.shows("*Untitled - Notepad", "Ctrl+V did not paste into Notepad");
        self.ctrl("s", false);
        if self.shows("Save As", "Save As did not open") {
            self.type_text(&format!("{dir}\\work\\pasted.txt"), true);
            self.until("Save As did not close", |s| !s.win.shown("Save As"));
        }
        self.shows("pasted.txt - Notepad", "Notepad's title did not become the file's name");
        let path = format!("{dir}\\work\\pasted.txt");
        match sys::read_file(&path) {
            Some(b) if b == b"title pasted" => {}
            Some(b) => {
                say!("opcomp: terminal scene: {path} holds {:?}", String::from_utf8_lossy(&b));
                self.fail("the text copied from the Terminal is not what Notepad saved");
            }
            None => self.fail("Notepad did not save pasted.txt"),
        }
        self.close("pasted.txt - Notepad");

        // Back in the Terminal (a click without a drag selects nothing),
        // Ctrl+V types the line and opsh runs it.
        let at = self.cell("sel", 40, 20);
        self.move_to(at.0, at.1);
        self.button(true);
        self.button(false);
        self.ctrl("v", false);
        self.keys("key:ret", 2);
        if !self.captioned("pasted") {
            return;
        }

        // Mark mode: from the cursor (the prompt after `notepad` and
        // `title pasted`, row 15) up to "title marked" (row 4), the whole
        // line (three arrows at a time: QEMU's PS/2 keyboard keeps 16
        // bytes of scan codes, four for each press and release of an
        // extended key).
        self.ctrl("m", true);
        if !self.captioned("Mark - pasted") {
            return;
        }
        for _ in 0..3 {
            self.keys("key:up key:up key:up", 6);
        }
        self.keys("key:up key:up key:home", 6);
        self.keys("key:shift:down key:end key:shift:up", 4);
        self.settle();
        shot("terminal-mark");
        self.ctrl("c", false);
        self.captioned("pasted");
        let at = self.cell("pasted", 40, 20);
        self.move_to(at.0, at.1);
        // The pasted line shows before Enter goes (the mouse and the
        // keyboard are separate devices). The press and the release go
        // apart: in one injection the mouse would report neither.
        let want = self.c.events + 2;
        say!("OPOS-INJECT btn:right:down");
        say!("OPOS-INJECT btn:right:up");
        self.until("the right click did not come", |s| s.c.events >= want && s.c.buttons == 0);
        self.settle();
        self.keys("key:ret", 2);
        if !self.captioned("marked") {
            return;
        }

        // A double click on "copied" (row 7, columns 6 to 11).
        let w = self.cell("marked", 8, 7);
        self.double_click(w.0, w.1);
        if !self.captioned("Select - marked") {
            return;
        }
        self.ctrl("c", true);
        self.captioned("marked");
        self.type_text("title ", false);
        self.ctrl("v", false);
        self.keys("key:ret", 2);
        self.captioned("copied");
        // The pointer back out of the way, where the scene keeps it.
        self.move_to(1200, 40);
        self.settle();
    }
}

pub fn terminal_scene(d: &mut Display, program: &str) -> u32 {
    let (w, h) = (d.width() as i32, d.height() as i32);
    let mut s = Scene::new(w as u32, h as u32, t::DESKTOP);
    let win = Windows::new(d.handle, Rect::new(0, 0, w, h));
    let (_, c) = d.read_cursor(0, Some(0));
    let p = Pointer::new(&mut s, c.x, c.y);
    let mut r = Run { d, s, win, p, c, failures: 0, name: "terminal" };
    r.win.pointer(&mut r.s, c.x, c.y, c.buttons != 0);
    let dir = program.rsplit_once('\\').map_or(".", |x| x.0);
    say!("opcomp: terminal scene: termtest is {program}");
    r.move_to(1200, 40);

    let shell = sys::spawn("opshell");
    if shell == 0 {
        r.fail("cannot start opshell");
        return r.failures;
    }
    r.until("the shell did not show its dock", |s| s.win.shown("Dock") || sys::exit_code(shell).is_some());
    r.settle();

    // The launcher starts the Terminal.
    r.keys("key:meta_l", 2);
    r.until("the launcher did not open", |s| s.win.shown("Launcher"));
    r.settle();
    r.keys("type:terminal", 16);
    r.until("the launcher did not take what was typed", |s| s.win.title_of("Launcher").as_deref() == Some("Launcher - terminal"));
    r.keys("key:ret", 2);
    r.titled("opsh");
    if r.win.shown("Launcher") {
        r.fail("the launcher is still open");
    }
    shot("terminal-start");

    // Files: a redirection, a pipe, type and dir.
    for l in [
        format!("cd {dir}"),
        String::from("md work"),
        String::from("cd work"),
        String::from("echo hello from opsh>greeting.txt"),
        String::from("type greeting.txt | ..\\termtest.exe upper > shout.txt"),
        String::from("type shout.txt"),
        String::from("dir"),
        String::from("title files"),
    ] {
        r.type_line(&l);
    }
    r.titled("files");
    let path = format!("{dir}\\work\\shout.txt");
    match sys::read_file(&path) {
        Some(b) if b == b"HELLO FROM OPSH\r\n" => {}
        Some(b) => {
            say!("opcomp: terminal scene: {path} holds {:?}", String::from_utf8_lossy(&b));
            r.fail("the pipe and redirection did not write what they should have");
        }
        None => r.fail("the redirection did not write shout.txt"),
    }
    shot("terminal-files");

    // Selecting, copying and pasting.
    for l in ["cls", "echo title pasted", "echo title marked", "echo it is copied now", "title sel"] {
        r.type_line(l);
    }
    r.titled("sel");
    r.selecting(dir);


    // Colours, cursor movement and scrolling by a console program.
    for l in ["cls", "..\\termtest.exe", "title colours"] {
        r.type_line(l);
    }
    r.titled("colours");
    shot("terminal-colors");

    // The network tools.
    r.network_tools();

    // A full screen of text and more, timed from Enter to its end.
    r.type_line(&format!("..\\termtest.exe lines {SCROLL_LINES}"));
    let t0 = sys::now();
    r.type_line("title scrolled");
    let mut us = alloc::vec::Vec::new();
    let mut skipped = 0;
    let mut frames = 0;
    while r.win.title_of("scrolled").as_deref() != Some("scrolled") && frames < 3 * MAX_FRAMES {
        let f = r.frame();
        us.push(f.compose_us);
        skipped += f.skipped;
        frames += 1;
    }
    let ms = sys::us(sys::now() - t0) / 1000;
    if !r.titled("scrolled") {
        return r.failures;
    }
    say!(
        "OPOS-METRIC terminal_scroll lines={SCROLL_LINES} ms={ms} frames={frames} skipped={skipped} compose_us_avg={} compose_us_p50={} compose_us_max={}",
        avg(&us),
        pct(&us, 50),
        pct(&us, 100)
    );
    shot("terminal-scrolled");

    // exit: opsh ends, the console has no process left, the Terminal
    // closes its window.
    r.type_line("exit");
    r.until("the Terminal did not close when opsh ended", |s| s.win.style_of("scrolled").is_none());
    let exit = sys::spawn("opshell exit");
    let mut code = None;
    for _ in 0..MAX_FRAMES {
        r.frame();
        code = sys::exit_code(shell);
        if code.is_some() && r.win.count() == 0 && !r.win.animating() {
            break;
        }
    }
    if exit != 0 {
        sys::close(exit);
    }
    sys::close(shell);
    match code {
        Some(0) => {}
        Some(c) => r.fail(&format!("opshell exited with {c:#x}")),
        None => r.fail("the shell did not end"),
    }
    if r.win.count() != 0 {
        r.fail("windows are left after the shell ended");
    }
    r.win.clear(&mut r.s);
    r.failures
}
