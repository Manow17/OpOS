//! Clears of storage.

use super::*;

const BITS: [u32; 4] = [0x12345, 0x1FF, 0x8000_0003, 0x7FFF_FFFF];
const FLOATS: [f32; 4] = [3.7, -1.5, 300.0, 0.5];

fn view(texture: &Texture, format: Format, mip: u32, layer: u32, layers: u32) -> ViewDesc {
    let dimension = if texture.desc.dimension == Dimension::Cube { Dimension::D2 } else { texture.desc.dimension };
    ViewDesc::Texture { texture: texture.clone(), format, dimension, mip, mips: 1, layer, layers, plane: 0, swizzle: [0, 1, 2, 3], write: true }
}

fn whole(value: ClearValue, b: &mut Bench, texture: &Texture) {
    let format = texture.desc.format;
    b.run(|blit, list, tracker| {
        tracker.texture(list, texture, [0, 1], [0, 1], Use::Storage);
        blit.clear(list, &view(texture, format, 0, 0, 1), value, &[])
    })
    .unwrap();
}

/// A program cleared a texel in each format with `BITS`, then with `FLOATS`, on
/// WARP: these are its bytes.
#[test]
fn texels_are_those_of_windows() {
    use Format::*;
    let mut b = Bench::new();
    let all: [(Format, &[u8], &[u8]); 13] = [
        (Rgba8Unorm, &[0x45, 0xFF, 0x03, 0xFF], &[0xFF, 0x00, 0xFF, 0x80]),
        (Rgba8Uint, &[0x45, 0xFF, 0x03, 0xFF], &[0; 4]),
        (Rgba8Sint, &[0x45, 0xFF, 0x03, 0xFF], &[0; 4]),
        (Rgba8Snorm, &[0x45, 0xFF, 0x03, 0xFF], &[0x7F, 0x81, 0x7F, 0x40]),
        (Bgra8Unorm, &[0x03, 0xFF, 0x45, 0xFF], &[0xFF, 0x00, 0xFF, 0x80]),
        (Rgb10a2Unorm, &[0x45, 0xFF, 0x37, 0xC0], &[0xFF, 0x03, 0xF0, 0xBF]),
        (Rgb10a2Uint, &[0x45, 0xFF, 0x37, 0xC0], &[0; 4]),
        (R11g11b10Float, &[0x45, 0xFB, 0xCF, 0x00], &[0x36, 0x04, 0x40, 0xB9]),
        (Rg16Float, &[0x45, 0x23, 0xFF, 0x01], &[0x66, 0x43, 0x00, 0xBE]),
        (R8Uint, &[0x45], &[0]),
        (A8Unorm, &[0xFF], &[0x80]),
        (Rgba32Float, &[0x45, 0x23, 1, 0, 0xFF, 1, 0, 0, 3, 0, 0, 0x80, 0xFF, 0xFF, 0xFF, 0x7F], &[0xCD, 0xCC, 0x6C, 0x40, 0, 0, 0xC0, 0xBF, 0, 0, 0x96, 0x43, 0, 0, 0, 0x3F]),
        (R16Unorm, &[0x45, 0x23], &[0xFF, 0xFF]),
    ];
    for (format, bits, floats) in all {
        let t = b.texture(Dimension::D2, format, [1, 1, 1], 1, 1, usage::STORAGE);
        whole(ClearValue::Bits(BITS), &mut b, &t);
        assert_eq!(b.read(&part(&t, 0, 0, 0)), bits, "{format:?}, bits");
        whole(ClearValue::Float(FLOATS), &mut b, &t);
        assert_eq!(b.read(&part(&t, 0, 0, 0)), floats, "{format:?}, floats");
    }
}

/// Every format that can be storage takes every bit that fits.
#[test]
fn bits_arrive_in_every_format() {
    let mut b = Bench::new();
    let mut r = Random(6);
    let mut formats = 0;
    for n in 1..=115 {
        let Some(format) = format(n).filter(|f| b.gpu.formats().uses(*f as u32) & usage::STORAGE != 0) else { continue };
        formats += 1;
        let t = b.texture(Dimension::D2, format, [1, 1, 1], 1, 1, usage::STORAGE);
        let ones = |b: &mut Bench, value| {
            whole(ClearValue::Bits(value), b, &t);
            b.read(&part(&t, 0, 0, 0))
        };
        let zero = ones(&mut b, [0; 4]);
        assert!(format == Format::Bgrx8Unorm || zero.iter().all(|v| *v == 0), "{format:?}");
        let full = ones(&mut b, [u32::MAX; 4]);
        assert!(full.iter().all(|v| *v == 255), "{format:?}: {full:?}");
        // One channel at a time: together they make what all of them do.
        let value: [u32; 4] = core::array::from_fn(|_| r.next() as u32);
        let mut sum = std::vec![0; full.len()];
        for c in 0..4 {
            let one = ones(&mut b, core::array::from_fn(|i| if i == c { value[i] } else { 0 }));
            sum.iter_mut().zip(one).for_each(|(s, v)| *s |= v);
        }
        assert_eq!(ones(&mut b, value), sum, "{format:?}");
    }
    assert!(formats > 30, "{formats}");
}

#[test]
fn areas_of_textures_are_cleared() {
    let mut b = Bench::new();
    let mut r = Random(31);
    use Dimension::*;
    for round in 0..if cfg!(debug_assertions) { 40 } else { 300 } {
        let dimension = *r.one(&[D1, D2, D3, Cube]);
        let size = match dimension {
            D1 => [1 + r.below(70), 1, 1 + r.below(3)],
            Cube => [9, 9, 6],
            _ => [1 + r.below(30), 1 + r.below(30), 1 + r.below(5)],
        };
        let mips = if size[0].max(size[1]) > 1 { 2 } else { 1 };
        let t = b.texture(dimension, Format::R32Uint, size, mips, 1, usage::STORAGE);
        let mip = r.below(mips);
        let [width, height, all] = extent(&t, mip);
        let layer = r.below(all);
        let layers = 1 + r.below(all - layer);
        let areas: Vec<[i32; 4]> = (0..r.below(4))
            .map(|_| {
                let mut at = |most: u32| r.below(most + 9) as i32 - 4;
                [at(width), at(height), at(width), at(height)]
            })
            .collect();
        let parts = |d: Dimension| if d == D3 { 1 } else { all };
        for l in 0..parts(dimension) {
            let p = part(&t, mip, l, 0);
            let count = Bench::rows(&p)[2];
            b.write(&p, &std::vec![0x11; count as usize]);
        }
        let desc = view(&t, Format::R32Uint, mip, layer, layers);
        b.run(|blit, list, tracker| {
            let of = if dimension == D3 { [0, 1] } else { [layer, layers] };
            tracker.texture(list, &t, [mip, 1], of, Use::Storage);
            blit.clear(list, &desc, ClearValue::Bits([7, 8, 9, 10]), &areas)
        })
        .unwrap();
        let mut got = Vec::new();
        (0..parts(dimension)).for_each(|l| got.extend(b.read(&part(&t, mip, l, 0))));
        for (i, got) in got.as_chunks::<4>().0.iter().enumerate() {
            let i = i as u32;
            let (x, y, z) = (i % width, i / width % height, i / width / height);
            let hit = areas.is_empty() || areas.iter().any(|a| (a[0]..a[2]).contains(&(x as i32)) && (a[1]..a[3]).contains(&(y as i32)));
            let want = if hit && (layer..layer + layers).contains(&z) { 7 } else { 0x1111_1111 };
            assert_eq!(u32::from_le_bytes(*got), want, "round {round}: {dimension:?} {size:?} mip {mip}, layers {layer} and {layers}, {areas:?}, at {x} {y} {z}");
        }
    }
}

#[test]
fn buffers_are_cleared() {
    let mut b = Bench::new();
    let memory = b.gpu.device.buffer(256).unwrap();
    let some = |offset, size| Buffer { offset, size, ..memory.clone() };
    let typed = |format| ViewDesc::Buffer { buffer: some(16, 64), stride: 0, format, write: true, counter: None };
    let structured = ViewDesc::Buffer { buffer: some(16, 64), stride: 8, format: Format::Unknown, write: true, counter: Some(some(128, 4)) };
    let run = |b: &mut Bench, view: &ViewDesc, value, areas: &[[i32; 4]]| {
        unsafe { memory.memory.cpu.write_bytes(0x11, 256) };
        b.run(|blit, list, tracker| {
            tracker.buffer(list, &some(16, 64), Use::Storage);
            blit.clear(list, view, value, areas)
        })
        .unwrap();
        let all = bytes(&memory);
        assert!(all[..16].iter().chain(&all[80..]).all(|v| *v == 0x11), "outside the view");
        all[16..80].to_vec()
    };
    let words = |w: u32| w.to_le_bytes().repeat(16);
    // As WARP: the first number for all words, and 0 for fractions.
    for view in [typed(Format::Unknown), structured] {
        assert_eq!(run(&mut b, &view, ClearValue::Bits([1, 2, 3, 4]), &[]), words(1));
        assert_eq!(run(&mut b, &view, ClearValue::Float(FLOATS), &[]), words(0));
    }
    assert_eq!(run(&mut b, &typed(Format::R32Uint), ClearValue::Float(FLOATS), &[]), words(0));
    assert_eq!(run(&mut b, &typed(Format::R32Float), ClearValue::Float(FLOATS), &[]), words(3.7_f32.to_bits()));
    assert_eq!(run(&mut b, &typed(Format::Rg16Uint), ClearValue::Bits([0x12345, 7, 0, 0]), &[]), words(0x7_2345));
    // From left to right alone.
    let got = run(&mut b, &typed(Format::R8Uint), ClearValue::Bits([0x222, 0, 0, 0]), &[[-5, 0, 3, 1], [10, 9, 12, 5], [60, 0, 900, 1], [30, 0, 20, 1]]);
    for (i, v) in got.into_iter().enumerate() {
        assert_eq!(v, if i < 3 || (10..12).contains(&i) || i >= 60 { 0x22 } else { 0x11 }, "at {i}");
    }
    // More groups than one line of a dispatch has.
    let large = b.gpu.device.buffer((65535 * 64 + 4096) & !4095).unwrap();
    unsafe { large.memory.cpu.write_bytes(0x11, large.size as usize) };
    let desc = ViewDesc::Buffer { buffer: large.clone(), stride: 0, format: Format::R8Uint, write: true, counter: None };
    let last = large.size as i32 - 1;
    b.run(|blit, list, tracker| {
        tracker.buffer(list, &large, Use::Storage);
        blit.clear(list, &desc, ClearValue::Bits([5; 4]), &[[1, 0, last, 1]])
    })
    .unwrap();
    let got = bytes(&large);
    assert!(got[0] == 0x11 && got[last as usize] == 0x11 && got[1..last as usize].iter().all(|v| *v == 5));

    let read = ViewDesc::Buffer { buffer: some(0, 64), stride: 0, format: Format::R8Uint, write: false, counter: None };
    b.run(|blit, list, _| {
        assert!(blit.clear(list, &read, ClearValue::Bits([0; 4]), &[]).is_err());
        assert!(blit.clear(list, &ViewDesc::Null(Dimension::D2), ClearValue::Bits([0; 4]), &[]).is_ok());
    });
}
