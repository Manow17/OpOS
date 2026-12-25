//! Pipelines, found again by what chooses them.

use alloc::sync::Arc;
use opos_gpu::Device;
use opos_gputypes::{Error, GraphicsDesc, Pipeline};

/// Everything that chooses a pipeline, equal bit for bit.
#[derive(Default)]
pub struct Pipelines {
    _list: (),
}

impl Pipelines {
    pub fn get(&self, _device: &Device, _desc: &GraphicsDesc) -> Result<Arc<dyn Pipeline>, Error> {
        Err(Error::Unsupported)
    }
}
