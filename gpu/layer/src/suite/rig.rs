//! What the tests share: a system and a back end that watch how long
//! memory lives, resources of every sort, and numbers at random.

use super::Make;
use super::shaders;
use crate::null::{self, Probe};
use crate::sync::Lock;
use crate::{Device, Finished, Hold, List, SamplerHeap, ViewHeap};
use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use alloc::sync::{Arc, Weak};
use alloc::vec;
use alloc::vec::Vec;
use core::mem::ManuallyDrop;
use opos_gputypes::shader::Shader;
use opos_gputypes::*;
use opos_winabi::gpu as abi;

// ------------------------------------------------------------ numbers ----

pub struct Random(pub u64);

impl Random {
    pub fn next(&mut self) -> u64 {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 8
    }

    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }

    pub fn one<'a, T>(&mut self, of: &'a [T]) -> &'a T {
        &of[self.below(of.len())]
    }
}

// ------------------------------------------------------------ watching ----

/// What the watching system and back end saw.
#[derive(Default)]
pub struct Watch {
    /// Memory the back end can reach: address and size.
    live: Lock<BTreeMap<u64, u64>>,
    /// Handles of memory and fences that are open.
    open: Lock<Vec<u64>>,
    wrong: Lock<Vec<String>>,
    /// Set: the system says the device is lost.
    pub lost: Lock<Option<abi::DeviceState>>,
    pub chains: Lock<Vec<abi::NewChain>>,
    pub presents: Lock<Vec<abi::Present>>,
    /// Lists that ran.
    pub ran: Lock<u32>,
    /// Set: how many memories there may be; with as many, lists and
    /// pipelines find no room either.
    pub room: Lock<Option<usize>>,
    /// Set: how many submissions the back end still takes.
    pub takes: Lock<Option<u32>>,
    /// Set: a queue that is dropped goes on, as a chip's does.
    pub stays: Lock<bool>,
    /// The code of every shader that was compiled.
    pub codes: Lock<Vec<Weak<dyn Code>>>,
    /// Set: what the back end was last given to translate.
    pub given: Lock<Option<Vec<Command>>>,
}

impl Watch {
    /// How many memories there are.
    pub fn live(&self) -> usize {
        self.live.lock().len()
    }

    /// How many bytes they have.
    pub fn live_bytes(&self) -> u64 {
        self.live.lock().values().sum()
    }

    /// How many handles are open.
    pub fn opened_now(&self) -> usize {
        self.open.lock().len()
    }

    /// Nothing went wrong on a queue's thread.
    pub fn assert_well(&self) {
        let wrong = self.wrong.lock();
        assert!(wrong.is_empty(), "{:?}", &wrong[..wrong.len().min(5)]);
    }

    /// Everything was given back, and the device itself is gone: the system
    /// and the back end under it hold the watch too, so nothing in a circle
    /// with the device is left.
    pub fn assert_over(self: &Arc<Watch>) {
        self.assert_well();
        assert_eq!(Arc::strong_count(self), 1, "something keeps the device");
        assert_eq!(self.live(), 0, "memory still reachable");
        assert_eq!(self.open.lock().len(), 0, "handles still open");
    }

    /// A handle that is to be closed.
    pub fn opened(&self, handle: u64) -> u64 {
        self.open.lock().push(handle);
        handle
    }

    fn closed(&self, handle: u64) {
        let mut open = self.open.lock();
        match open.iter().position(|&h| h == handle) {
            Some(i) => _ = open.swap_remove(i),
            None => self.wrong.lock().push(format!("closed {handle:#x}, which was not open")),
        }
    }
}

struct Watched {
    inner: Arc<dyn System>,
    watch: Arc<Watch>,
}

impl System for Watched {
    fn memory(&self, size: u64, flags: u32) -> Result<Memory, Error> {
        if self.watch.room.lock().is_some_and(|room| self.watch.live() >= room) {
            return Err(Error::NoMemory);
        }
        let memory = self.inner.memory(size, flags)?;
        self.watch.opened(memory.handle);
        Ok(memory)
    }
    fn import(&self, section: u64, size: u64, write: bool) -> Result<Memory, Error> {
        let memory = self.inner.import(section, size, write)?;
        self.watch.opened(memory.handle);
        Ok(memory)
    }
    fn free(&self, memory: &Memory) {
        self.watch.closed(memory.handle);
        self.inner.free(memory);
    }
    fn bind(&self, memory: &Memory, address: u64, flags: u32) -> Result<(), Error> {
        self.inner.bind(memory, address, flags)
    }
    fn unbind(&self, address: u64, size: u64) {
        self.inner.unbind(address, size);
    }
    fn queue(&self, kind: u32) -> Result<u32, Error> {
        self.inner.queue(kind)
    }
    fn submit(&self, queue: u32, commands: u64, length: u64, wait: &[Point], signal: &[Point]) -> Result<(), Error> {
        self.inner.submit(queue, commands, length, wait, signal)
    }
    fn fence(&self, value: u64) -> Result<u64, Error> {
        Ok(self.watch.opened(self.inner.fence(value)?))
    }
    fn close_fence(&self, fence: u64) {
        self.watch.closed(fence);
        self.inner.close_fence(fence);
    }
    fn value(&self, fence: u64) -> u64 {
        self.inner.value(fence)
    }
    fn signal(&self, point: Point) -> Result<(), Error> {
        self.inner.signal(point)
    }
    fn wait(&self, points: &[Point], all: bool, timeout: i64) -> Result<bool, Error> {
        self.inner.wait(points, all, timeout)
    }
    fn event(&self, point: Point, event: u64) -> Result<(), Error> {
        self.inner.event(point, event)
    }
    fn state(&self) -> Option<abi::DeviceState> {
        *self.watch.lost.lock()
    }
    fn chain(&self, new: &abi::NewChain) -> Result<u32, Error> {
        let mut chains = self.watch.chains.lock();
        chains.push(*new);
        Ok(chains.len() as u32)
    }
    fn present(&self, present: &abi::Present) -> Result<(), Error> {
        self.watch.presents.lock().push(*present);
        Ok(())
    }
    fn crew(&self) -> Arc<dyn Crew> {
        self.inner.crew()
    }
}

/// `null`, but that its lists look whether what they use is still there when
/// they run.
struct Back {
    inner: Arc<dyn Backend>,
    watch: Arc<Watch>,
}

/// The addresses of all memory a command uses.
fn uses(command: &Command, out: &mut Vec<u64>) {
    let part = |p: &Part| p.texture.memory.address;
    match command {
        Command::Heaps { views, samplers } => out.extend([*views, *samplers].iter().filter(|&&a| a != 0)),
        Command::Vertices { address, size, .. } | Command::Indices { address, size, .. } if *size > 0 => out.push(*address),
        Command::Targets { color, depth } => out.extend(color.iter().flatten().chain(depth).map(|a| part(&a.part))),
        Command::ClearColor { target, .. } | Command::ClearDepth { target, .. } => out.push(part(&target.part)),
        Command::Indirect { args, counter, .. } => out.extend(counter.iter().chain([args]).map(|b| b.memory.address)),
        Command::FillBuffer { to, .. } | Command::QueryBegin { to, .. } | Command::QueryEnd { to, .. } => out.push(to.memory.address),
        Command::CopyBuffer { from, to } => out.extend([from.memory.address, to.memory.address]),
        Command::CopyTexture { from, to, .. } | Command::Resolve { from, to, .. } | Command::ResolveArea { from, to, .. } => out.extend([part(from), part(to)]),
        Command::Upload { from, to, .. } => out.extend([from.memory.address, part(to)]),
        Command::Download { from, to, .. } => out.extend([part(from), to.memory.address]),
        Command::Barrier { buffer, texture, .. } => {
            out.extend(buffer.iter().map(|b| b.memory.address));
            out.extend(texture.iter().map(|t| t.memory.address));
        }
        Command::Predicate { from: Some(from), .. } => out.push(from.memory.address),
        Command::ClearStorage { view: ViewDesc::Buffer { buffer, .. }, .. } => out.push(buffer.memory.address),
        Command::ClearStorage { view: ViewDesc::Texture { texture, .. }, .. } => out.push(texture.memory.address),
        _ => {}
    }
}

impl Back {
    fn room(&self) -> Result<(), Error> {
        if self.watch.room.lock().is_some_and(|room| self.watch.live() >= room) { Err(Error::NoMemory) } else { Ok(()) }
    }
}

impl Backend for Back {
    fn info(&self) -> &Info {
        self.inner.info()
    }
    fn format(&self, format: Format) -> u32 {
        self.inner.format(format)
    }
    fn layout(&self, desc: &TextureDesc) -> Result<Layout, Error> {
        let mut layout = self.inner.layout(desc)?;
        if desc.width == ODD {
            layout.align = 1 << 60;
        }
        Ok(layout)
    }
    fn bind(&self, memory: &Memory, purpose: Purpose, write: bool) -> Result<u64, Error> {
        let address = self.inner.bind(memory, purpose, write)?;
        self.watch.live.lock().insert(address, memory.size);
        Ok(address)
    }
    fn unbind(&self, memory: &Memory) {
        if self.watch.live.lock().remove(&memory.address).is_none() {
            self.watch.wrong.lock().push(format!("{:#x} unbound twice", memory.address));
        }
        self.inner.unbind(memory);
    }
    fn view(&self, desc: &ViewDesc, out: &mut [u8; VIEW_BYTES]) -> Result<(), Error> {
        self.inner.view(desc, out)
    }
    fn sampler(&self, desc: &SamplerDesc, out: &mut [u8; SAMPLER_BYTES]) -> Result<(), Error> {
        self.inner.sampler(desc, out)
    }
    fn code(&self, _: &Arc<Shader>) -> Result<Arc<dyn Code>, Error> {
        self.room()?;
        struct Own;
        impl Code for Own {
            fn any(&self) -> &dyn core::any::Any {
                self
            }
        }
        // Slow enough for others to come meanwhile.
        (0..200_000).for_each(|_| core::hint::spin_loop());
        let code: Arc<dyn Code> = Arc::new(Own);
        self.watch.codes.lock().push(Arc::downgrade(&code));
        Ok(code)
    }
    fn graphics(&self, desc: &GraphicsDesc, codes: &Codes) -> Result<Arc<dyn Pipeline>, Error> {
        self.room()?;
        self.inner.graphics(desc, codes)
    }
    fn compute(&self, desc: &ComputeDesc, code: &Arc<dyn Code>) -> Result<Arc<dyn Pipeline>, Error> {
        self.room()?;
        self.inner.compute(desc, code)
    }
    fn translate(&self, _: u32, commands: &[Command]) -> Result<Arc<dyn Ready>, Error> {
        self.room()?;
        if let Some(given) = &mut *self.watch.given.lock() {
            *given = commands.to_vec();
        }
        let mut used = Vec::new();
        commands.iter().for_each(|c| uses(c, &mut used));
        let watch = self.watch.clone();
        Ok(Arc::new(Probe(Box::new(move || {
            *watch.ran.lock() += 1;
            let live = watch.live.lock();
            for &address in &used {
                let there = live.range(..=address).next_back().is_some_and(|(&start, &size)| address - start < size);
                if !there {
                    watch.wrong.lock().push(format!("a list ran after {address:#x} was freed"));
                }
            }
        }))))
    }
    fn queue(&self, kind: u32) -> Result<Box<dyn BackQueue>, Error> {
        Ok(Box::new(Refusing { inner: ManuallyDrop::new(self.inner.queue(kind)?), watch: self.watch.clone() }))
    }
}

/// A queue that refuses when the watch says so.
struct Refusing {
    inner: ManuallyDrop<Box<dyn BackQueue>>,
    watch: Arc<Watch>,
}

impl Drop for Refusing {
    fn drop(&mut self) {
        if !*self.watch.stays.lock() {
            // SAFETY: once, and nobody uses it after this.
            unsafe { ManuallyDrop::drop(&mut self.inner) };
        }
    }
}

pub const REFUSED: Error = Error::Os(-1);

impl BackQueue for Refusing {
    fn submit(&self, lists: &[Arc<dyn Ready>], wait: &[Point], signal: &[Point]) -> Result<(), Error> {
        if let Some(left) = &mut *self.watch.takes.lock() {
            *left = left.checked_sub(1).ok_or(REFUSED)?;
        }
        self.inner.submit(lists, wait, signal)
    }
}

/// A texture of this width needs an alignment that no memory has.
pub const ODD: u32 = 77;

pub fn watched(make: Make) -> (Device, Arc<Watch>) {
    let watch = Arc::new(Watch::default());
    let system: Arc<dyn System> = Arc::new(Watched { inner: make(), watch: watch.clone() });
    let back = Arc::new(Back { inner: null::open(system.clone()), watch: watch.clone() });
    (Device::over(system, back), watch)
}

// ------------------------------------------------------------ resources ----

pub fn flat(format: Format, width: u32, height: u32, usage: u32) -> TextureDesc {
    TextureDesc { dimension: Dimension::D2, format, width, height, depth: 1, layers: 1, mips: 1, samples: 1, usage }
}

pub fn part(t: &Texture, mip: u32, layer: u32) -> Part {
    Part { texture: t.clone(), mip, layer, plane: 0 }
}

pub fn attachment(t: &Texture, mip: u32, layer: u32) -> Attachment {
    Attachment { part: part(t, mip, layer), format: t.desc.format, layers: 1 }
}

pub fn area(x0: u32, y0: u32, x1: u32, y1: u32) -> Area {
    Area { x0, y0, z0: 0, x1, y1, z1: 1 }
}

pub fn texture_view(t: &Texture, format: Format) -> ViewDesc {
    let d = &t.desc;
    ViewDesc::Texture { texture: t.clone(), format, dimension: d.dimension, mip: 0, mips: d.mips, layer: 0, layers: if d.dimension == Dimension::D3 { d.depth } else { d.layers }, plane: 0, swizzle: [0, 1, 2, 3], write: false }
}

pub const SAMPLER: SamplerDesc = SamplerDesc {
    min: Filter::Linear,
    mag: Filter::Linear,
    mip: Filter::Point,
    anisotropy: 1,
    wrap: [Wrap::Clamp; 3],
    bias: 0.0,
    min_lod: 0.0,
    max_lod: 15.0,
    compare: None,
    border: [0.0; 4],
};

const KEEP: StencilFace = StencilFace { fail: StencilOp::Keep, depth_fail: StencilOp::Keep, pass: StencilOp::Keep, test: Compare::Always };
pub const NO_DEPTH: Depth = Depth { test: None, write: false, stencil: false, read_mask: 255, write_mask: 255, front: KEEP, back: KEEP };

/// One of everything, over a watched device.
pub struct Rig {
    pub device: Device,
    pub watch: Arc<Watch>,
    pub bytes: Buffer,
    /// 64x64 with all its mips, two layers.
    pub color: Texture,
    /// What the shaders sample.
    pub picture: Texture,
    pub depth: Texture,
    pub samples: Texture,
    pub volume: Texture,
    pub blocks: Texture,
    pub views: ViewHeap,
    pub samplers: SamplerHeap,
    pub graphics: GraphicsDesc,
    pub draw: Arc<dyn Pipeline>,
    pub dispatch: Arc<dyn Pipeline>,
}

impl Rig {
    pub fn new(make: Make) -> Rig {
        use usage::*;
        let (device, watch) = watched(make);
        let color = device.texture(&TextureDesc { layers: 2, mips: 7, ..flat(Format::Rgba8Unorm, 64, 64, TARGET | SAMPLED | STORAGE) }).unwrap();
        let picture = device.texture(&flat(Format::Rgba8Unorm, 16, 16, SAMPLED)).unwrap();
        let bytes = device.buffer(65536).unwrap();
        let (views, samplers) = (device.views(8).unwrap(), device.samplers(4).unwrap());
        views.set(0, &ViewDesc::Buffer { buffer: Buffer { offset: 32768, size: 4096, ..bytes.clone() }, stride: 0, format: Format::Unknown, write: true, counter: None }).unwrap();
        views.set(1, &texture_view(&picture, Format::Rgba8Srgb)).unwrap();
        samplers.set(0, &SAMPLER).unwrap();
        let graphics = GraphicsDesc {
            vertex: shaders::vertex(),
            middle: None,
            pixel: Some(shaders::pixel(1)),
            elements: vec![Element { slot: 0, format: Format::Rgba32Float, offset: 0, instances: 0, input: 0 }],
            topology: Topology::Triangles,
            strip_cut: false,
            raster: Raster { wire: false, cull: Cull::None, front_ccw: false, bias: 0, bias_clamp: 0.0, bias_slope: 0.0, clip_depth: true },
            depth: NO_DEPTH,
            depth_format: Format::Unknown,
            targets: vec![Target { format: Format::Rgba8Unorm, blend: None, logic: None, mask: 15 }],
            alpha_to_coverage: false,
            samples: 1,
            sample_mask: !0,
        };
        Rig {
            draw: device.graphics(&graphics).unwrap(),
            dispatch: device.compute(&ComputeDesc { shader: shaders::compute([8, 8, 1]) }).unwrap(),
            depth: device.texture(&flat(Format::D24UnormS8, 64, 64, DEPTH | SAMPLED)).unwrap(),
            samples: device.texture(&TextureDesc { samples: 4, ..flat(Format::Rgba8Unorm, 64, 64, TARGET) }).unwrap(),
            volume: device.texture(&TextureDesc { dimension: Dimension::D3, depth: 8, ..flat(Format::Rgba8Unorm, 32, 32, TARGET | SAMPLED) }).unwrap(),
            blocks: device.texture(&TextureDesc { mips: 5, ..flat(Format::Bc1Unorm, 16, 16, SAMPLED) }).unwrap(),
            device,
            watch,
            bytes,
            color,
            picture,
            views,
            samplers,
            graphics,
        }
    }

    pub fn cut(&self, offset: u64, size: u64) -> Buffer {
        Buffer { offset, size, ..self.bytes.clone() }
    }

    /// A list for a kind of queue, checked.
    pub fn list(&self, queue: u32, record: impl FnOnce(&mut List)) -> Result<Finished, Error> {
        let mut list = self.device.list(queue, Hold::Everything);
        record(&mut list);
        list.finish()
    }

    /// Sets all a draw needs.
    pub fn set(&self, l: &mut List) {
        let at = self.bytes.memory.address;
        l.push(Command::Pipeline(self.draw.clone()));
        l.push(Command::Heaps { views: self.views.address(), samplers: self.samplers.address() });
        l.root_address(false, 0, at + 1024);
        l.root(false, 2, &[0, 0]);
        l.push(Command::Vertices { slot: 0, address: at, size: 512, stride: 16 });
        l.push(Command::Indices { address: at + 512, size: 512, wide: false });
        l.targets(&[&self.color], None);
    }

    /// The same for a dispatch.
    pub fn set_compute(&self, l: &mut List) {
        l.push(Command::Pipeline(self.dispatch.clone()));
        l.push(Command::Heaps { views: self.views.address(), samplers: 0 });
        l.root(true, 2, &[0, 0, 0, 7]);
    }

    /// Draws after `change`.
    pub fn drawn(&self, change: impl FnOnce(&mut List)) -> Result<Finished, Error> {
        self.list(abi::QUEUE_GRAPHICS, |l| {
            self.set(l);
            change(l);
            l.push(DRAW);
        })
    }

    pub fn dispatched(&self, change: impl FnOnce(&mut List)) -> Result<Finished, Error> {
        self.list(abi::QUEUE_COMPUTE, |l| {
            self.set_compute(l);
            change(l);
            l.push(Command::Dispatch { groups: [1; 3] });
        })
    }

    /// One command on a graphics queue.
    pub fn one(&self, command: Command) -> Result<Finished, Error> {
        self.list(abi::QUEUE_GRAPHICS, |l| l.push(command))
    }

    pub fn graphics(&self, change: impl FnOnce(&mut GraphicsDesc)) -> Result<Arc<dyn Pipeline>, Error> {
        let mut desc = self.graphics.clone();
        change(&mut desc);
        self.device.graphics(&desc)
    }
}

pub const DRAW: Command = Command::Draw { vertices: 3, instances: 1, first: 0, first_instance: 0 };
pub const DRAW_INDEXED: Command = Command::DrawIndexed { indices: 3, instances: 1, first: 0, base: 0, first_instance: 0 };
