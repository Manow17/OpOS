//! Copies, fills, clears and resolves of random parts of random textures,
//! against plain loops over texels whose addresses are worked out here. The
//! whole memory is compared, so a byte written beside the area is seen.

mod common;

use common::*;
use opos_gpu::Hold;
use opos_gputypes::Format::*;
use opos_gputypes::*;
use opos_texture::{blocks, bytes as texel_bytes};

const COLORS: &[Format] = &[R8Unorm, Rg8Uint, B5g6r5Unorm, Rgba8Unorm, Rgba8Srgb, Rgb10a2Unorm, Rgba16Float, Rg32Uint, Rgb32Float, Rgba32Float];
const BLOCKS: &[Format] = &[Bc1Unorm, Bc3Srgb, Bc4Snorm, Bc7Unorm];
const DEPTHS: &[Format] = &[D16Unorm, D32Float, D24UnormS8, D32FloatS8];

/// The bytes of a plane in its texel, and what a buffer has for one.
fn plane(format: Format, plane: u8) -> (usize, usize, usize) {
    match (format, plane) {
        (D24UnormS8, 0) => (0, 3, 4),
        (D24UnormS8, 1) => (3, 1, 1),
        (D32FloatS8, 0) => (0, 4, 4),
        (D32FloatS8, 1) => (4, 1, 1),
        _ => (0, texel_bytes(format) as usize, texel_bytes(format) as usize),
    }
}

/// Where a texel (block, sample) of a part starts in the texture's memory.
fn place(p: &Part, x: u32, y: u32, z: u32) -> usize {
    let (t, mip) = (&p.texture, &p.texture.layout.mips[p.mip as usize]);
    let row = u64::from(y) * u64::from(mip.row) + u64::from(x * texel_bytes(t.desc.format));
    (t.offset + u64::from(p.layer) * t.layout.layer + mip.offset + u64::from(z) * mip.slice + row) as usize
}

fn mip_size(p: &Part) -> [u32; 3] {
    let d = &p.texture.desc;
    [d.width, d.height, d.depth].map(|s| (s >> p.mip).max(1))
}

fn random_desc(r: &mut Random, format: Format, usage: u32) -> TextureDesc {
    let block = blocks(format);
    let dimension = if usage & usage::DEPTH != 0 { Dimension::D2 } else { r.pick(&[Dimension::D2, Dimension::D3, Dimension::Cube]) };
    let [mut width, mut height] = [0; 2].map(|_: u32| r.from(1, 24) * block);
    let (mut depth, mut layers) = (1, r.from(1, 3));
    match dimension {
        Dimension::D3 => (depth, layers) = (r.from(1, 9), 1),
        Dimension::Cube => (height, layers) = (width, 6),
        _ => {}
    }
    if usage & usage::DEPTH != 0 {
        (width, height) = (r.from(1, 60), r.from(1, 40));
    }
    let mips = r.from(1, 32 - width.max(height).max(depth).leading_zeros());
    TextureDesc { dimension, format, width, height, depth, layers, mips, samples: 1, usage }
}

fn random_part(r: &mut Random, t: &Texture) -> Part {
    let stencil = matches!(t.desc.format, D24UnormS8 | D32FloatS8);
    part(t, r.below(t.desc.mips), r.below(t.desc.layers), if stencil { r.below(2) as u8 } else { 0 })
}

/// A range on one side: whole blocks, or up to the mip's end.
fn random_side(r: &mut Random, size: u32, block: u32) -> (u32, u32) {
    let count = size.div_ceil(block);
    let from = r.below(count);
    let to = r.from(from + 1, count);
    (from * block, (to * block).min(size))
}

fn random_area(r: &mut Random, p: &Part) -> Area {
    let ([w, h, d], block) = (mip_size(p), blocks(p.texture.desc.format));
    let ((x0, x1), (y0, y1), (z0, z1)) = (random_side(r, w, block), random_side(r, h, block), random_side(r, d, 1));
    Area { x0, y0, z0, x1, y1, z1 }
}

/// Every block of an area: its place from the area's start, in blocks.
fn each(a: &Area, block: u32) -> impl Iterator<Item = (u32, u32, u32)> {
    let (w, h, d) = ((a.x1 - a.x0).div_ceil(block), (a.y1 - a.y0).div_ceil(block), a.z1 - a.z0);
    (0..d).flat_map(move |z| (0..h).flat_map(move |y| (0..w).map(move |x| (x, y, z))))
}

#[test]
fn buffers_to_textures_and_back() {
    let rig = Rig::new();
    let mut r = Random(1);
    for turn in 0..400 {
        let (list, usage) = r.pick(&[(COLORS, usage::SAMPLED), (BLOCKS, usage::SAMPLED), (DEPTHS, usage::DEPTH)]);
        let format = r.pick(list);
        let texture = rig.texture(random_desc(&mut r, format, usage));
        r.fill(bytes_mut(&texture.memory));
        let p = random_part(&mut r, &texture);
        let area = random_area(&mut r, &p);
        let (block, (first, count, step)) = (blocks(format), plane(format, p.plane));
        let align = if step == 12 { 4 } else { step as u32 };
        let (wide, high) = ((area.x1 - area.x0).div_ceil(block), (area.y1 - area.y0).div_ceil(block));
        let row = wide * step as u32 + r.below(5) * align;
        let slice = row * high + r.below(3) * align;
        let offset = r.below(4) * align;
        let mut buffer = rig.device.buffer(u64::from(offset + slice * (area.z1 - area.z0))).unwrap();
        (buffer.offset, buffer.size) = (offset.into(), buffer.size - u64::from(offset));
        r.fill(bytes_mut(&buffer.memory));
        let up = r.below(2) == 0;
        let (mut want_texture, mut want_buffer) = (bytes(&texture.memory).to_vec(), bytes(&buffer.memory).to_vec());
        for (x, y, z) in each(&area, block) {
            let t = place(&p, area.x0 / block + x, area.y0 / block + y, area.z0 + z) + first;
            let b = (offset + z * slice + y * row) as usize + x as usize * step;
            if up {
                want_texture[t..t + count].copy_from_slice(&want_buffer[b..b + count]);
            } else {
                want_buffer[b..b + step].fill(0);
                want_buffer[b..b + count].copy_from_slice(&want_texture[t..t + count]);
            }
        }
        rig.one(if up {
            Command::Upload { from: buffer.clone(), row, slice, to: p.clone(), area }
        } else {
            Command::Download { from: p.clone(), area, to: buffer.clone(), row, slice }
        });
        assert!(bytes(&texture.memory) == want_texture, "turn {turn}: the texture, {format:?} {area:?} plane {} up {up}", p.plane);
        assert!(bytes(&buffer.memory) == want_buffer, "turn {turn}: the buffer, {format:?} {area:?} plane {} up {up}", p.plane);
    }
}

#[test]
fn textures_to_textures() {
    let rig = Rig::new();
    let mut r = Random(2);
    for turn in 0..400 {
        let list = r.pick(&[COLORS, BLOCKS]);
        let format = r.pick(list);
        let block = blocks(format);
        let [from, to] = [0; 2].map(|_| {
            let texture = rig.texture(random_desc(&mut r, format, usage::SAMPLED));
            r.fill(bytes_mut(&texture.memory));
            random_part(&mut r, &texture)
        });
        // As much of a random area as fits at a random place, in whole blocks.
        let mut area = random_area(&mut r, &from);
        let ([w, h, d], [fw, fh, _]) = (mip_size(&to), mip_size(&from));
        let at = [r.below(w.div_ceil(block)) * block, r.below(h.div_ceil(block)) * block, r.below(d)];
        let fit = |from: u32, end: u32, at: u32, size: u32, all: u32| {
            let most = (size.next_multiple_of(block) - at) / block;
            (from + (end - from).div_ceil(block).min(most) * block).min(all)
        };
        area.x1 = fit(area.x0, area.x1, at[0], w, fw);
        area.y1 = fit(area.y0, area.y1, at[1], h, fh);
        area.z1 = area.z1.min(area.z0 + d - at[2]);
        let mut want = bytes(&to.texture.memory).to_vec();
        let source = bytes(&from.texture.memory).to_vec();
        let count = texel_bytes(format) as usize;
        for (x, y, z) in each(&area, block) {
            let f = place(&from, area.x0 / block + x, area.y0 / block + y, area.z0 + z);
            let t = place(&to, at[0] / block + x, at[1] / block + y, at[2] + z);
            want[t..t + count].copy_from_slice(&source[f..f + count]);
        }
        rig.one(Command::CopyTexture { from: from.clone(), area, to: to.clone(), at });
        assert!(bytes(&to.texture.memory) == want, "turn {turn}: {format:?} {area:?} to {at:?}");
        assert!(bytes(&from.texture.memory) == source, "turn {turn}: the source changed");
    }
}

/// One plane of depth and stencil, and every sample, are copied whole.
#[test]
fn planes_and_samples() {
    let rig = Rig::new();
    let mut r = Random(3);
    for format in [D24UnormS8, D32FloatS8, D32Float, Rgba8Unorm, Rgba16Float] {
        for samples in [1, 2, 4, 8] {
            for p in 0..if matches!(format, D24UnormS8 | D32FloatS8) { 2 } else { 1 } {
                let usage = if DEPTHS.contains(&format) { usage::DEPTH } else { usage::TARGET };
                let desc = TextureDesc { samples, ..flat(format, 21, 13, usage) };
                let [from, to] = [0; 2].map(|_| {
                    let t = rig.texture(desc);
                    r.fill(bytes_mut(&t.memory));
                    t
                });
                let (first, count, _) = plane(format, p);
                let mut want = bytes(&to.memory).to_vec();
                for (x, y) in (0..13).flat_map(|y| (0..21 * samples).map(move |x| (x, y))) {
                    let at = place(&part(&to, 0, 0, 0), x, y, 0) + first;
                    want[at..at + count].copy_from_slice(&bytes(&from.memory)[at..at + count]);
                }
                let area = Area { x0: 0, y0: 0, z0: 0, x1: 21, y1: 13, z1: 1 };
                rig.one(Command::CopyTexture { from: part(&from, 0, 0, p), area, to: part(&to, 0, 0, p), at: [0; 3] });
                assert!(bytes(&to.memory) == want, "{format:?}, {samples} samples, plane {p}");
            }
        }
    }
}

#[test]
fn buffers() {
    let rig = Rig::new();
    let mut r = Random(4);
    // The longest take the crew's threads.
    for size in [4, 8, 60, 4096, 65536, 65540, 1 << 20, (3 << 20) + 12] {
        let [from, to] = [0; 2].map(|_| {
            let mut b = rig.device.buffer(size + 64).unwrap();
            r.fill(bytes_mut(&b.memory));
            (b.offset, b.size) = (u64::from(r.below(8)) * 4, size);
            b
        });
        let mut want = bytes(&to.memory).to_vec();
        want[to.offset as usize..][..size as usize].copy_from_slice(&read(&from));
        rig.one(Command::CopyBuffer { from, to: to.clone() });
        assert!(bytes(&to.memory) == want, "a copy of {size} bytes");
        for value in [0, 0x0101_0101, 0x1234_5678] {
            want[to.offset as usize..][..size as usize].chunks_mut(4).for_each(|w| w.copy_from_slice(&u32::to_le_bytes(value)));
            rig.one(Command::FillBuffer { to: to.clone(), value });
            assert!(bytes(&to.memory) == want, "a fill of {size} bytes with {value:#x}");
        }
    }
}

fn random_rectangles(r: &mut Random, [w, h, _]: [u32; 3]) -> Vec<[i32; 4]> {
    (0..r.below(4))
        .map(|_| {
            let ((x0, x1), (y0, y1)) = (random_side(r, w, 1), random_side(r, h, 1));
            [x0, y0, x1, y1].map(|n| n as i32)
        })
        .collect()
}

/// The parts of `target` a clear reaches, with the first texel of each pixel's
/// samples; the slices of a volume are its layers.
fn cleared(target: &Attachment, areas: &[[i32; 4]]) -> Vec<usize> {
    let p = &target.part;
    let [w, h, _] = mip_size(p);
    let (samples, deep) = (p.texture.desc.samples, p.texture.desc.dimension == Dimension::D3);
    let inside = |x: u32, y: u32| areas.is_empty() || areas.iter().any(|a| (a[0]..a[2]).contains(&(x as i32)) && (a[1]..a[3]).contains(&(y as i32)));
    let mut out = Vec::new();
    for layer in p.layer..p.layer + target.layers {
        let (p, z) = if deep { (Part { layer: 0, ..p.clone() }, layer) } else { (Part { layer, ..p.clone() }, 0) };
        for (x, y) in (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).filter(|&(x, y)| inside(x, y)) {
            out.extend((0..samples).map(|s| place(&p, x * samples + s, y, z)));
        }
    }
    out
}

#[test]
fn clears_of_color() {
    let rig = Rig::new();
    let mut r = Random(5);
    // What each format makes of (0.25, 1, -3, 0.5): worked out by hand.
    let cases: &[(Format, &[u8])] = &[
        (R8Unorm, &[64]),
        (Rgba8Unorm, &[64, 255, 0, 128]),
        (Rgba8Srgb, &[137, 255, 0, 128]),
        (Bgra8Unorm, &[0, 255, 64, 128]),
        (Rgba8Sint, &[0, 1, 0xFD, 0]),
        (Rgba8Uint, &[0, 1, 0, 0]),
        (R32Uint, &[0, 0, 0, 0]),
        (Rg32Sint, &[0, 0, 0, 0, 1, 0, 0, 0]),
        (Rgba16Float, &[0, 0x34, 0, 0x3C, 0, 0xC2, 0, 0x38]),
        (Rgba32Float, &[0, 0, 0x80, 0x3E, 0, 0, 0x80, 0x3F, 0, 0, 0x40, 0xC0, 0, 0, 0, 0x3F]),
    ];
    for turn in 0..300 {
        let (format, value) = r.pick(cases);
        let mut desc = random_desc(&mut r, format, usage::TARGET);
        if desc.dimension == Dimension::D2 && desc.mips == 1 {
            desc.samples = r.pick(&[1, 2, 4, 8]);
        }
        let texture = rig.texture(desc);
        r.fill(bytes_mut(&texture.memory));
        let mut p = random_part(&mut r, &texture);
        let all = if desc.dimension == Dimension::D3 { mip_size(&p)[2] } else { desc.layers };
        p.layer = r.below(all);
        let target = Attachment { layers: r.from(1, all - p.layer), format, part: p };
        let areas = random_rectangles(&mut r, mip_size(&target.part));
        let mut want = bytes(&texture.memory).to_vec();
        for at in cleared(&target, &areas) {
            want[at..at + value.len()].copy_from_slice(value);
        }
        rig.one(Command::ClearColor { target, color: [0.25, 1.0, -3.0, 0.5], areas: areas.clone() });
        assert!(bytes(&texture.memory) == want, "turn {turn}: {desc:?} {areas:?}");
    }
}

#[test]
fn clears_of_depth() {
    let rig = Rig::new();
    let mut r = Random(6);
    for turn in 0..200 {
        let format = r.pick(DEPTHS);
        let has_stencil = matches!(format, D24UnormS8 | D32FloatS8);
        let desc = random_desc(&mut r, format, usage::DEPTH);
        let texture = rig.texture(desc);
        r.fill(bytes_mut(&texture.memory));
        let part = part(&texture, r.below(desc.mips), r.below(desc.layers), 0);
        let target = Attachment { layers: r.from(1, desc.layers - part.layer), format, part };
        let areas = random_rectangles(&mut r, mip_size(&target.part));
        let (depth, stencil) = if has_stencil { r.pick(&[(Some(0.5), None), (None, Some(0xA5)), (Some(0.5), Some(0xA5))]) } else { (Some(0.5), None) };
        let mut want = bytes(&texture.memory).to_vec();
        for at in cleared(&target, &areas) {
            if depth.is_some() {
                let half: &[u8] = match format {
                    D16Unorm => &[0, 0x80],
                    D24UnormS8 => &[0, 0, 0x80],
                    _ => &[0, 0, 0, 0x3F],
                };
                want[at..at + half.len()].copy_from_slice(half);
            }
            if let Some(stencil) = stencil {
                want[at + plane(format, 1).0] = stencil;
            }
        }
        rig.one(Command::ClearDepth { target, depth, stencil, areas });
        let mut got = bytes(&texture.memory).to_vec();
        if format == D32FloatS8 {
            // The three bytes beside the stencil are nobody's.
            for bytes in [&mut got, &mut want] {
                bytes.chunks_exact_mut(8).for_each(|t| t[5..].fill(0));
            }
        }
        assert!(got == want, "turn {turn}: {desc:?} {depth:?} {stencil:?}");
    }
}

#[test]
fn resolves() {
    let rig = Rig::new();
    let mut r = Random(7);
    for format in [R8Unorm, Rgba8Unorm, Rgba8Srgb, Rgba8Snorm, Rgb10a2Unorm, Rgba16Float, Rgba32Float] {
        for samples in [2, 4, 8] {
            let from = rig.texture(TextureDesc { samples, ..flat(format, 37, 23, usage::TARGET) });
            let step = texel_bytes(format) as usize;
            if matches!(format, Rgba16Float | Rgba32Float) {
                // Small numbers, no NaN.
                let value = [0; 4].map(|_: u32| (r.below(1000) as f32 / 256.0 - 1.0).to_bits());
                bytes_mut(&from.memory).chunks_exact_mut(step).for_each(|t| opos_texture::store(format, value.map(|v| (f32::from_bits(v) + r.below(64) as f32 / 64.0).to_bits()), t));
            } else {
                r.fill(bytes_mut(&from.memory));
            }
            let to = rig.texture(TextureDesc { mips: 2, layers: 2, ..flat(format, 74, 46, usage::TARGET) });
            r.fill(bytes_mut(&to.memory));
            let (from_part, to_part) = (part(&from, 0, 0, 0), part(&to, 1, 1, 0));
            let before = bytes(&to.memory).to_vec();
            rig.one(Command::Resolve { from: from_part.clone(), to: to_part.clone(), format });
            let mut rest = bytes(&to.memory).to_vec();
            for (x, y) in (0..23).flat_map(|y| (0..37).map(move |x| (x, y))) {
                let load = |t: &[u8]| opos_texture::load(format, t).map(|v| f64::from(f32::from_bits(v)));
                let mut middle = [0.0; 4];
                for s in 0..samples {
                    let at = place(&from_part, x * samples + s, y, 0);
                    let v = load(&bytes(&from.memory)[at..at + step]);
                    (0..4).for_each(|c| middle[c] += v[c] / f64::from(samples));
                }
                let at = place(&to_part, x, y, 0);
                let mut want = vec![0; step];
                opos_texture::store(format, middle.map(|m| (m as f32).to_bits()), &mut want);
                let (got, want) = (load(&rest[at..at + step]), load(&want));
                // The sum is rounded otherwise than here: a step where it falls between two.
                let step_of = |c: usize| match format {
                    Rgb10a2Unorm => 1.0 / if c == 3 { 3.0 } else { 1023.0 },
                    Rgba8Snorm => 1.0 / 127.0,
                    Rgba8Srgb if c < 3 => 0.0092, // between the two brightest
                    Rgba16Float => 1.0 / 512.0,
                    Rgba32Float => 1e-6,
                    _ => 1.0 / 255.0,
                };
                let near = |c: usize| (got[c] - want[c]).abs() <= step_of(c) * 1.0001;
                assert!((0..4).all(near), "{format:?} {samples} samples at {x}, {y}: {got:?}, not {want:?}");
                rest[at..at + step].copy_from_slice(&before[at..at + step]);
            }
            assert!(rest == before, "{format:?}: a resolve wrote beside its part");
        }
    }
}

/// A predicate leaves out all that writes, on every kind of queue that has it,
/// and is asked when it is set, not later.
#[test]
fn predicates() {
    let rig = Rig::new();
    let zero = rig.words(&[0; 2]);
    let from = rig.words(&[0x0102_0304; 256]);
    let area = Area { x0: 0, y0: 0, z0: 0, x1: 8, y1: 8, z1: 1 };
    let color = |samples, usage| rig.texture(TextureDesc { samples, ..flat(Rgba8Unorm, 8, 8, usage) });
    let [source, many] = [color(1, usage::TARGET), color(4, usage::TARGET)];
    rig.run(|list| [&source, &many].iter().for_each(|t| list.push(Command::ClearColor { target: attach(t), color: [1.0; 4], areas: vec![] })));
    let (to, t, depth) = (rig.words(&[0; 256]), color(1, usage::TARGET), rig.texture(flat(D32Float, 8, 8, usage::DEPTH)));
    let whole = |t: &Texture| part(t, 0, 0, 0);
    let commands = [
        (COPY, Command::FillBuffer { to: to.clone(), value: 5 }),
        (COPY, Command::CopyBuffer { from: from.clone(), to: to.clone() }),
        (COPY, Command::CopyTexture { from: whole(&source), area, to: whole(&t), at: [0; 3] }),
        (COPY, Command::Upload { from: from.clone(), row: 32, slice: 0, to: whole(&t), area }),
        (COPY, Command::Download { from: whole(&source), area, to: to.clone(), row: 32, slice: 0 }),
        (GRAPHICS, Command::Resolve { from: whole(&many), to: whole(&t), format: Rgba8Unorm }),
        (GRAPHICS, Command::ClearColor { target: attach(&t), color: [1.0; 4], areas: vec![] }),
        (GRAPHICS, Command::ClearDepth { target: attach(&depth), depth: Some(1.0), stencil: None, areas: vec![] }),
    ];
    let written = [&to.memory, &t.memory, &depth.memory];
    for (i, (queue, command)) in commands.into_iter().enumerate() {
        for skipped in [true, false] {
            written.iter().for_each(|m| bytes_mut(m).fill(0));
            write(&zero, &[0; 8]);
            let mut list = rig.device.list(queue, Hold::Everything);
            list.push(Command::Predicate { from: Some(zero.clone()), equal_zero: skipped });
            list.push(command.clone());
            let queue = rig.device.queue(queue).unwrap();
            queue.submit(&[&list.finish().unwrap()], &[], &[]).unwrap();
            queue.idle().unwrap();
            let untouched = written.iter().all(|m| bytes(m).iter().all(|&b| b == 0));
            assert_eq!(untouched, skipped, "command {i}");
        }
    }
    // What the list itself writes there later does not count until it is asked again.
    write(&zero, &[0; 8]);
    write(&to, &[0; 1024]);
    let [first, second] = [0, 512].map(|offset| Buffer { offset: to.offset + offset, size: 256, ..to.clone() });
    let ask = || Command::Predicate { from: Some(zero.clone()), equal_zero: false };
    let moves = |before, after| Command::Barrier { buffer: Some(zero.clone()), texture: None, before, after };
    rig.run(|list| {
        list.push(ask());
        list.push(moves(Use::Indirect, Use::CopyTo));
        list.push(Command::FillBuffer { to: zero.clone(), value: 1 });
        list.push(moves(Use::CopyTo, Use::Indirect));
        list.push(Command::FillBuffer { to: first.clone(), value: 1 });
        list.push(ask());
        list.push(Command::FillBuffer { to: second.clone(), value: 1 });
    });
    assert_eq!((read_words(&first), read_words(&second)), (vec![1; 64], vec![0; 64]));
}
