//! Pictures that go straight to the screen: when nothing of a frame is to
//! be seen but one picture of a chain, as large as the screen, the kernel
//! shows that picture itself (SCAN), and nothing is composed.
//!
//! * Every frame asks anew ([`picture`]). Whatever lies above it, a menu, a
//!   notification, the pointer where it is a layer, or an animation, makes
//!   the same frame a composed one, all of it.
//! * The kernel may refuse: the memory is not for the screen, or the program
//!   does not want it. Then the frame is composed as any other.
//! * The scene's layers are not said to be seen ([`Scene::seen`]): what
//!   changed under the picture is still new to the renderer.

use crate::chains::{check, device::Device};
use crate::display::Display;
use crate::render::{Drawn, When, rectangles};
use crate::{say, sys};
use alloc::vec::Vec;
use opos_gfx::{Content, Frame, Scene};
use opos_winabi::gpu::Scan;

#[derive(Default)]
pub struct Direct {
    /// Opened with the first such picture.
    device: Option<Device>,
    /// The one the screen shows; None: a composed frame.
    shows: Option<Frame>,
    /// How many went there.
    pub count: u64,
}

/// The picture that is all there is to see of `scene`, pixel for pixel.
fn picture(scene: &Scene) -> Option<Frame> {
    let (top, screen) = (scene.layers().iter().rfind(|l| l.shows())?, scene.bounds());
    let Content::Frame(f) = &top.content else { return None };
    let whole = top.rect == screen && (f.width, f.height) == (scene.width, scene.height);
    (whole && top.covers_opaquely(&screen)).then_some(*f)
}

impl Display {
    /// Shows the scene's picture itself, if it is one. None: the frame is
    /// to be composed.
    pub fn draw_direct(&mut self, scene: &mut Scene, when: &When) -> Option<Drawn> {
        let start = sys::now();
        let shown = picture(scene).and_then(|f| {
            let same = |old: &Frame| (old.chain, old.serial) == (f.chain, f.serial);
            // (What changed below it is not to be seen.)
            if self.direct.shows.as_ref().is_some_and(same) || self.scan(scene, &f, when) { Some(f) } else { None }
        });
        let Some(f) = shown else {
            if self.direct.shows.take().is_some() {
                told("composes again");
                scene.damage_all();
            }
            return None;
        };
        if self.direct.shows.replace(f).is_none() {
            told("a picture goes straight to the screen");
        }
        Some(Drawn { region: scene.take_damage(), compose: 0, present: sys::now() - start })
    }

    fn scan(&mut self, scene: &Scene, f: &Frame, when: &When) -> bool {
        // The screen has the picture before it, but not after another frame.
        let (count, damage) = if self.direct.shows.is_some() { rectangles(scene.pending_damage()) } else { Default::default() };
        let frame = self.frame_of(when);
        if self.direct.device.is_none() {
            self.direct.device = Device::open();
        }
        let how = Scan { chain: f.chain, buffer: f.buffer, serial: f.serial, frame, count, reserved: 0, damage };
        let done = self.direct.device.as_ref().is_some_and(|d| d.scan(&how));
        self.direct.count += u64::from(done);
        done
    }
}

/// For the harness.
fn told(what: &str) {
    if check::is_on() {
        say!("opcomp: {what}");
    }
}

impl Direct {
    /// The screen's size is another: what it shows is not known.
    pub fn forget(&mut self) {
        self.shows = None;
    }

    /// The pixels of the picture that shows, if one does.
    pub fn read(&self, out: &mut Vec<u32>) -> bool {
        let Some(f) = &self.shows else { return false };
        out.clear();
        out.resize(f.width as usize * f.height as usize, 0);
        for (y, row) in out.chunks_exact_mut(f.width as usize).enumerate() {
            f.read(0, y as u32, row);
        }
        true
    }
}
