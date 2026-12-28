//! The process's one opening of an adapter.

use crate::blit::Tools;
use crate::formats::Formats;
use crate::sync::Lock;
use crate::{Pipelines, Shaders, Workers};
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use opos_gpu::{Device, Pool, Queue};
use opos_gputypes::Error;
use opos_winabi::gpu::QUEUE_GRAPHICS;

/// What the pool takes from the system at once.
const BLOCK: u64 = 16 << 20;

/// The process's one opening of an adapter, made by the first device.
pub struct Gpu {
    pub device: Device,
    pub pool: Pool,
    pub direct: Queue,
    pub shaders: Shaders,
    pub pipelines: Pipelines,
    pub workers: Workers,
    formats: Formats,
    /// What `Blit` draws with.
    pub(crate) tools: Tools,
}

impl Gpu {
    /// Over a device that is there: for tests. Programs' devices ask [`gpu`].
    pub fn over(device: Device) -> Result<Arc<Gpu>, Error> {
        let pool = Pool::new(&device, BLOCK);
        let workers = Workers::default();
        Ok(Arc::new(Gpu {
            direct: device.queue(QUEUE_GRAPHICS)?,
            shaders: Shaders::new(&device, &pool, &workers),
            pipelines: Pipelines::default(),
            formats: Formats::of(&device),
            tools: Tools::default(),
            device,
            pool,
            workers,
        }))
    }

    /// What the adapter can do with each of DXGI's formats.
    pub fn formats(&self) -> &Formats {
        &self.formats
    }
}

/// Those there are, by the adapter's id. A lock for the opening too, so that
/// two first devices do not open one adapter twice.
static OPEN: Lock<Vec<(u32, Weak<Gpu>)>> = Lock::new(Vec::new());

/// The same for every device of the process, as long as one of them lives. A
/// lost one stays with its devices, and the next to ask gets a new one.
pub fn gpu(adapter: u32) -> Result<Arc<Gpu>, Error> {
    let mut open = OPEN.lock();
    let there = open.iter().filter(|(id, _)| *id == adapter).find_map(|(_, gpu)| gpu.upgrade());
    if let Some(gpu) = there.filter(|gpu| gpu.device.lost().is_none()) {
        return Ok(gpu);
    }
    let gpu = Gpu::over(Device::open(adapter)?)?;
    open.retain(|(id, old)| *id != adapter && old.strong_count() > 0);
    open.push((adapter, Arc::downgrade(&gpu)));
    Ok(gpu)
}
