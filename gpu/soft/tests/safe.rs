//! Lists with `Checks::Safe`, most of whose commands are wrong, over memory
//! that lies between pages nobody may touch: an access outside ends the test.

mod common;

use common::*;
use opos_gpu::{Checks, Device, Hold, List, host};
use opos_gputypes::backend::{Point, System};
use opos_gputypes::*;
use opos_shader::{AtomicOp, Bin, Bound, Builder, Interpolate, Lod, Op, Place, Stage, SysValue};
use opos_winabi::gpu as abi;
use std::sync::Arc;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn VirtualAlloc(at: *mut u8, size: usize, kind: u32, protect: u32) -> *mut u8;
    fn VirtualFree(at: *mut u8, size: usize, kind: u32) -> i32;
}

/// On both sides of each memory.
const GUARD: usize = 1 << 20;

/// The host, but for its memory.
struct Guarded(Arc<dyn System>);

impl System for Guarded {
    fn memory(&self, size: u64, _: u32) -> Result<Memory, Error> {
        const RESERVE: u32 = 0x2000;
        const COMMIT: u32 = 0x1000;
        // SAFETY: new memory, of which the middle can be touched.
        let cpu = unsafe {
            let all = VirtualAlloc(std::ptr::null_mut(), size as usize + 2 * GUARD, RESERVE, 1);
            if all.is_null() { all } else { VirtualAlloc(all.add(GUARD), size as usize, COMMIT, 4) }
        };
        if cpu.is_null() { Err(Error::NoMemory) } else { Ok(Memory { handle: 4, size, cpu, address: 0, owner: None }) }
    }
    fn free(&self, memory: &Memory) {
        // SAFETY: made above, and used by nobody any more.
        unsafe { VirtualFree(memory.cpu.sub(GUARD), 0, 0x8000) };
    }
    fn import(&self, _: u64, _: u64, _: bool) -> Result<Memory, Error> {
        Err(Error::Unsupported)
    }
    fn bind(&self, memory: &Memory, address: u64, flags: u32) -> Result<(), Error> {
        self.0.bind(memory, address, flags)
    }
    fn unbind(&self, address: u64, size: u64) {
        self.0.unbind(address, size);
    }
    fn queue(&self, kind: u32) -> Result<u32, Error> {
        self.0.queue(kind)
    }
    fn submit(&self, queue: u32, commands: u64, length: u64, wait: &[Point], signal: &[Point]) -> Result<(), Error> {
        self.0.submit(queue, commands, length, wait, signal)
    }
    fn fence(&self, value: u64) -> Result<u64, Error> {
        self.0.fence(value)
    }
    fn close_fence(&self, fence: u64) {
        self.0.close_fence(fence);
    }
    fn value(&self, fence: u64) -> u64 {
        self.0.value(fence)
    }
    fn signal(&self, point: Point) -> Result<(), Error> {
        self.0.signal(point)
    }
    fn wait(&self, points: &[Point], all: bool, timeout: i64) -> Result<bool, Error> {
        self.0.wait(points, all, timeout)
    }
    fn event(&self, point: Point, event: u64) -> Result<(), Error> {
        self.0.event(point, event)
    }
    fn state(&self) -> Option<abi::DeviceState> {
        self.0.state()
    }
    fn chain(&self, new: &abi::NewChain) -> Result<u32, Error> {
        self.0.chain(new)
    }
    fn present(&self, present: &abi::Present) -> Result<(), Error> {
        self.0.present(present)
    }
    fn crew(&self) -> Arc<dyn Crew> {
        self.0.crew()
    }
}

fn guarded() -> Rig {
    let system: Arc<dyn System> = Arc::new(Guarded(host::system()));
    let back = opos_soft::backend(system.clone(), &host::adapters()[0]).unwrap();
    let device = Device::over(system, back);
    Rig { queue: device.queue(GRAPHICS).unwrap(), device }
}

/// Buffers and textures of every sort, each just as long as its memory where
/// that is possible, and pipelines that read and write through all of them.
struct World {
    rig: Rig,
    bytes: Vec<Buffer>,
    /// What indirect commands read; no command writes there.
    args: Buffer,
    textures: Vec<Texture>,
    views: opos_gpu::ViewHeap,
    samplers: opos_gpu::SamplerHeap,
    graphics: Vec<Arc<dyn Pipeline>>,
    compute: Vec<Arc<dyn Pipeline>>,
}

const VIEWS: u32 = 16;

impl World {
    fn new(r: &mut Random) -> World {
        use usage::*;
        let rig = guarded();
        let d = &rig.device;
        let bytes: Vec<Buffer> = [4096, 4096, 16384, 65536].map(|size| d.buffer(size).unwrap()).into();
        bytes.iter().for_each(|b| r.fill(bytes_mut(&b.memory)));
        let all = SAMPLED | STORAGE | TARGET;
        let textures: Vec<Texture> = [
            TextureDesc { layers: 3, mips: 6, ..flat(Format::Rgba8Unorm, 64, 32, all) },
            flat(Format::Rgba16Float, 32, 16, all),
            flat(Format::R8Unorm, 63, 65, all),
            flat(Format::R32Uint, 64, 16, all),
            TextureDesc { samples: 4, ..flat(Format::Rgba8Unorm, 32, 32, TARGET | SAMPLED) },
            TextureDesc { samples: 8, ..flat(Format::D24UnormS8, 16, 32, DEPTH | SAMPLED) },
            flat(Format::D32Float, 64, 16, DEPTH | SAMPLED),
            flat(Format::D24UnormS8, 32, 32, DEPTH | SAMPLED),
            TextureDesc { dimension: Dimension::D3, depth: 8, mips: 4, ..flat(Format::Rgba8Unorm, 16, 8, all) },
            TextureDesc { dimension: Dimension::Cube, layers: 6, mips: 3, ..flat(Format::Rgb10a2Unorm, 16, 16, all) },
            TextureDesc { mips: 5, ..flat(Format::Bc1Unorm, 64, 128, SAMPLED) },
            TextureDesc { dimension: Dimension::D1, ..flat(Format::Rgba32Float, 256, 1, all) },
        ]
        .map(|desc| rig.texture(desc))
        .into();
        let (views, samplers) = (d.views(VIEWS).unwrap(), d.samplers(2).unwrap());
        for i in 0..VIEWS {
            // Of two kinds in turn, as the shaders below want them.
            while views.set(i, &if i % 2 == 0 { words(r, &bytes) } else { sampled(r, &textures) }).is_err() {}
        }
        let sampler = |wrap| SamplerDesc { min: Filter::Linear, mag: Filter::Linear, mip: Filter::Linear, anisotropy: 4, wrap: [wrap; 3], bias: 0.0, min_lod: 0.0, max_lod: 15.0, compare: None, border: [1.0; 4] };
        samplers.set(0, &sampler(Wrap::Repeat)).unwrap();
        samplers.set(1, &sampler(Wrap::Border)).unwrap();
        // Commands of each layout below, all of them good and small.
        let [low, high] = halves(&bytes[0]);
        let args: Vec<u32> = (0..16).flat_map(|i| [low, high, 4000 + i, i * 4, 3 + i, 1 + i % 3, i, i]).collect();
        let args = rig.words(&args);
        World { graphics: pipelines(d), compute: vec![stores(d, false), stores(d, true)], rig, bytes, args, textures, views, samplers }
    }
}

/// Raw, structured and typed views to write.
fn words(r: &mut Random, bytes: &[Buffer]) -> ViewDesc {
    let b = pick(r, bytes);
    let (stride, format) = r.pick(&[(0, Format::Unknown), (4, Format::Unknown), (64, Format::Unknown), (0, Format::R32Uint)]);
    let size = r.from(1, b.size as u32 / 64) * 64;
    let offset = r.pick(&[0, b.memory.size as u32 - size]);
    ViewDesc::Buffer { buffer: Buffer { offset: offset.into(), size: size.into(), ..b.clone() }, stride, format, write: true, counter: None }
}

fn sampled(r: &mut Random, textures: &[Texture]) -> ViewDesc {
    let t = pick(r, textures);
    let d = &t.desc;
    let mip = r.below(d.mips);
    let deep = d.dimension == Dimension::D3;
    let (format, plane) = match d.format {
        Format::D32Float => (Format::R32Float, 0),
        Format::D24UnormS8 => r.pick(&[(Format::R24UnormX8, 0), (Format::X24G8Uint, 1)]),
        format => (format, 0),
    };
    let dimension = if d.dimension == Dimension::Cube { r.pick(&[Dimension::Cube, Dimension::D2]) } else { d.dimension };
    ViewDesc::Texture { texture: t.clone(), format, dimension, mip, mips: d.mips - mip, layer: 0, layers: if deep { (d.depth >> mip).max(1) } else { d.layers }, plane, swizzle: [0, 1, 2, 3], write: false }
}

fn pick<'a, T>(r: &mut Random, list: &'a [T]) -> &'a T {
    &list[r.below(list.len() as u32) as usize]
}

/// A number that depends on where the pixel or thread is: any word.
fn somewhere(b: &mut Builder, from: [SysValue; 2]) -> opos_shader::Value {
    let [x, y] = from.map(|s| b.one(Op::System(s)));
    let (wide, odd) = (b.i32(0x0101_0101), b.i32(0x4321_1234));
    let x = b.bin(Bin::Mul, x, wide);
    let y = b.bin(Bin::Mul, y, odd);
    b.bin(Bin::Xor, x, y)
}

/// A pixel shader that writes a word anywhere in view `root[2]`, reads at the
/// address in root words 0 and 1, and samples view `root[3]` + 1.
fn pixel(outputs: u32) -> Arc<opos_shader::Shader> {
    let mut b = Builder::new(Stage::Pixel);
    let xy = [SysValue::PositionX, SysValue::PositionY];
    let [x, y] = xy.map(|s| b.one(Op::System(s)));
    let (zero, one, small) = (b.i32(0), b.i32(1), b.f32(0.13));
    let [u, v] = [x, y].map(|v| b.bin(Bin::Mul, v, small));
    let [xi, yi] = [x, y].map(|v| b.convert(opos_shader::Conv::Bits, opos_shader::Type::I32, v));
    let at = b.bin(Bin::Xor, xi, yi);
    b.op(1, Op::Atomic { op: AtomicOp::Add, on: Place::View(Bound { table: 2, index: zero, varies: false }), at, value: one, compare: None });
    let word = b.one(Op::Load { from: Place::Root(0), at: zero });
    let word = b.convert(opos_shader::Conv::Bits, opos_shader::Type::F32, word);
    let color = b.op_as(
        opos_shader::Type::F32,
        4,
        Op::Sample { view: Bound { table: 3, index: one, varies: false }, sampler: Bound { table: 4, index: zero, varies: false }, at: [u, v, word, word], lod: Lod::Auto, least: None, offset: [0; 3], compare: None },
    );
    for slot in 0..outputs {
        for component in 0..4 {
            let v = b.input(1, component, Interpolate::Smooth);
            let v = b.bin(Bin::Add, v, color[component as usize]);
            b.output(slot, component, None, v);
        }
    }
    Arc::new(b.finish().unwrap())
}

fn pipelines(d: &Device) -> Vec<Arc<dyn Pipeline>> {
    let tested = Depth { test: Some(Compare::GreaterEqual), write: true, stencil: true, ..NO_DEPTH };
    let color = |format| Target { format, blend: None, logic: None, mask: 15 };
    let base = GraphicsDesc { pixel: Some(pixel(1)), ..graphics(Format::Rgba8Unorm) };
    let descs = [
        base.clone(),
        GraphicsDesc { topology: Topology::Lines, ..base.clone() },
        GraphicsDesc { topology: Topology::Points, targets: vec![color(Format::R8Unorm)], ..base.clone() },
        GraphicsDesc { pixel: Some(pixel(2)), targets: vec![color(Format::Rgba8Unorm), color(Format::Rgba16Float)], ..base.clone() },
        GraphicsDesc { samples: 4, topology: Topology::TriangleStrip, strip_cut: true, ..base.clone() },
        GraphicsDesc { depth: tested, depth_format: Format::D24UnormS8, ..base.clone() },
        GraphicsDesc { depth: tested, depth_format: Format::D24UnormS8, samples: 8, targets: vec![], pixel: None, ..base.clone() },
        GraphicsDesc { depth: Depth { stencil: false, ..tested }, depth_format: Format::D32Float, raster: Raster { clip_depth: false, wire: true, ..base.raster }, ..base.clone() },
    ];
    descs.iter().map(|desc| d.graphics(desc).unwrap()).collect()
}

/// Writes words anywhere in view `root[2]` and, if so asked, one at the
/// address in root words 0 and 1.
fn stores(d: &Device, root: bool) -> Arc<dyn Pipeline> {
    let mut b = compute([4, 4, 1], 0);
    let (zero, at) = (b.i32(0), somewhere(&mut b, [SysValue::LocalX, SysValue::LocalY]));
    let mut places = vec![(Place::View(Bound { table: 2, index: zero, varies: false }), at)];
    if root {
        places.push((Place::Root(0), zero));
    }
    for (to, at) in places {
        b.op(0, Op::Store { to, at, values: [at; 4], count: 1 });
    }
    d.compute(&ComputeDesc { shader: b.finish().unwrap().into() }).unwrap()
}

// ------------------------------------------------------- commands ----

/// Mostly a small number, sometimes one at an edge.
fn number(r: &mut Random) -> u32 {
    match r.below(12) {
        0 => u32::MAX,
        1 => 0x8000_0000,
        2 => r.next() as u32,
        3 => 65536,
        4..7 => 0,
        _ => r.below(70),
    }
}

fn float(r: &mut Random) -> f32 {
    match r.below(10) {
        0 => f32::NAN,
        1 => f32::INFINITY,
        2 => f32::from_bits(r.next() as u32),
        3 => -1e9,
        _ => r.below(200) as f32 - 60.0,
    }
}

impl World {
    /// A range of a buffer, half of them good.
    fn buffer(&self, r: &mut Random) -> Buffer {
        let b = pick(r, &self.bytes).clone();
        if r.below(2) == 0 {
            return Buffer { offset: r.next() >> r.below(64), size: r.next() >> r.below(64), ..b };
        }
        let size = r.from(1, b.size as u32 / 64) * 64;
        Buffer { offset: r.pick(&[0, b.size - u64::from(size)]), size: size.into(), ..b }
    }

    fn address(&self, r: &mut Random) -> u64 {
        let b = pick(r, &self.bytes);
        match r.below(8) {
            0 => r.next(),
            1 => 0,
            2 => b.memory.address + b.size,
            3 => b.memory.address + b.size - 4,
            _ => b.memory.address + u64::from(r.below(b.size as u32 / 4)) * 4,
        }
    }

    fn part(&self, r: &mut Random) -> Part {
        let t = pick(r, &self.textures);
        if r.below(4) == 0 {
            return part(t, number(r), number(r), r.below(3) as u8);
        }
        part(t, r.below(t.desc.mips), r.below(t.desc.layers), if t.desc.format == Format::D24UnormS8 { r.below(2) as u8 } else { 0 })
    }

    fn attachment(&self, r: &mut Random) -> Attachment {
        let p = self.part(r);
        let format = if r.below(8) == 0 { Format::R16Uint } else { p.texture.desc.format };
        Attachment { part: Part { plane: 0, ..p }, format, layers: if r.below(4) == 0 { number(r) } else { 1 } }
    }

    /// Inside the part, or anywhere.
    fn area(&self, r: &mut Random, p: &Part) -> Area {
        if r.below(3) == 0 {
            return Area { x0: number(r), y0: number(r), z0: number(r), x1: number(r), y1: number(r), z1: number(r) };
        }
        let d = &p.texture.desc;
        let [x1, y1, z1] = [d.width, d.height, d.depth].map(|s| (s >> p.mip.min(31)).max(1));
        let block = opos_texture::blocks(d.format);
        Area { x0: r.below(x1.div_ceil(block)) * block, y0: r.below(y1.div_ceil(block)) * block, z0: r.below(z1), x1, y1, z1 }
    }

    fn rectangles(&self, r: &mut Random) -> Vec<[i32; 4]> {
        (0..r.below(4)).map(|_| [0; 4].map(|_: i32| if r.below(3) == 0 { number(r) as i32 } else { r.below(80) as i32 - 8 })).collect()
    }

    fn command(&self, r: &mut Random) -> Command {
        match r.below(32) {
            0..3 => Command::Pipeline(pick(r, &self.graphics).clone()),
            3 => Command::Pipeline(pick(r, &self.compute).clone()),
            4 => Command::Heaps { views: if r.below(4) == 0 { self.address(r) } else { self.views.address() }, samplers: self.samplers.address() },
            5 => {
                let address = self.address(r);
                Command::Root { compute: r.below(2) == 0, first: 0, count: 2, words: std::array::from_fn(|i| if i == 0 { address as u32 } else { (address >> 32) as u32 }) }
            }
            6 => Command::Root { compute: r.below(2) == 0, first: r.from(2, 4) as u8, count: 1, words: [if r.below(6) == 0 { number(r) } else { r.below(VIEWS / 2) * 2 }; 16] },
            7 => Command::Vertices { slot: if r.below(4) == 0 { number(r) } else { 0 }, address: self.address(r), size: if r.below(2) == 0 { number(r) } else { r.below(4000) }, stride: r.pick(&[0, 1, 28, 2048, 4096]) },
            8 => Command::Indices { address: self.address(r), size: if r.below(2) == 0 { number(r) } else { r.below(4000) }, wide: r.below(2) == 0 },
            9 => Command::Viewports((0..r.below(18)).map(|_| Viewport { x: float(r), y: float(r), width: float(r), height: float(r), near: float(r), far: float(r) }).collect()),
            10 => Command::Scissors((0..r.below(18)).map(|_| [0; 4].map(|_: i32| if r.below(3) == 0 { number(r) as i32 } else { r.below(80) as i32 })).collect()),
            11..14 => {
                let depth = (r.below(2) == 0).then(|| self.attachment(r));
                Command::Targets { color: (0..r.below(3)).map(|_| (r.below(8) != 0).then(|| self.attachment(r))).collect(), depth }
            }
            14 => Command::ClearColor { target: self.attachment(r), color: [float(r); 4], areas: self.rectangles(r) },
            15 => Command::ClearDepth { target: self.attachment(r), depth: (r.below(3) != 0).then(|| float(r)), stencil: (r.below(2) == 0).then_some(3), areas: self.rectangles(r) },
            16 | 17 => Command::Draw { vertices: r.below(40), instances: r.below(3), first: number(r), first_instance: number(r) },
            18 => Command::DrawIndexed { indices: r.below(40), instances: r.below(3), first: number(r), base: number(r) as i32, first_instance: number(r) },
            19 => Command::Dispatch { groups: [r.below(4), r.below(4), if r.below(8) == 0 { 65536 } else { 1 }] },
            20 => {
                let layout = r.pick(&[&[IndirectArg::Vertices { slot: 0 }, IndirectArg::Draw][..], &[IndirectArg::Root { compute: false, first: 5, count: 4 }, IndirectArg::Draw], &[IndirectArg::Draw, IndirectArg::Draw]]);
                let (most, args) = (if r.below(4) == 0 { number(r) } else { 1 + r.below(16) }, Buffer { offset: r.pick(&[0, 32, 4000]), size: r.pick(&[64, 480, 512, 4096]), ..self.args.clone() });
                Command::Indirect { layout: layout.into(), args, stride: 32, most: most.min(1 << 20), counter: None }
            }
            21 => Command::FillBuffer { to: self.buffer(r), value: number(r) },
            22 => Command::CopyBuffer { from: self.buffer(r), to: self.buffer(r) },
            23 => {
                let (from, to) = (self.part(r), self.part(r));
                let (from, to) = if r.below(2) == 0 { (from.clone(), Part { layer: 0, mip: 0, ..from }) } else { (from, to) };
                Command::CopyTexture { area: self.area(r, &from), from, to, at: [number(r) & !3, number(r) & !3, number(r)] }
            }
            24 | 25 => {
                let (p, b) = (self.part(r), self.buffer(r));
                let (area, row, slice) = (self.area(r, &p), if r.below(4) == 0 { number(r) } else { r.from(0, 8) * 64 }, if r.below(4) == 0 { number(r) } else { r.from(0, 16) * 256 });
                if r.below(2) == 0 { Command::Upload { from: b, row, slice, to: p, area } } else { Command::Download { from: p, area, to: b, row, slice } }
            }
            26 => {
                let (from, to) = (self.part(r), self.part(r));
                Command::Resolve { from, to, format: Format::Rgba8Unorm }
            }
            27 => {
                let (from, to) = (if r.below(2) == 0 { part(&self.textures[4], 0, 0, 0) } else { self.part(r) }, if r.below(2) == 0 { part(&self.textures[0], 0, r.below(3), 0) } else { self.part(r) });
                let format = r.pick(&[Format::Rgba8Unorm, Format::D24UnormS8]);
                Command::ResolveArea { area: self.area(r, &from), from, to, at: [number(r), number(r)], format, how: r.pick(&[ResolveHow::Average, ResolveHow::Min, ResolveHow::Max, ResolveHow::First]) }
            }
            28 => {
                let view = if r.below(2) == 0 {
                    let (stride, format) = r.pick(&[(0, Format::Unknown), (12, Format::Unknown), (0, Format::Rgba8Unorm), (0, Format::Rgba32Float)]);
                    ViewDesc::Buffer { buffer: self.buffer(r), stride, format, write: true, counter: None }
                } else {
                    let a = self.attachment(r);
                    let dimension = if a.part.texture.desc.dimension == Dimension::Cube { Dimension::D2 } else { a.part.texture.desc.dimension };
                    ViewDesc::Texture { texture: a.part.texture, format: a.format, dimension, mip: a.part.mip, mips: 1, layer: a.part.layer, layers: a.layers, plane: 0, swizzle: [0, 1, 2, 3], write: true }
                };
                Command::ClearStorage { view, value: if r.below(2) == 0 { ClearValue::Float([0.5; 4]) } else { ClearValue::Bits([7; 4]) }, areas: self.rectangles(r) }
            }
            29 => {
                let (kind, to) = (r.pick(&[QueryKind::Samples, QueryKind::Statistics, QueryKind::Time]), self.buffer(r));
                if r.below(2) == 0 { Command::QueryBegin { kind, to } } else { Command::QueryEnd { kind, to } }
            }
            30 => Command::Topology(r.pick(&[Topology::Triangles, Topology::TriangleStrip, Topology::TriangleFan, Topology::Lines, Topology::LineStrip, Topology::Points, Topology::Patches(32), Topology::LinesAdjacent])),
            _ => Command::Predicate { from: (r.below(2) == 0).then(|| self.buffer(r)), equal_zero: r.below(2) == 0 },
        }
    }

    /// All a draw needs, so that much of what follows is drawn.
    fn set(&self, r: &mut Random, list: &mut List) {
        list.push(Command::Pipeline(self.graphics[0].clone()));
        list.push(Command::Heaps { views: self.views.address(), samplers: self.samplers.address() });
        list.targets(&[&self.textures[0]], None);
        list.push(vertices(&self.bytes[2]));
        list.push(Command::Indices { address: address(&self.bytes[1]), size: 4096, wide: false });
        for compute in [false, true] {
            list.root(compute, 0, &halves(&self.bytes[3]));
            list.root(compute, 2, &[r.below(VIEWS / 2) * 2, r.below(VIEWS / 2) * 2, r.below(2)]);
        }
    }
}

#[test]
fn nothing_is_touched_outside_memory() {
    let mut r = Random(0xBAD);
    let lists = if cfg!(debug_assertions) { 400 } else { 4000 };
    let world = World::new(&mut r);
    // Random corners are far outside; some near ones make pictures.
    let corners: Vec<u8> = (0..4096).flat_map(|_| (r.below(4000) as f32 / 1000.0 - 2.0).to_le_bytes()).collect();
    let counted = world.rig.words(&[0; 22]);
    let mut drawn = 0;
    for turn in 0..lists {
        write(&world.bytes[2], &corners);
        let hold = r.pick(&[Hold::Everything, Hold::Nothing]);
        let mut list = world.rig.device.list_with(GRAPHICS, hold, Checks::Safe);
        list.push(Command::QueryBegin { kind: QueryKind::Statistics, to: counted.clone() });
        world.set(&mut r, &mut list);
        (0..r.from(1, 24)).for_each(|_| list.push(world.command(&mut r)));
        list.push(Command::Predicate { from: None, equal_zero: false });
        list.push(Command::QueryEnd { kind: QueryKind::Statistics, to: counted.clone() });
        let list = list.finish().unwrap_or_else(|e| panic!("list {turn}: {e:?}"));
        world.rig.queue.submit(&[&list], &[], &[]).unwrap();
        world.rig.queue.idle().unwrap();
        drawn += u32::from(read_words(&counted)[0] != 0);
    }
    assert!(world.rig.device.lost().is_none());
    assert!(drawn > lists / 3, "only {drawn} of {lists} lists drew something");
}
