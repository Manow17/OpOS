//! `opos-gpuscenes`: scenes that together use every state of the graphics
//! layer, drawn on any device.
//!
//! * `geometry.rs`, `states.rs`, `textures.rs`, `formats.rs`, `compute.rs`,
//!   `commands.rs`: the scenes, written with the words of `kit.rs`;
//! * [`compare`]: whether two pictures agree;
//! * [`change`]: a device that leaves out a command or shifts a draw, to
//!   see that the comparison notices;
//! * `cover.rs`: every state there is, and which ones a scene uses;
//! * `record.rs` (feature `record`): a device that draws nothing and writes
//!   down what it was given. `windows/warp.cpp` draws that with Direct3D 11
//!   on WARP, with the shaders in `windows/*.hlsl`. So a scene is
//!   written once, and only what draws it differs.
//!
//! The references are in `warp/<name>.raw` (tight rows), `warp/STATES.md`
//! says which scene covers which state. `cargo xtask warp` makes both.

#![no_std]

extern crate alloc;
#[cfg(any(test, feature = "record"))]
extern crate std;

pub mod change;
mod commands;
pub mod compare;
mod compute;
#[cfg(any(test, feature = "record"))]
pub mod cover;
mod formats;
mod geometry;
mod kit;
#[cfg(any(test, feature = "record"))]
pub mod record;
mod states;
#[cfg(test)]
mod tests;
mod textures;

use alloc::boxed::Box;
use alloc::vec::Vec;
use opos_gpu::{Device, Hold, List};
use opos_gputypes::{Area, Command, Dimension, Error, Format, Part, Texture, TextureDesc, usage};

/// The queue that draws (`QUEUE_GRAPHICS` of `opos-winabi`).
const QUEUE_GRAPHICS: u32 = 0;

pub struct Case {
    pub name: &'static str, // also of its reference, gpu/scenes/warp/<name>.png or .raw
    pub size: [u32; 2],
    pub format: Format,
    pub tolerance: Tolerance,
    pub draw: fn(&Device, &mut List, &Texture) -> Result<Keep, Error>,
}

#[derive(Clone, Copy)]
pub struct Tolerance { pub channel: u32, pub pixels: u32, pub why: &'static str } // steps of the format (floats: 1/255); pixels that may exceed it; {1, 0, ""} unless it says why
pub type Keep = Vec<Box<dyn core::any::Any>>; // what must live until it is drawn

/// Every scene, in the order of the files.
pub fn cases() -> Vec<Case> {
    [geometry::cases(), states::cases(), textures::cases(), formats::cases(), compute::cases(), commands::cases()].into_iter().flatten().collect()
}

/// Draws a scene; tight rows. The scene is a list of its own, before the one
/// that reads its picture.
pub fn run(device: &Device, case: &Case) -> Result<Vec<u8>, Error> {
    let [width, height] = case.size;
    let desc = TextureDesc { dimension: Dimension::D2, format: case.format, width, height, depth: 1, layers: 1, mips: 1, samples: 1, usage: usage::TARGET | usage::SAMPLED };
    let target = device.texture(&desc)?;
    let mut list = device.list(QUEUE_GRAPHICS, Hold::Everything);
    let keep = (case.draw)(device, &mut list, &target)?;
    let drawn = list.finish()?;

    let row = width * compare::bytes(case.format)?;
    let to = device.buffer(u64::from(row) * u64::from(height))?;
    let mut list = device.list(QUEUE_GRAPHICS, Hold::Everything);
    let from = Part { texture: target, mip: 0, layer: 0, plane: 0 };
    let area = Area { x0: 0, y0: 0, z0: 0, x1: width, y1: height, z1: 1 };
    list.push(Command::Download { from, area, to: to.clone(), row, slice: row * height });
    let read = list.finish()?;

    let queue = device.queue(QUEUE_GRAPHICS)?;
    queue.submit(&[&drawn, &read], &[], &[])?;
    queue.idle()?;
    drop(keep);
    // SAFETY: the buffer's bytes are mapped, and what wrote them is over.
    Ok(unsafe { core::slice::from_raw_parts(to.memory.cpu.add(to.offset as usize), to.size as usize) }.to_vec())
}
