//! Scenes of formats: each one there is, as vertices, as a texture, as a
//! target, as storage and as a typed buffer. Their pictures are of floats,
//! so that nothing is lost on the way.

use crate::Case;
use crate::kit::*;
use alloc::vec;
use alloc::vec::Vec;
use opos_gputypes::Format::*;
use opos_gputypes::*;

pub fn cases() -> Vec<Case> {
    vec![
        scene!("vertex-formats", 64 x 48, Rgba32Float, vertex_formats),
        scene!("texture-formats", 64 x 56, Rgba32Float, texture_formats),
        scene!("target-formats", 64 x 49, Rgba32Float, target_formats),
        scene!("storage-formats", 64 x 48, Rgba32Float, storage_formats),
        scene!("buffer-formats", 64 x 48, Rgba32Float, buffer_formats),
        scene!("blocks", 64 x 16, Rgba32Float, blocks),
    ]
}

/// What the input assembler reads and what views of buffers may have.
const PLAIN: [Format; 23] = [
    Rgba32Float, Rgb32Float, Rgba16Float, Rgba16Unorm, Rgba16Snorm, Rg32Float, Rgb10a2Unorm, R11g11b10Float, Rgba8Unorm, Rgba8Snorm, Rg16Float, Rg16Unorm,
    Rg16Snorm, R32Float, Rg8Unorm, Rg8Snorm, R16Float, R16Unorm, R16Snorm, R8Unorm, R8Snorm, Bgra8Unorm, Bgrx8Unorm,
];
const UNSIGNED: [Format; 11] = [Rgba32Uint, Rgb32Uint, Rgba16Uint, Rg32Uint, Rgb10a2Uint, Rgba8Uint, Rg16Uint, R32Uint, Rg8Uint, R16Uint, R8Uint];
const SIGNED: [Format; 10] = [Rgba32Sint, Rgb32Sint, Rgba16Sint, Rg32Sint, Rgba8Sint, Rg16Sint, R32Sint, Rg8Sint, R16Sint, R8Sint];
/// Only textures have these; the first three are not drawn into as storage.
const COLORS: [Format; 8] = [Rgba8Srgb, Bgra8Srgb, Bgrx8Srgb, A8Unorm, B5g6r5Unorm, B5g5r5a1Unorm, Bgra4Unorm, Rgb9e5];

/// One of the three ways to read a format in a shader.
#[derive(Clone, Copy)]
enum As {
    Float,
    Uint,
    Sint,
}

impl As {
    fn of(self, names: [&'static str; 3]) -> &'static str {
        names[self as usize]
    }

    /// Makes large numbers small, as floats show them.
    fn scale(self) -> f32 {
        if matches!(self, As::Float) { 1.0 } else { 1.0 / 128.0 }
    }
}

fn all(also: &[Format]) -> Vec<(Format, As)> {
    let kinds = [(&PLAIN[..], As::Float), (&UNSIGNED[..], As::Uint), (&SIGNED[..], As::Sint), (also, As::Float)];
    kinds.into_iter().flat_map(|(all, how)| all.iter().map(move |&f| (f, how))).collect()
}

/// `count` texels at random; no infinities, and floats of few digits.
fn some(format: Format, seed: u32, count: usize) -> Vec<u8> {
    let bytes = noise(seed, count * texel(format) as usize);
    let numbers = |n: usize| bytes[..bytes.len() / n].iter().map(|&b| (f32::from(b) - 64.0) / 64.0).collect::<Vec<f32>>();
    match format {
        Rgba32Float | Rgb32Float | Rg32Float | R32Float => floats(&numbers(4)),
        Rgba16Float | Rg16Float | R16Float => halves(&numbers(2)),
        // The highest bit of each exponent.
        R11g11b10Float => bytes.as_chunks().0.iter().flat_map(|w| (u32::from_le_bytes(*w) & !(1 << 10 | 1 << 21 | 1 << 31)).to_le_bytes()).collect(),
        // Whole numbers of 32 bits that floats hold.
        Rgba32Uint | Rgb32Uint | Rg32Uint | R32Uint => bytes.as_chunks().0.iter().flat_map(|w| (u32::from_le_bytes(*w) >> 9).to_le_bytes()).collect(),
        Rgba32Sint | Rgb32Sint | Rg32Sint | R32Sint => bytes.as_chunks().0.iter().flat_map(|w| (i32::from_le_bytes(*w) >> 9).to_le_bytes()).collect(),
        _ => bytes,
    }
}

fn vertex_formats(k: &mut Kit) -> Done {
    k.vertices(0, 16, &[-1.0, -1.0, 0.5, 1.0, -1.0, 1.0, 0.5, 1.0, 1.0, -1.0, 0.5, 1.0, 1.0, 1.0, 0.5, 1.0])?;
    for (n, (format, how)) in all(&[]).into_iter().enumerate() {
        let mut d = k.plan(how.of(["v_format_f", "v_format_u", "v_format_s"]), "p_flat");
        // Something else before it.
        let offset = texel(format).min(4);
        d.elements = vec![element(0, Rgba32Float, 0, 0), Element { instances: 1, ..element(1, format, offset, 1) }];
        k.set(&d)?;
        let mut data = vec![0x55; offset as usize];
        data.extend(some(format, 40 + n as u32, 1));
        k.vertices_of(1, 20, &data)?;
        k.cell(inner(grid(n as u32, 8, 8)));
        k.draw(4, 1);
    }
    Ok(())
}

fn texture_formats(k: &mut Kit) -> Done {
    for (n, (format, how)) in all(&COLORS).into_iter().enumerate() {
        let n = n as u32;
        let t = k.texture(&flat(format, 4, 4, usage::SAMPLED))?;
        k.upload(part(&t, 0, 0), &some(format, 140 + n, 16))?;
        k.becomes(&t, Use::CopyTo, Use::Sampled);
        k.show(grid(n, 8, 8), &whole(&t), how.of(["p_show", "p_show_u", "p_show_s"]), [0, 0, 1], how.scale())?;
    }
    Ok(())
}

/// Cleared, drawn into, and blended with where that can be.
fn target_formats(k: &mut Kit) -> Done {
    let formats = all(&COLORS[..7]).into_iter().filter(|(f, _)| texel(*f) != 12);
    for (n, (format, how)) in formats.enumerate() {
        let t = k.texture(&flat(format, 8, 8, usage::TARGET | usage::SAMPLED))?;
        k.list.targets(&[&t], None);
        let whole_ones = !matches!(how, As::Float);
        let color = if whole_ones { [3.0, 2.0, 1.0, 2.0] } else { [0.25, 0.75, 0.5, 0.75] };
        k.push(Command::ClearColor { target: attach(&t, 0, 0, 1), color, areas: Vec::new() });
        let mut d = k.plan("v_screen", if whole_ones { "p_ramp_i" } else { "p_ramp" });
        d.targets = vec![plain(format)];
        k.set(&d)?;
        k.port([1.0, 1.0, 6.0, 6.0], [0, 0, 8, 8]);
        if whole_ones {
            // Below zero where the format has a sign.
            k.words(4, &[0, 0, if matches!(how, As::Sint) { -9_i32 as u32 } else { 40 }, 3]);
        } else {
            let signed = matches!(format, Rgba16Snorm | Rgba8Snorm | Rg16Snorm | Rg8Snorm | R16Snorm | R8Snorm | Rgba32Float | Rgba16Float | Rg32Float | Rg16Float | R32Float | R16Float);
            // Nowhere a number the format has, or just between two.
            k.reals(4, &if signed { [-0.97, 1.0] } else { [0.0, 0.97] });
        }
        k.quad();
        if !whole_ones {
            d.pixel = Some(shader("p_const"));
            d.targets[0].blend = Some(Blend { src: Factor::SrcAlpha, dst: Factor::InvSrcAlpha, op: BlendOp::Add, src_alpha: Factor::One, dst_alpha: Factor::InvSrcAlpha, op_alpha: BlendOp::Add });
            k.set(&d)?;
            k.reals(4, &[1.0, 0.25, 0.75, 0.53125]); // no mean just between two steps
            k.port([2.0, 2.0, 3.0, 5.0], [0, 0, 8, 8]);
            k.quad();
        }
        k.becomes(&t, Use::Target, Use::Sampled);
        k.home();
        k.show(grid(n as u32, 8, 8), &whole(&t), how.of(["p_show", "p_show_u", "p_show_s"]), [0; 3], how.scale())?;
    }
    Ok(())
}

/// Written by compute shaders.
fn storage_formats(k: &mut Kit) -> Done {
    let formats = all(&COLORS[3..7]).into_iter().filter(|(f, _)| texel(*f) != 12);
    for (n, (format, how)) in formats.enumerate() {
        let t = k.texture(&flat(format, 8, 8, usage::STORAGE | usage::SAMPLED))?;
        k.view(&[written(&t, 0)])?;
        if matches!(how, As::Float) {
            k.compute("c_fill")?;
            k.given(4, &[0, 1.0f32.to_bits()]);
        } else {
            k.compute("c_fill_i")?;
            k.given(6, &[if matches!(how, As::Sint) { -9_i32 as u32 } else { 40 }, 3]);
        }
        k.push(Command::Dispatch { groups: [1; 3] });
        k.becomes(&t, Use::Storage, Use::Sampled);
        k.show(grid(n as u32, 8, 8), &whole(&t), how.of(["p_show", "p_show_u", "p_show_s"]), [0; 3], how.scale())?;
    }
    Ok(())
}

/// Typed views of buffers, whose first elements lie before the view.
fn buffer_formats(k: &mut Kit) -> Done {
    for (n, (format, how)) in all(&[]).into_iter().enumerate() {
        let n = n as u32;
        let bytes = u64::from(texel(format));
        let b = k.buffer(&some(format, 240 + n, 40))?;
        let view = ViewDesc::Buffer { buffer: Buffer { offset: 4 * bytes, size: 36 * bytes, ..b }, stride: 0, format, write: false, counter: None };
        let at = inner(grid(n, 8, 8));
        k.cell(at);
        k.plain("v_screen", how.of(["p_texels", "p_texels_u", "p_texels_s"]))?;
        k.view(&[view])?;
        k.words(4, &[at[0], at[1], 6, how.scale().to_bits()]);
        k.quad();
    }
    Ok(())
}

/// Every block format, of blocks at random: all the ways to make one.
fn blocks(k: &mut Kit) -> Done {
    let formats = [Bc1Unorm, Bc1Srgb, Bc2Unorm, Bc2Srgb, Bc3Unorm, Bc3Srgb, Bc4Unorm, Bc4Snorm, Bc5Unorm, Bc5Snorm, Bc6hUf16, Bc6hSf16, Bc7Unorm, Bc7Srgb];
    for (n, format) in formats.into_iter().enumerate() {
        let n = n as u32;
        let t = k.texture(&flat(format, 8, 8, usage::SAMPLED))?;
        k.upload(part(&t, 0, 0), &noise(340 + n, 4 * texel(format) as usize))?;
        k.becomes(&t, Use::CopyTo, Use::Sampled);
        k.show(grid(n, 8, 8), &whole(&t), "p_show", [0; 3], 1.0)?;
    }
    Ok(())
}
