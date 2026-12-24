//! `opos-gpu-apps`: what the programs of the GPU's exit tests draw, all of
//! it through the graphics layer.
//!
//! * [`Cubes`]: a thousand lit cubes with textures and shadows;
//! * [`Particles`]: moved by a compute shader, and by plain Rust
//!   ([`particles::Plain`]) to the same bits;
//! * [`Frame`]: a picture that shows its own size;
//! * [`endless`]: work that never ends.
//!
//! Every picture depends on its number and size alone, so it can be compared
//! wherever it is drawn: the host's tests hold them against plain Rust, the
//! step `gpu` holds OpOS's screen against the host's (`xtask/src/gpu/apps.rs`).
//!
//! The programs are in `programs/`. The library brings no allocator and no
//! panic handler.

#![no_std]

extern crate alloc;
#[cfg(any(test, feature = "host"))]
extern crate std;

pub mod cubes;
mod endless;
mod frame;
mod kit;
mod maths;
#[cfg(any(test, feature = "host"))]
pub mod native;
pub mod particles;
#[cfg(test)]
mod tests;
mod write;

pub use cubes::Cubes;
pub use endless::endless;
pub use frame::Frame;
pub use particles::Particles;

use alloc::boxed::Box;
use opos_gpu::{Device, Error, List, Texture};

/// What a program shows.
pub trait Scene {
    /// Draws picture `n` over all of `target`, which is then in `Use::Screen`.
    fn draw(&mut self, list: &mut List, target: &Texture, n: u64) -> Result<(), Error>;

    /// Called when the queue is idle: whether what the GPU has made so far is
    /// right, where the scene can tell.
    fn check(&mut self) -> Result<(), &'static str> {
        Ok(())
    }
}

/// The picture every program shows when it is told to stand still.
pub const STILL: u64 = 40;

/// The scene of the program called `name`.
pub fn scene(name: &str, device: &Device) -> Result<Box<dyn Scene>, Error> {
    Ok(match name {
        "cubes" => Box::new(Cubes::new(device)?),
        "particles" => Box::new(Particles::new(device)?),
        "gpuresize" => Box::new(Frame::new(device)?),
        _ => return Err(Error::Invalid("no scene of this name")),
    })
}
