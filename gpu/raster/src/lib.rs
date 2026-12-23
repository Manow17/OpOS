//! `opos-raster`: draws triangles, lines and points into memory, on a crew.

#![no_std]

extern crate alloc;

use opos_gputypes::{Crew, Format, GraphicsDesc, ROOT_WORDS, Viewport};
use opos_shader::run::{Help, Program};

/// A target's memory: one mip of `layers` layers.
#[derive(Clone, Copy)]
pub struct Plane { pub base: *mut u8, pub row: u32, pub layer: u64, pub layers: u32, pub width: u32, pub height: u32, pub samples: u32, pub format: Format }
#[derive(Clone, Copy)]
pub struct Stream { pub base: *const u8, pub size: u32, pub stride: u32 }
pub struct Drawing<'a> {
    pub state: &'a GraphicsDesc,
    pub vertex: &'a dyn Program,
    pub pixel: Option<&'a dyn Program>,
    pub color: [Option<Plane>; 8],
    pub depth: Option<Plane>,
    pub viewports: &'a [Viewport],
    pub scissors: &'a [[i32; 4]],
    pub blend: [f32; 4],
    pub stencil: u8,
    pub streams: [Option<Stream>; 32],
    pub indices: Option<(Stream, bool)>, // 32-bit ones?
    pub first: u32, pub count: u32, pub base: i32, pub first_instance: u32, pub instances: u32,
    pub root: &'a [u32; ROOT_WORDS],
    pub views: *const u8, pub samplers: *const u8,
    pub help: &'a Help,
}

#[derive(Clone, Copy, Default)]
pub struct Counts { pub samples: u64, pub statistics: [u64; 11] }
/// # Safety
/// The memory named is valid and nobody else writes it.
pub unsafe fn draw(d: &Drawing, crew: &dyn Crew) -> Counts {
    let _ = (d, crew);
    unimplemented!("Phase 8 piece 8")
}
