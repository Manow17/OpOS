//! One adapter opened, and what is made from it.

use crate::chain::Chain;
use crate::base::Core;
use crate::desc::{self, need};
use crate::fence::Fence;
use crate::heap::{self, SamplerHeap, ViewHeap};
use crate::list::{Checks, List};
use crate::pipeline::{self, Made};
use crate::queue::{Queue, Running};
use crate::sync::Lock;
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_gputypes::backend::{Backend, Info, Purpose, System};
use opos_gputypes::shader::Shader;
use opos_gputypes::{Buffer, ComputeDesc, Dimension, Error, Format, GraphicsDesc, Layout, Memory, Pipeline, SAMPLER_BYTES, SamplerDesc, Texture, TextureDesc, VIEW_BYTES, ViewDesc, usage};
use opos_winabi::gpu as abi;

/// How long a device whose last handle goes waits for what was submitted.
const FAREWELL: i64 = 20_000_000; // two seconds, after which a job counts as hung

/// Whether a list keeps alive what it uses.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hold {
    /// Until the list is dropped and every run of it is over.
    Everything,
    /// The caller does, as in Direct3D 12: memory, heaps and pipelines must
    /// live until the last run is over.
    Nothing,
}

/// A device and its queues. What is made from it holds the `Core` in it, so
/// that queues, which hold such things, are never held by them.
pub struct Inner {
    pub core: Arc<Core>,
    pub queues: Lock<Vec<Arc<Running>>>,
}

impl Inner {
    /// Lets go of what finished work used, and of queues nobody has.
    pub fn retire(&self) {
        let queues = self.queues.lock().clone();
        queues.iter().for_each(|q| _ = q.retire());
        drop(queues);
        let mut over = Vec::new();
        self.queues.lock().retain(|q| {
            let keep = Arc::strong_count(q) > 1 || !q.retire();
            if !keep {
                over.push(q.clone());
            }
            keep
        });
        // They end here, without the lock.
        drop(over);
        self.core.shaders.sweep();
    }

    /// Makes something of memory; tries again without what finished work
    /// still held if there is none left.
    pub fn make<T>(&self, how: impl Fn() -> Result<T, Error>) -> Result<T, Error> {
        match how() {
            Err(Error::NoMemory) => {
                self.retire();
                how()
            }
            result => result,
        }
    }

    fn memory(&self, size: u64, flags: u32) -> Result<Arc<Memory>, Error> {
        self.make(|| self.core.memory(size, flags, Purpose::Data))
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        let queues = core::mem::take(&mut *self.queues.lock());
        for queue in &queues {
            // Lost, or time is up: dropping the queue stops it.
            _ = queue.idle(FAREWELL);
        }
    }
}

/// One adapter opened. Everything made from it keeps it alive.
#[derive(Clone)]
pub struct Device {
    pub(crate) inner: Arc<Inner>,
}

impl Device {
    /// Opens an adapter of [`adapters`](crate::adapters), by its id.
    pub fn open(adapter: u32) -> Result<Device, Error> {
        let (system, adapter) = crate::system::open(adapter)?;
        let open = match adapter.kind {
            abi::KIND_SOFTWARE => opos_soft::backend,
            abi::KIND_XE => opos_xe_user::backend,
            _ => return Err(Error::Unsupported),
        };
        Ok(Device::over(system.clone(), open(system, &adapter)?))
    }

    /// For host tests and for running over a given system and back end.
    pub fn over(system: Arc<dyn System>, back: Arc<dyn Backend>) -> Device {
        Device { inner: Arc::new(Inner { core: Core::new(system, back), queues: Lock::default() }) }
    }

    fn core(&self) -> &Arc<Core> {
        &self.inner.core
    }

    pub fn info(&self) -> &Info {
        self.core().back.info()
    }

    /// Why the device is lost, if it is. Then every call that makes or
    /// submits something fails with `Error::Lost`, and fences count as
    /// reached.
    pub fn lost(&self) -> Option<abi::DeviceState> {
        self.core().look()
    }

    // ------------------------------------------------------ memory ----

    /// Whole pages of memory that the program and the GPU read and write.
    pub fn memory(&self, size: u64) -> Result<Arc<Memory>, Error> {
        self.inner.memory(size, 0)
    }

    /// A buffer in memory of its own.
    pub fn buffer(&self, size: u64) -> Result<Buffer, Error> {
        Ok(Buffer { memory: self.memory(size)?, offset: 0, size })
    }

    /// A texture in memory of its own.
    pub fn texture(&self, desc: &TextureDesc) -> Result<Texture, Error> {
        self.texture_in(desc, |size, flags| self.inner.memory(size, flags))
    }

    /// A texture at the start of new memory, by its size and MEMORY_*.
    pub(crate) fn texture_in(&self, desc: &TextureDesc, memory: impl FnOnce(u64, u32) -> Result<Arc<Memory>, Error>) -> Result<Texture, Error> {
        let layout = self.layout(desc)?;
        let flags = if desc.usage & usage::SCREEN != 0 { abi::MEMORY_SCREEN } else { 0 };
        let memory = memory(layout.size, flags)?;
        need(memory.address.is_multiple_of(layout.align.max(1)), "memory less aligned than the back end's textures")?;
        Ok(Texture { memory, offset: 0, desc: *desc, layout: Arc::new(layout) })
    }

    /// Where the parts of such a texture would lie.
    pub fn layout(&self, desc: &TextureDesc) -> Result<Layout, Error> {
        self.core().well()?;
        desc::texture(self.core(), desc)?;
        self.core().heed(self.core().back.layout(desc))
    }

    /// A texture at `offset` of memory that may hold others too.
    pub fn place(&self, desc: &TextureDesc, memory: &Arc<Memory>, offset: u64) -> Result<Texture, Error> {
        let layout = self.layout(desc)?;
        let texture = Texture { memory: memory.clone(), offset, desc: *desc, layout: Arc::new(layout) };
        desc::own(self.core(), &texture)?;
        need((memory.address + offset).is_multiple_of(texture.layout.align.max(1)), "a texture at an odd place")?;
        Ok(texture)
    }

    /// GPU memory of another process or device, by a section's handle, which
    /// stays the caller's.
    pub fn import(&self, section: u64, size: u64, write: bool) -> Result<Arc<Memory>, Error> {
        self.inner.make(|| self.core().import(section, size, write))
    }

    // ------------------------------------------------ what shaders use ----

    pub fn views(&self, count: u32) -> Result<ViewHeap, Error> {
        self.inner.make(|| ViewHeap::new(self.core(), count))
    }

    pub fn samplers(&self, count: u32) -> Result<SamplerHeap, Error> {
        self.inner.make(|| SamplerHeap::new(self.core(), count))
    }

    pub fn graphics(&self, desc: &GraphicsDesc) -> Result<Arc<dyn Pipeline>, Error> {
        let core = self.core();
        core.well()?;
        let facts = pipeline::graphics(core, desc)?;
        let back = self.inner.make(|| core.heed(pipeline::made(core, desc)))?;
        Ok(Arc::new(Made { core: core.clone(), back, facts: Arc::new(facts) }))
    }

    pub fn compute(&self, desc: &ComputeDesc) -> Result<Arc<dyn Pipeline>, Error> {
        let core = self.core();
        core.well()?;
        let facts = pipeline::compute(core, desc)?;
        let back = self.inner.make(|| core.heed(core.shaders.code(core, &desc.shader).and_then(|code| core.back.compute(desc, &code))))?;
        Ok(Arc::new(Made { core: core.clone(), back, facts: Arc::new(facts) }))
    }

    /// Compiles ahead, on any thread. The same Arc is compiled once, by
    /// this or by the first pipeline that names it; whoever needs it
    /// meanwhile waits.
    pub fn prepare(&self, shader: &Arc<Shader>) -> Result<(), Error> {
        let core = self.core();
        core.well()?;
        self.inner.make(|| core.heed(pipeline::prepare(core, shader)))
    }

    /// A heap whose entries the layer does not know: only `Hold::Nothing`
    /// lists use it, by its address. Written with `pack_*`, copied with
    /// memcpy. A slot that shaders may read has to be written first: a null
    /// view is packed too.
    pub fn plain_heap(&self, purpose: Purpose, bytes: u64) -> Result<Arc<Memory>, Error> {
        self.inner.make(|| heap::plain(self.core(), purpose, bytes))
    }

    /// An entry of a plain heap. It keeps nothing alive.
    pub fn pack_view(&self, desc: &ViewDesc) -> Result<[u8; VIEW_BYTES], Error> {
        heap::pack_view(self.core(), desc)
    }

    /// As [`Device::pack_view`].
    pub fn pack_sampler(&self, desc: &SamplerDesc) -> Result<[u8; SAMPLER_BYTES], Error> {
        heap::pack_sampler(self.core(), desc)
    }

    // ------------------------------------------------ work and its end ----

    /// A list for queues of a kind (QUEUE_*).
    pub fn list(&self, queue: u32, hold: Hold) -> List {
        self.list_with(queue, hold, Checks::Full)
    }

    pub fn list_with(&self, queue: u32, hold: Hold, checks: Checks) -> List {
        List::new(&self.inner, queue, hold, checks)
    }

    pub fn queue(&self, kind: u32) -> Result<Queue, Error> {
        self.inner.retire();
        Queue::new(&self.inner, kind)
    }

    pub fn fence(&self, value: u64) -> Result<Fence, Error> {
        self.core().well()?;
        Ok(Fence::new(self.core(), self.core().heed(self.core().system.fence(value))?))
    }

    /// A fence of another process or device, by its handle, which becomes
    /// the layer's.
    pub fn import_fence(&self, handle: u64) -> Fence {
        Fence::new(self.core(), handle)
    }

    /// Pictures for a window of this process, 2 to `MAX_BUFFERS` of them.
    /// Shaders may read and write them too, where the back end has that.
    pub fn chain(&self, window: usize, width: u32, height: u32, format: Format, buffers: u32) -> Result<Chain, Error> {
        use Format::*;
        need((2..=abi::MAX_BUFFERS as u32).contains(&buffers), "a chain of two pictures or more, but not more than fit")?;
        need(matches!(format, Bgra8Unorm | Bgrx8Unorm | Rgba8Unorm | Rgb10a2Unorm | Rgba16Float), "a format no window shows")?;
        let shaders = self.core().back.format(format) & (usage::SAMPLED | usage::STORAGE);
        let usage = usage::TARGET | usage::SCREEN | shaders;
        let desc = TextureDesc { dimension: Dimension::D2, format, width, height, depth: 1, layers: 1, mips: 1, samples: 1, usage };
        let textures = (0..buffers).map(|_| self.texture(&desc)).collect::<Result<Vec<_>, _>>()?;
        Chain::new(self.core(), window, textures)
    }
}
