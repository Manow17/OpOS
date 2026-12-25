//! What the tests share: a device over the software GPU, small shaders,
//! memory as bytes, and a source of random numbers.
#![allow(dead_code)] // each test program uses a part

use opos_gpu::{Device, Fence, Hold, List, Queue};
use opos_gputypes::*;
use opos_shader::{Bin, Builder, Conv, Interpolate, Op, Shader, Stage, Sys, SysValue, Type, Un, Value};
use opos_winabi::gpu::{QUEUE_GRAPHICS, QUEUE_COPY};
use std::sync::Arc;

pub struct Rig {
    pub device: Device,
    pub queue: Queue,
}

impl Rig {
    pub fn new() -> Rig {
        let device = device();
        Rig { queue: device.queue(QUEUE_GRAPHICS).unwrap(), device }
    }

    /// Records a list, runs it and waits.
    pub fn run(&self, record: impl FnOnce(&mut List)) {
        let mut list = self.device.list(QUEUE_GRAPHICS, Hold::Everything);
        record(&mut list);
        self.queue.submit(&[&list.finish().unwrap()], &[], &[]).unwrap();
        self.queue.idle().unwrap();
    }

    /// The same, one command.
    pub fn one(&self, command: Command) {
        self.run(|list| list.push(command));
    }

    pub fn buffer(&self, bytes: &[u8]) -> Buffer {
        let buffer = self.device.buffer(bytes.len().max(4) as u64).unwrap();
        write(&buffer, bytes);
        buffer
    }

    pub fn words(&self, words: &[u32]) -> Buffer {
        self.buffer(&words.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<_>>())
    }

    pub fn floats(&self, floats: &[f32]) -> Buffer {
        self.words(&floats.iter().map(|f| f.to_bits()).collect::<Vec<_>>())
    }

    pub fn texture(&self, desc: TextureDesc) -> Texture {
        self.device.texture(&desc).unwrap()
    }

    pub fn fence(&self) -> Fence {
        self.device.fence(0).unwrap()
    }
}

pub fn device() -> Device {
    let adapter = opos_gpu::adapters().pop().unwrap();
    Device::open(adapter.id).unwrap()
}

pub const COPY: u32 = QUEUE_COPY;
pub const GRAPHICS: u32 = QUEUE_GRAPHICS;

/// A flat texture of one mip and layer.
pub fn flat(format: Format, width: u32, height: u32, usage: u32) -> TextureDesc {
    TextureDesc { dimension: Dimension::D2, format, width, height, depth: 1, layers: 1, mips: 1, samples: 1, usage }
}

/// The bytes of a memory; nothing may be using it.
pub fn bytes(memory: &Memory) -> &[u8] {
    // SAFETY: mapped for as long as the memory lives; the tests read it only
    // once its queues are idle.
    unsafe { std::slice::from_raw_parts(memory.cpu, memory.size as usize) }
}

#[allow(clippy::mut_from_ref)]
pub fn bytes_mut(memory: &Memory) -> &mut [u8] {
    // SAFETY: as above, and no other reference is held meanwhile.
    unsafe { std::slice::from_raw_parts_mut(memory.cpu, memory.size as usize) }
}

pub fn write(b: &Buffer, data: &[u8]) {
    bytes_mut(&b.memory)[b.offset as usize..][..data.len()].copy_from_slice(data);
}

pub fn read(b: &Buffer) -> Vec<u8> {
    bytes(&b.memory)[b.offset as usize..][..b.size as usize].to_vec()
}

pub fn read_words(b: &Buffer) -> Vec<u32> {
    read(b).chunks_exact(4).map(|w| u32::from_le_bytes(w.try_into().unwrap())).collect()
}

pub fn read_longs(b: &Buffer) -> Vec<u64> {
    read(b).chunks_exact(8).map(|w| u64::from_le_bytes(w.try_into().unwrap())).collect()
}

/// A texel of a flat texture without samples.
pub fn texel(t: &Texture, x: u32, y: u32) -> &[u8] {
    let step = opos_texture::bytes(t.desc.format);
    let at = t.offset + t.layout.mips[0].offset + u64::from(y * t.layout.mips[0].row + x * step);
    &bytes(&t.memory)[at as usize..][..step as usize]
}

pub fn address(b: &Buffer) -> u64 {
    b.memory.address + b.offset
}

/// Two root words that hold an address.
pub fn halves(b: &Buffer) -> [u32; 2] {
    [address(b) as u32, (address(b) >> 32) as u32]
}

pub fn attach(t: &Texture) -> Attachment {
    Attachment { part: part(t, 0, 0, 0), format: t.desc.format, layers: 1 }
}

pub fn part(t: &Texture, mip: u32, layer: u32, plane: u8) -> Part {
    Part { texture: t.clone(), mip, layer, plane }
}

pub fn every_format() -> impl Iterator<Item = Format> {
    (1..=115).map(opos_texture::from_number).filter(|&f| f != Format::Unknown)
}

/// xorshift64*: the same numbers every time.
pub struct Random(pub u64);

impl Random {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Below `n`.
    pub fn below(&mut self, n: u32) -> u32 {
        ((self.next() >> 32) * u64::from(n) >> 32) as u32
    }

    /// `from..=to`.
    pub fn from(&mut self, from: u32, to: u32) -> u32 {
        from + self.below(to - from + 1)
    }

    pub fn pick<T: Copy>(&mut self, list: &[T]) -> T {
        list[self.below(list.len() as u32) as usize]
    }

    pub fn fill(&mut self, bytes: &mut [u8]) {
        bytes.fill_with(|| self.next() as u8);
    }
}

// ------------------------------------------------------------ shaders ----

/// Slot 0 is a position (x, y, depth), slot 1 a colour; the instance moves it
/// right by 0.5 of the screen for each.
pub fn vertex() -> Arc<Shader> {
    let mut b = Builder::new(Stage::Vertex);
    let instance = b.one(Op::System(SysValue::InstanceId));
    let instance = b.convert(Conv::UintToFloat, Type::F32, instance);
    let half = b.f32(0.5);
    let right = b.bin(Bin::Mul, instance, half);
    let one = b.f32(1.0);
    for component in 0..3 {
        let mut v = b.input(0, component, Interpolate::Smooth);
        if component == 0 {
            v = b.bin(Bin::Add, v, right);
        }
        b.output(0, component, Some(Sys::Position), v);
    }
    b.output(0, 3, Some(Sys::Position), one);
    for component in 0..4 {
        let v = b.input(1, component, Interpolate::Smooth);
        b.output(1, component, None, v);
    }
    Arc::new(b.finish().unwrap())
}

/// The colour, plus the root words 0 to 3.
pub fn pixel() -> Arc<Shader> {
    let mut b = Builder::new(Stage::Pixel);
    for component in 0..4 {
        let v = b.input(1, component, Interpolate::Flat);
        let add = b.one(Op::RootWord(component));
        let add = b.convert(Conv::Bits, Type::F32, add);
        let v = b.bin(Bin::Add, v, add);
        b.output(0, component, None, v);
    }
    Arc::new(b.finish().unwrap())
}

pub const KEEP: StencilFace = StencilFace { fail: StencilOp::Keep, depth_fail: StencilOp::Keep, pass: StencilOp::Keep, test: Compare::Always };
pub const NO_DEPTH: Depth = Depth { test: None, write: false, stencil: false, read_mask: 0xFF, write_mask: 0xFF, front: KEEP, back: KEEP };

/// Positions of 12 bytes and colours of 16 in slot 0, lists of triangles, one
/// target.
pub fn graphics(format: Format) -> GraphicsDesc {
    let element = |format, offset, input| Element { slot: 0, format, offset, instances: 0, input };
    GraphicsDesc {
        vertex: vertex(),
        middle: None,
        pixel: Some(pixel()),
        elements: vec![element(Format::Rgb32Float, 0, 0), element(Format::Rgba32Float, 12, 1)],
        topology: Topology::Triangles,
        strip_cut: false,
        raster: Raster { wire: false, cull: Cull::None, front_ccw: false, bias: 0, bias_clamp: 0.0, bias_slope: 0.0, clip_depth: true },
        depth: NO_DEPTH,
        depth_format: Format::Unknown,
        targets: vec![Target { format, blend: None, logic: None, mask: 15 }],
        alpha_to_coverage: false,
        samples: 1,
        sample_mask: !0,
    }
}

pub const STRIDE: u32 = 28;

/// A rectangle of pixels as two triangles of `graphics`' vertices.
pub fn rectangle(size: [u32; 2], [x0, y0, x1, y1]: [u32; 4], depth: f32, color: [f32; 4]) -> Vec<f32> {
    let x = |x: u32| x as f32 / size[0] as f32 * 2.0 - 1.0;
    let y = |y: u32| 1.0 - y as f32 / size[1] as f32 * 2.0;
    let corner = |a: u32, b: u32| [&[x(a), y(b), depth][..], &color].concat();
    [(x0, y0), (x1, y0), (x0, y1), (x0, y1), (x1, y0), (x1, y1)].into_iter().flat_map(|(a, b)| corner(a, b)).collect()
}

pub fn vertices(b: &Buffer) -> Command {
    Command::Vertices { slot: 0, address: address(b), size: b.size as u32, stride: STRIDE }
}

/// A new compute shader's builder with this group.
pub fn compute(group: [u32; 3], shared: u32) -> Builder {
    let mut b = Builder::new(Stage::Compute);
    b.group(group, shared);
    b
}

/// The thread's number in its group.
pub fn thread(b: &mut Builder, group: [u32; 3]) -> Value {
    let [x, y, z] = [SysValue::LocalX, SysValue::LocalY, SysValue::LocalZ].map(|s| b.one(Op::System(s)));
    let (wide, high) = (b.i32(group[0] as i32), b.i32(group[1] as i32));
    let zy = b.bin(Bin::Mul, z, high);
    let zy = b.bin(Bin::Add, zy, y);
    let zyx = b.bin(Bin::Mul, zy, wide);
    b.bin(Bin::Add, zyx, x)
}

pub fn not(b: &mut Builder, v: Value) -> Value {
    b.un(Un::Not, v)
}
