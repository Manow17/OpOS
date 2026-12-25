//! The resources of `windows/world.hlsl` as the software GPU sees them.

use super::record::Chunks;
use opos_gputypes::front::{Binding, Class, Where};
use opos_gputypes::shader::Shader;
use opos_gputypes::*;
use opos_texture::{borders, layout, pack_sampler, pack_view};
use std::sync::Arc;

/// Where things lie in the view heap.
const VIEWS: u32 = 0;
const STORAGE: u32 = 32;
const CONSTANTS: u32 = 40;
const HEAP: usize = 43;

/// Root words: two that hold the start of a table, a table that starts at 0,
/// then addresses.
const VIEW_TABLE: u32 = 0;
const STORAGE_TABLE: u32 = 1;
const SAMPLER_TABLE: u32 = 2;
const ADDRESSES: u32 = 4;
pub const DATA: u32 = 10;

/// Memory that views may point into.
pub struct Block(Vec<u128>, usize);

impl Block {
    fn new(bytes: &[u8]) -> Block {
        let mut b = Block(vec![0; bytes.len().div_ceil(16).max(1)], bytes.len());
        b.bytes().copy_from_slice(bytes);
        b
    }

    pub fn at(&mut self) -> *mut u8 {
        self.0.as_mut_ptr().cast()
    }

    pub fn bytes(&mut self) -> &mut [u8] {
        // SAFETY: the words are there, and any bytes are good ones.
        unsafe { std::slice::from_raw_parts_mut(self.0.as_mut_ptr().cast(), self.1) }
    }

    fn memory(&mut self) -> Arc<Memory> {
        Arc::new(Memory { handle: 0, size: self.1 as u64, cpu: self.at(), address: self.at() as u64, owner: None })
    }
}

#[derive(Clone, Copy)]
struct Shape {
    dimension: Dimension,
    format: Format,
    size: [u32; 3],
    layers: u32,
    mips: u32,
    samples: u32,
}

const fn shape(dimension: Dimension, format: Format, size: [u32; 3], layers: u32, mips: u32, samples: u32) -> Shape {
    Shape { dimension, format, size, layers, mips, samples }
}

fn texture(n: u8) -> Option<Shape> {
    use Dimension::*;
    use Format::*;
    Some(match n {
        3 => shape(D2, Rgba8Unorm, [16, 8, 1], 1, 5, 1),
        4 => shape(D2, Rgba32Float, [8, 8, 1], 3, 4, 1),
        5 => shape(D3, Rgba16Float, [8, 4, 4], 1, 4, 1),
        6 => shape(Cube, Rgba8Unorm, [8, 8, 1], 6, 4, 1),
        7 => shape(Cube, Rgba8Unorm, [8, 8, 1], 12, 4, 1),
        8 => shape(D2, Rgba32Uint, [8, 8, 1], 1, 1, 1),
        9 => shape(D2, Rgba8Unorm, [8, 8, 1], 1, 1, 4),
        10 => shape(D1, R32Float, [16, 1, 1], 1, 5, 1),
        11 => shape(D1, R32Float, [16, 1, 1], 3, 5, 1),
        12 => shape(D2, R32Float, [16, 16, 1], 1, 5, 1),
        13 => shape(D2, Rgba8Sint, [8, 8, 1], 1, 1, 1),
        14 => shape(D2, Rgba8Unorm, [8, 8, 1], 2, 1, 4),
        _ => return None,
    })
}

fn storage_texture(n: u8) -> Option<Shape> {
    Some(match n {
        2 => shape(Dimension::D2, Format::R32Uint, [16, 16, 1], 1, 1, 1),
        6 => shape(Dimension::D2, Format::Rgba32Float, [8, 8, 1], 3, 1, 1),
        7 => shape(Dimension::D3, Format::R32Float, [8, 4, 4], 1, 1, 1),
        _ => return None,
    })
}

/// A buffer's stride (0 with a format: typed; `Unknown`: raw).
fn buffer(n: u8) -> (u32, Format) {
    match n {
        0 => (0, Format::Rgba32Float),
        1 => (32, Format::Unknown),
        2 => (0, Format::Unknown),
        _ => (0, Format::Rgba8Uint),
    }
}

fn storage_buffer(n: u8) -> (u32, Format) {
    match n {
        0 => (0, Format::Unknown),
        1 => (16, Format::Unknown),
        3 => (0, Format::R32Sint),
        _ => (4, Format::Unknown),
    }
}

impl Shape {
    fn desc(&self) -> TextureDesc {
        let [width, height, depth] = self.size;
        TextureDesc { dimension: self.dimension, format: self.format, width, height, depth, layers: self.layers, mips: self.mips, samples: self.samples, usage: usage::SAMPLED }
    }

    /// Goes over the rows of a tight texture: where each lies there, in the
    /// layout, and its bytes.
    fn rows(&self, mut f: impl FnMut(usize, usize, usize)) -> usize {
        let l = layout(&self.desc()).unwrap();
        let mut tight = 0;
        for layer in 0..u64::from(self.layers) {
            for (mip, at) in l.mips.iter().enumerate() {
                let [x, y, z] = self.size.map(|s| (s >> mip).max(1));
                let bytes = (x * opos_texture::bytes(self.format) * self.samples) as usize;
                for z in 0..u64::from(z) {
                    for y in 0..u64::from(y) {
                        f(tight, (layer * l.layer + at.offset + z * at.slice + y * u64::from(at.row)) as usize, bytes);
                        tight += bytes;
                    }
                }
            }
        }
        l.size as usize
    }

    fn lay(&self, tight: &[u8]) -> Block {
        let mut b = Block::new(&vec![0; self.rows(|_, _, _| {})]);
        self.rows(|from, to, n| b.bytes()[to..to + n].copy_from_slice(&tight[from..from + n]));
        b
    }

    fn tight(&self, laid: &mut Block, size: usize) -> Vec<u8> {
        let mut t = vec![0; size];
        self.rows(|to, from, n| t[to..to + n].copy_from_slice(&laid.bytes()[from..from + n]));
        t
    }

    fn view(&self, b: &mut Block, write: bool) -> ViewDesc {
        let desc = self.desc();
        let texture = Texture { memory: b.memory(), offset: 0, desc, layout: Arc::new(layout(&desc).unwrap()) };
        let layers = if self.dimension == Dimension::D3 { self.size[2] } else { self.layers };
        ViewDesc::Texture { texture, format: self.format, dimension: self.dimension, mip: 0, mips: self.mips, layer: 0, layers, plane: 0, swizzle: [0, 1, 2, 3], write }
    }
}

fn whole(b: &mut Block) -> Buffer {
    Buffer { memory: b.memory(), offset: 0, size: b.1 as u64 }
}

pub struct World {
    pub start: Chunks,
    pub views: Vec<[u8; VIEW_BYTES]>,
    pub samplers: Vec<[u8; SAMPLER_BYTES]>,
    pub root: [u32; ROOT_WORDS],
    held: Vec<Block>, // what nobody writes
    storage: Vec<Block>,
    counters: Vec<Block>,
}

impl World {
    /// `stride`: the shader declares u0 as a structured buffer.
    pub fn new(start: &Chunks, stride: Option<u32>) -> World {
        let mut w = World {
            start: start.clone(),
            views: vec![pack_view(&ViewDesc::Null(Dimension::D2)).unwrap(); HEAP],
            samplers: samplers(),
            root: [0; ROOT_WORDS],
            held: Vec::new(),
            storage: Vec::new(),
            counters: Vec::new(),
        };
        w.root[STORAGE_TABLE as usize] = STORAGE;
        for n in 0..16 {
            let bytes = &start[&('t', n)];
            let (b, view) = match texture(n) {
                Some(s) => {
                    let mut b = s.lay(bytes);
                    let view = s.view(&mut b, false);
                    (b, view)
                }
                None => {
                    let mut b = Block::new(bytes);
                    let (stride, format) = buffer(n);
                    let view = ViewDesc::Buffer { buffer: whole(&mut b), stride, format, write: false, counter: None };
                    (b, view)
                }
            };
            w.views[usize::from(n)] = pack_view(&view).unwrap();
            w.held.push(b);
        }
        for n in 0..8 {
            let bytes = &start[&('u', n)];
            let mut count = Block::new(start.get(&('c', n)).map_or(&[0; 4], |c| &c[..]));
            let (b, view) = match storage_texture(n) {
                Some(s) => {
                    let mut b = s.lay(bytes);
                    let view = s.view(&mut b, true);
                    (b, view)
                }
                None => {
                    let mut b = Block::new(bytes);
                    let (mut of, format) = storage_buffer(n);
                    let mut buffer = whole(&mut b);
                    if let Some(own) = stride.filter(|_| n == 0) {
                        of = own;
                        buffer.size -= buffer.size % u64::from(own);
                    }
                    let counter = start.contains_key(&('c', n)).then(|| whole(&mut count));
                    (b, ViewDesc::Buffer { buffer, stride: of, format, write: true, counter })
                }
            };
            w.views[STORAGE as usize + usize::from(n)] = pack_view(&view).unwrap();
            w.storage.push(b);
            w.counters.push(count);
        }
        for n in 0..3 {
            let mut b = Block::new(&start[&('b', n)]);
            let at = b.at() as u64;
            let word = (ADDRESSES + 2 * u32::from(n)) as usize;
            (w.root[word], w.root[word + 1]) = (at as u32, (at >> 32) as u32);
            let view = ViewDesc::Buffer { buffer: whole(&mut b), stride: 0, format: Format::Unknown, write: false, counter: None };
            w.views[CONSTANTS as usize + usize::from(n)] = pack_view(&view).unwrap();
            w.held.push(b);
        }
        w
    }

    /// Where a shader finds all this. `tables`: constant buffers through the
    /// heap too, else by their addresses.
    pub fn bindings(&self, tables: bool) -> Vec<Binding> {
        let table = |class, count, word, first| Binding { class, space: 0, first: 0, count, to: Where::Table { word, first } };
        let mut all = vec![table(Class::View, 32, VIEW_TABLE, VIEWS), table(Class::Access, 8, STORAGE_TABLE, 0), table(Class::Sampler, 5, SAMPLER_TABLE, 0)];
        if tables {
            all.push(table(Class::Constants, 3, VIEW_TABLE, CONSTANTS));
        } else {
            for n in 0..3 {
                let bytes = self.start[&('b', n as u8)].len() as u32;
                all.push(Binding { class: Class::Constants, space: 0, first: n, count: 1, to: Where::Address { word: ADDRESSES + 2 * n, bytes } });
            }
        }
        all
    }

    /// Gives the shader its own constants.
    pub fn data(&mut self, data: &[u32]) {
        let bytes: Vec<u8> = data.iter().flat_map(|w| w.to_le_bytes()).collect();
        let mut b = Block::new(&bytes);
        let at = b.at() as u64;
        (self.root[DATA as usize], self.root[DATA as usize + 1]) = (at as u32, (at >> 32) as u32);
        self.held.push(b);
    }

    /// The storage now, tight.
    pub fn storage(&mut self, n: u8) -> Vec<u8> {
        let size = self.start[&('u', n)].len();
        let b = &mut self.storage[usize::from(n)];
        match storage_texture(n) {
            Some(s) => s.tight(b, size),
            None => b.bytes().to_vec(),
        }
    }

    pub fn counter(&mut self, n: u8) -> Vec<u8> {
        self.counters[usize::from(n)].bytes().to_vec()
    }
}

fn samplers() -> Vec<[u8; SAMPLER_BYTES]> {
    use Filter::{Linear, Point};
    use Wrap::{Clamp, Mirror, Repeat};
    let one = |min, mip, wrap, compare| {
        let desc = SamplerDesc { min, mag: min, mip, anisotropy: 1, wrap, bias: 0.0, min_lod: 0.0, max_lod: f32::MAX, compare, border: [0.0; 4] };
        pack_sampler(&desc, borders().add([0.0; 4]))
    };
    vec![
        one(Point, Point, [Repeat; 3], None),
        one(Linear, Point, [Clamp; 3], None),
        one(Linear, Linear, [Repeat, Mirror, Clamp], None),
        one(Linear, Point, [Clamp; 3], Some(Compare::LessEqual)),
        one(Point, Point, [Repeat; 3], Some(Compare::Greater)),
    ]
}

/// Whether a group's threads wait for each other.
pub fn waits(s: &Shader) -> bool {
    s.blocks.iter().flatten().any(|i| matches!(i.op, opos_gputypes::shader::Op::Barrier { group: true, .. }))
}
