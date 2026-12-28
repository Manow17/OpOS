//! Copies of bits, and depth with stencil in one texel.

use super::*;

fn random(r: &mut Random, count: u32) -> Vec<u8> {
    (0..count).map(|_| r.next() as u8).collect()
}

/// Blocks to numbers and back, and within a family: the same units of bytes in
/// the same order, and what lies around stays.
#[test]
fn units_are_copied() {
    let mut b = Bench::new();
    let mut r = Random(14);
    use Format::*;
    let pairs = [(Bc1Unorm, Rg32Uint), (Rgba16Uint, Bc4Unorm), (Bc3Srgb, Rgba32Uint), (Rgba32Float, Bc7Unorm), (Bc1Unorm, Bc1Srgb), (Bc1Unorm, Bc4Snorm), (Rgba8Unorm, Rgba8Uint), (R32Float, Rgba8Unorm), (D32Float, R32Float), (D16Unorm, D16Unorm), (D24UnormS8, D24UnormS8)];
    for round in 0..if cfg!(debug_assertions) { 60 } else { 400 } {
        let (from_format, to_format) = *r.one(&pairs);
        let block = |f: Format| shape(f as u32).unwrap().block;
        let deep = |f: Format| if matches!(f, D32Float | D16Unorm | D24UnormS8) { usage::DEPTH } else { 0 };
        let mut size = |f| [(1 + r.below(6)) * 4, (1 + r.below(6)) * 4, if deep(f) == 0 { 1 + r.below(3) } else { 1 }];
        let (from_size, to_size) = (size(from_format), size(to_format));
        let volume = deep(from_format) == 0 && r.below(3) == 0;
        let of = if volume { Dimension::D3 } else { Dimension::D2 };
        let from = b.texture(of, from_format, from_size, 3, 1, deep(from_format));
        let to = b.texture(of, to_format, to_size, 3, 1, deep(to_format));
        let mut some = |t: &Texture| part(t, r.below(3), if volume { 0 } else { r.below(t.desc.layers) }, 0);
        let (from, to) = (some(&from), some(&to));
        let units = |p: &Part| {
            let [w, h, d] = Bench::size(p);
            [w.div_ceil(block(p.texture.desc.format)), h.div_ceil(block(p.texture.desc.format)), d]
        };
        let (from_units, to_units) = (units(&from), units(&to));
        let bytes = (Bench::rows(&from)[0] / from_units[0]) as usize;
        let mask = |bytes: &mut Vec<u8>| {
            // The byte beside 24 bits of depth is nobody's.
            if from_format == D24UnormS8 {
                bytes.iter_mut().skip(3).step_by(4).for_each(|v| *v = 0);
            }
        };
        let (mut source, mut before) = (random(&mut r, Bench::rows(&from)[2]), random(&mut r, Bench::rows(&to)[2]));
        mask(&mut source);
        mask(&mut before);
        b.write(&from, &source);
        b.write(&to, &before);
        // In units: how many, from where, to where.
        let count: [u32; 3] = core::array::from_fn(|i| 1 + r.below(from_units[i].min(to_units[i])));
        let first: [u32; 3] = core::array::from_fn(|i| r.below(from_units[i] - count[i] + 1));
        let at: [u32; 3] = core::array::from_fn(|i| r.below(to_units[i] - count[i] + 1));
        let scale = |f: Format| [block(f), block(f), 1];
        let (a, z, s) = (scale(from_format), scale(to_format), Bench::size(&from));
        let end: [u32; 3] = core::array::from_fn(|i| ((first[i] + count[i]) * a[i]).min(s[i]));
        let area = Area { x0: first[0] * a[0], y0: first[1] * a[1], z0: first[2], x1: end[0], y1: end[1], z1: end[2] };
        let to_at = core::array::from_fn(|i| at[i] * z[i]);
        b.run(|blit, list, tracker| blit.copy(list, tracker, &from, area, &to, to_at)).unwrap();
        let mut got = b.read(&to);
        mask(&mut got);
        for (i, got) in got.chunks(bytes).enumerate() {
            let i = i as u32;
            let place = [i % to_units[0], i / to_units[0] % to_units[1], i / to_units[0] / to_units[1]];
            let within = (0..3).all(|k| (at[k]..at[k] + count[k]).contains(&place[k]));
            let source_at: [u32; 3] = core::array::from_fn(|k| place[k].wrapping_sub(at[k]).wrapping_add(first[k]));
            let from_at = ((source_at[2].wrapping_mul(from_units[1]).wrapping_add(source_at[1])).wrapping_mul(from_units[0]).wrapping_add(source_at[0])) as usize;
            let want = if within { &source[from_at * bytes..][..bytes] } else { &before[i as usize * bytes..][..bytes] };
            assert_eq!(got, want, "round {round}: {from_format:?} {area:?} to {to_format:?} at {to_at:?}, unit {place:?}");
        }
    }
}

#[test]
fn a_part_is_moved_within_itself() {
    let mut b = Bench::new();
    let t = part(&b.texture(Dimension::D2, Format::R32Uint, [8, 8, 1], 1, 1, 0), 0, 0, 0);
    let old = random(&mut Random(4), 256);
    b.write(&t, &old);
    b.run(|blit, list, tracker| blit.copy(list, tracker, &t, Area { x0: 0, y0: 0, z0: 0, x1: 7, y1: 7, z1: 1 }, &t, [1, 1, 0])).unwrap();
    let got = b.read(&t);
    for (i, got) in got.chunks(4).enumerate() {
        let from = if i >= 8 && i % 8 != 0 { i - 9 } else { i };
        assert_eq!(got, &old[from * 4..][..4]);
    }

    let memory = b.gpu.device.buffer(4096).unwrap();
    let piece = |offset| Buffer { offset, size: 1000, ..memory.clone() };
    let mut r = Random(1);
    for (from, to) in [(0, 0), (0, 100), (100, 0), (0, 2000), (0, 1000)] {
        let mut want = random(&mut r, 4096);
        unsafe { memory.memory.cpu.copy_from_nonoverlapping(want.as_ptr(), 4096) };
        b.run(|blit, list, tracker| blit.move_bytes(list, tracker, &piece(from), &piece(to))).unwrap();
        want.copy_within(from as usize..from as usize + 1000, to as usize);
        assert_eq!(bytes(&memory), want, "{from} to {to}");
    }
}

#[test]
fn wrong_copies_leave_the_list_as_it_was() {
    let mut b = Bench::new();
    let blocks = part(&b.texture(Dimension::D2, Format::Bc1Unorm, [16, 16, 1], 1, 1, 0), 0, 0, 0);
    let numbers = part(&b.texture(Dimension::D2, Format::Rg32Uint, [4, 4, 1], 1, 1, 0), 0, 0, 0);
    let bytes = part(&b.texture(Dimension::D2, Format::Rgba8Unorm, [4, 4, 1], 1, 1, 0), 0, 0, 0);
    let samples = part(&b.texture(Dimension::D2, Format::Rgba8Unorm, [4, 4, 1], 1, 4, usage::TARGET), 0, 0, 0);
    let area = |x0, y0, x1, y1| Area { x0, y0, z0: 0, x1, y1, z1: 1 };
    let memory = b.gpu.device.buffer(4096).unwrap();
    b.run(|blit, list, tracker| {
        for (from, a, to, at) in [
            (&blocks, area(0, 0, 16, 16), &bytes, [0; 3]),
            (&blocks, area(0, 0, 20, 16), &numbers, [0; 3]),
            (&blocks, area(2, 0, 4, 4), &numbers, [0; 3]),
            (&blocks, area(0, 0, 6, 4), &numbers, [0; 3]),
            (&blocks, area(0, 0, 0, 4), &numbers, [0; 3]),
            (&blocks, area(0, 0, 16, 16), &numbers, [1, 0, 0]),
            (&blocks, area(0, 0, 16, 16), &numbers, [0, 0, 1]),
            (&blocks, area(0, 0, 16, 16), &numbers, [u32::MAX, 0, 0]),
            (&numbers, area(0, 0, 4, 4), &blocks, [4, 0, 0]),
            (&numbers, area(0, 0, 1, 1), &blocks, [1, 0, 0]),
            (&samples, area(0, 0, 4, 4), &bytes, [0; 3]),
            (&samples, area(0, 0, 1, 1), &samples, [1, 0, 0]),
            (&Part { mip: 1, ..bytes.clone() }, area(0, 0, 1, 1), &bytes, [0; 3]),
            (&Part { plane: 1, ..bytes.clone() }, area(0, 0, 1, 1), &bytes, [0; 3]),
        ] {
            assert!(matches!(blit.copy(list, tracker, from, a, to, at), Err(Error::Invalid(_))), "{a:?} {at:?}");
        }
        let past = Buffer { offset: 4000, size: 200, ..memory.clone() };
        assert!(blit.move_bytes(list, tracker, &past, &Buffer { offset: 0, ..past.clone() }).is_err());
        assert!(blit.move_bytes(list, tracker, &memory, &Buffer { size: 8, ..memory.clone() }).is_err());
        blit.copy(list, tracker, &blocks, area(0, 0, 16, 16), &numbers, [0; 3]).unwrap();
    });
}

/// What Map shows of a depth texture, and back.
#[test]
fn depth_and_stencil_share_a_texel() {
    let mut b = Bench::new();
    for (format, texel) in [(Format::D24UnormS8, 4), (Format::D32FloatS8, 8)] {
        assert_eq!(shape(format as u32).unwrap().bytes, texel);
        let t = b.texture(Dimension::D2, format, [3, 2, 1], 1, 1, usage::DEPTH);
        let target = Attachment { part: part(&t, 0, 0, 0), format, layers: 1 };
        b.run(|_, list, tracker| {
            tracker.texture(list, &t, [0, 1], [0, 1], Use::DepthWrite);
            list.push(Command::ClearDepth { target, depth: Some(1.0), stencil: Some(0xA5), areas: Vec::new() });
        });
        let (depth, stencil) = (b.read(&part(&t, 0, 0, 0)), b.read(&part(&t, 0, 0, 1)));
        let mut both = std::vec![0xCC; 6 * texel as usize];
        join(&depth, &stencil, texel, &mut both);
        let want: &[u8] = if texel == 4 { &[0xFF, 0xFF, 0xFF, 0xA5] } else { &[0, 0, 0x80, 0x3F, 0xA5, 0, 0, 0] };
        assert_eq!(both, want.repeat(6), "{format:?}");
        let (mut again, mut numbers) = (std::vec![0; 24], std::vec![0; 6]);
        split(&both, texel, &mut again, &mut numbers);
        assert_eq!(numbers, stencil);
        b.write(&part(&t, 0, 0, 0), &again);
        b.write(&part(&t, 0, 0, 1), &numbers);
        let mut rejoined = std::vec![0; both.len()];
        join(&b.read(&part(&t, 0, 0, 0)), &b.read(&part(&t, 0, 0, 1)), texel, &mut rejoined);
        assert_eq!(rejoined, both);
        // Lengths that do not fit end with the shortest.
        join(&depth[..5], &stencil, texel, &mut both[..]);
        split(&both[..3], texel, &mut again, &mut numbers);
    }
}
