//! A back end that checks and draws nothing. Its queues wait, "run" and
//! signal in order like any other, each on a thread of its own, so that
//! everything about the layer but the pictures can be tried over it.

use crate::format::{blocks, facts, mip_size, plane_of};
use crate::sync::{Lock, Thread};
use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::any::Any;
use opos_gputypes::backend::{BackQueue, Backend, Code, Codes, Info, Point, Purpose, Ready, System};
use opos_gputypes::shader::Shader;
use opos_gputypes::{
    Command, ComputeDesc, Error, Format, GraphicsDesc, Layout, Memory, MipPlace, Pipeline, SAMPLER_BYTES, SamplerDesc, TextureDesc, VIEW_BYTES, ViewDesc, usage,
};
use opos_winabi::gpu as abi;

/// Rows of a texture for the screen are multiples of this.
const ROW: u32 = 64;

/// In the form of `opos_gputypes::backend::Open`.
pub fn backend(system: Arc<dyn System>, _: &abi::Adapter) -> Result<Arc<dyn Backend>, Error> {
    Ok(open(system))
}

pub fn open(system: Arc<dyn System>) -> Arc<dyn Backend> {
    let info = Info {
        name: String::from("null"),
        software: true,
        lanes: [1, 1],
        max_texture: 16384,
        address_align: 4096,
        geometry: false,
        tessellation: false,
        doubles: true,
        fused: true,
        timer: 10_000_000,
    };
    Arc::new(Null { system, info })
}

struct Null {
    system: Arc<dyn System>,
    info: Info,
}

struct Nothing;

/// A list that calls something when it runs: how the layer's own tests watch.
pub(crate) struct Probe(pub Box<dyn Fn() + Send + Sync>);

impl Ready for Probe {
    fn any(&self) -> &dyn Any {
        self
    }
}

impl Pipeline for Nothing {
    fn any(&self) -> &dyn Any {
        self
    }
}

impl Code for Nothing {
    fn any(&self) -> &dyn Any {
        self
    }
}

impl Ready for Nothing {
    fn any(&self) -> &dyn Any {
        self
    }
}

impl Backend for Null {
    fn info(&self) -> &Info {
        &self.info
    }

    fn format(&self, format: Format) -> u32 {
        let Some(f) = facts(format) else { return 0 };
        if f.depth {
            return usage::DEPTH | usage::SAMPLED;
        }
        let read_only = f.block > 1 || f.bytes == 12 || plane_of(format) == 1 || matches!(format, Format::Rgb9e5 | Format::R32FloatX8 | Format::R24UnormX8);
        if read_only { usage::SAMPLED } else { usage::SAMPLED | usage::STORAGE | usage::TARGET | usage::SCREEN }
    }

    /// Linear: the mips of a layer one after another; samples side by side
    /// in a row; stencil a surface of its own behind everything.
    fn layout(&self, d: &TextureDesc) -> Result<Layout, Error> {
        let f = facts(d.format).ok_or(Error::Unsupported)?;
        let surface = |bytes: u32, start: u64| -> Result<Layout, Error> {
            let (mut mips, mut at) = (Vec::new(), 0_u64);
            for mip in 0..d.mips {
                let columns = blocks(mip_size(d.width, mip), f.block);
                let row = (columns * bytes * d.samples).next_multiple_of(ROW);
                let slice = u64::from(row) * u64::from(blocks(mip_size(d.height, mip), f.block));
                mips.push(MipPlace { offset: start + at, row, slice });
                at = slice.checked_mul(mip_size(d.depth, mip).into()).and_then(|s| s.checked_add(at)).ok_or(Error::NoMemory)?;
            }
            let size = at.checked_mul(d.layers.into()).ok_or(Error::NoMemory)?;
            Ok(Layout { size, align: 256, tiling: 0, layer: at, mips, stencil: None })
        };
        let mut layout = surface(f.bytes, 0)?;
        if f.stencil {
            let stencil = surface(1, layout.size)?;
            layout.size += stencil.size;
            layout.stencil = Some(Box::new(stencil));
        }
        Ok(layout)
    }

    fn bind(&self, memory: &Memory, _: Purpose, _: bool) -> Result<u64, Error> {
        Ok(memory.cpu as u64)
    }

    fn unbind(&self, _: &Memory) {}

    fn view(&self, _: &ViewDesc, out: &mut [u8; VIEW_BYTES]) -> Result<(), Error> {
        out.fill(1);
        Ok(())
    }

    fn sampler(&self, _: &SamplerDesc, out: &mut [u8; SAMPLER_BYTES]) -> Result<(), Error> {
        out.fill(1);
        Ok(())
    }

    fn code(&self, _: &Arc<Shader>) -> Result<Arc<dyn Code>, Error> {
        Ok(Arc::new(Nothing))
    }

    fn graphics(&self, _: &GraphicsDesc, _: &Codes) -> Result<Arc<dyn Pipeline>, Error> {
        Ok(Arc::new(Nothing))
    }

    fn compute(&self, _: &ComputeDesc, _: &Arc<dyn Code>) -> Result<Arc<dyn Pipeline>, Error> {
        Ok(Arc::new(Nothing))
    }

    fn translate(&self, _: u32, _: &[Command]) -> Result<Arc<dyn Ready>, Error> {
        Ok(Arc::new(Nothing))
    }

    fn queue(&self, _: u32) -> Result<Box<dyn BackQueue>, Error> {
        let work = Arc::new(Work { bell: Bell::new(&self.system)?, stop: Bell::new(&self.system)?, jobs: Lock::default() });
        let thread = Thread::start({
            let work = work.clone();
            move || work.run()
        })?;
        Ok(Box::new(Turns { work, _thread: thread }))
    }
}

/// A fence of the back end's own.
struct Bell {
    system: Arc<dyn System>,
    fence: u64,
}

impl Bell {
    fn new(system: &Arc<dyn System>) -> Result<Bell, Error> {
        Ok(Bell { fence: system.fence(0)?, system: system.clone() })
    }

    fn at(&self, value: u64) -> Point {
        Point { fence: self.fence, value }
    }

    fn ring(&self, value: u64) {
        _ = self.system.signal(self.at(value));
    }
}

impl Drop for Bell {
    fn drop(&mut self) {
        self.system.close_fence(self.fence);
    }
}

struct Job {
    lists: Vec<Arc<dyn Ready>>,
    wait: Vec<Point>,
    signal: Vec<Point>,
}

#[derive(Default)]
struct Jobs {
    given: u64,
    waiting: VecDeque<Job>,
}

struct Work {
    /// Counts the jobs given.
    bell: Bell,
    /// Rings once, when the queue goes.
    stop: Bell,
    jobs: Lock<Jobs>,
}

impl Work {
    /// Waits for a point. False: the queue stops.
    fn reach(&self, point: Point) -> bool {
        // An error (a fence that was closed) is no reason to wait.
        _ = self.bell.system.wait(&[point, self.stop.at(1)], false, -1);
        self.bell.system.value(self.stop.fence) == 0
    }

    fn run(&self) {
        let system = &self.bell.system;
        let mut done = 0;
        while self.reach(self.bell.at(done + 1)) {
            let Some(job) = self.jobs.lock().waiting.pop_front() else { break };
            done += 1;
            let go = job.wait.iter().all(|&p| self.reach(p));
            if go {
                job.lists.iter().filter_map(|l| l.any().downcast_ref::<Probe>()).for_each(|p| p.0());
            }
            job.signal.iter().for_each(|&p| _ = system.signal(p));
            if !go {
                break;
            }
        }
        // Nobody hangs behind a queue that ends.
        let left = core::mem::take(&mut self.jobs.lock().waiting);
        left.iter().flat_map(|j| &j.signal).for_each(|&p| _ = system.signal(p));
    }
}

struct Turns {
    work: Arc<Work>,
    _thread: Thread,
}

impl BackQueue for Turns {
    fn submit(&self, lists: &[Arc<dyn Ready>], wait: &[Point], signal: &[Point]) -> Result<(), Error> {
        let mut jobs = self.work.jobs.lock();
        jobs.waiting.push_back(Job { lists: lists.to_vec(), wait: wait.to_vec(), signal: signal.to_vec() });
        jobs.given += 1;
        self.work.bell.ring(jobs.given);
        Ok(())
    }
}

impl Drop for Turns {
    fn drop(&mut self) {
        // The thread ends when the field after this one is dropped.
        self.work.stop.ring(1);
    }
}
