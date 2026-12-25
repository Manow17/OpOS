//! Renderers: what turns the scene into a picture on the screen.
//!
//! There are two, the CPU's (`cpu.rs`) and the GPU's (`gpu.rs`). Everything
//! that shows a scene draws through [`Display::draw`], which asks the one
//! chosen at the first frame. A renderer that cannot go on (its GPU is
//! lost) says so, and the same frame is drawn by the CPU's, which goes on
//! from there: nothing is lost, as windows' pixels are in sections.
//!
//! A frame that is nothing but one picture of a chain goes past both
//! (`direct.rs`).

use crate::display::Display;
use crate::{cpu, gpu, say, sys};
use alloc::boxed::Box;
use alloc::vec::Vec;
use opos_gfx::{Region, Scene};

pub trait Renderer {
    /// "cpu" or "gpu".
    fn name(&self) -> &'static str;
    /// Draws the scene's damage and shows it; returns what it covered.
    /// Err: it cannot go on, and another renderer draws everything.
    fn frame(&mut self, scene: &mut Scene, display: &mut Display, when: When) -> Result<Drawn, Lost>;
    /// The newest present of this chain it no longer reads.
    fn released(&mut self, chain: u32) -> u64;
    /// The whole picture as it is on the screen, for screenshots and
    /// checks.
    fn picture(&mut self, display: &Display, out: &mut Vec<u32>);
}

pub struct Lost;

pub enum When {
    /// On the frame clock's tick.
    Tick,
    /// Between two frames, for the pointer.
    Now,
}

pub struct Drawn {
    pub region: Region,
    /// Counter ticks.
    pub compose: u64,
    pub present: u64,
}

/// The renderer for `display`: the GPU's where it is wanted and there,
/// else the CPU's. `wish`: "cpu" or "gpu", as the command line says.
pub fn choose(display: &Display, wish: Option<&str>) -> Box<dyn Renderer> {
    let gpu = if wish == Some("cpu") { None } else { gpu::open(display, wish) };
    gpu.unwrap_or_else(|| cpu::open(display))
}

/// `damage` as a present names it: how many rectangles, and which. Too many
/// to name are 0, which means everything.
pub fn rectangles(damage: &Region) -> (u32, [[i32; 4]; 16]) {
    let (from, mut rects) = (damage.rects(), [[0; 4]; 16]);
    if from.len() > rects.len() {
        return (0, rects);
    }
    for (to, r) in rects.iter_mut().zip(from) {
        *to = [r.x0, r.y0, r.x1, r.y1];
    }
    (from.len() as u32, rects)
}

/// The option that names the renderer, before the command line's words.
const OPTION: &str = "--renderer=";

/// The command line `args` without the option.
pub fn after_option(args: &str) -> &str {
    if args.starts_with(OPTION) { args.split_once(' ').map_or("", |x| x.1.trim()) } else { args }
}

fn wish() -> Option<&'static str> {
    sys::arguments().strip_prefix(OPTION)?.split(' ').next()
}

impl Display {
    /// Draws the scene's damage and shows it.
    pub fn draw(&mut self, scene: &mut Scene, when: When) -> Drawn {
        if let Some(drawn) = self.draw_direct(scene, &when) {
            return drawn;
        }
        let mut r = self.renderer.get_mut().take().unwrap_or_else(|| choose(self, wish()));
        let now = matches!(when, When::Now);
        let drawn = r.frame(scene, self, when).or_else(|Lost| {
            say!("opcomp: the {} renderer is lost; the CPU draws from now on", r.name());
            r = cpu::open(self);
            scene.damage_all();
            r.frame(scene, self, if now { When::Now } else { When::Tick })
        });
        *self.renderer.get_mut() = Some(r);
        drawn.unwrap_or(Drawn { region: Region::new(), compose: 0, present: 0 })
    }

    /// The whole picture as it is on the screen (rows `width` pixels
    /// apart; all 0 before the first frame).
    pub fn picture(&self) -> Vec<u32> {
        let mut out = Vec::new();
        if self.direct.read(&mut out) {
            return out;
        }
        match self.renderer.borrow_mut().as_mut() {
            Some(r) => r.picture(self, &mut out),
            None => out.extend_from_slice(&self.back),
        }
        out
    }

    /// The newest present of `chain` that is no longer read.
    pub fn released(&self, chain: u32) -> u64 {
        self.renderer.borrow_mut().as_mut().map_or(0, |r| r.released(chain))
    }
}
