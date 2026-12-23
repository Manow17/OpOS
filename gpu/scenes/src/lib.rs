//! `opos-gpuscenes`: scenes that together use every state of the graphics
//! layer, drawn on any device. Their references are in `warp/`.

#![no_std]

extern crate alloc;

use alloc::boxed::Box;
use alloc::vec::Vec;
use opos_gpu::{Device, List};
use opos_gputypes::{Error, Format, Texture};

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

pub fn cases() -> Vec<Case> {
    Vec::new() // piece 11
}

/// Tight rows.
pub fn run(device: &Device, case: &Case) -> Result<Vec<u8>, Error> {
    let _ = (device, case);
    Err(Error::Unsupported)
}
