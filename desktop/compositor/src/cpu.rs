//! The CPU renderer: `opos-gfx` composes the damage into the display's
//! back buffer, and the kernel copies it from there to the screen.

use crate::display::Display;
use crate::render::{Drawn, Lost, Renderer, When};
use crate::sys;
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_gfx::Scene;
use opos_gputypes::Crew;

struct Cpu {
    crew: Arc<dyn Crew>,
}

/// (On one thread until Phase 8's piece 12.)
pub fn open(_display: &Display) -> Box<dyn Renderer> {
    Box::new(Cpu { crew: opos_crew::alone() })
}

impl Renderer for Cpu {
    fn name(&self) -> &'static str {
        "cpu"
    }

    fn frame(&mut self, scene: &mut Scene, display: &mut Display, when: When) -> Result<Drawn, Lost> {
        let t0 = sys::now();
        let region = scene.compose_with(&mut display.target(), &*self.crew);
        scene.seen();
        let t1 = sys::now();
        match when {
            When::Tick => display.present(&region),
            When::Now => display.present_now(&region),
        };
        Ok(Drawn { region, compose: t1 - t0, present: sys::now() - t1 })
    }

    /// Chains' pictures are read only while a frame is composed: all are
    /// free but the one that shows, which `chains.rs` keeps.
    fn released(&mut self, _chain: u32) -> u64 {
        u64::MAX
    }

    fn picture(&mut self, display: &Display, out: &mut Vec<u32>) {
        out.clear();
        out.extend_from_slice(&display.back);
    }
}
