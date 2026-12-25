//! Layouts, view heaps, and what [`HELP`] does with texels that are not
//! filtered; and filtering with numbers no program means.

mod record;

use opos_gputypes::shader::AtomicOp;
use opos_gputypes::{Buffer, Dimension, Error, Format, Memory, SamplerDesc, Texture, TextureDesc, VIEW_BYTES, ViewDesc, usage};
use opos_shader::run::{Call, LANES, Lanes, SampleHow};
use record::Random;
use opos_texture::{HELP, blocks, borders, bytes, from_number, layout, load, pack_sampler, pack_view, store};
use std::sync::Arc;

const ALL: u32 = 0xff;
const FLAT: TextureDesc = TextureDesc {
    dimension: Dimension::D2,
    format: Format::R32Uint,
    width: 13,
    height: 7,
    depth: 1,
    layers: 1,
    mips: 1,
    samples: 1,
    usage: usage::SAMPLED | usage::STORAGE,
};

/// Every kind of texture, with sides that fill no row.
fn kinds() -> [TextureDesc; 5] {
    [
        TextureDesc { dimension: Dimension::D1, height: 1, layers: 3, mips: 4, ..FLAT },
        TextureDesc { layers: 3, mips: 4, ..FLAT },
        TextureDesc { dimension: Dimension::D3, depth: 5, mips: 4, ..FLAT },
        TextureDesc { dimension: Dimension::Cube, width: 9, height: 9, layers: 12, mips: 4, ..FLAT },
        TextureDesc { samples: 4, layers: 2, ..FLAT },
    ]
}

/// Memory of its own, zeroed, freed with the last who holds it.
fn memory(size: u64) -> Arc<Memory> {
    struct Free;
    impl opos_gputypes::Owner for Free {
        fn free(&self, memory: &Memory) {
            // SAFETY: made below with this size.
            drop(unsafe { Vec::from_raw_parts(memory.cpu.cast::<u64>(), 0, memory.size as usize / 8) });
        }
    }
    let mut words = std::mem::ManuallyDrop::new(vec![0u64; size.div_ceil(8) as usize].into_boxed_slice());
    let cpu = words.as_mut_ptr().cast::<u8>();
    Arc::new(Memory { handle: 0, size: words.len() as u64 * 8, cpu, address: cpu as u64, owner: Some(Arc::new(Free)) })
}

fn contents(memory: &Memory) -> &mut [u8] {
    // SAFETY: the test looks while nothing else does.
    unsafe { std::slice::from_raw_parts_mut(memory.cpu, memory.size as usize) }
}

fn texture(desc: TextureDesc) -> Texture {
    let layout = layout(&desc).unwrap();
    Texture { memory: memory(layout.size), offset: 0, desc, layout: Arc::new(layout) }
}

fn buffer(size: u64) -> Buffer {
    Buffer { memory: memory(size), offset: 0, size }
}

/// All of a texture, to be written too.
fn whole(texture: &Texture) -> ViewDesc {
    let d = texture.desc;
    ViewDesc::Texture {
        texture: texture.clone(),
        format: d.format,
        dimension: d.dimension,
        mip: 0,
        mips: d.mips,
        layer: 0,
        layers: if d.dimension == Dimension::D3 { d.depth } else { d.layers },
        plane: 0,
        swizzle: [0, 1, 2, 3],
        write: true,
    }
}

fn typed(buffer: &Buffer, format: Format) -> ViewDesc {
    let buffer = Buffer { memory: buffer.memory.clone(), offset: buffer.offset, size: buffer.size };
    ViewDesc::Buffer { buffer, stride: 0, format, write: true, counter: None }
}

/// A view heap and the calls shaders make with it, each for one view.
struct Heap(Vec<[u8; VIEW_BYTES]>);

impl Heap {
    fn of(views: &[ViewDesc]) -> Heap {
        Heap(views.iter().map(|v| pack_view(v).unwrap()).collect())
    }

    fn call(&self) -> Call {
        // SAFETY: numbers and pointers.
        let mut call: Call = unsafe { std::mem::zeroed() };
        call.views = self.0.as_ptr().cast();
        call
    }

    /// Fetches `at` (x, y, z, layer) in every lane; lane 0's answer.
    fn fetch(&self, view: u32, at: [u32; 4], mip: u32, sample: u32) -> [u32; 4] {
        let (mut out, at) = ([[7; LANES]; 4], at.map(|v| [v; LANES]));
        // SAFETY: the heap holds the view, whose memory lives.
        unsafe { (HELP.fetch)(&self.call(), &[view; LANES], at.as_ptr(), &[mip; LANES], &[sample; LANES], ALL, out.as_mut_ptr()) };
        assert!(out.iter().all(|v| *v == [v[0]; LANES]));
        out.map(|v| v[0])
    }

    fn write(&self, view: u32, at: [u32; 4], value: [u32; 4]) {
        let (at, value) = (at.map(|v| [v; LANES]), value.map(|v| [v; LANES]));
        // SAFETY: as above.
        unsafe { (HELP.write)(&self.call(), &[view; LANES], at.as_ptr(), value.as_ptr(), 1) };
    }

    fn atomic(&self, view: u32, op: AtomicOp, at: [u32; 4], value: u32, compare: u32) -> u32 {
        let (mut out, at) = ([7; LANES], at.map(|v| [v; LANES]));
        // SAFETY: as above.
        unsafe {
            (HELP.atomic)(&self.call(), &[view; LANES], op as u32, at.as_ptr(), &[value; LANES], &[compare; LANES], 1, &mut out)
        };
        assert_eq!(out[1..], [7; LANES - 1]);
        out[0]
    }

    /// Of 64 bits, each lane with its own place in a row, value and comparison.
    fn atomic_long(&self, view: u32, op: AtomicOp, x: Lanes, value: [u64; LANES], compare: [u64; LANES], live: u32) -> [u64; LANES] {
        let (mut out, at) = ([7; LANES], [x, [0; LANES], [0; LANES], [0; LANES]]);
        let long = |v: &[u64; LANES]| std::ptr::from_ref(v).cast::<Lanes>();
        // SAFETY: as above.
        unsafe {
            let out = (&raw mut out).cast();
            (HELP.atomic)(&self.call(), &[view; LANES], op as u32 | 256, at.as_ptr(), long(&value), long(&compare), live, out)
        };
        out
    }

    fn samples(&self, view: Lanes) -> Lanes {
        let mut out = [7; LANES];
        // SAFETY: as above.
        unsafe { (HELP.samples)(&self.call(), &view, 0x7f, &mut out) };
        out
    }

    fn size(&self, view: u32, mip: u32) -> [u32; 4] {
        let mut out = [[7; LANES]; 4];
        // SAFETY: as above.
        unsafe { (HELP.size)(&self.call(), &[view; LANES], &[mip; LANES], ALL, out.as_mut_ptr()) };
        out.map(|v| v[0])
    }
}

/// Every texel of every mip, as (mip, x, y, z, layer as `Op::Fetch` counts).
fn texels(desc: &TextureDesc) -> Vec<(u32, [u32; 4])> {
    let mut out = Vec::new();
    for mip in 0..desc.mips {
        let [w, h, d] = [desc.width, desc.height, desc.depth].map(|s| (s >> mip).max(1));
        for i in 0..w * h * d * desc.layers {
            let (x, y, z, layer) = (i % w, i / w % h, i / (w * h) % d, i / (w * h * d));
            // A cube's face is its z.
            out.push((mip, if desc.dimension == Dimension::Cube { [x, y, layer % 6, layer / 6] } else { [x, y, z, layer] }));
        }
    }
    out
}

#[test]
fn layouts_keep_their_rules() {
    let formats = (1..=300).map(from_number).filter(|f| *f != Format::Unknown);
    for format in formats {
        let block = blocks(format);
        for desc in kinds() {
            let mut desc = TextureDesc { format, ..desc };
            if block == 4 {
                if desc.dimension == Dimension::D1 || desc.samples != 1 {
                    assert!(layout(&desc).is_err());
                    continue;
                }
                assert!(layout(&desc).is_err(), "sides of part of a block");
                (desc.width, desc.height) = (12, if desc.dimension == Dimension::Cube { 12 } else { 8 });
            }
            let made = layout(&desc).unwrap();
            assert_eq!((made.mips.len() as u32, made.align, made.tiling), (desc.mips, 64, 0));
            let mut end = 0;
            for (mip, place) in made.mips.iter().enumerate() {
                let [w, h, d] = [desc.width, desc.height, desc.depth].map(|s| (s >> mip).max(1));
                assert_eq!((place.offset, place.row % 64, place.offset % 64), (end, 0, 0));
                assert!(place.row >= w.div_ceil(block) * bytes(format) * desc.samples);
                assert_eq!(place.slice, place.row as u64 * h.div_ceil(block) as u64);
                end += place.slice * d as u64;
            }
            assert_eq!((made.layer, made.size), (end, end * desc.layers as u64));
        }
    }
    let shown = layout(&TextureDesc { usage: usage::TARGET | usage::SCREEN, ..FLAT }).unwrap();
    assert_eq!(shown.align, 4096);
    // The largest: 16384 a side, 2 GiB a layer.
    let huge = TextureDesc { format: Format::Rgba32Float, width: 16384, height: 16384, layers: 2048, mips: 15, ..FLAT };
    assert!(layout(&huge).unwrap().size > 16384 * 16384 * 16 * 2048);
}

#[test]
fn layouts_refuse_what_no_texture_is() {
    use Dimension::*;
    let bad = [
        TextureDesc { format: Format::Unknown, ..FLAT },
        TextureDesc { width: 0, ..FLAT },
        TextureDesc { height: 16385, ..FLAT },
        TextureDesc { depth: 2, ..FLAT },
        TextureDesc { layers: 0, ..FLAT },
        TextureDesc { layers: 2049, ..FLAT },
        TextureDesc { mips: 0, ..FLAT },
        TextureDesc { mips: 5, ..FLAT },
        TextureDesc { samples: 0, ..FLAT },
        TextureDesc { samples: 3, ..FLAT },
        TextureDesc { samples: 16, ..FLAT },
        TextureDesc { samples: 4, mips: 2, ..FLAT },
        TextureDesc { dimension: D1, ..FLAT },
        TextureDesc { dimension: D3, layers: 2, ..FLAT },
        TextureDesc { dimension: D3, width: 2049, ..FLAT },
        TextureDesc { dimension: Cube, layers: 6, ..FLAT },
        TextureDesc { dimension: Cube, height: 13, layers: 5, ..FLAT },
        TextureDesc { width: u32::MAX, height: u32::MAX, depth: u32::MAX, layers: u32::MAX, mips: u32::MAX, samples: u32::MAX, ..FLAT },
    ];
    for desc in bad {
        assert!(matches!(layout(&desc), Err(Error::Invalid(_))), "{:?} {}x{}", desc.dimension, desc.width, desc.height);
    }
}

/// Each texel has a place of its own, and a view of a mip or a layer finds
/// the same ones.
#[test]
fn every_texel_has_its_place() {
    for desc in kinds() {
        let texture = texture(desc);
        let heap = Heap::of(&[whole(&texture)]);
        let texels = texels(&desc);
        let number = |i: usize, sample: u32| (i as u32 + 1) * 8 + sample;
        for (i, &(mip, [x, y, z, layer])) in texels.iter().enumerate() {
            let (z, layer) = if desc.dimension == Dimension::Cube { (0, layer * 6 + z) } else { (z, layer) };
            let place = texture.layout.mips[mip as usize];
            for sample in 0..desc.samples {
                let at = layer as u64 * texture.layout.layer
                    + place.offset
                    + z as u64 * place.slice
                    + y as u64 * place.row as u64
                    + (x * desc.samples + sample) as u64 * 4;
                contents(&texture.memory)[at as usize..][..4].copy_from_slice(&number(i, sample).to_le_bytes());
            }
        }
        for (i, &(mip, at)) in texels.iter().enumerate() {
            for sample in 0..desc.samples {
                assert_eq!(heap.fetch(0, at, mip, sample), [number(i, sample), 0, 0, 1], "{:?} {at:?}", desc.dimension);
            }
            assert_eq!(heap.fetch(0, at, mip, desc.samples), [0, 0, 0, 1]);
            assert_eq!(heap.fetch(0, at, desc.mips, 0), [0, 0, 0, 1]);
        }
        if desc.dimension != Dimension::D2 {
            continue;
        }
        let ViewDesc::Texture { texture, format, dimension, plane, swizzle, write, .. } = whole(&texture) else { unreachable!() };
        let (mip, layer) = (desc.mips / 2, desc.layers - 1);
        let part = ViewDesc::Texture { texture, format, dimension, mip, mips: 1, layer, layers: 1, plane, swizzle, write };
        let heap = Heap::of(&[part]);
        for (i, &(of, [x, y, z, l])) in texels.iter().enumerate() {
            if of == mip && l == layer {
                assert_eq!(heap.fetch(0, [x, y, z, 0], 0, 0)[0], number(i, 0));
            }
        }
        assert_eq!(heap.fetch(0, [0; 4], 1, 0), [0, 0, 0, 1]);
        assert_eq!(heap.fetch(0, [0, 0, 0, 1], 0, 0), [0, 0, 0, 1]);
    }
}

#[test]
fn writes_hit_one_texel() {
    use Format::*;
    for desc in kinds().into_iter().filter(|d| d.samples == 1) {
        for format in [R32Uint, Rgba32Float, Rgba8Unorm, Rg16Sint, R8Uint] {
            let desc = TextureDesc { format, mips: 1, ..desc };
            let texture = texture(desc);
            let heap = Heap::of(&[whole(&texture)]);
            for (i, (_, at)) in texels(&desc).into_iter().enumerate() {
                let value = if format == Rgba8Unorm || format == Rgba32Float { [0.2f32, 0.4, 0.6, 1.0].map(f32::to_bits) } else { [i as u32 & 127; 4] };
                let mut texel = [0; 16];
                store(format, value, &mut texel);
                contents(&texture.memory).fill(0xa5);
                heap.write(0, at, value);
                assert_eq!(heap.fetch(0, at, 0, 0), load(format, &texel));
                let changed = contents(&texture.memory).iter().filter(|b| **b != 0xa5).count();
                assert!(changed > 0 && changed <= bytes(format) as usize, "{format:?} {changed}");
            }
            contents(&texture.memory).fill(0xa5);
            let most = [desc.width, desc.height, desc.depth, desc.layers];
            for i in 0..4 {
                // The coordinates a dimension lacks do not count.
                let counts = match desc.dimension {
                    Dimension::D1 => [true, false, false, true],
                    Dimension::D2 => [true, true, false, true],
                    Dimension::D3 => [true, true, true, false],
                    Dimension::Cube => [true, true, false, true],
                };
                for beyond in [most[i], u32::MAX, 1 << 31, u32::MAX / 6 + 1].into_iter().filter(|_| counts[i]) {
                    let at = std::array::from_fn(|k| if k == i { beyond } else { 0 });
                    heap.write(0, at, [1; 4]);
                    assert_eq!(heap.atomic(0, AtomicOp::Add, at, 1, 0), 0);
                }
            }
            assert!(contents(&texture.memory).iter().all(|b| *b == 0xa5), "a write beyond the texture");
        }
    }
}

/// A written view of some depths counts them from its first and ends with its
/// last; its size is the mip's all the same, as in WARP.
#[test]
fn depths_are_a_views_layers() {
    let deep = texture(TextureDesc { dimension: Dimension::D3, depth: 16, mips: 3, ..FLAT });
    let part = |at: u32, count: u32, first: u32, number: u32, written: bool| {
        let mut view = whole(&deep);
        if let ViewDesc::Texture { mip, mips, layer, layers, write, .. } = &mut view {
            (*mip, *mips, *layer, *layers, *write) = (at, count, first, number, written);
        }
        view
    };
    for mip in 0..3 {
        let depth = 16 >> mip;
        contents(&deep.memory).fill(0);
        let heap = Heap::of(&[part(mip, 1, 1, 2, true), part(mip, 1, 0, depth, false)]);
        for z in [0, 1, 2, 3, depth - 1, u32::MAX] {
            heap.write(0, [2, 0, z, 0], [z.wrapping_add(9); 4]);
        }
        assert_eq!(heap.atomic(0, AtomicOp::Add, [2, 0, 1, 0], 1, 0), 10);
        assert_eq!(heap.atomic(0, AtomicOp::Add, [2, 0, 2, 0], 1, 0), 0);
        let found: Vec<u32> = (0..depth).map(|z| heap.fetch(1, [2, 0, z, 0], 0, 0)[0]).collect();
        assert_eq!((found[..3].to_vec(), found[3..].iter().sum::<u32>()), (vec![0, 9, 11], 0), "mip {mip}");
        assert_eq!((heap.fetch(0, [2, 0, 1, 0], 0, 0)[0], heap.fetch(0, [2, 0, 2, 0], 0, 0)[0]), (11, 0));
        assert_eq!(heap.size(0, 0), [13 >> mip, 7 >> mip, depth, 1]);
    }
    // A mip's own depths, all of them where a shader samples or sees more mips.
    for (view, right) in [
        (part(1, 2, 0, 8, false), true),
        (part(1, 2, 0, 16, false), false),
        (part(0, 1, 0, 15, false), false),
        (part(0, 2, 1, 2, true), false),
        (part(0, 1, 15, 2, true), false),
        (part(0, 1, 15, 1, true), true),
    ] {
        assert_eq!(pack_view(&view).is_ok(), right);
    }
}

#[test]
fn reading_views_are_not_written() {
    let texture = texture(FLAT);
    let mut view = whole(&texture);
    if let ViewDesc::Texture { write, .. } = &mut view {
        *write = false;
    }
    let heap = Heap::of(&[view]);
    heap.write(0, [0; 4], [9; 4]);
    assert_eq!(heap.atomic(0, AtomicOp::Swap, [0; 4], 9, 0), 0);
    assert_eq!(heap.fetch(0, [0; 4], 0, 0)[0], 0);
}

#[test]
fn atomics_give_what_was() {
    use AtomicOp::*;
    let least = i32::MIN as u32;
    let (words, flat) = (buffer(16), texture(FLAT));
    let heap = Heap::of(&[typed(&words, Format::R32Uint), whole(&flat)]);
    for view in 0..2 {
        let at = [2, 0, 0, 0];
        for (op, value, compare, after) in [
            (Swap, 12, 0, 12),
            (Add, 5, 0, 17),
            (Add, u32::MAX, 0, 16),
            (Or, 3, 0, 19),
            (And, 18, 0, 18),
            (Xor, 0xff, 0, 0xed),
            (Min, least, 0, least),
            (Max, 4, 0, 4),
            (MinU, least, 0, 4),
            (MaxU, least, 0, least),
            (CompareSwap, 1, 2, least),
            (CompareSwap, 1, least, 1),
        ] {
            let before = heap.fetch(view, at, 0, 0)[0];
            assert_eq!(heap.atomic(view, op, at, value, compare), before, "{op:?}");
            assert_eq!(heap.fetch(view, at, 0, 0)[0], after, "{op:?}");
        }
    }
    // Lanes with one texel come one after another.
    let (mut old, at) = ([0; LANES], [[0; LANES]; 4]);
    // SAFETY: the heap holds the view.
    unsafe { (HELP.atomic)(&heap.call(), &[0; LANES], Add as u32, at.as_ptr(), &[1; LANES], std::ptr::null(), ALL, &mut old) };
    assert_eq!(old, std::array::from_fn(|i| i as u32));
}

/// What an atomic leaves where `old` was.
fn after(op: AtomicOp, old: u64, value: u64, compare: u64) -> u64 {
    use AtomicOp::*;
    let signed = |pick: fn(i64, i64) -> i64| pick(old as i64, value as i64) as u64;
    match op {
        Add => old.wrapping_add(value),
        And => old & value,
        Or => old | value,
        Xor => old ^ value,
        Min => signed(i64::min),
        Max => signed(i64::max),
        MinU => old.min(value),
        MaxU => old.max(value),
        Swap => value,
        CompareSwap => if old == compare { value } else { old },
    }
}

/// Every operation on random numbers, eight lanes after one another, some of
/// them beyond the end, against plain Rust.
#[test]
fn long_atomics_are_plain_numbers() {
    use AtomicOp::*;
    let desc = TextureDesc { format: Format::Rg32Uint, width: 5, ..FLAT };
    let (words, flat) = (buffer(40), texture(desc));
    let heap = Heap::of(&[typed(&words, Format::Rg32Uint), whole(&flat)]);
    let mut r = Random(1);
    let mut long = || {
        let v = (r.word() as u64) << 32 | r.word() as u64;
        // Small ones too, and ones that differ only above.
        [v, v & 0xff, v & 0xff << 32, v | u64::MAX << 40][r.below(4) as usize]
    };
    for (view, memory) in [&words.memory, &flat.memory].into_iter().enumerate() {
        let mut mine = [0u64; 5];
        for turn in 0..4000 {
            let op = [Add, And, Or, Xor, Min, Max, MinU, MaxU, Swap, CompareSwap][turn % 10];
            let x: Lanes = std::array::from_fn(|_| (long() % 7) as u32);
            let value: [u64; LANES] = std::array::from_fn(|_| long());
            let compare = std::array::from_fn(|lane| match mine.get(x[lane] as usize) {
                Some(&now) if lane % 2 == 0 => now,
                _ => value[lane] ^ 1,
            });
            let live = turn as u32 * 37 & ALL;
            let was = std::array::from_fn(|lane| match mine.get_mut(x[lane] as usize) {
                _ if live >> lane & 1 == 0 => 7,
                Some(now) => {
                    let old = *now;
                    *now = after(op, old, value[lane], compare[lane]);
                    old
                }
                None => 0,
            });
            assert_eq!(heap.atomic_long(view as u32, op, x, value, compare, live), was, "{op:?}");
            let row: Vec<u8> = mine.iter().flat_map(|v| v.to_le_bytes()).collect();
            assert_eq!(contents(memory)[..40], row, "{op:?}");
        }
    }
}

/// Neither texels of another size nor a word that is not aligned nor a view
/// that only reads.
#[test]
fn long_atomics_need_long_texels() {
    let words = buffer(64);
    let part = |offset| Buffer { memory: words.memory.clone(), offset, size: 24 };
    let only_read = ViewDesc::Buffer { buffer: part(0), stride: 0, format: Format::Rg32Uint, write: false, counter: None };
    let heap = Heap::of(&[typed(&part(0), Format::R32Uint), typed(&part(4), Format::Rg32Uint), only_read, ViewDesc::Null(Dimension::D2)]);
    contents(&words.memory).fill(3);
    for view in 0..4 {
        assert_eq!(heap.atomic_long(view, AtomicOp::Add, [0; LANES], [1; LANES], [0; LANES], ALL), [0; LANES]);
    }
    assert!(contents(&words.memory).iter().all(|&b| b == 3));
    // Nor does a word of 32 bits fit a texel of 64.
    let heap = Heap::of(&[typed(&part(0), Format::Rg32Uint)]);
    assert_eq!(heap.atomic(0, AtomicOp::Add, [0; 4], 1, 0), 0);
}

#[test]
fn threads_count_together() {
    let (flat, long) = (texture(FLAT), texture(TextureDesc { format: Format::Rg32Uint, ..FLAT }));
    let heap = Heap::of(&[whole(&flat), whole(&long)]);
    // Both halves change, and one carries into the other.
    let step = 3 << 32 | 0x8000_0001;
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                for _ in 0..10_000 {
                    heap.atomic(0, AtomicOp::Add, [3, 4, 0, 0], 1, 0);
                    heap.atomic_long(1, AtomicOp::Add, [3; LANES], [step; LANES], [0; LANES], 1);
                }
            });
        }
    });
    assert_eq!(heap.fetch(0, [3, 4, 0, 0], 0, 0)[0], 80_000);
    let [low, high, ..] = heap.fetch(1, [3, 0, 0, 0], 0, 0);
    assert_eq!((high as u64) << 32 | low as u64, step * 80_000);
}

#[test]
fn buffers_hold_elements() {
    let words = buffer(64);
    let bytes: Vec<u8> = (0..64).collect();
    contents(&words.memory).copy_from_slice(&bytes);
    // From byte 8 on, 20 bytes: five elements of 4 bytes, one of 16.
    let part = Buffer { memory: words.memory.clone(), offset: 8, size: 20 };
    let structured = ViewDesc::Buffer { buffer: buffer(100), stride: 12, format: Format::Unknown, write: false, counter: None };
    let odd = Buffer { memory: words.memory.clone(), offset: 1, size: 20 };
    let heap = Heap::of(&[
        typed(&part, Format::Rgba8Uint),
        typed(&part, Format::Rgba32Uint),
        typed(&part, Format::Unknown),
        structured,
        typed(&odd, Format::R32Uint),
    ]);
    assert_eq!([0, 1, 2, 3].map(|view| heap.size(view, 0)), [5, 1, 20, 8].map(|n| [n, 0, 0, 0]));
    assert_eq!(heap.fetch(0, [4, 0, 0, 0], 0, 0), [24, 25, 26, 27]);
    assert_eq!(heap.fetch(0, [5, 0, 0, 0], 0, 0), [0; 4]);
    assert_eq!(heap.fetch(1, [0; 4], 0, 0)[1], 0x0f0e0d0c);
    assert_eq!(heap.fetch(1, [1, 0, 0, 0], 0, 0), [0; 4]);
    heap.write(0, [4, 0, 0, 0], [1, 2, 3, 4]);
    heap.write(0, [5, 0, 0, 0], [9; 4]);
    heap.write(1, [1, 0, 0, 0], [9; 4]);
    assert_eq!(contents(&words.memory)[23..29], [23, 1, 2, 3, 4, 28]);
    assert_eq!(heap.atomic(4, AtomicOp::Add, [0; 4], 1, 0), 0, "a word across two");
}

#[test]
fn sizes_are_the_views() {
    let [line, flat, deep, cube, sampled] = kinds().map(texture);
    let heap = Heap::of(&[&line, &flat, &deep, &cube, &sampled].map(whole));
    for (view, mip, size) in [
        (0, 0, [13, 1, 3, 4]),
        (0, 2, [3, 1, 3, 4]),
        (1, 1, [6, 3, 3, 4]),
        (1, 3, [1, 1, 3, 4]),
        (1, 4, [0, 0, 0, 4]),
        (2, 1, [6, 3, 2, 4]),
        (3, 0, [9, 9, 2, 4]),
        (4, 0, [13, 7, 2, 1]),
    ] {
        assert_eq!(heap.size(view, mip), size);
    }
}

/// WARP says 0 of a null view, and leaves lanes that do not run alone.
#[test]
fn samples_are_the_views() {
    let [flat, pair, many] = [1, 2, 8].map(|samples| texture(TextureDesc { samples, ..FLAT }));
    let null = ViewDesc::Null(Dimension::D2);
    let heap = Heap::of(&[whole(&flat), whole(&pair), whole(&many), null, typed(&buffer(16), Format::R32Uint)]);
    assert_eq!(heap.samples([0, 1, 2, 3, 4, 2, 2, 1]), [1, 2, 8, 0, 0, 8, 8, 7]);
}

/// The least mip counts from the view's first and goes before an exact one,
/// which HLSL cannot ask of WARP; the mip there would be does not change.
#[test]
fn least_mip_of_an_exact_one() {
    let texture = texture(TextureDesc { format: Format::R32Float, width: 16, height: 16, mips: 5, ..FLAT });
    for (mip, place) in texture.layout.mips.iter().enumerate() {
        for y in 0..16 >> mip {
            let row = &mut contents(&texture.memory)[(place.offset + y * place.row as u64) as usize..][..64 >> mip];
            row.as_chunks_mut::<4>().0.fill((mip as f32).to_le_bytes());
        }
    }
    let ViewDesc::Texture { texture, format, dimension, layer, layers, plane, swizzle, .. } = whole(&texture) else { unreachable!() };
    let heap = Heap::of(&[ViewDesc::Texture { texture, format, dimension, mip: 1, mips: 4, layer, layers, plane, swizzle, write: false }]);
    let linear = SamplerDesc { mip: opos_gputypes::Filter::Linear, max_lod: 2.5, ..point() };
    let sampler = pack_sampler(&linear, 0);
    let mut call = heap.call();
    call.samplers = sampler.as_ptr();
    let (zero, at, mut out) = ([0; LANES], [[0; LANES]; 4], [[7; LANES]; 4]);
    let mut lod = [zero; 7];
    lod[0] = [0.0, 0.0, 2.0, 9.0, 9.0, 9.0, 2.0, 2.0f32].map(f32::to_bits);
    lod[6] = [0.0, 1.25, 1.0, 1.0, 2.75, 7.0, f32::NAN, f32::INFINITY].map(f32::to_bits);
    let how = SampleHow { kind: 2 << 8 | 1 << 10, channel: 0, offset: [0; 3], reserved: 0 };
    // SAFETY: the heaps hold what is named.
    unsafe { (HELP.sample)(&call, &zero, &zero, &how, at.as_ptr(), lod.as_ptr(), std::ptr::null(), ALL, out.as_mut_ptr()) };
    assert_eq!(out[0].map(f32::from_bits), [1.0, 2.25, 3.0, 3.5, 3.75, 4.0, 1.0, 1.0]);
}

#[test]
fn null_views_are_empty() {
    let heap = Heap::of(&[ViewDesc::Null(Dimension::D2)]);
    let sampler = pack_sampler(&SamplerDesc { border: [1.0; 4], ..point() }, borders().add([1.0; 4]));
    let mut call = heap.call();
    call.samplers = sampler.as_ptr();
    let (zero, at, mut out) = ([0; LANES], [[0; LANES]; 6], [[7; LANES]; 4]);
    for kind in 0..3 {
        let how = SampleHow { kind, channel: 0, offset: [0; 3], reserved: 0 };
        // SAFETY: the heaps hold what is named.
        unsafe { (HELP.sample)(&call, &zero, &zero, &how, at.as_ptr(), at.as_ptr(), std::ptr::null(), ALL, out.as_mut_ptr()) };
        assert_eq!(out, [[0; LANES]; 4]);
    }
    heap.write(0, [0; 4], [1; 4]);
    assert_eq!((heap.fetch(0, [0; 4], 0, 0), heap.size(0, 0)), ([0; 4], [0; 4]));
    assert_eq!(heap.atomic(0, AtomicOp::Add, [0; 4], 1, 0), 0);
}

/// Whatever the coordinates, mips, slopes and samplers, nothing overflows and
/// nothing beside the texture is read: it is all zeros, between bytes that are
/// not.
#[test]
fn hostile_numbers_stay_inside() {
    use opos_gputypes::Compare;
    const GUARD: u64 = 1 << 16;
    let mut r = Random(5);
    let odd = |r: &mut Random| match r.below(8) {
        0 => [0, 1 << 31, 0x7f80_0000, 0xff80_0000, 0x7fc0_0000, 0x7f7f_ffff, 0xff7f_ffff, 1][r.below(8) as usize],
        1 => [1.0f32, -1.0, 0.5, 1e9, -1e9, 1e-30, 65536.0, 0.999_999_94][r.below(8) as usize].to_bits(),
        2 | 3 => r.word(),
        _ => r.between(-2.0, 2.0).to_bits(),
    };
    for desc in kinds().into_iter().filter(|d| d.samples == 1) {
        for format in [Format::Rgba8Unorm, Format::R32Float, Format::Bc7Unorm, Format::R16Uint] {
            if format == Format::Bc7Unorm && desc.dimension == Dimension::D1 {
                continue;
            }
            let desc = match format {
                Format::Bc7Unorm => TextureDesc { format, width: 12, height: 12, ..desc },
                _ => TextureDesc { format, ..desc },
            };
            let layout = layout(&desc).unwrap();
            let memory = memory(layout.size + 2 * GUARD);
            contents(&memory).fill(0x5a);
            contents(&memory)[GUARD as usize..][..layout.size as usize].fill(0);
            let texture = Texture { memory, offset: GUARD, desc, layout: Arc::new(layout) };
            let heap = Heap::of(&[whole(&texture)]);
            for _ in 0..3000 {
                let desc = hostile(&mut r, odd);
                let compared = desc.compare.is_some() && format != Format::R16Uint;
                let sampler = pack_sampler(&desc, borders().add([0.0; 4]));
                let mut call = heap.call();
                call.samplers = sampler.as_ptr();
                let kind = [0, 0, 1, 2][r.below(4) as usize] | r.below(4) << 8;
                let how = SampleHow { kind, channel: r.below(4), offset: [(); 3].map(|()| r.below(16) as i32 - 8), reserved: 0 };
                let at: [Lanes; 4] = [(); 4].map(|()| std::array::from_fn(|_| odd(&mut r)));
                let lod: [Lanes; 6] = [(); 6].map(|()| std::array::from_fn(|_| odd(&mut r)));
                let with: Lanes = std::array::from_fn(|_| odd(&mut r));
                let compare = if compared { &raw const with } else { std::ptr::null() };
                let mut out = [[7; LANES]; 4];
                let zero = [0; LANES];
                // SAFETY: the heaps hold what is named.
                unsafe { (HELP.sample)(&call, &zero, &zero, &how, at.as_ptr(), lod.as_ptr(), compare, ALL, out.as_mut_ptr()) };
                if kind & 255 == 2 {
                    continue; // mips, not texels
                }
                let known = |v: u32| if compared { (0.0..=1.0).contains(&f32::from_bits(v)) } else { v == 0 };
                let alpha = [0, 1, 1f32.to_bits()];
                for v in out.as_flattened() {
                    assert!(known(*v) || alpha.contains(v), "{:?} {format:?} {kind:#x} {v:#x}", heap.size(0, 0));
                }
            }
            for _ in 0..2000 {
                let at = [(); 4].map(|()| if r.below(2) == 0 { r.word() } else { r.below(20) });
                let (mip, sample) = (if r.below(4) == 0 { r.word() } else { r.below(5) }, r.word() >> r.below(33).min(31));
                let texel = heap.fetch(0, at, mip, sample);
                assert_eq!(texel[..3], [0; 3]);
                heap.size(0, mip);
            }
        }
    }
    fn hostile(r: &mut Random, odd: impl Fn(&mut Random) -> u32) -> SamplerDesc {
        use opos_gputypes::{Filter, Wrap::*};
        let filter = |r: &mut Random| if r.below(3) == 0 { Filter::Point } else { Filter::Linear };
        let number = |r: &mut Random| f32::from_bits(odd(r));
        SamplerDesc {
            min: filter(r),
            mag: filter(r),
            mip: filter(r),
            anisotropy: [1, 1, 2, 16, 0, u32::MAX][r.below(6) as usize],
            wrap: [(); 3].map(|()| [Repeat, Mirror, Clamp, Border, MirrorOnce][r.below(5) as usize]),
            bias: number(r),
            min_lod: number(r),
            max_lod: number(r),
            compare: (r.below(3) == 0).then_some(Compare::LessEqual),
            border: [0.0; 4],
        }
    }
}

fn point() -> SamplerDesc {
    use opos_gputypes::{Filter, Wrap};
    SamplerDesc {
        min: Filter::Point,
        mag: Filter::Point,
        mip: Filter::Point,
        anisotropy: 1,
        wrap: [Wrap::Clamp; 3],
        bias: 0.0,
        min_lod: 0.0,
        max_lod: 100.0,
        compare: None,
        border: [0.0; 4],
    }
}

/// Lanes may name different views; the dead ones stay as they were.
#[test]
fn lanes_are_on_their_own() {
    let views: Vec<Buffer> = (0..3u8).map(|i| {
        let one = buffer(8);
        contents(&one.memory).fill(i + 1);
        one
    }).collect();
    let heap = Heap::of(&views.iter().map(|b| typed(b, Format::R8Uint)).collect::<Vec<_>>());
    let (view, at, mut out) = ([0, 1, 2, 0, 0, 2, 2, 1], [[0; LANES]; 4], [[7; LANES]; 4]);
    // SAFETY: the heap holds the views named.
    unsafe { (HELP.fetch)(&heap.call(), &view, at.as_ptr(), std::ptr::null(), std::ptr::null(), 0b1011_0111, out.as_mut_ptr()) };
    assert_eq!(out[0], [1, 2, 3, 7, 1, 3, 7, 2]);
    // A view's number that no view has, in a dead lane, is never looked at.
    let view: Lanes = [0, u32::MAX, 1, 2, u32::MAX, 0, 0, 0];
    unsafe { (HELP.fetch)(&heap.call(), &view, at.as_ptr(), std::ptr::null(), std::ptr::null(), 0b1101, out.as_mut_ptr()) };
    assert_eq!(out[0][..4], [1, 2, 2, 3]);
}

#[test]
fn planes_and_channels_are_picked() {
    let both = texture(TextureDesc { format: Format::D32FloatS8, ..FLAT });
    let mut texel = [0; 8];
    store(Format::D32FloatS8, [0.25f32.to_bits(), 200, 0, 0], &mut texel);
    contents(&both.memory)[..8].copy_from_slice(&texel);
    let color = texture(TextureDesc { format: Format::Rgba8Uint, ..FLAT });
    contents(&color.memory)[..4].copy_from_slice(&[1, 2, 3, 4]);
    let seen = |of: &Texture, to: Format, part: u8, order: [u8; 4]| {
        let mut view = whole(of);
        if let ViewDesc::Texture { format, plane, swizzle, .. } = &mut view {
            (*format, *plane, *swizzle) = (to, part, order);
        }
        Heap::of(&[view]).fetch(0, [0; 4], 0, 0)
    };
    let one = 1f32.to_bits();
    let plain = [0, 1, 2, 3];
    assert_eq!(seen(&both, Format::D32FloatS8, 0, plain), [0.25f32.to_bits(), 0, 0, one]);
    assert_eq!(seen(&both, Format::D32FloatS8, 1, plain), [0, 200, 0, 1]);
    assert_eq!(seen(&both, Format::X32G8Uint, 1, [1, 1, 4, 5]), [200, 200, 0, 1]);
    assert_eq!(seen(&color, Format::Rgba8Uint, 0, [3, 2, 1, 0]), [4, 3, 2, 1]);
    assert_eq!(seen(&color, Format::Rgba8Sint, 0, [0, 4, 5, 0]), [1, 0, 1, 1]);
}

#[test]
fn views_refuse_what_is_not_there() {
    let flat = texture(TextureDesc { layers: 6, mips: 2, ..FLAT });
    type Change = fn(&mut ViewDesc);
    let mut refused = vec![];
    macro_rules! change {
        ($field:ident, $value:expr) => {
            refused.push((stringify!($field), (|v| if let ViewDesc::Texture { $field, .. } = v { *$field = $value }) as Change))
        };
    }
    change!(format, Format::R16Uint);
    change!(format, Format::Unknown);
    change!(format, Format::Bc1Unorm);
    change!(dimension, Dimension::D3);
    change!(dimension, Dimension::D1);
    change!(dimension, Dimension::Cube);
    change!(mip, 1);
    change!(mips, 0);
    change!(mip, u32::MAX);
    change!(layer, 1);
    change!(layer, u32::MAX);
    change!(layers, 0);
    change!(plane, 1);
    change!(swizzle, [0, 1, 2, 6]);
    for (name, change) in refused {
        let mut view = whole(&flat);
        change(&mut view);
        assert!(matches!(pack_view(&view), Err(Error::Invalid(_))), "{name}");
    }
    let beyond = Texture { offset: 64, ..flat.clone() };
    assert!(pack_view(&whole(&beyond)).is_err());
    let words = buffer(64);
    assert!(pack_view(&typed(&Buffer { offset: 8, ..words.clone() }, Format::R32Uint)).is_err());
    assert!(pack_view(&typed(&Buffer { offset: u64::MAX, ..words.clone() }, Format::R32Uint)).is_err());
    assert!(pack_view(&typed(&words, Format::Bc1Unorm)).is_err());
}

#[test]
fn borders_are_kept_once() {
    let color = |i: u32| [i as f32 + 0.5, 0.0, -0.0, f32::NAN];
    let all: Vec<Vec<u32>> = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..4).map(|_| scope.spawn(|| (0..700).map(|i| borders().add(color(i))).collect())).collect();
        threads.into_iter().map(|t| t.join().unwrap()).collect()
    });
    assert!(all.iter().all(|one| *one == all[0]));
    for (i, &index) in all[0].iter().enumerate() {
        assert_eq!(borders().get(index).map(f32::to_bits), color(i as u32).map(f32::to_bits));
    }
    assert_eq!(borders().get(u32::MAX), [0.0; 4]);
}
