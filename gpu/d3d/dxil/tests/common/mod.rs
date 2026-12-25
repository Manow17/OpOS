//! What Windows did with our shaders (`windows.bin`), and the same world of
//! buffers and textures over the software GPU.
//!
//! `windows/run.cpp` made the file on WARP, from `tests/shaders`; its head
//! says how. Both sides follow the same rules for what a resource holds.
#![allow(dead_code)] // each test program uses a part

pub mod lanes;

use opos_dxil::Program;
use opos_gpu::{Device, Hold, List, Queue, SamplerHeap, ViewHeap};
use opos_gputypes::front::{Binding, Class, Front, Places, Where, slot};
use opos_gputypes::shader::{Op, Shader, Stage};
use opos_gputypes::*;
use std::collections::BTreeMap;
use std::sync::Arc;

// ------------------------------------------------------------ the file ----

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Compute,
    Draw,
    /// Translated, but Windows did not run it.
    Only,
}

pub struct Entry {
    pub name: String,
    pub variant: String,
    pub kind: Kind,
    pub result: u32,
    /// The error that is allowed; 0: none.
    pub about: f32,
    /// Groups, or vertices, instances and samples.
    pub counts: [u32; 3],
    pub shaders: Vec<Vec<u8>>,
    pub outputs: Vec<(u8, Vec<u8>)>,
}

struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, n: usize) -> &'a [u8] {
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        a
    }
    fn byte(&mut self) -> u8 {
        self.take(1)[0]
    }
    fn word(&mut self) -> u32 {
        u32::from_le_bytes(self.take(4).try_into().unwrap())
    }
    fn text(&mut self) -> String {
        let n = u16::from_le_bytes(self.take(2).try_into().unwrap());
        String::from_utf8(self.take(n.into()).to_vec()).unwrap()
    }
}

pub fn entries() -> Vec<Entry> {
    let mut b = Bytes(include_bytes!("../windows.bin"));
    assert_eq!(b.take(4), b"OPDX");
    let mut first: BTreeMap<(String, u8), Vec<u8>> = BTreeMap::new();
    let count = b.word();
    let list = (0..count).map(|_| {
        let (name, variant) = (b.text(), b.text());
        let kind = [Kind::Compute, Kind::Draw, Kind::Only][b.byte() as usize];
        let (result, about) = (b.word(), f32::from_bits(b.word()));
        let counts = [b.word(), b.word(), b.word()];
        let shaders = (0..b.byte())
            .map(|_| {
                let n = b.word();
                b.take(n as usize).to_vec()
            })
            .collect();
        let outputs = (0..b.byte())
            .map(|_| {
                let (which, n) = (b.byte(), b.word());
                let key = (name.clone(), which);
                // The same as the first variant's.
                let data = if n == !0 { first[&key].clone() } else { b.take(n as usize).to_vec() };
                first.entry(key).or_insert_with(|| data.clone());
                (which, data)
            })
            .collect();
        Entry { name, variant, kind, result, about, counts, shaders, outputs }
    });
    let list = list.collect();
    assert!(b.0.is_empty());
    list
}

/// Does it to every item, on eight threads.
pub fn on_threads<T: Sync, R: Send>(items: &[T], each: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut out: Vec<(usize, R)> = std::thread::scope(|s| {
        let threads: Vec<_> = (0..8)
            .map(|_| {
                s.spawn(|| {
                    let mut out = Vec::new();
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(item) = items.get(i) else { return out };
                        out.push((i, each(item)));
                    }
                })
            })
            .collect();
        threads.into_iter().flat_map(|t| t.join().unwrap()).collect()
    });
    out.sort_by_key(|r| r.0);
    out.into_iter().map(|r| r.1).collect()
}

// ------------------------------------------------------------ numbers ----

fn mix(mut x: u64) -> u64 {
    x = (x ^ x >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ x >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ x >> 31
}

/// Word `k` of resource `r`.
pub fn word(r: u32, k: u32) -> u32 {
    mix((u64::from(r) << 32 | u64::from(k)).wrapping_add(0x9e37_79b9_7f4a_7c15)) as u32
}

fn nice(w: u32) -> u32 {
    ((w as i32 >> 8) as f32 / 65536.0).to_bits()
}

fn unit(w: u32) -> u32 {
    ((w & 0xffff) as f32 / 65536.0).to_bits()
}

#[allow(clippy::excessive_precision)]
const EDGE_FLOATS: [f32; 32] = [
    0.0, -0.0, 1.0, -1.0, 0.5, -0.5, 1.5, 2.5, -2.5, 0.99999994, 1.0000001, 1e-39, -1e-39, 1.17549435e-38, 3.4028235e38, -3.4028235e38, f32::INFINITY, f32::NEG_INFINITY, f32::NAN, 8388607.5, 2147483648.0, 4294967296.0, 1e-19,
    1e19, std::f32::consts::PI, 100.0, -100.0, 65504.0, 65520.0, 6.1e-5, 5.96e-8, 0.333333343,
];
const EDGE_INTS: [u32; 24] = [0, 1, 2, 3, 31, 32, 33, 0x7fff_ffff, 0x8000_0000, !0, !1, 0xffff, 0x8000, 0x7fff, 0x10000, 0xff, 0x80, 0x7f, 0x100, 0x1234_5678, 0xdead_beef, 0x5555_5555, 0xaaaa_aaaa, 7];

#[derive(Clone, Copy)]
enum Rule {
    Zero,
    Word,
    Nice,
    Unit,
    Constants,
    Raw,
    Structs,
}

fn value(rule: Rule, r: u32, k: u32) -> u32 {
    let w = word(r, k);
    match rule {
        Rule::Zero => 0,
        Rule::Word => w,
        Rule::Nice => nice(w),
        Rule::Unit => unit(w),
        Rule::Constants => match k / 4 {
            0..8 => nice(w),
            8..12 => w & 15,
            _ => w,
        },
        Rule::Raw => match k {
            // The file's NaN, whatever this machine's constant is.
            0..64 if EDGE_FLOATS[k as usize % 32].is_nan() => 0x7fc0_0000,
            0..64 => EDGE_FLOATS[k as usize % 32].to_bits(),
            64..128 => EDGE_INTS[(k as usize - 64) % 24],
            128..256 => nice(w),
            256..768 => w,
            _ => unit(w),
        },
        Rule::Structs => if k % 8 < 4 { nice(w) } else { w },
    }
}

// ------------------------------------------------------------ the world ----

/// Root words: where each binding finds its part.
mod root {
    pub const VIEWS: u32 = 0;
    pub const SAMPLERS: u32 = 1;
    pub const CONSTANTS: u32 = 2; // eight
    pub const B2: u32 = 10;
    pub const T40: u32 = 12;
    pub const U20: u32 = 14;
    pub const MANY: u32 = 16;
    pub const ZERO: u32 = 17;
    pub const DATA: u32 = 18;
    pub const COUNT: u32 = 20;
}

const fn bind(class: Class, space: u32, first: u32, count: u32, to: Where) -> Binding {
    Binding { class, space, first, count, to }
}

pub const BINDINGS: [Binding; 9] = [
    bind(Class::Constants, 0, 0, 1, Where::Table { word: root::VIEWS, first: 0 }),
    bind(Class::View, 0, 0, 30, Where::Table { word: root::VIEWS, first: 1 }),
    bind(Class::Access, 0, 0, 16, Where::Table { word: root::VIEWS, first: 31 }),
    bind(Class::Sampler, 0, 0, 6, Where::Table { word: root::SAMPLERS, first: 0 }),
    bind(Class::Constants, 0, 1, 1, Where::Root { word: root::CONSTANTS, words: 8 }),
    bind(Class::Constants, 0, 2, 1, Where::Address { word: root::B2, bytes: 256 }),
    bind(Class::View, 0, 40, 1, Where::Address { word: root::T40, bytes: 1024 }),
    bind(Class::Access, 0, 20, 1, Where::Address { word: root::U20, bytes: 1024 }),
    bind(Class::View, 1, 0, u32::MAX, Where::Table { word: root::MANY, first: 0 }),
];
const STATIC: Binding = bind(Class::Sampler, 2, 0, 1, Where::Table { word: root::SAMPLERS, first: 6 });

pub fn bindings() -> Vec<Binding> {
    BINDINGS.into_iter().chain([STATIC]).collect()
}

/// Everything bound where the world has it.
pub fn places(bindings: &[Binding], fused: bool) -> Places<'_> {
    Places { bindings, zero: Some(root::ZERO), data: Some(root::DATA), fused }
}

pub const HEAP: usize = 47;

pub struct World {
    pub device: Device,
    queue: Queue,
    pub buffers: BTreeMap<&'static str, Buffer>,
    pub textures: BTreeMap<&'static str, Texture>,
    pub views: Vec<ViewDesc>,
    samplers: Vec<SamplerDesc>,
}

fn bytes(memory: &Memory) -> &[u8] {
    // SAFETY: mapped as long as the memory lives; read only while the queue
    // is idle.
    unsafe { std::slice::from_raw_parts(memory.cpu, memory.size as usize) }
}

#[allow(clippy::mut_from_ref)]
fn bytes_mut(memory: &Memory) -> &mut [u8] {
    // SAFETY: as above, and no other reference is held meanwhile.
    unsafe { std::slice::from_raw_parts_mut(memory.cpu, memory.size as usize) }
}

pub fn address(b: &Buffer) -> u64 {
    b.memory.address + b.offset
}

/// Where a texture's rows lie, in Direct3D's order, and how long they are.
fn rows(t: &Texture) -> impl Iterator<Item = (usize, usize)> + '_ {
    let (d, step) = (&t.desc, opos_texture::bytes(t.desc.format) * t.desc.samples);
    (0..d.layers).flat_map(move |layer| {
        t.layout.mips.iter().enumerate().flat_map(move |(mip, place)| {
            let side = move |n: u32| (n >> mip).max(1);
            (0..side(d.depth)).flat_map(move |z| {
                (0..side(d.height)).map(move |y| {
                    let at = t.offset + u64::from(layer) * t.layout.layer + place.offset + u64::from(z) * place.slice + u64::from(y * place.row);
                    (at as usize, (side(d.width) * step) as usize)
                })
            })
        })
    })
}

fn fill(to: &mut [u8], k: &mut u32, mut word: impl FnMut(u32) -> u32) {
    for w in to.chunks_exact_mut(4) {
        w.copy_from_slice(&word(*k).to_le_bytes());
        *k += 1;
    }
}

fn read(b: &Buffer) -> Vec<u8> {
    bytes(&b.memory)[b.offset as usize..][..b.size as usize].to_vec()
}

impl World {
    pub fn new() -> World {
        let device = Device::open(opos_gpu::adapters().pop().unwrap().id).unwrap();
        let queue = device.queue(opos_winabi::gpu::QUEUE_GRAPHICS).unwrap();
        let mut w = World { device, queue, buffers: BTreeMap::new(), textures: BTreeMap::new(), views: Vec::new(), samplers: Vec::new() };
        w.make();
        w.describe();
        w
    }

    fn buffer(&mut self, name: &'static str, id: u32, rule: Rule, size: u32) {
        let b = self.device.buffer(size.into()).unwrap();
        fill(&mut bytes_mut(&b.memory)[b.offset as usize..][..size as usize], &mut 0, |k| value(rule, id, k));
        self.buffers.insert(name, b);
    }

    fn texture(&mut self, name: &'static str, id: u32, rule: Rule, desc: TextureDesc) {
        let t = self.device.texture(&desc).unwrap();
        let mut k = 0;
        for (at, n) in rows(&t) {
            fill(&mut bytes_mut(&t.memory)[at..at + n], &mut k, |k| value(rule, id, k));
        }
        self.textures.insert(name, t);
    }

    fn make(&mut self) {
        use Dimension::*;
        use Format::*;
        use Rule::*;
        let shape = |dimension, format, [width, height, depth]: [u32; 3], layers, mips, usage| TextureDesc { dimension, format, width, height, depth, layers, mips, samples: 1, usage };
        let seen = |dimension, size, layers, mips| shape(dimension, Rgba8Unorm, size, layers, mips, usage::SAMPLED);
        let written = |dimension, format, size, layers| shape(dimension, format, size, layers, 1, usage::STORAGE);
        for (name, id, rule, size) in [
            ("b0", 200, Constants, 256),
            ("b2", 202, Constants, 256),
            ("t40", 40, Word, 1024),
            ("u20", 120, Word, 1024),
            ("t0", 0, Raw, 4096),
            ("t1", 1, Structs, 2048),
            ("t2", 2, Word, 256),
            ("t3", 3, Word, 256),
            ("t4", 4, Nice, 512),
            ("u0", 100, Zero, 16384),
            ("u1", 101, Word, 1024),
            ("u2", 102, Word, 256),
            ("u3", 103, Nice, 1024),
            ("u10", 110, Word, 256),
            ("c1", 0, Zero, 4),
            ("v0", 300, Structs, 32 * 256),
            ("v1", 301, Nice, 16 * 64),
        ] {
            self.buffer(name, id, rule, size);
        }
        bytes_mut(&self.buffers["c1"].memory)[self.buffers["c1"].offset as usize] = 5;
        for (name, id, rule, desc) in [
            ("t5", 5, Word, seen(D1, [16, 1, 1], 1, 5)),
            ("t6", 6, Word, seen(D1, [16, 1, 1], 3, 5)),
            ("t7", 7, Word, seen(D2, [16, 16, 1], 1, 5)),
            ("t8", 8, Word, seen(D2, [16, 8, 1], 3, 5)),
            ("t9", 9, Word, seen(D3, [8, 8, 8], 1, 4)),
            ("t10", 10, Word, seen(Cube, [8, 8, 1], 6, 4)),
            ("t11", 11, Word, seen(Cube, [8, 8, 1], 12, 4)),
            ("t12", 12, Zero, TextureDesc { samples: 4, usage: usage::SAMPLED | usage::TARGET, ..seen(D2, [8, 8, 1], 1, 1) }),
            ("t13", 13, Unit, shape(D2, R32Float, [16, 16, 1], 1, 1, usage::SAMPLED)),
            ("t14", 14, Word, shape(D2, R32Uint, [16, 16, 1], 1, 1, usage::SAMPLED)),
            ("t16", 16, Word, seen(D2, [4, 4, 1], 1, 1)),
            ("t17", 17, Word, seen(D2, [4, 4, 1], 1, 1)),
            ("t18", 18, Word, seen(D2, [4, 4, 1], 1, 1)),
            ("t19", 19, Word, seen(D2, [4, 4, 1], 1, 1)),
            ("u4", 104, Nice, written(D2, Rgba32Float, [8, 8, 1], 1)),
            ("u5", 105, Word, written(D2, R32Uint, [8, 8, 1], 1)),
            ("u6", 106, Word, written(D1, R32Uint, [8, 1, 1], 1)),
            ("u7", 107, Word, written(D2, R32Uint, [8, 8, 1], 2)),
            ("u8", 108, Word, written(D3, R32Uint, [4, 4, 4], 1)),
            ("u9", 109, Word, written(D2, Rg32Uint, [8, 8, 1], 1)),
            ("u11", 111, Word, written(D1, R32Uint, [8, 1, 1], 2)),
        ] {
            self.texture(name, id, rule, desc);
        }
        // The samples of a texel lie side by side.
        let many = &self.textures["t12"];
        for (y, (at, n)) in rows(many).enumerate() {
            for (k, texel) in bytes_mut(&many.memory)[at..at + n].chunks_exact_mut(4).enumerate() {
                let (x, s) = (k / 4, k % 4);
                texel.copy_from_slice(&[(x * 16 + s) as u8, (y * 16) as u8, (s * 64) as u8, 255]);
            }
        }
    }

    fn describe(&mut self) {
        use Dimension::*;
        let b = |name: &str, stride, format, write, counter: Option<&str>| ViewDesc::Buffer { buffer: self.buffers[name].clone(), stride, format, write, counter: counter.map(|c| self.buffers[c].clone()) };
        let t = |name: &str, write| {
            let t = &self.textures[name];
            let d = t.desc;
            let layers = if d.dimension == D3 { d.depth } else { d.layers };
            ViewDesc::Texture { texture: t.clone(), format: d.format, dimension: d.dimension, mip: 0, mips: d.mips, layer: 0, layers, plane: 0, swizzle: [0, 1, 2, 3], write }
        };
        let raw = Format::Unknown;
        let mut views = vec![b("b0", 0, raw, false, None), b("t0", 0, raw, false, None), b("t1", 32, raw, false, None)];
        views.extend([b("t2", 0, Format::Rgba8Unorm, false, None), b("t3", 0, Format::R32Uint, false, None), b("t4", 0, Format::Rg32Float, false, None)]);
        views.extend(["t5", "t6", "t7", "t8", "t9", "t10", "t11", "t12", "t13", "t14"].map(|n| t(n, false)));
        views.push(ViewDesc::Null(D2));
        views.extend(["t16", "t17", "t18", "t19"].map(|n| t(n, false)));
        views.resize(31, ViewDesc::Null(D1));
        views.extend([b("u0", 0, raw, true, None), b("u1", 16, raw, true, Some("c1")), b("u2", 0, Format::R32Uint, true, None), b("u3", 0, Format::Rgba32Float, true, None)]);
        views.extend(["u4", "u5", "u6", "u7", "u8", "u9"].map(|n| t(n, true)));
        views.extend([b("u10", 0, Format::R32Sint, true, None), t("u11", true)]);
        views.resize(HEAP, ViewDesc::Null(D1));
        self.views = views;
        let all = |filter, wrap| SamplerDesc { min: filter, mag: filter, mip: filter, anisotropy: 1, wrap: [wrap; 3], bias: 0.0, min_lod: 0.0, max_lod: f32::MAX, compare: None, border: [0.0; 4] };
        self.samplers = vec![
            all(Filter::Linear, Wrap::Repeat),
            all(Filter::Point, Wrap::Clamp),
            SamplerDesc { compare: Some(Compare::LessEqual), ..all(Filter::Linear, Wrap::Clamp) },
            all(Filter::Linear, Wrap::Mirror),
            SamplerDesc { border: [1.0; 4], ..all(Filter::Linear, Wrap::Border) },
            SamplerDesc { mip: Filter::Point, bias: 0.5, max_lod: 3.0, ..all(Filter::Linear, Wrap::MirrorOnce) },
            all(Filter::Linear, Wrap::Clamp),
        ];
    }

    fn heaps(&self) -> (ViewHeap, SamplerHeap) {
        let views = self.device.views(HEAP as u32).unwrap();
        self.views.iter().enumerate().for_each(|(i, v)| views.set(i as u32, v).unwrap());
        let samplers = self.device.samplers(self.samplers.len() as u32).unwrap();
        self.samplers.iter().enumerate().for_each(|(i, s)| samplers.set(i as u32, s).unwrap());
        (views, samplers)
    }

    /// The root words, and the buffer of the shader's own constants.
    pub fn root(&self, data: &[u32]) -> (Vec<u32>, Buffer) {
        let table = self.device.buffer((data.len().max(1) * 4) as u64).unwrap();
        fill(&mut bytes_mut(&table.memory)[table.offset as usize..][..data.len() * 4], &mut 0, |k| data[k as usize]);
        let mut words = vec![0, 0, 1, 2, 3, 4, 1.5f32.to_bits(), (-2.25f32).to_bits(), 0x8000_0001, 77];
        for b in [&self.buffers["b2"], &self.buffers["t40"], &self.buffers["u20"]] {
            words.extend([address(b) as u32, (address(b) >> 32) as u32]);
        }
        words.extend([17, 0, address(&table) as u32, (address(&table) >> 32) as u32]);
        assert_eq!(words.len(), root::COUNT as usize);
        (words, table)
    }

    fn run(&self, compute: bool, words: &[u32], record: impl FnOnce(&mut List)) -> Result<(), Error> {
        let (views, samplers) = self.heaps();
        let mut list = self.device.list(opos_winabi::gpu::QUEUE_GRAPHICS, Hold::Everything);
        list.push(Command::Heaps { views: views.address(), samplers: samplers.address() });
        list.root(compute, 0, words);
        record(&mut list);
        self.queue.submit(&[&list.finish()?], &[], &[])?;
        self.queue.idle()
    }

    pub fn dispatch(&self, f: &Front, groups: [u32; 3]) -> Result<(), Error> {
        let pipeline = self.device.compute(&ComputeDesc { shader: Arc::new(f.shader.clone()) })?;
        let (words, _data) = self.root(&f.data);
        self.run(true, &words, |list| {
            list.push(Command::Pipeline(pipeline));
            list.push(Command::Dispatch { groups });
        })
    }

    /// Draws into four targets and a depth.
    pub fn draw(&mut self, vertex: &Front, pixel: &Front, [vertices, instances, samples]: [u32; 3], elements: Vec<Element>) -> Result<(), Error> {
        let target = |format, usage| TextureDesc { dimension: Dimension::D2, format, width: 16, height: 16, depth: 1, layers: 1, mips: 1, samples, usage };
        let targets: Vec<Texture> = (0..4).map(|_| self.device.texture(&target(Format::Rgba32Float, usage::TARGET)).unwrap()).collect();
        let depth = self.device.texture(&target(Format::D32Float, usage::DEPTH)).unwrap();
        let keep = StencilFace { fail: StencilOp::Keep, depth_fail: StencilOp::Keep, pass: StencilOp::Keep, test: Compare::Always };
        let [shader, other] = thin([&vertex.shader, &pixel.shader]);
        let elements = elements.into_iter().collect();
        let pipeline = self.device.graphics(&GraphicsDesc {
            vertex: shader.into(),
            middle: None,
            pixel: Some(other.into()),
            elements,
            topology: Topology::Triangles,
            strip_cut: false,
            raster: Raster { wire: false, cull: Cull::None, front_ccw: false, bias: 0, bias_clamp: 0.0, bias_slope: 0.0, clip_depth: true },
            depth: Depth { test: Some(Compare::Always), write: true, stencil: false, read_mask: 0xff, write_mask: 0xff, front: keep, back: keep },
            depth_format: Format::D32Float,
            targets: vec![Target { format: Format::Rgba32Float, blend: None, logic: None, mask: 15 }; 4],
            alpha_to_coverage: false,
            samples,
            sample_mask: !0,
        })?;
        assert!(vertex.data.is_empty() || pixel.data.is_empty(), "only one of them has tables here");
        let (words, _data) = self.root(if vertex.data.is_empty() { &pixel.data } else { &vertex.data });
        let whole = |t: &Texture| Attachment { part: Part { texture: t.clone(), mip: 0, layer: 0, plane: 0 }, format: t.desc.format, layers: 1 };
        self.run(false, &words, |list| {
            targets.iter().for_each(|t| list.push(Command::ClearColor { target: whole(t), color: [0.0; 4], areas: vec![] }));
            list.push(Command::ClearDepth { target: whole(&depth), depth: Some(1.0), stencil: None, areas: vec![] });
            list.targets(&targets.iter().collect::<Vec<_>>(), Some(&depth));
            list.push(Command::Pipeline(pipeline));
            for (slot, name, stride) in [(0, "v0", 32), (1, "v1", 16)] {
                let b = &self.buffers[name];
                list.push(Command::Vertices { slot, address: address(b), size: b.size as u32, stride });
            }
            list.push(Command::Viewports(vec![Viewport { x: 0.0, y: 0.0, width: 16.0, height: 16.0, near: 0.0, far: 1.0 }]));
            list.push(Command::Scissors(vec![[0, 0, 16, 16]]));
            list.push(Command::Draw { vertices, instances, first: 0, first_instance: 0 });
        })?;
        for (name, t) in ["target0", "target1", "target2", "target3"].into_iter().zip(targets).chain([("depth", depth)]) {
            self.textures.insert(name, t);
        }
        Ok(())
    }

    /// An output by its number in the file.
    pub fn output(&self, which: u8) -> Vec<u8> {
        let name = match which {
            0..50 => format!("u{which}"),
            50..100 => format!("c{}", which - 50),
            110 => "depth".into(),
            _ => format!("target{}", which - 100),
        };
        match self.buffers.get(&*name) {
            Some(b) => read(b),
            None => {
                let t = &self.textures[&*name];
                rows(t).flat_map(|(at, n)| bytes(&t.memory)[at..at + n].to_vec()).collect()
            }
        }
    }
}

/// What our `INST` and `ATTR` are for a vertex shader.
pub fn elements(vertex: &Program) -> Vec<Element> {
    let input = |s: &front::Semantic| {
        let (slot, format, offset, instances) = match (&*s.name, s.index) {
            ("ATTR", 0) => (0, Format::Rgba32Float, 0, 0),
            ("ATTR", 1) => (0, Format::Rgba32Uint, 16, 0),
            ("INST", 0) => (1, Format::Rgba32Float, 0, 1),
            _ => return None,
        };
        (s.slot != u32::MAX).then_some(Element { slot, format, offset, instances, input: s.slot })
    };
    vertex.facts().inputs.iter().filter_map(input).collect()
}

/// The slots from 32 on moved down to 16: more than 32 of them wait for 108.
/// Our shaders use no register so high.
fn thin(shaders: [&Shader; 2]) -> [Shader; 2] {
    let low = |slot: &mut u32| if *slot >= slot::POSITION { *slot -= 16 };
    let [mut vertex, mut pixel] = shaders.map(Shader::clone);
    let squeeze = |list: &mut Vec<shader::Io>| {
        let high: Vec<_> = if list.len() > 32 { list.drain(32..).collect() } else { return };
        assert!(list[16.min(list.len())..].iter().all(|io| io.mask == 0));
        list.truncate(16);
        list.extend(high);
    };
    squeeze(&mut vertex.outputs);
    squeeze(&mut pixel.inputs);
    for i in vertex.blocks.iter_mut().flatten() {
        if let Op::Output { slot, .. } = &mut i.op {
            low(slot);
        }
    }
    for i in pixel.blocks.iter_mut().flatten() {
        if let Op::Input { slot, .. } | Op::InputAt { slot, .. } = &mut i.op {
            low(slot);
        }
    }
    [vertex, pixel]
}

// ------------------------------------------------------------ comparing ----

/// Where we need not be equal to Windows, beyond a shader's `about`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Excuse {
    None,
    /// The two zeros count as one.
    Zeros,
    /// So large an error is allowed.
    About(f32),
    /// Only these bits of the words are compared.
    Bits(u32),
    /// These words are not.
    Words(&'static [usize]),
    /// These of every so many are not.
    Every(usize, &'static [usize]),
    All,
}

/// Says how many words are not what they should be, and the first of them.
pub fn differs(ours: &[u8], theirs: &[u8], entry: &Entry, excuse: Excuse) -> Option<String> {
    let words = |b: &[u8]| b.chunks_exact(4).map(|w| u32::from_le_bytes(w.try_into().unwrap())).collect::<Vec<_>>();
    let (ours, theirs) = (words(&ours[..theirs.len().min(ours.len())]), words(theirs));
    assert_eq!(ours.len(), theirs.len());
    let about = if let Excuse::About(more) = excuse { entry.about.max(more) } else { entry.about };
    // The bits of a NaN are nobody's promise, not in halves either.
    let halves = entry.variant.contains("16bit") || entry.name.contains("half") || entry.name.contains("short");
    let nan = |half: u32| half & 0x7fff > 0x7c00;
    let zero = |a: u32, b: u32| excuse == Excuse::Zeros && (a | b) & 0x7fff == 0;
    let half = |a: u32, b: u32| a == b || halves && (nan(a) && nan(b) || zero(a, b));
    let same = |a: u32, b: u32| {
        let (x, y) = (f32::from_bits(a), f32::from_bits(b));
        // Whole numbers look like floats too small to be one.
        let small = x.is_subnormal() || y.is_subnormal();
        half(a & 0xffff, b & 0xffff) && half(a >> 16, b >> 16) || x.is_nan() && y.is_nan() || excuse == Excuse::Zeros && x == 0.0 && y == 0.0 || about > 0.0 && !small && (x - y).abs() <= about * y.abs().max(1.0)
    };
    let excused = |k: usize| match excuse {
        Excuse::Bits(mask) => (ours[k] ^ theirs[k]) & mask == 0,
        Excuse::Words(list) => list.contains(&k),
        Excuse::Every(n, list) => list.contains(&(k % n)),
        Excuse::All => true,
        _ => false,
    };
    let bad: Vec<usize> = (0..ours.len()).filter(|&k| !same(ours[k], theirs[k]) && !excused(k)).collect();
    let show = |&k: &usize| format!("word {k}: {:#x} ({:e}) instead of {:#x} ({:e})", ours[k], f32::from_bits(ours[k]), theirs[k], f32::from_bits(theirs[k]));
    let first: Vec<String> = bad.iter().take(4).map(show).collect();
    (!bad.is_empty()).then(|| format!("{} of {} words: {}", bad.len(), ours.len(), first.join("; ")))
}

/// Whether it has what the back ends lack until piece 108.
pub fn waits(shader: &Shader) -> bool {
    let stencil = shader.stage == Stage::Pixel && shader.outputs.len() > 10;
    let shader = Shader { outputs: Vec::new(), inputs: Vec::new(), ..shader.clone() };
    stencil || opos_shader::plain(&shader).is_err()
}
