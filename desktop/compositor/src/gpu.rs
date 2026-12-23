//! The GPU renderer: `opos-render-gpu` over the graphics layer. Not there
//! yet (Phase 8, piece 13): the CPU draws.

use crate::display::Display;
use crate::render::Renderer;
use alloc::boxed::Box;

/// The GPU's renderer for `display`: where the adapter is a real one, or
/// on any if `wish` is "gpu". None: there is none, or it does not start.
pub fn open(_display: &Display, _wish: Option<&str>) -> Option<Box<dyn Renderer>> {
    None
}
