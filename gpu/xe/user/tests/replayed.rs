//! Piece 11's scenes through the whole back end: the layer's commands become
//! batches, and piece 24 draws those from their bytes alone, as piece 19
//! decodes them. The pictures have to be the software GPU's:
//! `18-batches-replayed`.

mod common;

use common::Space;
use common::counts::Counts;
use common::stream::{PIPE_CONTROL, PRIMITIVE, Stream, Told, WALKER};
use opos_gpu::{Device, Hold, List};
use opos_gputypes::shader::Shader;
use opos_gputypes::*;
use opos_gpuscenes::{Case, Keep, Tolerance, cases, compare::compare, run};
use opos_winabi::gpu::QUEUE_COPY;
use opos_xe::Frames;
use opos_xe_model::decode::{self, order::Order};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

const GT_MODE: u32 = 0x7008;

/// The device's memory as piece 24 reads it.
struct Seen<'a>(&'a Space);

impl Frames for Seen<'_> {
    fn take(&self) -> Option<u64> {
        None
    }
    fn give(&self, _: u64) {}
    fn read(&self, address: u64) -> u64 {
        u64::from_le_bytes(self.0.read(address).unwrap_or_else(|| panic!("a read of {address:#x}, where nothing is")))
    }
    fn write(&self, address: u64, value: u64) {
        self.0.write(address, value.to_le_bytes()).unwrap_or_else(|| panic!("a write to {address:#x}, where nothing is"));
    }
    fn flush(&self, _: u64, _: u64) {}
    fn now(&self) -> u64 {
        0
    }
}

/// A command that works: a draw, a walker, a copy.
fn works(t: &Told) -> bool {
    matches!(t.code(), PRIMITIVE | WALKER) || t.words[0] >> 29 == 2
}

/// A draw or walker with its numbers out of the registers in it.
fn settled(mut t: Told) -> Told {
    let from = |r: u32| t.registers.get(&r).copied().unwrap_or(0);
    let places: &[(usize, u32)] = match t.code() {
        _ if t.words[0] >> 10 & 1 == 0 => &[],
        PRIMITIVE => &[(2, 0x2434), (3, 0x2430), (4, 0x2438), (5, 0x243c), (6, 0x2440)],
        WALKER => &[(7, 0x2500), (10, 0x2504), (12, 0x2508)],
        _ => &[],
    };
    let new: Vec<_> = places.iter().map(|&(at, r)| (at, from(r))).collect();
    for (at, value) in new {
        t.words[at] = value;
    }
    if matches!(t.code(), PRIMITIVE | WALKER) {
        t.words[0] &= !(1 << 10 | 1 << 8);
    }
    t
}

/// Runs a batch: what works is replayed before the engine's front reads
/// memory again.
fn engine(space: &Space, queue: u32, address: u64, crew: &dyn Crew) {
    let of = if queue == QUEUE_COPY { decode::COPY } else { decode::RENDER };
    let mut order = Order::new(of);
    let (mut state, mut open, mut worked, mut counts) = (Vec::new(), Vec::new(), false, Counts::default());
    let replay = |state: &mut Vec<_>, open: &mut Vec<_>| {
        let all: Vec<_> = state.iter().chain(open.iter()).map(|(_, p): &(bool, opos_xe_model::Packet)| p.clone()).collect();
        opos_xe_eu::replay(&all, &Seen(space), crew).unwrap_or_else(|e| panic!("the replay: {e:?}"));
        state.extend(open.drain(..).filter(|(kept, _)| *kept));
    };
    Stream::new(space).run(queue, address, &mut |front, told| {
        let packet = decode::command(of, told.address, &told.words).unwrap_or_else(|b| panic!("a command the manual does not know: {b:?}"));
        if let Err(b) = order.next(&packet) {
            panic!("an order the manual does not allow: {b:?}");
        }
        if told.is_mi() {
            if worked && matches!(told.words[0] >> 23, 0x29 | 0x2e | 0x0a) {
                replay(&mut state, &mut open);
                worked = false;
            }
            // How binding tables lie is state like any other.
            if told.words.starts_with(&[0x1100_0001, GT_MODE]) {
                open.push((true, packet));
            }
            return;
        }
        if !told.runs {
            return;
        }
        worked |= works(&told);
        let kept = !works(&told) && told.code() != PIPE_CONTROL;
        let told = settled(told);
        counts.see(front, &told);
        let packet = decode::command(of, told.address, &told.words).expect("it was one before");
        open.push((kept, packet));
    });
}

fn device() -> Device {
    let crew: Arc<dyn Crew> = opos_crew::start(2);
    common::device(Box::new(move |space, queue, address, _| engine(space, queue, address, &*crew)))
}

/// What is wrong with a scene.
fn look(software: &Device, case: &Case) -> Option<String> {
    let want = run(software, case).unwrap();
    let said = match std::panic::catch_unwind(|| run(&device(), case)) {
        Ok(Ok(got)) => compare(case, &got, &want).err(),
        // What the device says that it has not.
        Ok(Err(Error::Unsupported)) if case.name == "wide" && !device().info().doubles => None,
        Ok(Err(e)) => Some(format!("{e:?}")),
        Err(p) => Some(p.downcast::<String>().map_or("it stopped".into(), |s| *s)),
    };
    said.map(|s| format!("{}: {s}", case.name))
}

#[test]
#[ignore = "waits: 4, 10, 11, 16, 17, 19, 24"]
fn every_scene_from_its_bytes() {
    let cases: Vec<Case> = cases();
    let software = Device::open(opos_gpu::adapters().pop().unwrap().id).unwrap();
    let (next, wrong) = (AtomicUsize::new(0), Mutex::new(Vec::new()));
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                while let Some(case) = cases.get(next.fetch_add(1, Ordering::Relaxed)) {
                    wrong.lock().unwrap().extend(look(&software, case));
                }
            });
        }
    });
    let wrong = wrong.into_inner().unwrap();
    assert!(wrong.is_empty(), "{} scenes:\n{}", wrong.len(), wrong.join("\n"));
}

/// Each pixel keeps its two coordinates in memory of its own, in a place that
/// its column picks, and shows what it finds there.
const KEEPS: &str = "shader pixel scratch 1024 out 0 xyzw flat 0 {
    v0 f32 = system position_x v1 f32 = system position_y v2 i32 = convert float_to_int v0 v3 i32 = const 4 v4 i32 = shl v2 v3
    store scratch v4 2 v0 v1 v1 v1
    v5 f32 f32 = load scratch v4 v7 f32 = const 0.015625 v8 f32 = mul v5 v7 v9 f32 = mul v6 v7
    output 0 x v8 output 0 y v9 output 0 z v7 output 0 w v7
}";

/// Sets a pipeline that draws strips, and the picture.
fn strips(device: &Device, list: &mut List, target: &Texture, vertex: Shader, pixel: &str, elements: Vec<Element>) -> Result<(), Error> {
    list.push(Command::Pipeline(strip(device, target, vertex, pixel, elements)?));
    list.targets(&[target], None);
    Ok(())
}

fn strip(device: &Device, target: &Texture, vertex: Shader, pixel: &str, elements: Vec<Element>) -> Result<Arc<dyn Pipeline>, Error> {
    let keep = StencilFace { fail: StencilOp::Keep, depth_fail: StencilOp::Keep, pass: StencilOp::Keep, test: Compare::Always };
    device.graphics(&GraphicsDesc {
        vertex: Arc::new(vertex),
        middle: None,
        pixel: Some(Arc::new(opos_shader::read(pixel)?)),
        elements,
        topology: Topology::TriangleStrip,
        strip_cut: false,
        raster: Raster { wire: false, cull: Cull::None, front_ccw: false, bias: 0, bias_clamp: 0.0, bias_slope: 0.0, clip_depth: true },
        depth: Depth { test: None, write: false, stencil: false, read_mask: 255, write_mask: 255, front: keep, back: keep },
        depth_format: Format::Unknown,
        targets: vec![Target { format: target.desc.format, blend: None, logic: None, mask: 15 }],
        alpha_to_coverage: false,
        samples: 1,
        sample_mask: !0,
    })
}

fn keeps(device: &Device, list: &mut List, target: &Texture) -> Result<Keep, Error> {
    strips(device, list, target, opos_scene_shaders::shader("v_screen").unwrap(), KEEPS, Vec::new())?;
    list.push(Command::Draw { vertices: 4, instances: 1, first: 0, first_instance: 0 });
    Ok(Vec::new())
}

/// Two draws whose vertices are named in memory: of four corners, and of no
/// bytes at all.
fn told_vertices(device: &Device, list: &mut List, target: &Texture) -> Result<Keep, Error> {
    let vertex = opos_shader::read("shader vertex in 0 xy flat out 0 xyzw flat position 0 {
        v0 f32 = input 0 x v1 f32 = input 0 y v2 f32 = const 0.0 v3 f32 = const 1.0
        output 0 x v0 output 0 y v1 output 0 z v2 output 0 w v3
    }")?;
    let pixel = "shader pixel out 0 xyzw flat 0 { v0 f32 = const 1.0 output 0 x v0 output 0 y v0 output 0 z v0 output 0 w v0 }";
    strips(device, list, target, vertex, pixel, vec![Element { slot: 0, format: Format::Rg32Float, offset: 0, instances: 0, input: 0 }])?;
    let corners = device.buffer(32)?;
    let args = device.buffer(64)?;
    let put = |b: &Buffer, words: &[u32]| {
        // SAFETY: as long as the buffer, which is mapped and not used yet.
        unsafe { std::ptr::copy_nonoverlapping(words.as_ptr(), b.memory.cpu.add(b.offset as usize).cast(), words.len()) };
    };
    put(&corners, &[-0.5f32, -0.5, -0.5, 0.5, 0.5, -0.5, 0.5, 0.5].map(f32::to_bits));
    let at = corners.memory.address + corners.offset;
    let one = |size: u32| [at as u32, (at >> 32) as u32, size, 8, 4, 1, 0, 0];
    put(&args, &[one(32), one(0)].concat());
    list.push(Command::Indirect { layout: Arc::from([IndirectArg::Vertices { slot: 0 }, IndirectArg::Draw]), args, stride: 32, most: 2, counter: None });
    Ok(vec![Box::new(corners)])
}

/// The memory of a pixel shader's threads: no scene asks for it.
#[test]
fn pixels_with_memory_of_their_own() {
    let software = Device::open(opos_gpu::adapters().pop().unwrap().id).unwrap();
    let case = Case { name: "memory", size: [64, 48], format: Format::Rgba8Unorm, tolerance: Tolerance { channel: 1, pixels: 0, why: "" }, draw: keeps };
    assert_eq!(look(&software, &case), None);
    // And it is what the shader says.
    let picture = run(&software, &case).unwrap();
    assert_eq!(picture[4 * (64 * 20 + 40)..][..2], [161, 82]);
}

#[test]
fn vertices_named_in_memory() {
    let software = Device::open(opos_gpu::adapters().pop().unwrap().id).unwrap();
    let case = Case { name: "vertices", size: [32, 32], format: Format::Rgba8Unorm, tolerance: Tolerance { channel: 1, pixels: 0, why: "" }, draw: told_vertices };
    assert_eq!(look(&software, &case), None);
}

/// A quarter of the picture for each draw of a strip's four corners: as the
/// pipeline has them; as triangles, which are half of it; that from numbers
/// in memory; and by the same pipeline set again.
fn told_topologies(device: &Device, list: &mut List, target: &Texture) -> Result<Keep, Error> {
    let pixel = "shader pixel out 0 xyzw flat 0 { v0 f32 = const 1.0 output 0 x v0 output 0 y v0 output 0 z v0 output 0 w v0 }";
    let pipeline = strip(device, target, opos_scene_shaders::shader("v_screen").unwrap(), pixel, Vec::new())?;
    let args = device.buffer(16)?;
    // SAFETY: as long as the buffer, which is mapped and not used yet.
    unsafe { args.memory.cpu.add(args.offset as usize).cast::<[u32; 4]>().write([4, 1, 0, 0]) };
    let draw = Command::Draw { vertices: 4, instances: 1, first: 0, first_instance: 0 };
    let told = Command::Indirect { layout: Arc::from([IndirectArg::Draw]), args: args.clone(), stride: 16, most: 1, counter: None };
    list.push(Command::Pipeline(pipeline.clone()));
    list.targets(&[target], None);
    let half = target.desc.width as f32 / 2.0;
    let commands = [vec![draw.clone()], vec![Command::Topology(Topology::Triangles), draw.clone()], vec![told], vec![Command::Pipeline(pipeline), draw]];
    for (i, commands) in commands.into_iter().enumerate() {
        list.push(Command::Viewports(vec![Viewport { x: half * (i % 2) as f32, y: half * (i / 2) as f32, width: half, height: half, near: 0.0, far: 1.0 }]));
        commands.into_iter().for_each(|c| list.push(c));
    }
    Ok(vec![Box::new(args)])
}

#[test]
fn topologies_as_a_command() {
    const SIDE: u32 = 32;
    let software = Device::open(opos_gpu::adapters().pop().unwrap().id).unwrap();
    let case = Case { name: "topologies", size: [SIDE; 2], format: Format::Rgba8Unorm, tolerance: Tolerance { channel: 0, pixels: 0, why: "" }, draw: told_topologies };
    assert_eq!(look(&software, &case), None);
    // And it is what the commands say.
    let picture = run(&software, &case).unwrap();
    let drawn = |i: u32| {
        let in_it = |p: &u32| p % SIDE / 16 == i % 2 && p / SIDE / 16 == i / 2;
        (0..SIDE * SIDE).filter(in_it).filter(|p| picture[*p as usize * 4] == 255).count()
    };
    let [whole, half, told, again] = [0, 1, 2, 3].map(drawn);
    assert_eq!((whole, again, told), (256, 256, half));
    assert!((100..156).contains(&half), "{half} pixels");
}

/// The copy queue: through a texture in tiles and one in rows, a part of each,
/// and back, with bytes that begin anywhere.
#[test]
#[ignore = "waits: 4, 10, 11, 16, 17, 19, 24"]
fn copies_on_a_queue_of_their_own() {
    const SIDE: u32 = 50;
    let device = device();
    let picture = |usage, format| {
        let d = TextureDesc { dimension: Dimension::D2, format, width: SIDE, height: SIDE, depth: 1, layers: 2, mips: 2, samples: 1, usage };
        device.texture(&d).unwrap()
    };
    for (format, bytes) in [(Format::R8Unorm, 1), (Format::Rg8Unorm, 2), (Format::Rgba8Unorm, 4), (Format::Rgba16Float, 8), (Format::Rgba32Float, 16)] {
        let (a, b) = (picture(usage::SAMPLED, format), picture(usage::SAMPLED | usage::TARGET, format));
        let row = 64 * bytes;
        let size = u64::from(row * SIDE);
        let (from, to) = (device.buffer(size).unwrap(), device.buffer(size + 3).unwrap());
        // SAFETY: both are mapped, and nothing uses them yet.
        let [given, got] = [&from, &to].map(|b| unsafe { std::slice::from_raw_parts_mut(b.memory.cpu.add(b.offset as usize), b.size as usize) });
        (0..).zip(given.iter_mut()).for_each(|(i, b): (u32, _)| *b = (i.wrapping_mul(0x9e37_79b1) >> 24) as u8);
        let part = |t: &Texture, layer| Part { texture: t.clone(), mip: 0, layer, plane: 0 };
        let area = |x0, y0, x1, y1| Area { x0, y0, z0: 0, x1, y1, z1: 1 };
        let back = Buffer { memory: to.memory.clone(), offset: to.offset + u64::from(3 & !(bytes - 1)), size };
        let mut list = device.list(QUEUE_COPY, Hold::Everything);
        for command in [
            Command::FillBuffer { to: Buffer { size: size & !3, ..to.clone() }, value: 0x0101_0101 },
            Command::Upload { from: from.clone(), row, slice: 0, to: part(&a, 1), area: area(0, 0, SIDE, SIDE) },
            Command::Barrier { buffer: None, texture: Some(a.clone()), before: Use::CopyTo, after: Use::CopyFrom },
            Command::CopyTexture { from: part(&a, 1), area: area(3, 5, 45, 49), to: part(&b, 0), at: [7, 1, 0] },
            Command::Barrier { buffer: None, texture: Some(b.clone()), before: Use::CopyTo, after: Use::CopyFrom },
            Command::Download { from: part(&b, 0), area: area(7, 1, 49, 45), to: Buffer { size: size - 3, ..back.clone() }, row, slice: 0 },
        ] {
            list.push(command);
        }
        let list = list.finish().unwrap();
        let queue = device.queue(QUEUE_COPY).unwrap();
        queue.submit(&[&list], &[], &[]).unwrap();
        queue.idle().unwrap();
        let skip = (back.offset - to.offset) as usize;
        let (row, bytes) = (row as usize, bytes as usize);
        for y in 0..44 {
            let (want, is) = (&given[(y + 5) * row + 3 * bytes..][..42 * bytes], &got[skip + y * row..][..42 * bytes]);
            assert!(want == is, "{format:?}, row {y}");
            assert!(y == 43 || got[skip + y * row + 42 * bytes..skip + (y + 1) * row].iter().all(|b| *b == 1), "{format:?}: beside row {y}");
        }
    }
}
