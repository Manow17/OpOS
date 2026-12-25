//! The process's one opening of an adapter.

use crate::{Pipelines, Shaders, Workers};
use alloc::sync::Arc;
use opos_gpu::{Device, Pool, Queue};
use opos_gputypes::Error;

/// The process's one opening of an adapter, made by the first device.
pub struct Gpu {
    pub device: Device,
    pub pool: Pool,
    pub direct: Queue,
    pub shaders: Shaders,
    pub pipelines: Pipelines,
    pub workers: Workers,
}

pub fn gpu(_adapter: u32) -> Result<Arc<Gpu>, Error> {
    Err(Error::Unsupported)
}
