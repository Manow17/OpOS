//! Layouts against the manual's formulas (volume 5, "Surface Layout and
//! Tiling"; pages 78 to 81, 95, 99 and 103).

use opos_gputypes::{Dimension, Format, TextureDesc, usage};
use opos_xe_user::layout::{Plane, STENCIL, Tile, layout, stencil_start};
use std::collections::HashSet;

fn flat(format: Format, width: u32, height: u32) -> TextureDesc {
    let depth = opos_xe_user::format::depth(format).is_some();
    let usage = if depth { usage::DEPTH } else { usage::SAMPLED };
    TextureDesc { dimension: Dimension::D2, format, width, height, depth: 1, layers: 1, mips: 1, samples: 1, usage }
}

/// Every element of every mip, layer and sample has bytes of its own, inside
/// the size told.
fn apart(d: &TextureDesc) {
    let told = layout(d).unwrap();
    let mut seen = HashSet::new();
    let planes = 1 + u8::from(told.stencil.is_some());
    for plane in 0..planes {
        let p = Plane::new(d, plane);
        let from = if plane == 1 { stencil_start(d) } else { 0 };
        for mip in 0..d.mips {
            let size = [d.width, d.height, d.depth].map(|s| (s >> mip).max(1));
            let layers = if d.dimension == Dimension::D3 { size[2] } else { d.layers };
            for (layer, sample) in (0..layers).flat_map(|l| (0..d.samples).map(move |s| (l, s))) {
                for (x, y) in (0..size[1].div_ceil(p.block)).flat_map(|y| (0..size[0].div_ceil(p.block)).map(move |x| (x, y))) {
                    let at = from + p.element(mip, layer, sample, x, y);
                    assert!(at + u64::from(p.bytes) <= told.size, "{d:?}: {at} of {}", told.size);
                    assert!((0..u64::from(p.bytes)).all(|b| seen.insert(at + b)), "{d:?}: plane {plane} mip {mip} layer {layer} sample {sample} at {x} {y}");
                }
            }
        }
    }
}

#[test]
fn nothing_lies_on_something_else() {
    use Format::*;
    for format in [R8Unorm, Rg8Unorm, Rgba8Unorm, Rgba16Float, Rgba32Float, Rgb32Float] {
        for (width, height, mips) in [(1, 1, 1), (33, 17, 6), (5, 70, 7), (64, 64, 7)] {
            apart(&TextureDesc { layers: 3, mips, ..flat(format, width, height) });
        }
        apart(&TextureDesc { dimension: Dimension::D3, depth: 9, mips: 5, ..flat(format, 20, 12) });
        apart(&TextureDesc { dimension: Dimension::D1, layers: 4, mips: 8, ..flat(format, 200, 1) });
        apart(&TextureDesc { dimension: Dimension::Cube, layers: 12, mips: 4, ..flat(format, 9, 9) });
    }
    for format in [Bc1Unorm, Bc3Unorm] {
        apart(&TextureDesc { layers: 2, mips: 7, ..flat(format, 64, 20) });
    }
    for samples in [1, 2, 4, 8] {
        for format in [D32Float, D16Unorm, D24UnormS8, D32FloatS8] {
            apart(&TextureDesc { layers: 2, samples, ..flat(format, 35, 21) });
        }
        apart(&TextureDesc { layers: 2, samples, ..flat(Rgba8Unorm, 35, 21) });
    }
    apart(&TextureDesc { layers: 2, mips: 6, ..flat(D24UnormS8, 40, 33) });
    apart(&TextureDesc { usage: usage::SCREEN | usage::TARGET, ..flat(Bgra8Unorm, 101, 7) });
}

/// The table of page 80: which address bit comes from where, highest first.
#[test]
fn tiles_as_in_the_table() {
    for (tile, table) in [(Tile::Y, "u6 u5 u4 v4 v3 v2 v1 v0 u3 u2 u1 u0"), (Tile::W, "u5 u4 u3 v5 v4 v3 v2 u2 v1 u1 v0 u0")] {
        let bits: Vec<_> = tile.bits().iter().rev().map(|&b| if b < 8 { format!("u{b}") } else { format!("v{}", b - 8) }).collect();
        assert_eq!(bits.join(" "), table);
    }
}

#[test]
fn mips_where_the_formulas_put_them() {
    // 100x60 of 4 bytes, aligned to 4x4: 100x60, 52x32, 28x16, 12x8, 8x4, 4x4, 4x4.
    let p = Plane::new(&TextureDesc { mips: 7, layers: 2, ..flat(Format::Rgba8Unorm, 100, 60) }, 0);
    let places: Vec<_> = (0..7).map(|m| p.place(m)).collect();
    assert_eq!(places, [[0, 0], [0, 60], [52, 60], [52, 76], [52, 84], [52, 88], [52, 92]]);
    // The column of small mips is higher than mip 1, and decides.
    assert_eq!((p.row, p.qpitch), (512, 96));
    // Layer 1, mip 2, texel 5 9: u = (52 + 5) * 4 = 228, v = 96 + 60 + 9 = 165.
    let (tile, inside) = ((165 / 32) * 4 + 228 / 128, (100 >> 4) << 9 | (165 % 32) << 4 | (100 & 15));
    assert_eq!(p.element(2, 1, 0, 5, 9), tile * 4096 + inside);

    // Blocks: 4 of them are what mips begin on.
    let p = Plane::new(&TextureDesc { mips: 3, ..flat(Format::Bc1Unorm, 64, 64) }, 0);
    assert_eq!([p.place(1), p.place(2)], [[0, 16], [8, 16]]);
    // A line: 64 texels.
    let p = Plane::new(&TextureDesc { dimension: Dimension::D1, mips: 3, layers: 2, ..flat(Format::R8Unorm, 100, 1) }, 0);
    assert_eq!([p.place(1), p.place(2)], [[128, 0], [192, 0]]);
    assert_eq!((p.row, p.tile), (256, Tile::Linear));
    // A volume's slices are whole tiles.
    let p = Plane::new(&TextureDesc { dimension: Dimension::D3, depth: 4, ..flat(Format::R8Unorm, 16, 16) }, 0);
    assert_eq!((p.qpitch, p.layers), (32, 4));
}

/// Page 78 and 79's sizes, and the pictures of pages 87 to 92.
#[test]
fn samples_of_depth_lie_in_cells() {
    for (samples, wide, high) in [(2, 72, 21), (4, 72, 44), (8, 144, 44)] {
        let p = Plane::new(&TextureDesc { samples, ..flat(Format::D32Float, 35, 21) }, 0);
        assert_eq!(p.elements(0), [wide, high]);
        assert_eq!(p.sample(3, 3, 0), [if samples == 8 { 9 } else { 5 }, if samples == 2 { 3 } else { 5 }]);
        assert_eq!(p.sample(0, 0, samples - 1), match samples {
            2 => [2, 0],
            4 => [2, 2],
            _ => [6, 2],
        });
    }
    // Those of colour are layers.
    let p = Plane::new(&TextureDesc { samples: 4, layers: 3, ..flat(Format::Rgba8Unorm, 35, 21) }, 0);
    assert_eq!((p.elements(0), p.slice(2, 3), p.layers), ([35, 21], 11, 12));
}

/// Page 103.
#[test]
fn depth_and_stencil_begin_where_the_table_says() {
    for (format, samples, align) in [(Format::D16Unorm, 1, [8, 8]), (Format::D16Unorm, 2, [16, 4]), (Format::D16Unorm, 4, [8, 8]), (Format::D16Unorm, 8, [16, 4]), (Format::D24UnormS8, 4, [8, 4]), (Format::D32Float, 1, [8, 4])] {
        assert_eq!(Plane::new(&TextureDesc { samples, ..flat(format, 64, 64) }, 0).align, align);
    }
    let d = flat(Format::D32FloatS8, 200, 100);
    let stencil = Plane::new(&d, 1);
    assert_eq!((stencil.align, stencil.tile, stencil.row, stencil.bytes), ([16, 8], STENCIL, 256, 1));
    let told = layout(&d).unwrap();
    assert_eq!(told.stencil.unwrap().mips[0].offset, stencil_start(&d));
}
