//! Memory in pieces, so that ten thousand textures need a few hundred handles.

use crate::device::Device;
use alloc::sync::Arc;
use opos_gputypes::{Buffer, Error, Texture, TextureDesc};

/// Memory in pieces of 64 KiB out of blocks. A piece goes back when its last
/// Arc does. (Piece 9: until then each buffer and texture has a memory of
/// its own.)
#[derive(Clone)]
pub struct Pool {
    inner: Arc<Inner>,
}

struct Inner {
    device: Device,
}

impl Pool {
    pub fn new(device: &Device, _block: u64) -> Pool {
        Pool { inner: Arc::new(Inner { device: device.clone() }) }
    }

    pub fn buffer(&self, size: u64) -> Result<Buffer, Error> {
        self.inner.device.buffer(size)
    }

    pub fn texture(&self, desc: &TextureDesc) -> Result<Texture, Error> {
        self.inner.device.texture(desc)
    }

    /// Gives empty blocks back. (used, taken from the system)
    pub fn trim(&self) -> (u64, u64) {
        (0, 0)
    }
}
