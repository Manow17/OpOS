//! A back end that draws the renderer's rectangles the plain way: pixel by
//! pixel, with the shaders run by the interpreter, on the thread that
//! submits. Memory, layouts and views are the software GPU's. It can lose
//! its device in the middle of a list.

use opos_gpu::Device;
use opos_gputypes::shader::Shader;
use opos_gputypes::*;
use opos_shader::run::{Call, LANES, Lanes, Program, interpret};
use opos_winabi::gpu as abi;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};

/// Draws until the device is lost: below 0, it is; `FOR_EVER`, it never is.
/// And the most bytes that a piece of memory may have.
pub struct Life(AtomicI64, AtomicU64);

const FOR_EVER: i64 = i64::MAX;

impl Life {
    /// The device is lost after so many more draws and copies.
    pub fn ends_after(&self, draws: u32) {
        self.0.store(draws.into(), Ordering::Relaxed);
    }

    /// There is no memory for larger pieces.
    pub fn at_most(&self, bytes: u64) {
        self.1.store(bytes, Ordering::Relaxed);
    }

    pub fn over(&self) -> bool {
        self.0.load(Ordering::Relaxed) < 0
    }

    /// One more draw or copy; false: the device is lost.
    fn draw(&self) -> bool {
        self.0.load(Ordering::Relaxed) == FOR_EVER || self.0.fetch_sub(1, Ordering::Relaxed) > 0
    }
}

/// A device whose shaders the interpreter runs, and its life.
pub fn device() -> (Device, Arc<Life>) {
    let (inner, life) = (opos_gpu::host::system(), Arc::new(Life(AtomicI64::new(FOR_EVER), AtomicU64::new(u64::MAX))));
    let adapter = opos_gpu::adapters().pop().unwrap();
    let system = Arc::new(Mortal { inner: inner.clone(), life: life.clone() });
    let soft = opos_soft::backend(inner, &adapter).unwrap();
    (Device::over(system.clone(), Arc::new(Plain { soft, system, life: life.clone() })), life)
}

/// The host's system, on which a device can be lost.
struct Mortal {
    inner: Arc<dyn System>,
    life: Arc<Life>,
}

impl System for Mortal {
    fn memory(&self, size: u64, flags: u32) -> Result<Memory, Error> {
        if size > self.life.1.load(Ordering::Relaxed) {
            return Err(Error::NoMemory);
        }
        self.inner.memory(size, flags)
    }
    fn import(&self, section: u64, size: u64, write: bool) -> Result<Memory, Error> {
        self.inner.import(section, size, write)
    }
    fn free(&self, memory: &Memory) {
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
        self.inner.fence(value)
    }
    fn close_fence(&self, fence: u64) {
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
        self.life.over().then_some(abi::DeviceState { state: abi::DEVICE_HUNG, queue: 0, address: 0 })
    }
    fn chain(&self, new: &abi::NewChain) -> Result<u32, Error> {
        self.inner.chain(new)
    }
    fn present(&self, present: &abi::Present) -> Result<(), Error> {
        self.inner.present(present)
    }
    fn crew(&self) -> Arc<dyn Crew> {
        self.inner.crew()
    }
}

struct Plain {
    soft: Arc<dyn Backend>,
    system: Arc<dyn System>,
    life: Arc<Life>,
}

struct Paint {
    vertex: Arc<dyn Program>,
    pixel: Arc<dyn Program>,
    blend: bool,
}

impl Pipeline for Paint {
    fn any(&self) -> &dyn std::any::Any {
        self
    }
}

struct Commands(Vec<Command>);

impl Ready for Commands {
    fn any(&self) -> &dyn std::any::Any {
        self
    }
}

impl Backend for Plain {
    fn info(&self) -> &Info {
        self.soft.info()
    }
    fn format(&self, format: Format) -> u32 {
        self.soft.format(format)
    }
    fn layout(&self, desc: &TextureDesc) -> Result<Layout, Error> {
        self.soft.layout(desc)
    }
    fn bind(&self, memory: &Memory, purpose: Purpose, write: bool) -> Result<u64, Error> {
        self.soft.bind(memory, purpose, write)
    }
    fn unbind(&self, memory: &Memory) {
        self.soft.unbind(memory);
    }
    fn view(&self, desc: &ViewDesc, out: &mut [u8; VIEW_BYTES]) -> Result<(), Error> {
        self.soft.view(desc, out)
    }
    fn sampler(&self, desc: &SamplerDesc, out: &mut [u8; SAMPLER_BYTES]) -> Result<(), Error> {
        self.soft.sampler(desc, out)
    }
    fn code(&self, shader: &Arc<Shader>) -> Result<Arc<dyn Code>, Error> {
        self.soft.code(shader)
    }
    fn graphics(&self, desc: &GraphicsDesc, _: &Codes) -> Result<Arc<dyn Pipeline>, Error> {
        let pixel = desc.pixel.as_ref().expect("the renderer's pipelines paint");
        Ok(Arc::new(Paint { vertex: interpret(&desc.vertex), pixel: interpret(pixel), blend: desc.targets[0].blend.is_some() }))
    }
    fn compute(&self, _: &ComputeDesc, _: &Arc<dyn Code>) -> Result<Arc<dyn Pipeline>, Error> {
        Err(Error::Unsupported)
    }
    fn translate(&self, _: u32, commands: &[Command]) -> Result<Arc<dyn Ready>, Error> {
        Ok(Arc::new(Commands(commands.to_vec())))
    }
    fn queue(&self, _: u32) -> Result<Box<dyn BackQueue>, Error> {
        Ok(Box::new(Queue { system: self.system.clone(), life: self.life.clone() }))
    }
}

struct Queue {
    system: Arc<dyn System>,
    life: Arc<Life>,
}

impl BackQueue for Queue {
    fn submit(&self, lists: &[Arc<dyn Ready>], wait: &[Point], signal: &[Point]) -> Result<(), Error> {
        self.system.wait(wait, true, -1)?;
        for list in lists {
            run(&list.any().downcast_ref::<Commands>().unwrap().0, &self.life);
        }
        // Those of a lost device are reached too.
        signal.iter().try_for_each(|&p| self.system.signal(p))
    }
}

/// A texture's memory, as rows of pixels.
struct Pixels<'a> {
    texture: &'a Texture,
}

impl Pixels<'_> {
    fn at(&self, x: u32, y: u32) -> *mut u32 {
        let (t, d) = (self.texture, &self.texture.desc);
        assert!(x < d.width && y < d.height && t.layout.tiling == 0);
        let at = t.offset + t.layout.mips[0].offset + u64::from(y * t.layout.mips[0].row + x * 4);
        // SAFETY: inside the texture, which is inside its memory.
        unsafe { t.memory.cpu.add(at as usize).cast() }
    }
}

/// Runs a list's commands; stops where the device is lost.
fn run(commands: &[Command], life: &Life) {
    let (mut paint, mut target, mut views, mut root): (Option<&Paint>, Option<&Texture>, u64, _) = (None, None, 0, [0_u32; ROOT_WORDS]);
    for c in commands {
        match c {
            Command::Pipeline(p) => paint = p.any().downcast_ref(),
            Command::Heaps { views: v, .. } => views = *v,
            Command::Root { first, count, words, .. } => root[*first as usize..][..*count as usize].copy_from_slice(&words[..*count as usize]),
            Command::Targets { color, .. } => target = color[0].as_ref().map(|a| &a.part.texture),
            Command::CopyTexture { from, area, to, at } => {
                if !life.draw() {
                    return;
                }
                let (from, to) = (Pixels { texture: &from.texture }, Pixels { texture: &to.texture });
                for y in 0..area.y1 - area.y0 {
                    // SAFETY: the layer checked both sides.
                    unsafe { from.at(area.x0, area.y0 + y).copy_to_nonoverlapping(to.at(at[0], at[1] + y), (area.x1 - area.x0) as usize) };
                }
            }
            Command::Upload { from, row, to, area, .. } => {
                let to = Pixels { texture: &to.texture };
                for y in area.y0..area.y1 {
                    let at = from.offset + u64::from((y - area.y0) * row);
                    // SAFETY: the layer checked both sides.
                    unsafe { from.memory.cpu.add(at as usize).cast::<u32>().copy_to_nonoverlapping(to.at(area.x0, y), (area.x1 - area.x0) as usize) };
                }
            }
            Command::Download { from, area, to, row, .. } => {
                let from = Pixels { texture: &from.texture };
                for y in area.y0..area.y1 {
                    let at = to.offset + u64::from((y - area.y0) * row);
                    // SAFETY: the layer checked both sides.
                    unsafe { from.at(area.x0, y).copy_to_nonoverlapping(to.memory.cpu.add(at as usize).cast(), (area.x1 - area.x0) as usize) };
                }
            }
            Command::Draw { vertices: 4, instances: 1, first: 0, first_instance: 0 } => {
                if !life.draw() {
                    return;
                }
                draw(paint.unwrap(), target.unwrap(), views, &root);
            }
            Command::Viewports(_) | Command::Scissors(_) | Command::Barrier { .. } => {}
            _ => panic!("a command the renderer did not use before"),
        }
    }
}

/// Runs a program on eight lanes with these system values.
fn shade(program: &dyn Program, system: &[Lanes; 32], helpers: u32, views: u64, root: &[u32]) -> [Lanes; 4] {
    let mut out = [[0; LANES]; 4];
    let mut call = Call {
        live: 0xFF,
        helpers,
        killed: 0,
        reserved: 0,
        inputs: std::ptr::null(),
        outputs: out.as_mut_ptr(),
        system: system.as_ptr(),
        root: root.as_ptr(),
        views: views as *const u8,
        samplers: std::ptr::null(),
        shared: std::ptr::null_mut(),
        scratch: std::ptr::null_mut(),
        ..Call::new(&opos_texture::HELP)
    };
    // SAFETY: the renderer's shaders have no inputs, one output of four
    // components, and read what the root names.
    unsafe { program.run(&mut call) };
    out
}

/// The rectangle of the four vertices, two quads of pixels at a time.
fn draw(paint: &Paint, target: &Texture, views: u64, root: &[u32]) {
    let mut system = [[0; LANES]; 32];
    system[opos_shader::SysValue::VertexId as usize] = std::array::from_fn(|i| i as u32 % 4);
    let place = shade(&*paint.vertex, &system, 0, views, root).map(|c| c.map(f32::from_bits));
    let (w, h) = (target.desc.width, target.desc.height);
    let edge = |v: f32, side: u32| ((v + 1.0) * side as f32 / 2.0).round() as u32;
    let [x0, x1] = [0, 1].map(|i| edge(place[0][i], w));
    let [y0, y1] = [0, 2].map(|i| edge(-place[1][i], h));
    assert!(x0 < x1 && y0 < y1 && x1 <= w && y1 <= h, "a rectangle inside its target: {x0} {y0} {x1} {y1} of {w} {h}");
    for y in (y0 & !1..y1).step_by(2) {
        for x in (x0 & !1..x1).step_by(4) {
            let at = |lane: usize| (x + lane as u32 % 2 + 2 * (lane as u32 / 4), y + lane as u32 / 2 % 2);
            let inside = |lane: usize| (x0..x1).contains(&at(lane).0) && (y0..y1).contains(&at(lane).1);
            let center = |p: u32| (p as f32 + 0.5).to_bits();
            system[opos_shader::SysValue::PositionX as usize] = std::array::from_fn(|l| center(at(l).0));
            system[opos_shader::SysValue::PositionY as usize] = std::array::from_fn(|l| center(at(l).1));
            let helpers = (0..LANES).filter(|&l| !inside(l)).map(|l| 1 << l).sum();
            let color = shade(&*paint.pixel, &system, helpers, views, root);
            for lane in (0..LANES).filter(|&l| inside(l)) {
                let to = Pixels { texture: target }.at(at(lane).0, at(lane).1);
                // SAFETY: inside the target, and nothing else uses it.
                unsafe { to.write(blend(color.map(|c| f32::from_bits(c[lane])), to.read(), paint.blend)) };
            }
        }
    }
}

/// Red, green, blue and alpha over (or in place of) a BGRA pixel.
fn blend(color: [f32; 4], below: u32, over: bool) -> u32 {
    let keep = if over { 1.0 - color[3] } else { 0.0 };
    [(0, 16), (1, 8), (2, 0), (3, 24)].into_iter().fold(0, |all, (i, shift)| {
        let sum = color[i] + (below >> shift & 0xFF) as f32 / 255.0 * keep;
        all | ((sum.clamp(0.0, 1.0) * 255.0 + 0.5) as u32) << shift
    })
}
