//! Against what WARP says (`warp.txt`), wherever the layer has the format.

use super::*;
use std::vec::Vec;

/// A device that draws, with the processor.
fn formats() -> Formats {
    Formats::of(&crate::tests::device())
}

/// A format's line: 11's two, levels for 2 to 16 samples, 12's two, planes.
type Line = (u32, [u32; 2], [bool; 4], [u32; 2], u32);

fn windows() -> Vec<Line> {
    let hex = |word: &str| u32::from_str_radix(word, 16).unwrap();
    let line = |line: &str| {
        let w: Vec<&str> = line.split(' ').collect();
        let levels: Vec<bool> = w[3].bytes().map(|b| b == b'1').collect();
        (w[0].parse().unwrap(), [hex(w[1]), hex(w[2])], levels.try_into().unwrap(), [hex(w[4]), hex(w[5])], w[6].parse().unwrap())
    };
    include_str!("warp.txt").lines().filter(|l| !l.starts_with('#')).map(line).collect()
}

/// What WARP can do and the layer cannot: bits of the first word, of the
/// second, and whether samples are among it.
fn lacks(number: u32) -> (u32, bool) {
    const TARGET: u32 = D3D12_FORMAT_SUPPORT1_RENDER_TARGET | D3D12_FORMAT_SUPPORT1_MULTISAMPLE_RENDERTARGET | D3D12_FORMAT_SUPPORT1_MULTISAMPLE_LOAD;
    const BLENDS: u32 = D3D12_FORMAT_SUPPORT1_BLENDABLE | D3D12_FORMAT_SUPPORT1_MULTISAMPLE_RESOLVE;
    match number {
        // Three channels of 32 bits as a target.
        6 => (TARGET | BLENDS | D3D11_FORMAT_SUPPORT_MIP_AUTOGEN, true),
        5 | 7 | 8 => (TARGET, true),
        // WARP alone shows and writes the shared exponent.
        67 => (TARGET | BLENDS | D3D12_FORMAT_SUPPORT1_TYPED_UNORDERED_ACCESS_VIEW | D3D12_FORMAT_SUPPORT1_DISPLAY, true),
        // Sixteen bits as vertices.
        85 | 86 | 115 => (D3D12_FORMAT_SUPPORT1_IA_VERTEX_BUFFER, false),
        _ => (0, false),
    }
}

/// Tiles, sharing and overlays are nothing of the layer's.
const NEVER: u32 = D3D11_FORMAT_SUPPORT2_TILED | D3D11_FORMAT_SUPPORT2_SHAREABLE | D3D11_FORMAT_SUPPORT2_DISPLAYABLE;

#[test]
fn answers_are_warps() {
    let ours = formats();
    let mut wrong = Vec::new();
    for (number, eleven, levels, twelve, planes) in windows() {
        // Two sampled forms of YUV, the bias of XR, and video.
        if number != 0 && shape(number).is_none() {
            assert!(matches!(number, 66 | 68 | 69 | 89 | 100..=114), "{number}");
            assert_eq!((ours.support11(number), ours.support12(number)), ([0; 2], [0; 2]));
            continue;
        }
        let (bits, samples) = lacks(number);
        let logic = if matches!(number, 7) { D3D11_FORMAT_SUPPORT2_OUTPUT_MERGER_LOGIC_OP } else { 0 };
        let stores = if number == 67 { D3D11_FORMAT_SUPPORT2_UAV_TYPED_LOAD | D3D11_FORMAT_SUPPORT2_UAV_TYPED_STORE } else { 0 };
        let cut = |[one, two]: [u32; 2]| [one & !bits, two & !(NEVER | logic | stores)];
        // Nothing is claimed that WARP lacks, and nothing is missing but what `lacks` names.
        for (which, ours, theirs) in [(11, ours.support11(number), eleven), (12, ours.support12(number), twelve)] {
            if ours != cut(theirs) {
                wrong.push(std::format!("{number} in {which}: ours {ours:x?}, theirs {:x?}", cut(theirs)));
            }
        }
        let counts = [2, 4, 8].map(|count| ours.samples(number, count));
        if counts != [levels[0] && !samples, levels[1] && !samples, levels[2] && !samples] {
            wrong.push(std::format!("{number}: samples {counts:?}"));
        }
        if number != 0 {
            assert_eq!(shape(number).unwrap().planes, planes, "{number}");
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn numbers_and_families() {
    for number in 0..300 {
        let Some(f) = format(number) else { continue };
        assert_eq!(f as u32, number);
        let s = shape(number).unwrap();
        assert!(!s.typeless);
        // The typeless one of the family sees it, and itself nothing.
        assert!(sees(s.family, number, false));
        assert!(casts(s.family, number, false));
        assert_eq!(shape(s.family).unwrap(), Shape { typeless: format(s.family).is_none(), ..s });
        assert!(casts(number, number, false));
        assert!(!sees(number, s.family, false) || format(s.family).is_some());
        assert_eq!(shape(stored(number, false).unwrap() as u32).unwrap().family, s.family);
    }
    assert_eq!(stored(39, true), Some(Format::D32Float));
    assert_eq!(stored(39, false), Some(Format::R32Float));
    assert_eq!((stored(45, false), stored(44, true)), (Some(Format::D24UnormS8), Some(Format::D24UnormS8)));
    assert_eq!((stored(28, true), stored(66, false), stored(u32::MAX, false)), (None, None, None));
    // As measured: 32 bits as one number, for unordered access of what has no type.
    assert!(casts(27, 42, true) && casts(90, 43, true) && !casts(27, 42, false) && !casts(28, 42, true) && !casts(28, 29, false));
    assert!(sees(28, 29, false) && !sees(28, 54, false) && !sees(28, 87, false) && !sees(28, 27, false) && !sees(9, 42, true));
}

/// Every format can be made and seen the way its answer says.
#[test]
fn answers_hold() {
    let device = crate::tests::device();
    let ours = Formats::of(&device);
    let views = device.views(4).unwrap();
    for number in 1..=115 {
        let Some(format) = format(number) else { continue };
        let [one, _] = ours.support12(number);
        for (bit, usage) in [
            (D3D12_FORMAT_SUPPORT1_SHADER_LOAD, usage::SAMPLED),
            (D3D12_FORMAT_SUPPORT1_TYPED_UNORDERED_ACCESS_VIEW, usage::STORAGE),
            (D3D12_FORMAT_SUPPORT1_RENDER_TARGET, usage::TARGET),
            (D3D12_FORMAT_SUPPORT1_DEPTH_STENCIL, usage::DEPTH),
        ] {
            if one & bit == 0 {
                continue;
            }
            let desc = TextureDesc { dimension: Dimension::D2, format: stored(number, usage == usage::DEPTH).unwrap(), width: 16, height: 16, depth: 1, layers: 1, mips: 1, samples: 1, usage };
            let texture = device.texture(&desc).unwrap_or_else(|e| panic!("{number}: {e:?}"));
            if usage & (usage::SAMPLED | usage::STORAGE) != 0 {
                let plane = u8::from(matches!(number, 22 | 47));
                let view = opos_gputypes::ViewDesc::Texture { texture, format, dimension: Dimension::D2, mip: 0, mips: 1, layer: 0, layers: 1, plane, swizzle: [0, 1, 2, 3], write: usage == usage::STORAGE };
                views.set(0, &view).unwrap_or_else(|e| panic!("{number}: {e:?}"));
            }
        }
    }
}
