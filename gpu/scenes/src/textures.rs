//! Scenes of textures read through samplers.

use crate::Case;
use crate::kit::*;
use crate::states::COMPARES;
use alloc::vec;
use alloc::vec::Vec;
use opos_gputypes::*;

pub fn cases() -> Vec<Case> {
    vec![
        scene!("filters", 64 x 64, Rgba8Unorm, filters),
        scene!("wraps", 64 x 40, Rgba8Unorm, wraps),
        scene!("anisotropy", 64 x 32, Rgba8Unorm, anisotropy),
        scene!("lods", 64 x 32, Rgba8Unorm, lods),
        scene!("compared", 64 x 48, Rgba8Unorm, compared),
        scene!("gathers", 64 x 32, Rgba8Unorm, gathers),
        scene!("cube", 64 x 48, Rgba8Unorm, cube, 2, 0, "eight texels of full contrast in one pixel: places between texels are only known to 1/256, which may add a step"),
        scene!("volume", 64 x 32, Rgba8Unorm, volume),
        scene!("arrays", 64 x 72, Rgba8Unorm, arrays),
        scene!("swizzles", 64 x 32, Rgba8Unorm, swizzles),
        scene!("nothing", 32 x 32, Rgba8Unorm, nothing),
        scene!("sizes", 48 x 16, Rgba8Unorm, sizes),
        scene!("choices", 66 x 34, Rgba8Unorm, choices),
        scene!("depth-read", 32 x 32, Rgba8Unorm, depth_read),
    ]
}

/// A colour at random for each texel of each part.
fn speckled([x, y, z, layer, mip]: [u32; 5]) -> [u8; 4] {
    let n = noise(1 + x + 37 * y + 1009 * z + 5003 * layer + 20011 * mip, 8);
    [n[4], n[5], n[6], n[7]]
}

fn with_mips(width: u32, height: u32, mips: u32) -> TextureDesc {
    TextureDesc { mips, ..flat(Format::Rgba8Unorm, width, height, usage::SAMPLED) }
}

/// Every pair of filters inside a mip, between mips or not; larger than the
/// texture and smaller.
fn filters(k: &mut Kit) -> Done {
    let t = k.picture(&with_mips(8, 8, 2), speckled)?;
    k.plain("v_screen", "p_tex")?;
    k.view(&[whole(&t)])?;
    let which = |n: u32, bit: u32| if n >> bit & 1 == 0 { Filter::Point } else { Filter::Linear };
    for n in 0..16 {
        k.sampler(&[SamplerDesc { min: which(n, 0), mag: which(n, 1), mip: which(n, 2), ..LINEAR }])?;
        let by = if n < 8 { 1.0 } else { 3.25 };
        k.reals(4, &[by, by, ASIDE, ASIDE]);
        k.cell(inner(grid(n, 4, 16)));
        k.quad();
    }
    Ok(())
}

/// Beyond every side of a texture, in five ways: another one down than
/// across. Then the third axis, of a volume.
fn wraps(k: &mut Kit) -> Done {
    let all = [Wrap::Repeat, Wrap::Mirror, Wrap::Clamp, Wrap::Border, Wrap::MirrorOnce];
    let t = k.picture(&with_mips(4, 4, 1), speckled)?;
    let v = k.picture(&TextureDesc { dimension: Dimension::D3, depth: 4, ..with_mips(4, 4, 1) }, speckled)?;
    for n in 0..15 {
        let row = n / 5;
        let filter = if row == 0 { Filter::Point } else { Filter::Linear };
        let desc = SamplerDesc { min: filter, mag: filter, wrap: [all[n % 5], all[(n + 1) % 5], all[(n + if row == 2 { 0 } else { 2 }) % 5]], border: [0.25, 1.0, 0.5, 0.75], ..LINEAR };
        k.sampler(&[desc])?;
        k.cell(inner([12 * (n as u32 % 5), 13 * row as u32, 12, 13]));
        if row < 2 {
            k.plain("v_screen", "p_tex")?;
            k.view(&[whole(&t)])?;
            k.reals(4, &[3.125, 3.0625, -1.0, -1.03125]);
        } else {
            k.plain("v_screen", "p_volume")?;
            k.view(&[whole(&v)])?;
            k.reals(4, &[1.0, 1.0, 0.0, 0.0, 1.34375, 0.0]);
        }
        k.quad();
    }
    Ok(())
}

fn anisotropy(k: &mut Kit) -> Done {
    let t = k.picture(&with_mips(32, 32, 5), speckled)?;
    k.plain("v_screen", "p_tex")?;
    k.view(&[whole(&t)])?;
    for (n, most) in [1, 2, 4, 16].into_iter().enumerate() {
        k.sampler(&[SamplerDesc { anisotropy: most, ..LINEAR }])?;
        for (row, by) in [[5.0, 0.5], [0.4375, 3.0]].into_iter().enumerate() {
            k.reals(4, &[by[0], by[1], 0.0, 0.0]);
            k.cell(inner([16 * n as u32, 16 * row as u32, 16, 16]));
            k.quad();
        }
    }
    Ok(())
}

/// The mip as a shader asks for it in four ways, as a sampler changes it in
/// three, and which one it would be.
fn lods(k: &mut Kit) -> Done {
    let t = k.picture(&with_mips(16, 16, 5), speckled)?;
    k.plain("v_screen", "p_lods")?;
    k.view(&[whole(&t)])?;
    let samplers = [LINEAR, LINEAR, LINEAR, LINEAR, SamplerDesc { bias: 1.25, ..LINEAR }, SamplerDesc { min_lod: 2.5, ..LINEAR }, SamplerDesc { max_lod: 0.375, ..LINEAR }, SamplerDesc { min_lod: 1.0, ..LINEAR }];
    for (n, sampler) in samplers.into_iter().enumerate() {
        let n = n as u32;
        k.sampler(&[sampler])?;
        let how = if n < 4 { n } else { 0 };
        if n == 7 {
            k.plain("v_screen", "p_lod_of")?;
        }
        k.reals(4, &[2.25, 1.75, 0.0, 0.0]);
        k.words(8, &[how]);
        k.reals(9, &[1.75, 0.25, 0.125]);
        k.cell(inner(grid(n, 4, 16)));
        k.quad();
    }
    Ok(())
}

/// Every comparison, with filters and without; depth in three formats.
fn compared(k: &mut Kit) -> Done {
    let depth = |x: u32, y: u32| (noise(900 + x + 11 * y, 4)[3] >> 6) as f32 * 0.25;
    let mut views = Vec::new();
    for (format, seen) in [(Format::D32Float, Format::R32Float), (Format::D16Unorm, Format::R16Unorm), (Format::D24UnormS8, Format::R24UnormX8)] {
        let t = k.texture(&flat(format, 8, 8, usage::DEPTH | usage::SAMPLED))?;
        k.fill(&t, |[x, y, ..]| {
            let z = depth(x, y);
            match format {
                Format::D32Float => z.to_le_bytes().to_vec(),
                Format::D16Unorm => ((z * 65535.0) as u16).to_le_bytes().to_vec(),
                _ => ((z * 16777215.0) as u32).to_le_bytes().to_vec(),
            }
        })?;
        views.push(seen_as(&t, seen));
    }
    k.plain("v_screen", "p_less")?;
    for n in 0..12 {
        let compare = if n < 8 { COMPARES[n as usize] } else { [Compare::Less, Compare::Greater][n as usize % 2] };
        let filter = if n % 2 == 0 { Filter::Linear } else { Filter::Point };
        k.view(&views[if n < 8 { 0 } else { (n as usize - 6) / 2 }..][..1])?;
        k.sampler(&[SamplerDesc { compare: Some(compare), min: filter, mag: filter, ..LINEAR }])?;
        k.reals(4, &[1.75, 1.5, 0.0, 0.0, if n < 8 { 0.5 } else { 0.375 }]);
        k.cell(inner(grid(n, 4, 16)));
        k.quad();
    }
    Ok(())
}

/// Four texels at once, of each channel and compared; and moved ones.
fn gathers(k: &mut Kit) -> Done {
    let t = k.picture(&with_mips(8, 8, 1), speckled)?;
    let z = k.texture(&flat(Format::D32Float, 8, 8, usage::DEPTH | usage::SAMPLED))?;
    k.fill(&z, |[x, y, ..]| (f32::from(noise(700 + x + 11 * y, 4)[3]) / 256.0).to_le_bytes().to_vec())?;
    k.view(&[whole(&t)])?;
    k.sampler(&[LINEAR])?;
    k.reals(4, &[1.125, 1.125, 0.04, 0.04]);
    k.plain("v_screen", "p_gather")?;
    for channel in 0..4 {
        k.words(8, &[channel]);
        k.cell(inner(grid(channel, 4, 16)));
        k.quad();
    }
    k.plain("v_screen", "p_offset")?;
    k.cell(inner(grid(4, 4, 16)));
    k.quad();
    k.plain("v_screen", "p_gather_less")?;
    k.view(&[seen_as(&z, Format::R32Float)])?;
    k.sampler(&[SamplerDesc { compare: Some(Compare::Less), ..LINEAR }])?;
    k.reals(8, &[0.5]);
    k.cell(inner(grid(5, 4, 16)));
    k.quad();
    Ok(())
}

/// Six sides and what lies beyond their edges, of the first cube and,
/// between two mips, of the second.
fn cube(k: &mut Kit) -> Done {
    let t = k.picture(&TextureDesc { dimension: Dimension::Cube, layers: 12, ..with_mips(8, 8, 2) }, speckled)?;
    k.plain("v_screen", "p_cube")?;
    k.view(&[whole(&t)])?;
    k.sampler(&[LINEAR])?;
    for n in 0..12 {
        k.words(8, &[n % 6]);
        k.reals(9, if n < 6 { &[0.0, 0.25] } else { &[1.0, 0.5] });
        k.cell(inner(grid(n, 4, 16)));
        k.quad();
    }
    Ok(())
}

/// A volume at some depths, between slices and between mips; lines.
fn volume(k: &mut Kit) -> Done {
    let v = k.picture(&TextureDesc { dimension: Dimension::D3, depth: 4, ..with_mips(8, 8, 2) }, speckled)?;
    k.plain("v_screen", "p_volume")?;
    k.view(&[whole(&v)])?;
    k.sampler(&[SamplerDesc { wrap: [Wrap::Clamp; 3], ..LINEAR }])?;
    for (n, [w, lod]) in [[0.125, 0.0], [0.5, 0.0], [0.6875, 0.5], [0.9375, 1.0]].into_iter().enumerate() {
        k.reals(4, &[1.0, 1.0, ASIDE, ASIDE, w, lod]);
        k.cell(inner(grid(n as u32, 4, 16)));
        k.quad();
    }
    let lines = k.picture(&TextureDesc { dimension: Dimension::D1, layers: 3, ..with_mips(16, 1, 3) }, speckled)?;
    k.plain("v_screen", "p_line")?;
    k.view(&[whole(&lines)])?;
    k.reals(8, &[3.0]);
    k.cell([1, 17, 27, 14]);
    k.quad();
    k.cell([33, 17, 7, 14]);
    k.quad();
    Ok(())
}

/// Views of some layers and some mips; a cube's sides as layers.
fn arrays(k: &mut Kit) -> Done {
    let t = k.picture(&TextureDesc { layers: 5, ..with_mips(16, 16, 4) }, speckled)?;
    let some = |mip, mips, layer, layers| {
        let ViewDesc::Texture { texture, format, dimension, plane, swizzle, write, .. } = whole(&t) else { unreachable!() };
        ViewDesc::Texture { texture, format, dimension, mip, mips, layer, layers, plane, swizzle, write }
    };
    k.plain("v_screen", "p_array")?;
    k.sampler(&[LINEAR])?;
    // The layer is rounded, and held within the view.
    for (n, (view, layer, by)) in [(some(0, 4, 0, 5), 3.0, 1.0), (some(0, 4, 1, 2), 0.75, 1.5), (some(1, 2, 2, 3), 1.25, 2.5), (some(3, 1, 4, 1), 7.0, 1.0)].into_iter().enumerate() {
        k.view(&[view])?;
        k.reals(4, &[by, by, 0.0, 0.0, layer]);
        k.cell(inner(grid(n as u32, 4, 16)));
        k.quad();
    }
    let sides = k.picture(&TextureDesc { dimension: Dimension::Cube, layers: 6, ..with_mips(16, 16, 1) }, speckled)?;
    let ViewDesc::Texture { texture, format, mip, mips, layers, plane, swizzle, write, .. } = whole(&sides) else { unreachable!() };
    let sides = ViewDesc::Texture { texture, format, dimension: Dimension::D2, mip, mips, layer: 0, layers, plane, swizzle, write };
    for side in 0..6 {
        k.show(inner(grid(4 + side, 4, 16)), &sides, "p_show", [0, side, 0], 1.0)?;
    }
    // Texels of a mip and a layer inside a view.
    k.show(inner(grid(10, 4, 16)), &some(1, 3, 2, 2), "p_show", [1, 1, 2], 1.0)?;
    for n in 0..20 {
        let [x, y, w, h] = grid(n, 8, 8);
        k.show([x, y + 48, w - 1, h - 1], &whole(&t), "p_show", [n / 5, n % 5, n / 5], 1.0)?;
    }
    Ok(())
}

/// Direct3D 11 has none: the reference's shader turns the channels round.
fn swizzles(k: &mut Kit) -> Done {
    let t = k.picture(&with_mips(8, 8, 1), speckled)?;
    let u = k.texture(&flat(Format::Rgba8Uint, 8, 8, usage::SAMPLED))?;
    k.fill(&u, |at| speckled(at).to_vec())?;
    k.sampler(&[LINEAR])?;
    for (n, turned) in [[2, 1, 0, 3], [3, 3, 3, 5], [4, 5, 0, 1], [0, 4, 5, 2], [1, 2, 3, 0], [5, 0, 4, 4]].into_iter().enumerate() {
        let n = n as u32;
        let at = inner(grid(n, 4, 16));
        let ViewDesc::Texture { texture, format, dimension, mip, mips, layer, layers, plane, write, .. } = whole(if n < 4 { &t } else { &u }) else { unreachable!() };
        let view = ViewDesc::Texture { texture, format, dimension, mip, mips, layer, layers, plane, write, swizzle: turned };
        if n < 4 {
            k.cell(at);
            k.plain("v_screen", "p_tex")?;
            k.view(&[view])?;
            k.reals(4, &[1.0, 1.0, 0.0, 0.0]);
            k.quad();
        } else {
            k.show(at, &view, "p_show_u", [0, 0, 1], 1.0 / 255.0)?;
        }
    }
    Ok(())
}

fn nothing(k: &mut Kit) -> Done {
    k.plain("v_screen", "p_nothing")?;
    k.view(&[Dimension::D1, Dimension::D2, Dimension::D3, Dimension::Cube].map(ViewDesc::Null))?;
    k.sampler(&[LINEAR])?;
    k.cell([2, 2, 28, 28]);
    k.quad();
    Ok(())
}

fn sizes(k: &mut Kit) -> Done {
    let some = |dimension, width, height, depth, layers, mips| TextureDesc { dimension, depth, layers, ..with_mips(width, height, mips) };
    let all = [some(Dimension::D1, 40, 1, 1, 7, 3), some(Dimension::D2, 48, 20, 1, 5, 4), some(Dimension::D3, 24, 32, 9, 1, 2), some(Dimension::Cube, 16, 16, 1, 18, 5)];
    let mut views = Vec::new();
    for d in all {
        views.push(whole(&k.texture(&d)?));
    }
    let b = k.room(256)?;
    views.push(ViewDesc::Buffer { buffer: Buffer { size: 50 * 4, ..b.clone() }, stride: 0, format: Format::Rgba8Unorm, write: false, counter: None });
    views.push(raw(&Buffer { size: 60, ..b }, false));
    k.plain("v_screen", "p_sizes")?;
    k.view(&views)?;
    for n in 0..12 {
        k.words(8, &[n % 6, n / 6]);
        k.cell(inner(grid(n, 6, 8)));
        k.quad();
    }
    Ok(())
}

/// Another view and sampler from pixel to pixel; views from two tables.
fn choices(k: &mut Kit) -> Done {
    let mut views = Vec::new();
    for n in 0..4 {
        views.push(whole(&k.picture(&with_mips(4 << (n % 2), 8, 1), |[x, y, ..]| speckled([x, y, n, 0, 9]))?));
    }
    k.plain("v_screen", "p_varies")?;
    k.view(&views)?;
    k.sampler(&[POINT, SamplerDesc { wrap: [Wrap::Mirror; 3], ..LINEAR }])?;
    k.words(4, &[0, 0]);
    k.cell([1, 1, 32, 32]);
    k.quad();
    let [a, b] = [1, 2].map(|n| k.picture(&with_mips(32, 32, 1), |[x, y, ..]| speckled([x / 4, y / 3, n, 1, 9])));
    let second = k.views_at(&[whole(&b?)])?;
    k.plain("v_screen", "p_tables")?;
    k.view(&[whole(&a?)])?;
    k.words(3, &[second, 34, 0]);
    k.cell([35, 1, 30, 30]);
    k.quad();
    Ok(())
}

/// Depth that a draw is tested against and its shader reads at once.
fn depth_read(k: &mut Kit) -> Done {
    let z = k.texture(&flat(Format::D32Float, 32, 32, usage::DEPTH | usage::SAMPLED))?;
    let t = k.target.clone();
    k.list.targets(&[&t], Some(&z));
    k.push(Command::ClearDepth { target: attach(&z, 0, 0, 1), depth: Some(0.875), stencil: None, areas: Vec::new() });
    let mut d = k.plan("v_screen", "p_depth");
    d.depth_format = Format::D32Float;
    d.depth.test = Some(Compare::Less);
    d.depth.write = true;
    k.set(&d)?;
    k.reals(4, &RED);
    k.cell([3, 3, 26, 20]);
    k.quad();
    k.becomes(&z, Use::DepthWrite, Use::DepthRead);
    k.becomes(&z, Use::DepthWrite, Use::Sampled);
    d.pixel = Some(shader("p_show"));
    d.depth.write = false;
    k.set(&d)?;
    k.view(&[seen_as(&z, Format::R32Float)])?;
    k.words(4, &[0, 0, 0, 1.0f32.to_bits(), 0, 0]);
    k.reals(2, &[0.5]);
    k.port([4.0, 6.0, 24.0, 23.0], [0, 0, 32, 32]);
    k.quad();
    Ok(())
}
