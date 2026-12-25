//! Sampling, gathering and fetching through [`HELP`], against WARP.

mod record;

use opos_gputypes::{Compare, Dimension, Filter, Memory, SamplerDesc, Texture, TextureDesc, ViewDesc, Wrap, usage};
use opos_shader::run::{Call, LANES, Lanes, SampleHow};
use opos_texture::{HELP, Kind, blocks, borders, bytes, from_number, kind, layout, pack_sampler, pack_view, store};
use record::{Random, Record};
use std::sync::Arc;

const LEVEL: i32 = 0;
const AUTO: i32 = 1;
const BIAS: i32 = 2;
const GRAD: i32 = 3;
const LODS: i32 = 4;
const GATHER: i32 = 5;
const FETCH: i32 = 6;

/// `Case` in `windows/warp.cpp`.
#[derive(Debug)]
struct Case {
    dimension: i32,
    format: i32,
    size: [i32; 3],
    layers: i32,
    mips: i32,
    how: i32,
    channel: i32,
    filters: [i32; 3], // min, mag, mip
    anisotropy: i32,
    wrap: [i32; 3],
    compare: i32,
    offset: [i32; 3],
    lod: [f32; 3], // bias, least, most
    border: [f32; 4],
    range: f32,
    reach: f32,
    /// Each pixel has a least mip, and only red was recorded.
    raised: bool,
    first: i32, // mip of the view
}

impl Case {
    fn read(bytes: &[u8]) -> Case {
        let i = |at: usize| i32::from_le_bytes(bytes[at * 4..][..4].try_into().unwrap());
        let three = |at: usize| [i(at), i(at + 1), i(at + 2)];
        let f = |at: usize| f32::from_bits(i(at) as u32);
        // The last two are only in `least.bin`.
        let raised = bytes.len() == 31 * 4;
        assert!(raised || bytes.len() == 29 * 4);
        Case {
            dimension: i(0),
            format: i(1),
            size: three(2),
            layers: i(5),
            mips: i(6),
            how: i(7),
            channel: i(8),
            filters: three(9),
            anisotropy: i(12),
            wrap: three(13),
            compare: i(16),
            offset: three(17),
            lod: [f(20), f(21), f(22)],
            border: [f(23), f(24), f(25), f(26)],
            range: f(27),
            reach: f(28),
            raised,
            first: if raised { i(30) } else { 0 },
        }
    }

    fn dimension(&self) -> Dimension {
        [Dimension::D1, Dimension::D2, Dimension::D3, Dimension::Cube][if self.dimension == 6 { 3 } else { self.dimension as usize - 1 }]
    }

    fn sampler(&self) -> SamplerDesc {
        use Compare::*;
        let filter = |linear: i32| if linear != 0 { Filter::Linear } else { Filter::Point };
        SamplerDesc {
            min: filter(self.filters[0]),
            mag: filter(self.filters[1]),
            mip: filter(self.filters[2]),
            anisotropy: self.anisotropy as u32,
            wrap: self.wrap.map(|w| [Wrap::Repeat, Wrap::Mirror, Wrap::Clamp, Wrap::Border, Wrap::MirrorOnce][w as usize - 1]),
            bias: self.lod[0],
            min_lod: self.lod[1],
            max_lod: self.lod[2],
            compare: (self.compare != 0)
                .then(|| [Never, Less, Equal, LessEqual, Greater, NotEqual, GreaterEqual, Always][self.compare as usize - 1]),
            border: self.border,
        }
    }

    /// The texture `content` makes, and what holds its memory.
    fn texture(&self, r: &mut Random) -> (Texture, Vec<u64>) {
        let format = from_number(self.format as u16);
        let [width, height, depth] = self.size.map(|s| s as u32);
        let desc = TextureDesc {
            dimension: self.dimension(),
            format,
            width,
            height,
            depth,
            layers: self.layers as u32,
            mips: self.mips as u32,
            samples: 1,
            usage: usage::SAMPLED,
        };
        let layout = layout(&desc).unwrap();
        let mut memory = vec![0u64; layout.size as usize / 8];
        let base = memory.as_mut_ptr().cast::<u8>();
        let place = unsafe { std::slice::from_raw_parts_mut(base, layout.size as usize) };
        let (side, size) = (blocks(format), bytes(format));
        for layer in 0..desc.layers {
            for (mip, at) in layout.mips.iter().enumerate() {
                let [x, y] = [width, height].map(|s| (s >> mip).max(1).div_ceil(side));
                let z = (depth >> mip).max(1);
                let data: Vec<u8> = (0..(x * y * z * size).div_ceil(4))
                    .flat_map(|_| {
                        let v = r.word();
                        match self.format {
                            2 | 16 | 41 => ((v >> 16) as f32 / 65536.0).to_bits(),
                            10 | 54 => v & 0x3bff_3bff,
                            26 => v & !0x0802_0040,
                            _ => v,
                        }
                        .to_le_bytes()
                    })
                    .collect();
                for (i, row) in data.chunks((x * size) as usize).take((y * z) as usize).enumerate() {
                    let (z, y) = (i as u32 / y, i as u32 % y);
                    let to = layer as u64 * layout.layer + at.offset + z as u64 * at.slice + y as u64 * at.row as u64;
                    place[to as usize..][..row.len()].copy_from_slice(row);
                }
            }
        }
        let memory_of = Memory { handle: 0, size: layout.size, cpu: base, address: base as u64, owner: None };
        (Texture { memory: Arc::new(memory_of), offset: 0, desc, layout: Arc::new(layout) }, memory)
    }

    /// `places` in `windows/warp.cpp`: four times four numbers a pixel.
    fn places(&self, r: &mut Random) -> Vec<[[f32; 4]; 4]> {
        let cube = self.dimension == 6;
        let side = self.size.map(|s| s as f32);
        let axes = if cube { 3 } else { self.dimension as usize };
        let mut out = vec![[[0.0; 4]; 4]; WIDE * HIGH];
        for q in 0..WIDE * HIGH / 4 {
            let (mut first, mut by) = ([0.0f32; 3], [[0.0f32; 3]; 2]);
            let edge = r.below(2) != 0;
            let tie = cube && r.below(8) == 0;
            for first in &mut first[..axes] {
                if cube {
                    *first = if edge { r.between(0.875, 1.0) } else { r.between(0.0, 1.0) };
                    if r.below(2) != 0 {
                        *first = -*first;
                    }
                    if edge && r.below(3) == 0 {
                        *first = r.between(-1.0, 1.0);
                    }
                    if tie && r.below(4) != 0 {
                        *first = if *first < 0.0 { -1.0 } else { 1.0 };
                    }
                } else {
                    *first = r.between(-self.range, 1.0 + self.range);
                }
            }
            for by in &mut by {
                let reach = if tie { 0.0 } else { (1 << r.below(self.reach as u32 + 1)) as f32 * 0.5 };
                for i in 0..axes {
                    by[i] = r.between(-1.0, 1.0) * reach / if cube { side[0] * 0.5 } else { side[i] };
                }
            }
            let layers = if cube { self.layers / 6 } else { self.layers };
            let layer = r.between(-1.0, layers as f32 + 0.5);
            for lane in 0..4 {
                let p = &mut out[pixel(q, lane)];
                for i in 0..axes {
                    let mut at = first[i];
                    if lane & 1 != 0 {
                        at += by[0][i];
                    }
                    if lane >> 1 != 0 {
                        at += by[1][i];
                    }
                    (p[0][i], p[1][i], p[2][i]) = (at, by[0][i], by[1][i]);
                }
                p[0][3] = layer;
                p[1][3] = r.between(-1.0, self.mips as f32 + 0.5);
                p[2][3] = r.between(-0.25, 1.25);
                if self.how == FETCH {
                    for i in 0..3 {
                        p[0][i] = (r.below(side[i] as u32 + 4) as i32 - 2) as f32;
                    }
                    p[0][3] = (r.below(self.layers as u32 + 2) as i32 - 1) as f32;
                    p[1][3] = (r.below(self.mips as u32 + 2) as i32 - 1) as f32;
                }
            }
        }
        if self.raised {
            const ODD: [f32; 6] = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 8388608.0, 100.0, 0.001];
            for p in &mut out {
                let k = r.below(24) as usize;
                p[3][0] = if k < 6 { ODD[k] } else { r.between(-1.0, self.mips as f32 + 0.5) };
            }
        }
        out
    }

    /// What this crate answers, pixel by pixel.
    fn answer(&self, r: &mut Random) -> Vec<[f32; 4]> {
        let (texture, _memory) = self.texture(r);
        let whole = kind(texture.desc.format) != Kind::Float;
        let first = self.first as u32;
        let view = pack_view(&ViewDesc::Texture {
            format: texture.desc.format,
            dimension: texture.desc.dimension,
            mip: first,
            mips: texture.desc.mips - first,
            layer: 0,
            layers: if self.dimension == 3 { (texture.desc.depth >> first).max(1) } else { texture.desc.layers },
            texture,
            plane: 0,
            swizzle: [0, 1, 2, 3],
            write: false,
        })
        .unwrap();
        let sampler = pack_sampler(&self.sampler(), borders().add(self.border));
        let places = self.places(r);
        let mut out = vec![[0.0; 4]; places.len()];
        let mut call: Call = unsafe { std::mem::zeroed() };
        (call.views, call.samplers) = (view.as_ptr(), sampler.as_ptr());
        let how = SampleHow {
            kind: match self.how {
                AUTO => 0,
                BIAS => 1 << 8,
                GRAD => 3 << 8,
                LODS => 2,
                GATHER => 1,
                LEVEL | FETCH => 2 << 8,
                how => panic!("{how}"),
            } | (self.raised as u32) << 10,
            channel: self.channel as u32,
            offset: self.offset,
            reserved: 0,
        };
        for pair in 0..places.len() / LANES {
            let lane = |lane: usize| pixel(pair * 2 + lane / 4, lane % 4);
            let lanes = |part: usize, i: usize| -> Lanes { std::array::from_fn(|l| places[lane(l)][part][i].to_bits()) };
            let at: [Lanes; 4] = std::array::from_fn(|i| lanes(0, i));
            let mut lod: [Lanes; 7] = std::array::from_fn(|i| lanes(1 + i / 3, i % 3));
            if self.how != GRAD {
                // A comparison has no mip of its own here: the first.
                lod[0] = if self.compare != 0 { [0; LANES] } else { lanes(1, 3) };
            }
            let with = lanes(2, 3);
            let compare: *const Lanes = if self.compare != 0 { &with } else { std::ptr::null() };
            let mut answer = [[0; LANES]; 4];
            let zero = [0; LANES];
            unsafe {
                if self.how == FETCH {
                    let whole = |l: Lanes| l.map(|v| f32::from_bits(v) as i32 as u32);
                    let at = at.map(whole);
                    (HELP.fetch)(&call, &zero, at.as_ptr(), &whole(lod[0]), &zero, 0xff, answer.as_mut_ptr());
                } else {
                    (HELP.sample)(&call, &zero, &zero, &how, at.as_ptr(), lod.as_ptr(), compare, 0xff, answer.as_mut_ptr());
                }
            }
            for l in 0..LANES {
                out[lane(l)] = answer.map(|v| if whole { v[l] as f32 } else { f32::from_bits(v[l]) });
            }
        }
        out
    }
}

const WIDE: usize = 64;
const HIGH: usize = 8;

/// The pixel of a quad's lane.
fn pixel(quad: usize, lane: usize) -> usize {
    (quad / (WIDE / 2) * 2 + (lane >> 1)) * WIDE + quad % (WIDE / 2) * 2 + (lane & 1)
}

/// How far two answers may lie apart: 1 in 255, or 1/255 below 1.
fn near(a: f32, b: f32, spare: f32) -> bool {
    a == b || (a.is_nan() && b.is_nan()) || (a - b).abs() <= b.abs().max(1.0) * (1.0 / 255.0 + spare)
}

#[test]
fn samples_are_warps() {
    assert!(compare("samples.bin", 3000) > 150);
}

/// A least mip for each lane, with every way to choose a mip that HLSL has.
#[test]
fn least_mips_are_warps() {
    assert_eq!(compare("least.bin", 5000), 18);
}

/// The number of cases in `file`, all of them right.
fn compare(file: &str, seed: u64) -> usize {
    let record = Record::open(file);
    let mut wrong = Vec::new();
    let count = record.names().filter(|n| n.starts_with("case")).count();
    for i in 0..count {
        let case = Case::read(record.bytes(&format!("case {i}")));
        let mut r = Random(seed + i as u64);
        let mine = case.answer(&mut r).concat();
        let mine: Vec<f32> = if case.raised { mine.into_iter().step_by(4).collect() } else { mine };
        let channels = if case.raised { 1 } else { 4 };
        let name = format!("values {i}");
        // Halves were rounded towards zero, by less than 1 in 1024.
        let (theirs, spare) = if record.whole { (record.floats(&name), 0.0) } else { (record.halves(&name), 1.0 / 1024.0) };
        let theirs = theirs.concat();
        assert_eq!(mine.len(), theirs.len());
        let pixels = mine.chunks(channels).zip(theirs.chunks(channels));
        // Points and fetched texels are whole texels: the very bits.
        let exact = case.how == FETCH || case.how == GATHER || (case.filters == [0; 3] && case.anisotropy == 1);
        let same = |a: f32, b: f32| {
            let half = |v: f32| {
                let mut texel = [0; 2];
                store(opos_gputypes::Format::R16Float, [v.to_bits(); 4], &mut texel);
                texel
            };
            if record.whole { a.to_bits() == b.to_bits() } else { half(a) == half(b) }
        };
        let right = |a: f32, b: f32| if exact { same(a, b) } else { near(a, b, spare) };
        let bad: Vec<_> = pixels.enumerate().filter(|(_, (a, b))| !a.iter().zip(*b).all(|(a, b)| right(*a, *b))).collect();
        if !bad.is_empty() {
            let mut text = format!("case {i}: {} of {} differ, {case:?}", bad.len(), mine.len() / channels);
            let places = {
                let mut r = Random(seed + i as u64);
                case.texture(&mut r);
                case.places(&mut r)
            };
            for (p, (mine, theirs)) in bad.iter().take(3) {
                text += &format!("\n  {p}: {mine:?} here, {theirs:?} in WARP, at {:?}", places[*p]);
            }
            wrong.push(text);
        }
    }
    assert!(wrong.is_empty(), "{} of {count} cases\n{}", wrong.len(), wrong.join("\n"));
    count
}
