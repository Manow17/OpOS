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
//! * `cls` and `termtest`: colours, VT renditions, a box drawn by moving
//!   the cursor, lines moved by ScrollConsoleScreenBuffer
//!   (`terminal-colors`);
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
use crate::scenes::{avg, pct, shot};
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

    // Colours, cursor movement and scrolling by a console program.
    for l in ["cls", "..\\termtest.exe", "title colours"] {
        r.type_line(l);
    }
    r.titled("colours");
    shot("terminal-colors");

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
