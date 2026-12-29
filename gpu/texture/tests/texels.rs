//! `load` and `store` against what WARP makes of the same texels and values.

mod record;

use opos_gputypes::Format;
use opos_texture::{Kind, bytes, from_number, kind, load, store, store_bits};
use record::{Random, Record, all, flat};

/// The formats that are not made of blocks.
fn plain() -> impl Iterator<Item = Format> {
    (1..=115).map(from_number).filter(|&f| f != Format::Unknown && opos_texture::blocks(f) == 1)
}

/// 65,536 texels: all there are of the formats up to 16 bits.
fn texels(format: Format) -> Vec<u8> {
    let size = bytes(format) as usize;
    match size {
        1 | 2 => (0..65536u32).flat_map(|i| i.to_le_bytes().into_iter().take(size)).collect(),
        _ => Random(format as u64).bytes(65536 * size),
    }
}

#[test]
fn loads_are_warps() {
    let record = Record::open("texels.bin");
    all(plain().filter(|&f| record.has(&format!("load {}", f as u16))).map(|format| {
        let mine = flat(texels(format).chunks(bytes(format) as usize).map(|t| load(format, t)));
        record.compare(&format!("load {}", format as u16), &mine, 16, 16 * 1024).map_err(|e| format!("{format:?} {e}"))
    }));
}

/// What `channel` in `windows/warp.cpp` makes.
fn channel(r: &mut Random, kind: Kind) -> u32 {
    const STEPS: [u32; 9] = [1, 15, 31, 63, 127, 255, 1023, 32767, 65535];
    let (how, mut bits) = (r.below(8), r.word());
    if kind != Kind::Float {
        return match how {
            0..3 => bits,
            3..6 => bits >> (bits & 31),
            _ => (bits >> 16).wrapping_neg(),
        };
    }
    match how {
        0 => bits,
        1..6 => {
            let n = STEPS[r.below(9) as usize];
            bits = (r.below(2 * n + 2) as f32 * 0.5 / n as f32).to_bits();
            bits += r.below(5);
            if bits >= 2 {
                bits -= 2;
            }
            if how < 3 { bits ^ (0x8000_0000 & r.word()) } else { bits }
        }
        6 => r.between(-1.5, 1.5).to_bits(),
        _ => r.between(-70000.0, 70000.0).to_bits(),
    }
}

fn stored(format: Format, value: impl Fn([u32; 4]) -> [u32; 4]) -> Vec<u8> {
    let mut r = Random(1000 + format as u64);
    let size = bytes(format) as usize;
    let mut out = vec![0; 65536 * size];
    for texel in out.chunks_mut(size) {
        let v = core::array::from_fn(|_| channel(&mut r, kind(format)));
        store(format, value(v), texel);
    }
    out
}

#[test]
fn stores_are_warps() {
    let record = Record::open("texels.bin");
    all(plain().flat_map(|format| ["target", "storage"].map(|how| (format, format!("{how} {}", format as u16)))).filter(|(_, name)| record.has(name)).map(
        |(format, name)| {
            let mine = stored(format, |v| v);
            let size = bytes(format) as usize;
            record.compare(&name, &mine, size, 1024 * size).map_err(|e| format!("{format:?} {e}"))
        },
    ));
}

#[test]
fn depth_is_stored_as_warp_does() {
    let record = Record::open("texels.bin");
    all([Format::D32FloatS8, Format::D32Float, Format::D24UnormS8, Format::D16Unorm].map(|format| {
        let mine = stored(format, |[depth, ..]| [depth, 0xa5, 0, 0]);
        let size = bytes(format) as usize;
        record.compare(&format!("depth {}", format as u16), &mine, size, 1024 * size)
    }));
}

/// Every value of 8 and 16 bits there and back.
/// What WARP's `ClearUnorderedAccessViewUint` leaves of these numbers.
#[test]
fn bits_are_warps() {
    use Format::*;
    const VALUE: [u32; 4] = [0xF1F2_F301, 0xE1E2_E302, 0xD1D2_D303, 0xC1C2_C305];
    let list: &[(Format, &[u8])] = &[
        (Rgba32Uint, &[0x01, 0xF3, 0xF2, 0xF1, 0x02, 0xE3, 0xE2, 0xE1, 0x03, 0xD3, 0xD2, 0xD1, 0x05, 0xC3, 0xC2, 0xC1]),
        (Rgba16Float, &[0x01, 0xF3, 0x02, 0xE3, 0x03, 0xD3, 0x05, 0xC3]),
        (Rgb10a2Unorm, &[0x01, 0x0B, 0x3C, 0x70]),
        (Rgb10a2Uint, &[0x01, 0x0B, 0x3C, 0x70]),
        (R11g11b10Float, &[0x01, 0x13, 0xD8, 0xC0]),
        (Rgba8Unorm, &[1, 2, 3, 5]),
        (Rgba8Uint, &[1, 2, 3, 5]),
        (Rgba8Sint, &[1, 2, 3, 5]),
        (Bgra8Unorm, &[3, 2, 1, 5]),
        (A8Unorm, &[5]),
        (R8Unorm, &[1]),
        (R16Snorm, &[0x01, 0xF3]),
        (B5g6r5Unorm, &[0x43, 0x08]),
        (B5g5r5a1Unorm, &[0x43, 0x84]),
        (Bgra4Unorm, &[0x23, 0x51]),
    ];
    for (format, want) in list {
        let mut texel = [0xAA; 16];
        store_bits(*format, VALUE, &mut texel);
        assert_eq!(&texel[..want.len()], *want, "{format:?}");
        assert!(texel[want.len()..].iter().all(|b| *b == 0xAA), "{format:?}");
    }
}

/// In formats of whole numbers, bits that fit are what a shader stores.
#[test]
fn bits_that_fit_are_numbers() {
    for format in plain().filter(|f| kind(*f) != Kind::Float) {
        let (mut bits, mut stored) = ([0; 16], [0; 16]);
        store_bits(format, [1, 0, 3, 2], &mut bits);
        store(format, [1, 0, 3, 2], &mut stored);
        let written = !matches!(format, Format::Rgb32Uint | Format::Rgb32Sint | Format::X24G8Uint | Format::X32G8Uint);
        assert!(!written && bits == [0; 16] || bits == stored, "{format:?}");
    }
}

#[test]
fn small_texels_come_back() {
    for format in plain().filter(|&f| bytes(f) <= 2) {
        let size = bytes(format) as usize;
        for i in 0..1u32 << (8 * size) {
            let mut back = [0; 2];
            store(format, load(format, &i.to_le_bytes()), &mut back);
            let back = u16::from_le_bytes(back) as u32;
            // The least signed number means -1 like the one above it, and a
            // half that is not a number comes back as another.
            let same = match format {
                Format::R8Snorm if i == 0x80 => 0x81,
                Format::Rg8Snorm => [0, 8].map(|at| (i >> at & 255) + (i >> at & 255 == 128) as u32).into_iter().rfold(0, |v, b| v << 8 | b),
                Format::R16Snorm if i == 0x8000 => 0x8001,
                Format::R16Float if i & 0x7fff > 0x7c00 => 0x7fff,
                _ => i,
            };
            assert_eq!(back, same, "{format:?} {i:#x}");
        }
    }
}

/// The same for the channels of wider texels, all with one value.
#[test]
fn channels_come_back() {
    use Format::*;
    for format in [Rgba8Unorm, Rgba8Srgb, Rgba8Uint, Rgba8Sint, Bgra8Unorm, Bgra8Srgb, Rgba16Unorm, Rgba16Uint, Rgba16Sint, Rg16Unorm, Rg16Uint, Rg16Sint] {
        let size = bytes(format) as usize;
        let narrow = matches!(format, Rgba8Unorm | Rgba8Srgb | Rgba8Uint | Rgba8Sint | Bgra8Unorm | Bgra8Srgb);
        for i in 0..if narrow { 256 } else { 65536u32 } {
            let texel: Vec<u8> = i.to_le_bytes().into_iter().take(if narrow { 1 } else { 2 }).cycle().take(size).collect();
            let mut back = vec![0; size];
            store(format, load(format, &texel), &mut back);
            assert_eq!(back, texel, "{format:?}");
        }
    }
    for i in 0..1024u32 {
        let texel = (i | (1023 - i) << 10 | (i ^ 341) << 20 | (i & 3) << 30).to_le_bytes();
        for format in [Rgb10a2Unorm, Rgb10a2Uint] {
            let mut back = [0; 4];
            store(format, load(format, &texel), &mut back);
            assert_eq!(back, texel, "{format:?}");
        }
    }
    for i in 0..1u32 << 11 {
        // Infinity has a fraction of 0; all other numbers of the last exponent are none.
        let number = |v: u32, bits: u32| if v >> bits == 31 { 31 << bits } else { v };
        let texel = number(i, 6) | number(2047 - i, 6) << 11 | number(i >> 1, 5) << 22;
        let mut back = [0; 4];
        store(R11g11b10Float, load(R11g11b10Float, &texel.to_le_bytes()), &mut back);
        assert_eq!(u32::from_le_bytes(back), texel);
    }
}

#[test]
fn depth_and_stencil_leave_each_other_alone() {
    for (both, depth, stencil) in [(Format::D24UnormS8, Format::R24UnormX8, Format::X24G8Uint), (Format::D32FloatS8, Format::R32FloatX8, Format::X32G8Uint)] {
        let mut texel = [0; 8];
        store(both, [0.25f32.to_bits(), 77, 0, 0], &mut texel);
        store(depth, [0.5f32.to_bits(), 0, 0, 0], &mut texel);
        let [d, s, ..] = load(both, &texel);
        assert_eq!((load(depth, &texel)[0], s), (d, 77));
        store(stencil, [0, 200, 0, 0], &mut texel);
        assert_eq!(load(both, &texel), [d, 200, 0, 1f32.to_bits()]);
        assert_eq!(load(stencil, &texel), [0, 200, 0, 1]);
    }
}

#[test]
fn numbers_name_formats() {
    for n in 0..=300 {
        let format = from_number(n);
        assert!(format == Format::Unknown || format as u16 == n);
    }
    assert_eq!((1..=300).filter(|&n| from_number(n) != Format::Unknown).count(), 74);
}
