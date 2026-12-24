//! Scenes of what happens to a pixel after its shader: depth, stencil,
//! blending, masks, samples.

use crate::Case;
use crate::kit::*;
use alloc::vec;
use alloc::vec::Vec;
use opos_gputypes::*;

pub fn cases() -> Vec<Case> {
    vec![
        scene!("depth-tests", 64 x 32, Rgba8Unorm, depth_tests),
        scene!("depth-formats", 64 x 64, Rgba8Unorm, depth_formats),
        scene!("depth-shader", 64 x 64, Rgba8Unorm, depth_shader),
        scene!("stencil-ops", 64 x 32, Rgba8Unorm, stencil_ops, exact),
        scene!("stencil-tests", 64 x 48, Rgba8Unorm, stencil_tests, exact),
        scene!("blend-factors", 64 x 64, Rgba8Unorm, blend_factors),
        scene!("blend-ops", 64 x 64, Rgba8Unorm, blend_ops),
        scene!("logic", 64 x 64, Rgba8Unorm, logic, exact),
        scene!("masks", 64 x 64, Rgba8Unorm, masks),
        scene!("targets", 64 x 32, Rgba8Unorm, targets),
        scene!("samples", 96 x 48, Rgba8Unorm, samples),
        scene!("sampling", 80 x 64, Rgba8Unorm, sampling),
        scene!("fades", 64 x 48, Rgba8Unorm, fades),
    ]
}

pub const COMPARES: [Compare; 8] =
    [Compare::Never, Compare::Less, Compare::Equal, Compare::LessEqual, Compare::Greater, Compare::NotEqual, Compare::GreaterEqual, Compare::Always];

fn clear_depth(t: &Texture, depth: Option<f32>, stencil: Option<u8>, areas: Vec<[i32; 4]>) -> Command {
    Command::ClearDepth { target: attach(t, 0, 0, 1), depth, stencil, areas }
}

/// `v_screen` with `p_ramp` from 0 to 1: a colour for each pixel, so that a
/// shift shows wherever something is drawn.
fn ramp(k: &mut Kit) {
    k.reals(4, &[0.0, 1.0]);
}

/// Depth 0.5 against 0.25, 0.5 and 0.75, which stand side by side in each
/// cell.
fn depth_tests(k: &mut Kit) -> Done {
    let z = k.texture(&flat(Format::D32Float, 64, 32, usage::DEPTH))?;
    let t = k.target.clone();
    k.list.targets(&[&t], Some(&z));
    k.push(clear_depth(&z, Some(0.75), None, Vec::new()));
    for (n, depth) in [0.25, 0.5].into_iter().enumerate() {
        let left = 5 * n as i32;
        k.push(clear_depth(&z, Some(depth), None, (0..4).map(|c| [16 * c + left, 0, 16 * c + left + 5, 32]).collect()));
    }
    ramp(k);
    k.reals(2, &[0.5]);
    for (n, test) in COMPARES.into_iter().enumerate() {
        let mut d = k.plan("v_screen", "p_ramp");
        d.depth_format = Format::D32Float;
        d.depth.test = Some(test);
        k.set(&d)?;
        k.cell(inner(grid(n as u32, 4, 16)));
        if test == Compare::Never {
            k.unseen("no pixel passes");
        }
        k.quad();
    }
    Ok(())
}

/// Two slopes through each other in every format, then the depth itself; in
/// the second half stencil too.
fn depth_formats(k: &mut Kit) -> Done {
    use Format::*;
    for (n, (format, seen, stencil)) in [(D16Unorm, R16Unorm, Unknown), (D32Float, R32Float, Unknown), (D24UnormS8, R24UnormX8, X24G8Uint), (D32FloatS8, R32FloatX8, X32G8Uint)].into_iter().enumerate() {
        let z = k.texture(&flat(format, 16, 16, usage::DEPTH | usage::SAMPLED))?;
        let c = k.texture(&flat(Rgba8Unorm, 16, 16, usage::TARGET | usage::SAMPLED))?;
        k.list.targets(&[&c], Some(&z));
        k.push(Command::ClearColor { target: attach(&c, 0, 0, 1), color: GOLD, areas: Vec::new() });
        let has = stencil != Unknown;
        k.push(clear_depth(&z, Some(0.875), has.then_some(40), Vec::new()));
        let mut d = k.plan("v_color", "p_color");
        d.depth_format = format;
        d.depth.test = Some(Compare::LessEqual);
        d.depth.write = true;
        d.depth.stencil = has;
        d.depth.front.pass = StencilOp::IncClamp;
        d.depth.back.pass = StencilOp::Replace;
        k.push(Command::StencilRef(200));
        k.set(&d)?;
        let slope = |a, b, color| [corner4([-0.875, -0.875, a, 1.0], color), corner4([-0.875, 0.75, a, 1.0], color), corner4([0.875, -0.875, b, 1.0], color), corner4([0.875, 0.75, b, 1.0], color)];
        k.corners(&slope(0.125, 0.75, RED))?;
        k.draw(4, 1);
        k.corners(&slope(0.625, 0.25, BLUE))?;
        k.draw(4, 1);
        k.becomes(&z, Use::DepthWrite, Use::Sampled);
        k.becomes(&c, Use::Target, Use::Sampled);
        k.home();
        let row = n as u32 * 4;
        k.show(grid(row, 4, 16), &whole(&c), "p_show", [0; 3], 1.0)?;
        k.show(grid(row + 1, 4, 16), &seen_as(&z, seen), "p_show", [0; 3], 1.0)?;
        if has {
            k.show(grid(row + 2, 4, 16), &seen_as(&z, stencil), "p_show_u", [0; 3], 1.0 / 255.0)?;
        }
    }
    Ok(())
}

/// Shaders that set the depth, leave pixels out, and count the pixels they
/// run for before or after the test.
fn depth_shader(k: &mut Kit) -> Done {
    let z = k.texture(&flat(Format::D24UnormS8, 64, 64, usage::DEPTH))?;
    let t = k.target.clone();
    k.list.targets(&[&t], Some(&z));
    k.push(clear_depth(&z, Some(0.75), Some(0), Vec::new()));
    let mut d = k.plan("v_screen", "p_depth");
    d.depth_format = Format::D24UnormS8;
    d.depth.test = Some(Compare::Less);
    d.depth.write = true;
    k.set(&d)?;
    k.cell([1, 1, 30, 30]);
    k.reals(4, &RED);
    k.quad();
    // Behind the left of it.
    d.pixel = Some(shader("p_const"));
    k.set(&d)?;
    k.reals(2, &[0.625]);
    k.reals(4, &GREEN);
    k.port([1.0, 9.0, 30.0, 14.0], [0, 0, 32, 32]);
    k.quad();
    // A pixel left out leaves no depth either.
    d.pixel = Some(shader("p_discard"));
    k.set(&d)?;
    k.cell([33, 1, 30, 30]);
    k.reals(4, &GOLD);
    k.reals(2, &[0.25]);
    k.quad();
    d.pixel = Some(shader("p_ramp"));
    k.set(&d)?;
    ramp(k);
    k.reals(2, &[0.5]);
    k.quad();
    // Half of what these draw is hidden.
    let counts = k.room(256)?;
    k.reals(4, &BLUE);
    for (n, name) in ["p_count", "p_count_early"].into_iter().enumerate() {
        let n = n as u32;
        d.pixel = Some(shader(name));
        d.depth.write = true;
        k.set(&d)?;
        k.list.root_address(false, 8, counts.memory.address + u64::from(16 * n));
        // Edges on even pixels: of a square of four half behind something,
        // WARP counts more than what is seen.
        k.reals(2, &[0.25]);
        k.port([(32 * n + 2) as f32, 34.0, 16.0, 12.0], [0, 32, 64, 32]);
        k.quad();
        k.port([(32 * n + 4) as f32, 36.0, 26.0, 8.0], [0, 32, 64, 32]);
        k.reals(2, &[0.5]);
        k.quad();
    }
    k.turns(&counts, Use::Storage, Use::Sampled);
    k.home();
    k.bytes([1, 50, 8, 1], &counts, 8)
}

/// Every operation, when stencil fails, when depth fails and when both
/// pass, on four values below each other.
fn stencil_ops(k: &mut Kit) -> Done {
    use StencilOp::*;
    let z = k.texture(&flat(Format::D24UnormS8, 64, 32, usage::DEPTH | usage::SAMPLED))?;
    k.list.targets(&[], Some(&z));
    k.push(clear_depth(&z, Some(0.5), Some(20), Vec::new()));
    for (n, value) in [0, 1, 40, 255].into_iter().enumerate() {
        let top = 2 * n as i32;
        k.push(clear_depth(&z, None, Some(value), (0..3).map(|r| [0, 8 * r + top, 64, 8 * r + top + 2]).collect()));
    }
    k.push(Command::StencilRef(0x2a));
    for (row, column) in (0..3).flat_map(|r| (0..8).map(move |c| (r, c))) {
        let op = [Keep, Zero, Replace, IncClamp, DecClamp, Invert, IncWrap, DecWrap][column as usize];
        let mut d = k.plan("v_screen", "");
        d.targets = Vec::new();
        d.depth_format = Format::D24UnormS8;
        d.depth.stencil = true;
        d.depth.test = Some(if row == 1 { Compare::Greater } else { Compare::Always });
        let test = if row == 0 { Compare::Never } else { Compare::Always };
        // The two others must not happen: they would show as zeros.
        let or = |at| if row == at { op } else { Zero };
        d.depth.front = StencilFace { fail: or(0), depth_fail: or(1), pass: or(2), test };
        d.depth.back = d.depth.front;
        k.set(&d)?;
        k.reals(2, &[0.25]);
        k.port([(8 * column + 1) as f32, (8 * row) as f32, 6.0, 8.0], [8 * column, 8 * row, 8, 8]);
        if op == Keep {
            k.unseen("what it keeps is there already");
        }
        k.quad();
    }
    k.becomes(&z, Use::DepthWrite, Use::Sampled);
    k.home();
    let ViewDesc::Texture { texture, format, dimension, mip, mips, layer, layers, plane, write, .. } = seen_as(&z, Format::X24G8Uint) else { unreachable!() };
    let grey = ViewDesc::Texture { texture, format, dimension, mip, mips, layer, layers, plane, write, swizzle: [1, 1, 1, 5] };
    // Five times as bright: one more or less must show.
    k.show([0, 0, 64, 24], &grey, "p_show_u", [0; 3], 5.0 / 255.0)
}

/// Every comparison behind a mask, then two faces that do two things.
fn stencil_tests(k: &mut Kit) -> Done {
    let z = k.texture(&flat(Format::D32FloatS8, 64, 48, usage::DEPTH | usage::SAMPLED))?;
    let t = k.target.clone();
    k.list.targets(&[&t], Some(&z));
    // Below, at and above 0x34 where the mask 0x3c looks.
    for (n, value) in [0xf0, 0x77, 0x3a].into_iter().enumerate() {
        let left = 5 * n as i32;
        k.push(clear_depth(&z, Some(1.0), Some(value), (0..4).map(|c| [16 * c + left, 0, 16 * c + left + if n == 2 { 6 } else { 5 }, 48]).collect()));
    }
    ramp(k);
    k.push(Command::StencilRef(0x35));
    let mut d = k.plan("v_screen", "p_ramp");
    d.depth_format = Format::D32FloatS8;
    d.depth.stencil = true;
    d.depth.read_mask = 0x3c;
    for (n, test) in COMPARES.into_iter().enumerate() {
        d.depth.front.test = test;
        d.depth.back.test = test;
        k.set(&d)?;
        k.cell(inner(grid(n as u32, 4, 16)));
        if test == Compare::Never {
            k.unseen("no pixel passes");
        }
        k.quad();
    }
    let mut d = k.plan("v_color", "p_color");
    d.depth_format = Format::D32FloatS8;
    d.depth.stencil = true;
    d.depth.write_mask = 0x0f;
    d.depth.front.pass = StencilOp::Invert;
    d.depth.back.pass = StencilOp::Replace;
    k.set(&d)?;
    k.cell([0, 32, 32, 16]);
    k.corners(&[corner(-0.75, -0.75, RED), corner(-0.75, 0.75, RED), corner(0.625, -0.75, GREEN), corner(0.625, 0.75, GREEN), corner(0.875, -0.75, GREEN), corner(0.875, 0.75, GREEN)])?;
    k.draw(3, 1);
    // The other way round.
    d.topology = Topology::Triangles;
    k.set(&d)?;
    k.wide_indices(&[2, 1, 3, 4, 5, 3])?;
    k.push(Command::DrawIndexed { indices: 3, instances: 1, first: 0, base: 0, first_instance: 0 });
    k.becomes(&z, Use::DepthWrite, Use::Sampled);
    k.home();
    // The lower strip of it, beside its picture.
    k.cell([32, 32, 32, 16]);
    k.plain("v_screen", "p_show_u")?;
    k.view(&[seen_as(&z, Format::X32G8Uint)])?;
    k.words(4, &[32, 0, 0, (1.0f32 / 255.0).to_bits(), 0, 0]);
    k.quad();
    Ok(())
}

const REPLACE: Blend = Blend { src: Factor::One, dst: Factor::Zero, op: BlendOp::Add, src_alpha: Factor::One, dst_alpha: Factor::Zero, op_alpha: BlendOp::Add };

/// Every factor for the new colour, for the old one, and for either alpha,
/// over a ramp in all four channels.
fn blend_factors(k: &mut Kit) -> Done {
    use Factor::*;
    k.cell([0, 0, 64, 60]);
    k.plain("v_screen", "p_ramp")?;
    ramp(k);
    k.quad();
    k.push(Command::BlendConstant([0.5, 0.25, 0.75, 0.875]));
    k.reals(4, &[0.375, 0.25, 0.125, 0.25]);
    k.reals(8, &[0.25, 0.875, 0.125, 0.375]);
    let all = [Zero, One, Src, InvSrc, SrcAlpha, InvSrcAlpha, Dst, InvDst, DstAlpha, InvDstAlpha, SrcAlphaSat, Constant, InvConstant, Src1, InvSrc1, Src1Alpha, InvSrc1Alpha];
    let plain = |f: &Factor| !matches!(f, Src | InvSrc | Dst | InvDst | Src1 | InvSrc1);
    let mut blends: Vec<Blend> = Vec::new();
    blends.extend(all.iter().map(|&src| Blend { src, ..REPLACE }));
    blends.extend(all.iter().map(|&dst| Blend { dst, ..REPLACE }));
    blends.extend(all.iter().filter(|f| plain(f)).map(|&src_alpha| Blend { src_alpha, ..REPLACE }));
    blends.extend(all.iter().filter(|f| plain(f)).map(|&dst_alpha| Blend { dst_alpha, ..REPLACE }));
    for (n, blend) in blends.into_iter().enumerate() {
        let mut d = k.plan("v_screen", "p_two");
        d.targets[0].blend = Some(blend);
        k.set(&d)?;
        k.cell(inner(grid(n as u32, 8, 8)));
        k.quad();
    }
    Ok(())
}

/// Each operation for the colour with each for alpha.
fn blend_ops(k: &mut Kit) -> Done {
    let all = [BlendOp::Add, BlendOp::Sub, BlendOp::RevSub, BlendOp::Min, BlendOp::Max];
    k.cell([0, 0, 62, 62]);
    k.plain("v_screen", "p_ramp")?;
    ramp(k);
    k.quad();
    k.reals(4, &[0.5, 0.375, 0.625, 0.25]);
    for n in 0..25 {
        let mut d = k.plan("v_screen", "p_const");
        d.targets[0].blend = Some(Blend { src: Factor::One, dst: Factor::One, op: all[n / 5], src_alpha: Factor::One, dst_alpha: Factor::One, op_alpha: all[n % 5] });
        k.set(&d)?;
        k.cell(inner(grid(n as u32, 5, 12)));
        k.quad();
    }
    Ok(())
}

/// Direct3D 12's sixteen operations on whole numbers.
fn logic(k: &mut Kit) -> Done {
    let t = k.texture(&flat(Format::Rgba8Uint, 64, 64, usage::TARGET | usage::SAMPLED))?;
    k.list.targets(&[&t], None);
    k.push(Command::ClearColor { target: attach(&t, 0, 0, 1), color: [200.0, 100.0, 50.0, 255.0], areas: Vec::new() });
    let mut d = k.plan("v_screen", "p_ramp_i");
    d.targets = vec![plain(Format::Rgba8Uint)];
    k.set(&d)?;
    k.words(4, &[0, 0, 3, 3]);
    k.cell([0, 0, 64, 62]);
    k.quad();
    d.pixel = Some(shader("p_const_i"));
    k.words(4, &[0x5a, 0xc3, 0x0f, 0x69]);
    for n in 0..16 {
        d.targets[0].logic = Some(n);
        k.set(&d)?;
        k.cell(inner(grid(n.into(), 4, 16)));
        if n == 4 {
            k.unseen("the operation that does nothing");
        }
        k.quad();
    }
    k.becomes(&t, Use::Target, Use::Sampled);
    k.home();
    k.show([0, 0, 64, 63], &whole(&t), "p_show_u", [0; 3], 1.0 / 255.0)
}

fn masks(k: &mut Kit) -> Done {
    ramp(k);
    for mask in 0..16 {
        let mut d = k.plan("v_screen", "p_ramp");
        d.targets[0].mask = mask;
        k.set(&d)?;
        k.cell(inner(grid(mask.into(), 4, 16)));
        if mask == 0 {
            k.unseen("no channel is written");
        }
        k.quad();
    }
    Ok(())
}

/// Eight at once, one of which is not there; each format, mask and blend its
/// own.
fn targets(k: &mut Kit) -> Done {
    use Format::*;
    let formats = [Rgba8Unorm, Rgba16Float, R32Uint, Unknown, Bgra8Unorm, R16Float, Rgba16Sint, Rg8Unorm];
    let mut all = Vec::new();
    for (n, f) in formats.into_iter().enumerate() {
        if f == Unknown {
            all.push(None);
            continue;
        }
        let t = k.texture(&flat(f, 16, 16, usage::TARGET | usage::SAMPLED))?;
        let whole_ones = matches!(f, R32Uint | Rgba16Sint);
        let color = if whole_ones { [90.0 + n as f32, 60.0, 30.0, 1.0] } else { [0.25, 0.5, 0.75, 1.0] };
        k.push(Command::ClearColor { target: attach(&t, 0, 0, 1), color, areas: Vec::new() });
        all.push(Some(t));
    }
    k.push(Command::Targets { color: all.iter().map(|t| t.as_ref().map(|t| attach(t, 0, 0, 1))).collect(), depth: None });
    let mut d = k.plan("v_screen", "p_eight");
    d.targets = formats.map(plain).to_vec();
    d.targets[0].mask = 0b1010;
    d.targets[1].blend = Some(Blend { src: Factor::Constant, dst: Factor::InvConstant, ..REPLACE });
    k.set(&d)?;
    k.push(Command::BlendConstant([0.25, 0.5, 0.75, 1.0]));
    k.port([1.0, 1.0, 14.0, 14.0], [0, 0, 16, 16]);
    k.words(4, &[0, 0]);
    k.quad();
    k.home();
    for (n, t) in all.iter().enumerate() {
        let Some(t) = t else { continue };
        k.becomes(t, Use::Target, Use::Sampled);
        let (how, by) = match t.desc.format {
            R32Uint => ("p_show_u", 1.0 / 255.0),
            Rgba16Sint => ("p_show_s", 1.0 / 255.0),
            _ => ("p_show", 1.0),
        };
        k.show(grid(n as u32, 4, 16), &whole(t), how, [0; 3], by)?;
    }
    Ok(())
}

fn several(k: &mut Kit, samples: u32, width: u32, height: u32) -> Result<Texture, Error> {
    let t = k.texture(&TextureDesc { samples, ..flat(Format::Rgba8Unorm, width, height, usage::TARGET | usage::SAMPLED) })?;
    k.list.targets(&[&t], None);
    // Not the picture's own background, before which it would not show.
    k.push(Command::ClearColor { target: attach(&t, 0, 0, 1), color: [0.5, 0.125, 0.375, 1.0], areas: Vec::new() });
    Ok(t)
}

/// A texture with samples as one without.
fn resolved(k: &mut Kit, from: &Texture) -> Result<Texture, Error> {
    let to = k.texture(&TextureDesc { samples: 1, ..from.desc })?;
    k.push(Command::Resolve { from: part(from, 0, 0), to: part(&to, 0, 0), format: from.desc.format });
    k.becomes(&to, Use::CopyTo, Use::Sampled);
    Ok(to)
}

/// A triangle in 2, 4 and 8 samples with depth: their mean, then each.
fn samples(k: &mut Kit) -> Done {
    for (row, samples) in [2, 4, 8].into_iter().enumerate() {
        let row = row as u32;
        let t = several(k, samples, 8, 16)?;
        let z = k.texture(&TextureDesc { samples, ..flat(Format::D32Float, 8, 16, usage::DEPTH) })?;
        k.list.targets(&[&t], Some(&z));
        k.push(clear_depth(&z, Some(1.0), None, Vec::new()));
        let mut d = k.plan("v_color", "p_color");
        d.topology = Topology::Triangles;
        d.samples = samples;
        d.depth_format = Format::D32Float;
        d.depth.test = Some(Compare::Less);
        d.depth.write = true;
        k.set(&d)?;
        k.corners(&[
            corner4([-0.8125, -0.875, 0.75, 1.0], RED), corner4([0.0625, 0.9375, 0.75, 1.0], GREEN), corner4([0.875, -0.6875, 0.75, 1.0], BLUE),
            corner4([-0.9375, 0.4375, 0.5, 1.0], GOLD), corner4([0.9375, 0.1875, 0.5, 1.0], GOLD), corner4([0.4375, -0.3125, 1.0, 1.0], GOLD),
        ])?;
        k.draw(6, 1);
        k.becomes(&t, Use::Target, Use::CopyFrom);
        let mean = resolved(k, &t)?;
        k.becomes(&t, Use::CopyFrom, Use::Sampled);
        k.home();
        k.show([0, 16 * row, 8, 16], &whole(&mean), "p_show", [0; 3], 1.0)?;
        for sample in 0..samples {
            let x = 10 * (sample + 1);
            k.cell([x, 16 * row, 8, 16]);
            k.plain("v_screen", "p_show_sample")?;
            k.view(&[whole(&t)])?;
            k.words(4, &[x, 16 * row, sample]);
            k.quad();
        }
    }
    Ok(())
}

/// A shader for each sample; what covers a pixel; a shader and a pipeline
/// that say which samples to cover. The samples below each other.
fn sampling(k: &mut Kit) -> Done {
    let t = several(k, 4, 80, 16)?;
    let mut d = k.plan("v_screen", "p_each_sample");
    d.samples = 4;
    k.set(&d)?;
    k.cell([1, 1, 14, 14]);
    k.quad();
    d = k.plan("v_color", "p_covered");
    d.samples = 4;
    k.set(&d)?;
    k.corners(&[corner(-0.875, -0.75, RED), corner(-0.75, 0.875, RED), corner(0.9375, -0.5, RED)])?;
    k.cell([16, 0, 16, 16]);
    k.draw(3, 1);
    // The mask counts in what the shader is told.
    d.sample_mask = 0b1011;
    k.set(&d)?;
    k.cell([32, 0, 16, 16]);
    k.draw(3, 1);
    d = k.plan("v_screen", "p_covers");
    d.samples = 4;
    k.set(&d)?;
    k.cell([49, 1, 14, 14]);
    k.words(4, &[48, 0, 0x3f60_0000, 0x3f80_0000, 0b1101_0110]);
    k.quad();
    d = k.plan("v_screen", "p_ramp");
    d.samples = 4;
    d.sample_mask = 0b0110;
    k.set(&d)?;
    ramp(k);
    k.cell([65, 1, 14, 14]);
    k.quad();
    k.becomes(&t, Use::Target, Use::Sampled);
    k.home();
    for sample in 0..4 {
        k.cell([0, 16 * sample, 79, 16]);
        k.plain("v_screen", "p_show_sample")?;
        k.view(&[whole(&t)])?;
        k.words(4, &[0, 16 * sample, sample]);
        k.quad();
    }
    Ok(())
}

/// Alpha as coverage. Direct3D 11 leaves the pattern open: the reference's
/// shader covers the first `round(alpha * samples)` samples itself.
fn fades(k: &mut Kit) -> Done {
    for (row, samples) in [2, 4, 8].into_iter().enumerate() {
        let row = row as u32;
        let t = several(k, samples, 64, 16)?;
        let mut d = k.plan("v_screen", "p_fades");
        d.samples = samples;
        d.alpha_to_coverage = true;
        k.set(&d)?;
        k.reals(4, &GOLD);
        k.words(9, &[samples]);
        // Across an odd number alpha is nowhere just between two counts.
        k.cell([1, 1, 61, 14]);
        k.quad();
        k.becomes(&t, Use::Target, Use::CopyFrom);
        let mean = resolved(k, &t)?;
        k.home();
        k.show([0, 16 * row, 63, 16], &whole(&mean), "p_show", [0; 3], 1.0)?;
    }
    Ok(())
}
