//! `opcomp desktop`: the desktop. The compositor owns the display, starts
//! the desktop shell (opshell.exe, from the initrd) and shows the windows
//! of the kernel's window manager with the pointer over them until the
//! shell ends (Ctrl+Alt+End, or `opshell exit`); then the console has the
//! screen again.
//!
//! When nothing moves it sleeps in `OpWaitDesktop`, which wakes it when
//! the cursor or the scene changes; while something animates it composes
//! once per tick of the frame clock. When the screen has another size, the
//! next tick draws everything anew.

use crate::display::Display;
use crate::pointer::Pointer;
use crate::render::When;
use crate::windows::Windows;
use crate::{say, sys};
use opos_gfx::{Rect, Scene};
use opos_winabi::theme as t;

pub fn run() -> u32 {
    let mut d = match Display::acquire() {
        Ok(d) => d,
        Err(s) => {
            say!("opcomp: cannot own the display: {:#010x}", s as u32);
            return 1;
        }
    };
    let (w, h) = (d.width(), d.height());
    let mut s = Scene::new(w, h, t::DESKTOP);
    let mut win = Windows::new(d.handle, Rect::new(0, 0, w as i32, h as i32));
    let (_, mut cursor) = d.read_cursor(0, Some(0));
    let mut p = Pointer::new(&mut s, cursor.x, cursor.y);
    win.pointer(&mut s, cursor.x, cursor.y, cursor.buttons != 0);
    let shell = sys::spawn("opshell");
    if shell == 0 {
        say!("opcomp: cannot start the desktop shell (opshell)");
        return 1;
    }
    say!("opcomp: the desktop ({w}x{h}); Ctrl+Alt+End ends it");
    loop {
        if !win.animating() {
            // Asleep until the cursor or the scene changes (a second at
            // most, to see whether the shell has ended).
            let timeout = -10_000_000i64;
            // SAFETY: a valid timeout.
            unsafe { sys::OpWaitDesktop(d.handle, cursor.serial, win.serial(), &timeout) };
        }
        d.wait_frame();
        if d.refresh() {
            let (w, h) = (d.width(), d.height());
            s.resize(w, h);
            win.resize([0, 0, w as i32, h as i32]);
        }
        let (_, c) = d.read_cursor(cursor.serial, Some(0));
        if c.serial != cursor.serial {
            cursor = c;
            p.follow(&mut s, &c);
            win.pointer(&mut s, c.x, c.y, c.buttons != 0);
        }
        if win.update(&mut s, None, d.frame) {
            p.keep_on_top(&mut s);
        }
        d.draw(&mut s, When::Tick);
        win.release(&d);
        if sys::exit_code(shell).is_some() && !win.animating() {
            break;
        }
    }
    sys::close(shell);
    win.clear(&mut s);
    0
}
