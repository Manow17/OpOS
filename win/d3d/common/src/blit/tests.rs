//! Each blit on the software GPU, against a reference as plain as can be, and
//! against what WARP was seen to do. Every list passes `Checks::Full`.

use super::*;
use crate::tests::{Random, Spy, device};
use crate::{format, shape};
use opos_gpu::Hold;
use opos_gputypes::shader::{Bound, Conv, Op, Stage, SysValue, Tri, Type};
use opos_shader::Builder;
use opos_winabi::gpu::QUEUE_GRAPHICS;
use std::format as text;

mod clears;
mod copies;
mod drawn;

/// A GPU, a blitter and the lists they need.
struct Bench {
    gpu: Arc<Gpu>,
    blit: Blit,
    runs: u64,
}

impl Bench {
    fn new() -> Bench {
        let gpu = Gpu::over(device()).unwrap();
        Bench { blit: Blit::new(&gpu), gpu, runs: 0 }
    }

    fn texture(&self, dimension: Dimension, format: Format, size: [u32; 3], mips: u32, samples: u32, usage: u32) -> Texture {
        let [width, height, last] = size;
        let (depth, layers) = if dimension == Dimension::D3 { (last, 1) } else { (1, last) };
        let desc = TextureDesc { dimension, format, width, height, depth, layers, mips, samples, usage: usage | usage::SAMPLED };
        self.gpu.device.texture(&desc).unwrap_or_else(|e| panic!("{desc:?}: {e:?}"))
    }

    /// Records, checks, runs and waits. The list holds nothing: what it needs
    /// is kept by the blitter, or by who calls.
    fn run<T>(&mut self, record: impl FnOnce(&mut Blit, &mut List, &mut Tracker) -> T) -> T {
        let mut list = self.gpu.device.list(QUEUE_GRAPHICS, Hold::Nothing);
        let mut tracker = Tracker::default();
        let result = record(&mut self.blit, &mut list, &mut tracker);
        let list = list.finish().unwrap();
        // What nobody kept is somebody else's by now. (A tracker keeps what it saw.)
        drop(tracker);
        let others: Vec<Buffer> = (0..4).map(|_| self.somebody()).collect();
        self.gpu.direct.submit(&[&list], &[], &[]).unwrap();
        self.gpu.direct.idle().unwrap();
        assert!(others.iter().flat_map(bytes).all(|b| b == 0xA5), "a blit wrote into memory it no longer has");
        self.runs += 1;
        self.blit.close(self.runs);
        self.blit.reached(self.runs);
        result
    }

    /// The first free bytes of the pool, with something else in them.
    fn somebody(&self) -> Buffer {
        let buffer = self.gpu.pool.buffer(65536).unwrap();
        // SAFETY: new memory of that size.
        unsafe { buffer.memory.cpu.add(buffer.offset as usize).write_bytes(0xA5, 65536) };
        buffer
    }

    fn size(p: &Part) -> [u32; 3] {
        let size = extent(&p.texture, p.mip);
        [size[0], size[1], if p.texture.desc.dimension == Dimension::D3 { size[2] } else { 1 }]
    }

    /// Bytes of a row, of a slice, of all of a part, with nothing between rows.
    fn rows(p: &Part) -> [u32; 3] {
        let s = shape(p.texture.desc.format as u32).unwrap();
        let bytes = if p.plane == 1 { 1 } else if s.planes == 2 { 4 } else { s.bytes };
        let [width, height, depth] = Bench::size(p);
        let row = width.div_ceil(s.block) * bytes;
        let slice = row * height.div_ceil(s.block);
        [row, slice, slice * depth]
    }

    fn write(&mut self, to: &Part, bytes: &[u8]) {
        let [row, slice, all] = Bench::rows(to);
        assert_eq!(bytes.len(), all as usize);
        let from = self.gpu.device.buffer(all.into()).unwrap();
        unsafe { from.memory.cpu.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len()) };
        let [x1, y1, z1] = Bench::size(to);
        self.run(|_, list, tracker| {
            tracker.texture(list, &to.texture, [to.mip, 1], layers(to), Use::CopyTo);
            list.push(Command::Upload { from: from.clone(), row, slice, to: to.clone(), area: Area { x0: 0, y0: 0, z0: 0, x1, y1, z1 } });
        });
    }

    fn read(&mut self, from: &Part) -> Vec<u8> {
        let [row, slice, all] = Bench::rows(from);
        let to = self.gpu.device.buffer(all.into()).unwrap();
        let [x1, y1, z1] = Bench::size(from);
        let into = to.clone();
        self.run(|_, list, tracker| {
            tracker.texture(list, &from.texture, [from.mip, 1], layers(from), Use::CopyFrom);
            list.push(Command::Download { from: from.clone(), area: Area { x0: 0, y0: 0, z0: 0, x1, y1, z1 }, to: into, row, slice });
        });
        bytes(&to)
    }

    fn write_floats(&mut self, to: &Part, texels: &[[f32; 4]]) {
        let bytes: Vec<u8> = texels.iter().flat_map(|t| encode(to.texture.desc.format, *t)).collect();
        self.write(to, &bytes);
    }

    fn read_floats(&mut self, from: &Part) -> Vec<[f32; 4]> {
        let format = from.texture.desc.format;
        let bytes = shape(format as u32).unwrap().bytes as usize;
        self.read(from).chunks(bytes).map(|t| decode(format, t)).collect()
    }
}

fn bytes(b: &Buffer) -> Vec<u8> {
    unsafe { core::slice::from_raw_parts(b.memory.cpu.add(b.offset as usize), b.size as usize) }.to_vec()
}

fn part(texture: &Texture, mip: u32, layer: u32, plane: u8) -> Part {
    Part { texture: texture.clone(), mip, layer, plane }
}

fn seen(part: &Part, area: [u32; 4], format: Format) -> Seen {
    Seen { part: part.clone(), area, format, swizzle: SAME, table: None }
}

fn into(part: &Part, area: [u32; 4], format: Format) -> Drawn {
    Drawn { part: part.clone(), area, format }
}

fn curve(v: f32) -> f32 {
    if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

fn uncurve(v: f32) -> f32 {
    if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

/// The few formats whose numbers the references need.
fn decode(format: Format, t: &[u8]) -> [f32; 4] {
    use Format::*;
    let unorm = |i: usize| f32::from(t[i]) / 255.0;
    let word = |i: usize| f32::from_le_bytes(t[i * 4..i * 4 + 4].try_into().unwrap());
    match format {
        Rgba32Float => [word(0), word(1), word(2), word(3)],
        R32Float | D32Float => [word(0), 0.0, 0.0, 1.0],
        Rgba8Unorm => [unorm(0), unorm(1), unorm(2), unorm(3)],
        Rgba8Srgb => [uncurve(unorm(0)), uncurve(unorm(1)), uncurve(unorm(2)), unorm(3)],
        Bgra8Unorm => [unorm(2), unorm(1), unorm(0), unorm(3)],
        Bgrx8Unorm => [unorm(2), unorm(1), unorm(0), 1.0],
        R8Unorm => [unorm(0), 0.0, 0.0, 1.0],
        B5g6r5Unorm => {
            let v = u16::from_le_bytes([t[0], t[1]]);
            [f32::from(v >> 11) / 31.0, f32::from(v >> 5 & 63) / 63.0, f32::from(v & 31) / 31.0, 1.0]
        }
        _ => panic!("no reference for {format:?}"),
    }
}

fn encode(format: Format, v: [f32; 4]) -> Vec<u8> {
    use Format::*;
    let unorm = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    match format {
        Rgba32Float => v.iter().flat_map(|v| v.to_le_bytes()).collect(),
        R32Float | D32Float => v[0].to_le_bytes().to_vec(),
        Rgba8Unorm => v.map(unorm).to_vec(),
        Rgba8Srgb => [unorm(curve(v[0])), unorm(curve(v[1])), unorm(curve(v[2])), unorm(v[3])].to_vec(),
        Bgra8Unorm | Bgrx8Unorm => [v[2], v[1], v[0], v[3]].map(unorm).to_vec(),
        R8Unorm => [unorm(v[0])].to_vec(),
        B5g6r5Unorm => {
            let part = |v: f32, most: f32| (v.clamp(0.0, 1.0) * most + 0.5) as u16;
            (part(v[0], 31.0) << 11 | part(v[1], 63.0) << 5 | part(v[2], 31.0)).to_le_bytes().to_vec()
        }
        _ => panic!("no reference for {format:?}"),
    }
}

/// How far apart two numbers may be in a format, rounding aside.
fn step(format: Format) -> f32 {
    match format {
        Format::Rgba32Float | Format::R32Float | Format::D32Float => 1.0 / 65536.0,
        Format::B5g6r5Unorm => 1.02 / 31.0,
        // The steps of a curve are up to four times as large at its bright end.
        Format::Rgba8Srgb => 1.02 / 100.0,
        _ => 1.02 / 255.0,
    }
}

fn close(a: [f32; 4], b: [f32; 4], by: f32, what: &str) {
    assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() <= by), "{what}: {a:?}, not {b:?}");
}

fn shares(r: &mut Random, count: u32) -> Vec<[f32; 4]> {
    (0..count).map(|_| core::array::from_fn(|_| r.below(4096) as f32 / 4095.0)).collect()
}
