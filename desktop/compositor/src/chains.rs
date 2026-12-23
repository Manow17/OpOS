//! Chains: the pictures that windows drawn by a GPU present whole
//! (`opos_winabi::gpu`: CHAIN, PRESENT). Not there yet (Phase 8, piece 15):
//! this is where they join the scene.
//!
//! A window that has one gets a layer over its body's client area, whose
//! content is the picture due (`Content::Frame`, `Scene::set_frame`): SHOWN
//! says which, LOOK gives its section, mapped here for as long as a
//! renderer reads it. RELEASE follows when it no longer does.

use opos_gfx::{Rect, Scene};

/// A window with a chain, as the kernel's scene last showed it.
#[allow(dead_code)] // Read by piece 15.
pub struct Place {
    pub window: u64,
    pub chain: u32,
    /// Its body's layer, whose place, scaling and opacity the picture
    /// follows (`Layer::rect`, `dest`, `opacity`).
    pub body: u32,
    /// Its client area on the screen.
    pub client: Rect,
}

pub struct Chains;

impl Chains {
    pub fn new() -> Chains {
        Chains
    }

    /// Shows each window's picture that is due and takes away the layers
    /// of windows that have no chain any more. `windows`: all that have
    /// one. Returns whether the scene changed.
    pub fn update(&mut self, _scene: &mut Scene, _windows: &[Place]) -> bool {
        false
    }

    /// The layer of `window`'s picture, which stays just above its body.
    pub fn layer(&self, _window: u64) -> Option<u32> {
        None
    }

    /// After a frame: `released` tells the newest present of a chain that
    /// is no longer read; up to there, but never the one that shows, the
    /// kernel gets them back.
    pub fn release(&mut self, _released: &dyn Fn(u32) -> u64) {}
}
