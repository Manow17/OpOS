//! A window with windows inside, some of which present; and what of each is
//! to be seen, as Windows' rules have it.

use crate::{layers, pattern, said, until_looked};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use gpu_chains::raw::Pictures;
use gpu_chains::sys::{self, Window};

/// The colour of a window that does not present: its brush.
pub const GDI: u32 = 0;
/// The number of the window around all others.
pub const ROOT: usize = 0;

struct Member {
    window: Window,
    parent: usize,
    /// Left, top, width, height in the parent.
    place: [i32; 4],
    color: u32,
    pictures: Option<Pictures>,
    shows: bool,
}

/// The windows by number (None: closed), and by height, the lowest first.
pub struct Family {
    adapter: u32,
    all: Vec<Option<Member>>,
    order: Vec<usize>,
}

impl Family {
    pub fn new(adapter: u32, root: Window) -> Family {
        let root = Member { window: root, parent: ROOT, place: [0; 4], color: GDI, pictures: None, shows: true };
        Family { adapter, all: [Some(root)].into(), order: Vec::new() }
    }

    fn member(&mut self, i: usize) -> &mut Member {
        self.all[i].as_mut().expect("a window that is open")
    }

    pub fn window(&mut self, i: usize) -> &Window {
        &self.member(i).window
    }

    /// A window inside `parent`, above all there; it presents unless its
    /// colour is GDI's.
    pub fn add(&mut self, parent: usize, place: [i32; 4], color: u32) -> Result<usize, String> {
        let window = Window::inside(self.window(parent), place);
        let pictures = if color == GDI { None } else { Some(Pictures::new(self.adapter, &window).map_err(said)?) };
        self.all.push(Some(Member { window, parent, place, color, pictures, shows: true }));
        let i = self.all.len() - 1;
        self.order.push(i);
        self.raise(i);
        Ok(i)
    }

    /// Above the others in its parent.
    pub fn raise(&mut self, i: usize) {
        self.window(i).raise();
        self.order.retain(|&o| o != i);
        self.order.push(i);
    }

    /// Moves it; of another size it gets new pictures.
    pub fn place(&mut self, i: usize, place: [i32; 4]) -> Result<(), String> {
        let adapter = self.adapter;
        let m = self.member(i);
        m.window.put(place);
        if place[2..] != m.place[2..] && m.pictures.is_some() {
            m.pictures = Some(Pictures::new(adapter, &m.window).map_err(said)?);
        }
        m.place = place;
        Ok(())
    }

    pub fn show(&mut self, i: usize, on: bool) {
        let m = self.member(i);
        m.window.show(on);
        m.shows = on;
    }

    pub fn end_chain(&mut self, i: usize) {
        let m = self.member(i);
        (m.pictures, m.color) = (None, GDI);
    }

    /// Closes it, and with it those inside.
    pub fn close(&mut self, i: usize) {
        for child in 0..self.all.len() {
            if child != ROOT && self.all[child].as_ref().is_some_and(|m| m.parent == i) {
                self.close(child);
            }
        }
        self.all[i] = None;
        self.order.retain(|&o| o != i);
    }

    /// The client areas inside window `i`, whose own is `area`, in the root's
    /// coordinates, the lowest first.
    fn seen(&self, i: usize, area: [i32; 4], out: &mut Vec<(u32, [i32; 4])>) {
        for &o in &self.order {
            let Some(m) = self.all[o].as_ref().filter(|m| m.parent == i && m.shows) else { continue };
            // (A place counts from the parent's corner, not from what is
            // seen of it; no parent here lies outside its own.)
            let [x, y, w, h] = m.place;
            let (l, t) = (area[0] + x, area[1] + y);
            let part = [l, t, (l + w).min(area[2]), (t + h).min(area[3])];
            if part[0] < part[2] && part[1] < part[3] {
                out.push((m.color, part));
                self.seen(o, part, out);
            }
        }
    }

    /// Presents until the harness has looked.
    pub fn looked(&mut self, what: &str) -> Result<(), String> {
        let (w, h) = self.window(ROOT).client();
        let area = [0, 0, w as i32, h as i32];
        let mut seen: Vec<_> = [(GDI, area)].into();
        self.seen(ROOT, area, &mut seen);
        let what = format!("{what}: {} {}", self.window(ROOT).place(), layers(&seen));
        until_looked(&what, |_| {
            self.window(ROOT).pump();
            let mut any = false;
            for m in self.all.iter_mut().flatten() {
                let color = m.color;
                if let Some(p) = &mut m.pictures {
                    p.show(&[], |p| pattern(p, color)).map_err(said)?;
                    any = true;
                }
            }
            if !any {
                sys::sleep(10);
            }
            Ok(())
        })
    }
}
