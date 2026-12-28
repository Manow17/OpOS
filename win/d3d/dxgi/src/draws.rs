//! Between DXGI and a device.

use crate::latency::Pace;
use crate::pictures::Pictures;
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ffi::c_void;
use opos_com::Guid;
use opos_d3d_common::Gpu;
use opos_gpu::{Fence, List, Shown};
use opos_gputypes::{Format, Texture};

/// What a swap chain asks of the device (or queue) it was made with.
pub trait Draws: Send + Sync {
    fn gpu(&self) -> &Arc<Gpu>;
    /// Makes the program's objects of the back buffers: all of them with
    /// Direct3D 12, else one whose picture changes behind it.
    fn buffers(&self, textures: &[Texture], desc: &ChainDesc) -> Result<Vec<Box<dyn BackBuffer>>, i32>;
    /// Submits what was drawn so far, then `last` (a copy into the chain's
    /// picture, say). Returns the point after it.
    fn finish(&self, last: &mut dyn FnMut(&mut List)) -> Result<(Fence, u64), i32>;
    fn removed(&self) -> i32; // S_OK, or DXGI's reason
}

pub trait BackBuffer: Send + Sync {
    fn query(&self, iid: &Guid) -> Option<*mut c_void>;
    /// Nobody but the chain holds it or a view of it.
    fn free(&self) -> bool;
    /// From now on it is this picture (Direct3D 11's buffer 0).
    fn show(&self, texture: &Texture);
    /// Takes it out of the output merger, as a flip does.
    fn unbind(&self);
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ChainDesc {
    pub width: u32,
    pub height: u32,
    pub format: Format,
    /// The program's name of it: DXGI's 89 is made in 24.
    pub number: u32,
    pub buffers: u32,
    pub samples: u32,
    pub usage: u32,
    pub flags: u32,
    pub model: Model,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Model {
    Discard,
    Sequential,
    FlipSequential,
    FlipDiscard,
}

/// Direct3D 9's chains, and DXGI's.
pub fn chain(draws: Arc<dyn Draws>, window: usize, desc: &ChainDesc) -> Result<Box<dyn Presents>, i32> {
    let pace = Pace::Device(Arc::default());
    Ok(Box::new(Pictures::new(draws, pace, window, desc)?))
}

pub trait Presents: Send {
    fn present(&mut self, interval: u32, flags: u32, damage: &[[i32; 4]]) -> i32;
    fn resize(&mut self, desc: &ChainDesc) -> i32;
    fn shown(&self) -> Result<Shown, i32>;
}
