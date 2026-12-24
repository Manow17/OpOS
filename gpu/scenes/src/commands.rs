//! Scenes of the commands beside plain draws: clears, copies, queries,
//! draws that take their numbers from memory.

use crate::Case;
use crate::kit::*;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use opos_gputypes::*;

pub fn cases() -> Vec<Case> {
    vec![
        scene!("clears", 64 x 48, Rgba8Unorm, clears),
        scene!("into-mips", 64 x 32, Rgba8Unorm, into_mips, 2, 0, "each mip is drawn from the one before, so that a step of each adds up"),
        scene!("copies", 64 x 64, Rgba8Unorm, copies),
        scene!("uploads", 64 x 32, Rgba8Unorm, uploads),
        scene!("buffers", 32 x 16, Rgba8Unorm, buffers, exact),
        scene!("copied-input", 32 x 16, Rgba8Unorm, copied_input),
        scene!("queries", 64 x 32, Rgba8Unorm, queries, exact),
        scene!("conditions", 64 x 48, Rgba8Unorm, conditions),
        scene!("indirect", 64 x 32, Rgba8Unorm, indirect),
        scene!("indirect-sets", 64 x 32, Rgba8Unorm, indirect_sets),
    ]
}

fn clear(target: Attachment, color: [f32; 4], areas: Vec<[i32; 4]>) -> Command {
    Command::ClearColor { target, color, areas }
}

const DRAWN: u32 = usage::TARGET | usage::SAMPLED;

/// Whole pictures, some areas, a mip of some layers, slices of a volume, and
/// numbers a format does not hold.
fn clears(k: &mut Kit) -> Done {
    let t = k.target.clone();
    k.push(clear(attach(&t, 0, 0, 1), GOLD, vec![[1, 1, 5, 15], [7, 3, 15, 9], [4, 8, 12, 14]]));
    let array = k.texture(&TextureDesc { layers: 3, mips: 2, ..flat(Format::Bgra8Srgb, 8, 8, DRAWN) })?;
    k.push(clear(attach(&array, 0, 0, 3), RED, Vec::new()));
    k.push(clear(attach(&array, 0, 1, 2), GREEN, vec![[2, 0, 6, 5]]));
    k.push(clear(attach(&array, 1, 0, 3), BLUE, Vec::new()));
    k.push(clear(attach(&array, 1, 2, 1), GOLD, Vec::new()));
    // Seen as a number, not as light.
    let plainly = Attachment { format: Format::Bgra8Unorm, ..attach(&array, 0, 0, 1) };
    k.push(clear(plainly, [0.5, 0.5, 0.5, 1.0], vec![[0, 4, 8, 8]]));
    k.becomes(&array, Use::Target, Use::Sampled);
    let volume = k.texture(&TextureDesc { dimension: Dimension::D3, depth: 4, ..flat(Format::Rgba8Unorm, 8, 8, DRAWN) })?;
    k.push(clear(attach(&volume, 0, 0, 4), RED, Vec::new()));
    k.push(clear(attach(&volume, 0, 1, 2), BLUE, Vec::new()));
    k.becomes(&volume, Use::Target, Use::Sampled);
    k.home();
    for n in 0..6 {
        let zoom = n / 3;
        k.show(inner([16 + 8 * n, 0, 8, 8]), &whole(&array), "p_show", [n / 3, n % 3, zoom], 1.0)?;
    }
    for n in 0..4 {
        k.cell(inner([16 + 8 * n, 8, 8, 8]));
        k.plain("v_screen", "p_volume")?;
        k.view(&[whole(&volume)])?;
        k.sampler(&[POINT])?;
        k.reals(4, &[1.0, 1.0, ASIDE, ASIDE, n as f32 * 0.25 + 0.125, 0.0]);
        k.quad();
    }
    // Held within what a format can say; a fraction is cut off.
    for (n, (format, color, how)) in [
        (Format::Rgba8Uint, [300.0, -5.0, 77.75, 255.0], "p_show_u"),
        (Format::Rgba8Sint, [300.0, -500.0, 77.75, 127.0], "p_show_s"),
        (Format::Rgba16Uint, [130.0, 70000.0, 20.5, 255.0], "p_show_u"),
        (Format::Rgba8Unorm, [1.5, -0.5, 0.25, 2.0], "p_show"),
        (Format::Rgba8Snorm, [0.75, -2.0, 0.25, 1.0], "p_show"),
        (Format::Rgb10a2Uint, [200.0, 90.0, 2000.0, 7.0], "p_show_u"),
    ]
    .into_iter()
    .enumerate()
    {
        let t = k.texture(&flat(format, 8, 8, DRAWN))?;
        k.push(clear(attach(&t, 0, 0, 1), color, Vec::new()));
        k.becomes(&t, Use::Target, Use::Sampled);
        k.show(inner([8 * n as u32, 24, 8, 8]), &whole(&t), how, [0; 3], if how == "p_show" { 1.0 } else { 1.0 / 255.0 })?;
    }
    Ok(())
}

/// Drawn into a mip of a layer and read through a sampler, mip after mip.
fn into_mips(k: &mut Kit) -> Done {
    let t = k.texture(&TextureDesc { layers: 2, mips: 3, ..flat(Format::Rgba8Unorm, 16, 16, DRAWN) })?;
    k.push(clear(attach(&t, 0, 0, 2), RED, Vec::new()));
    k.push(Command::Targets { color: vec![Some(attach(&t, 0, 1, 1))], depth: None });
    k.cell([1, 1, 14, 12]);
    k.plain("v_screen", "p_ramp")?;
    k.reals(4, &[0.0, 1.0]);
    k.quad();
    let only = |mip| {
        let ViewDesc::Texture { texture, format, dimension, plane, swizzle, write, .. } = whole(&t) else { unreachable!() };
        ViewDesc::Texture { texture, format, dimension, mip, mips: 1, layer: 1, layers: 1, plane, swizzle, write }
    };
    k.sampler(&[SamplerDesc { wrap: [Wrap::Clamp; 3], ..LINEAR }])?;
    for mip in 1..3 {
        // The texture is a target in one part and read in another.
        k.becomes(&t, Use::Target, Use::Sampled);
        k.becomes(&t, Use::Sampled, Use::Target);
        let side = 16 >> mip;
        k.push(clear(attach(&t, mip, 1, 1), GOLD, Vec::new()));
        k.becomes(&t, Use::Target, Use::Sampled);
        k.push(Command::Barrier { buffer: None, texture: Some(t.clone()), before: Use::Sampled, after: Use::Target });
        k.push(Command::Targets { color: vec![Some(attach(&t, mip, 1, 1))], depth: None });
        k.port([0.0, 0.0, side as f32, side as f32 - 1.0], [0, 0, side, side]);
        k.plain("v_screen", "p_array")?;
        k.view(&[only(mip - 1)])?;
        k.reals(4, &[1.0, 1.0, 0.0, 0.0, 0.0]);
        k.quad();
    }
    k.becomes(&t, Use::Target, Use::Sampled);
    k.home();
    for mip in 0..3 {
        k.show(inner(grid(mip, 4, 16)), &whole(&t), "p_show", [mip, 1, mip], 1.0)?;
    }
    k.show(inner(grid(3, 4, 16)), &whole(&t), "p_show", [0, 0, 0], 1.0)
}

fn spots(seed: u32) -> impl Fn([u32; 5]) -> [u8; 4] {
    move |[x, y, z, layer, mip]| *noise(seed + x + 37 * y + 1009 * z + 5003 * layer + 20011 * mip, 8).last_chunk().unwrap()
}

fn copy(k: &mut Kit, from: Part, [x0, y0, z0, x1, y1, z1]: [u32; 6], to: Part, at: [u32; 3]) {
    k.push(Command::CopyTexture { from, area: Area { x0, y0, z0, x1, y1, z1 }, to, at });
}

/// Between textures of one family, mips, layers and slices; of blocks, of
/// depth, of samples.
fn copies(k: &mut Kit) -> Done {
    let from = k.picture(&TextureDesc { mips: 2, layers: 2, ..flat(Format::Rgba8Unorm, 16, 16, usage::SAMPLED) }, spots(1))?;
    k.becomes(&from, Use::Sampled, Use::CopyFrom);
    let to = k.picture(&flat(Format::Rgba8Snorm, 16, 16, usage::SAMPLED), |_| [90, 30, 60, 127])?;
    k.becomes(&to, Use::Sampled, Use::CopyTo);
    copy(k, part(&from, 0, 0), [3, 2, 0, 10, 12, 1], part(&to, 0, 0), [1, 4, 0]);
    copy(k, part(&from, 1, 1), [0, 0, 0, 8, 3, 1], part(&to, 0, 0), [8, 0, 0]);
    copy(k, part(&from, 1, 0), [1, 2, 0, 5, 6, 1], part(&to, 0, 0), [11, 8, 0]);
    k.becomes(&to, Use::CopyTo, Use::Sampled);
    k.show(grid(0, 4, 16), &whole(&to), "p_show", [0; 3], 1.0)?;

    let deep = k.picture(&TextureDesc { dimension: Dimension::D3, depth: 4, ..flat(Format::Rgba8Unorm, 8, 8, usage::SAMPLED) }, spots(5))?;
    k.becomes(&deep, Use::Sampled, Use::CopyTo);
    copy(k, part(&from, 0, 1), [4, 4, 0, 9, 10, 1], part(&deep, 0, 0), [2, 1, 2]);
    k.becomes(&deep, Use::CopyTo, Use::Sampled);
    for n in 0..4 {
        k.cell([16 + 8 * (n % 2), 8 * (n / 2), 7, 7]);
        k.plain("v_screen", "p_volume")?;
        k.view(&[whole(&deep)])?;
        k.sampler(&[POINT])?;
        k.reals(4, &[1.0, 1.0, ASIDE, ASIDE, n as f32 * 0.25 + 0.125, 0.0]);
        k.quad();
    }

    // Blocks: into a mip whose last block is only half there.
    let blocks = k.texture(&flat(Format::Bc1Unorm, 16, 16, usage::SAMPLED))?;
    k.upload(part(&blocks, 0, 0), &noise(6, 128))?;
    k.becomes(&blocks, Use::CopyTo, Use::CopyFrom);
    let small = k.texture(&TextureDesc { mips: 2, ..flat(Format::Bc1Srgb, 12, 12, usage::SAMPLED) })?;
    k.fill(&small, |[x, y, _, _, mip]| noise(7 + x + 5 * y + 25 * mip, 8))?;
    k.becomes(&small, Use::Sampled, Use::CopyTo);
    copy(k, part(&blocks, 0, 0), [4, 4, 0, 8, 12, 1], part(&small, 1, 0), [4, 0, 0]);
    copy(k, part(&blocks, 0, 0), [8, 0, 0, 16, 4, 1], part(&small, 0, 0), [4, 8, 0]);
    k.becomes(&small, Use::CopyTo, Use::Sampled);
    k.show([32, 0, 12, 12], &whole(&small), "p_show", [0; 3], 1.0)?;
    k.show([48, 0, 12, 12], &whole(&small), "p_show", [1, 0, 1], 1.0)?;

    // Depth and stencil, each alone.
    let z = |usage| flat(Format::D24UnormS8, 16, 16, usage);
    let (a, b) = (k.texture(&z(usage::DEPTH))?, k.texture(&z(usage::DEPTH | usage::SAMPLED))?);
    for (t, depth, stencil) in [(&a, 0.25, 50), (&b, 0.75, 220)] {
        k.push(Command::ClearDepth { target: attach(t, 0, 0, 1), depth: Some(depth), stencil: Some(stencil), areas: Vec::new() });
        k.push(Command::ClearDepth { target: attach(t, 0, 0, 1), depth: Some(1.0 - depth * 0.5), stencil: Some(255 - stencil / 2), areas: vec![[2, 2, 9, 12]] });
    }
    k.becomes(&a, Use::DepthWrite, Use::CopyFrom);
    k.becomes(&b, Use::DepthWrite, Use::CopyTo);
    let stencil = |t| Part { plane: 1, ..part(t, 0, 0) };
    copy(k, stencil(&a), [0, 0, 0, 16, 16, 1], stencil(&b), [0; 3]);
    k.becomes(&b, Use::CopyTo, Use::Sampled);
    k.show(inner(grid(4, 4, 16)), &seen_as(&b, Format::R24UnormX8), "p_show", [0; 3], 1.0)?;
    k.show(inner(grid(5, 4, 16)), &seen_as(&b, Format::X24G8Uint), "p_show_u", [0; 3], 1.0 / 255.0)?;

    // Samples: copied, then resolved.
    let several = |usage| TextureDesc { samples: 4, ..flat(Format::Rgba8Unorm, 16, 16, usage) };
    let (a, b) = (k.texture(&several(usage::TARGET))?, k.texture(&several(usage::TARGET))?);
    k.list.targets(&[&a], None);
    k.push(clear(attach(&a, 0, 0, 1), GOLD, Vec::new()));
    let mut d = k.plan("v_color", "p_color");
    d.samples = 4;
    d.topology = Topology::Triangles;
    k.set(&d)?;
    k.corners(&[corner(-0.875, -0.75, RED), corner(0.125, 0.875, GREEN), corner(0.8125, -0.6875, BLUE)])?;
    k.draw(3, 1);
    k.becomes(&a, Use::Target, Use::CopyFrom);
    copy(k, part(&a, 0, 0), [0, 0, 0, 16, 16, 1], part(&b, 0, 0), [0; 3]);
    k.becomes(&b, Use::CopyTo, Use::CopyFrom);
    let mean = k.texture(&flat(Format::Rgba8Unorm, 16, 16, usage::SAMPLED))?;
    k.push(Command::Resolve { from: part(&b, 0, 0), to: part(&mean, 0, 0), format: Format::Rgba8Unorm });
    k.becomes(&mean, Use::CopyTo, Use::Sampled);
    k.home();
    k.show(grid(6, 4, 16), &whole(&mean), "p_show", [0; 3], 1.0)?;

    // A line, layer to layer.
    let line = k.picture(&TextureDesc { dimension: Dimension::D1, layers: 2, ..flat(Format::Rgba8Unorm, 16, 1, usage::SAMPLED) }, spots(8))?;
    k.becomes(&line, Use::Sampled, Use::CopyFrom);
    let other = k.picture(&TextureDesc { dimension: Dimension::D1, layers: 3, ..flat(Format::Rgba8Unorm, 16, 1, usage::SAMPLED) }, |_| [40, 80, 120, 255])?;
    k.becomes(&other, Use::Sampled, Use::CopyTo);
    copy(k, part(&line, 0, 1), [2, 0, 0, 12, 1, 1], part(&other, 0, 2), [5, 0, 0]);
    copy(k, part(&line, 0, 0), [0, 0, 0, 4, 1, 1], part(&other, 0, 0), [9, 0, 0]);
    k.becomes(&other, Use::CopyTo, Use::Sampled);
    k.cell([1, 33, 32, 12]);
    k.plain("v_screen", "p_line")?;
    k.view(&[whole(&other)])?;
    k.sampler(&[POINT])?;
    k.reals(8, &[3.0]);
    k.quad();
    Ok(())
}

/// Rows with space between them, from within a buffer, into parts of
/// textures; and back again.
fn uploads(k: &mut Kit) -> Done {
    let from = k.buffer(&noise(20, 4096))?;
    let at = |offset, size| Buffer { memory: from.memory.clone(), offset, size };
    let t = k.picture(&flat(Format::Rgba8Unorm, 16, 16, usage::SAMPLED), |_| [90, 30, 60, 255])?;
    k.becomes(&t, Use::Sampled, Use::CopyTo);
    k.push(Command::Upload { from: at(20, 1000), row: 100, slice: 0, to: part(&t, 0, 0), area: Area { x0: 2, y0: 3, z0: 0, x1: 13, y1: 12, z1: 1 } });
    k.becomes(&t, Use::CopyTo, Use::Sampled);
    k.show(grid(0, 4, 16), &whole(&t), "p_show", [0; 3], 1.0)?;

    let v = k.picture(&TextureDesc { dimension: Dimension::D3, depth: 3, ..flat(Format::Rgba8Unorm, 8, 8, usage::SAMPLED) }, |_| [30, 90, 60, 255])?;
    k.becomes(&v, Use::Sampled, Use::CopyTo);
    k.push(Command::Upload { from: at(400, 2000), row: 36, slice: 400, to: part(&v, 0, 0), area: Area { x0: 1, y0: 0, z0: 1, x1: 7, y1: 5, z1: 3 } });
    // Back into a buffer, turned into other rows and slices.
    k.becomes(&v, Use::CopyTo, Use::CopyFrom);
    let to = k.room(1024)?;
    k.push(Command::Download { from: part(&v, 0, 0), area: Area { x0: 0, y0: 1, z0: 0, x1: 8, y1: 6, z1: 3 }, to: Buffer { offset: 16, size: 1000, ..to.clone() }, row: 64, slice: 320 });
    k.turns(&to, Use::CopyTo, Use::Sampled);
    k.bytes([17, 0, 16, 16], &to, 16)?;

    // Stencil alone, a byte a texel; then depth back out.
    let z = k.texture(&flat(Format::D32FloatS8, 16, 16, usage::DEPTH | usage::SAMPLED))?;
    k.push(Command::ClearDepth { target: attach(&z, 0, 0, 1), depth: Some(0.375), stencil: Some(9), areas: Vec::new() });
    k.becomes(&z, Use::DepthWrite, Use::CopyTo);
    let whole_one = area(&z, 0);
    k.push(Command::Upload { from: at(1000, 1000), row: 24, slice: 0, to: Part { plane: 1, ..part(&z, 0, 0) }, area: whole_one });
    k.becomes(&z, Use::CopyTo, Use::CopyFrom);
    let to = k.room(1024)?;
    k.push(Command::Download { from: part(&z, 0, 0), area: whole_one, to: to.clone(), row: 64, slice: 0 });
    k.becomes(&z, Use::CopyFrom, Use::Sampled);
    k.show(grid(2, 4, 16), &seen_as(&z, Format::X32G8Uint), "p_show_u", [0; 3], 1.0 / 255.0)?;
    k.turns(&to, Use::CopyTo, Use::Sampled);
    k.bytes(inner(grid(3, 4, 16)), &to, 16)?;

    // Texels of twelve bytes, and blocks.
    let wide = k.texture(&flat(Format::Rgb32Float, 4, 4, usage::SAMPLED))?;
    k.upload(part(&wide, 0, 0), &floats(&noise(21, 48).iter().map(|b| f32::from(*b) / 256.0).collect::<Vec<_>>()))?;
    k.becomes(&wide, Use::CopyTo, Use::Sampled);
    k.show(inner(grid(4, 4, 16)), &whole(&wide), "p_show", [0, 0, 2], 1.0)?;
    let blocks = k.texture(&flat(Format::Bc4Unorm, 16, 16, usage::SAMPLED))?;
    k.upload(part(&blocks, 0, 0), &noise(22, 128))?;
    k.push(Command::Upload { from: at(3000, 1000), row: 40, slice: 0, to: part(&blocks, 0, 0), area: Area { x0: 4, y0: 8, z0: 0, x1: 16, y1: 16, z1: 1 } });
    k.becomes(&blocks, Use::CopyTo, Use::Sampled);
    k.show(inner(grid(5, 4, 16)), &whole(&blocks), "p_show", [0; 3], 1.0)
}

fn buffers(k: &mut Kit) -> Done {
    let from = k.buffer(&noise(30, 512))?;
    let to = k.buffer(&noise(31, 512))?;
    let at = |b: &Buffer, offset, size| Buffer { memory: b.memory.clone(), offset, size };
    k.push(Command::FillBuffer { to: at(&to, 20, 100), value: 0xff20_c040 });
    k.push(Command::CopyBuffer { from: at(&from, 5, 163), to: at(&to, 202, 163) });
    k.turns(&at(&from, 64, 64), Use::CopyFrom, Use::CopyTo);
    k.push(Command::CopyBuffer { from: at(&from, 256, 64), to: at(&from, 64, 64) });
    k.push(Command::Barrier { buffer: None, texture: None, before: Use::CopyTo, after: Use::Sampled });
    k.push(Command::Barrier { buffer: None, texture: None, before: Use::CopyFrom, after: Use::Sampled });
    k.bytes([1, 1, 14, 9], &to, 14)?;
    k.bytes([17, 1, 14, 9], &from, 14)
}

/// Corners, their order and a shader's own places, all of them copied there
/// just before.
fn copied_input(k: &mut Kit) -> Done {
    let mut copied = |bytes: &[u8], after| -> Result<Buffer, Error> {
        let (from, to) = (k.buffer(bytes)?, k.room(bytes.len() as u32)?);
        k.push(Command::CopyBuffer { from, to: to.clone() });
        k.turns(&to, Use::CopyTo, after);
        Ok(to)
    };
    let shape = [corner(-0.875, -0.75, RED), corner(-0.75, 0.75, GREEN), corner(0.75, -0.625, BLUE), corner(0.875, 0.875, GOLD)];
    let corners = copied(&floats(shape.as_flattened()), Use::Vertex)?;
    let order = copied(&words(&[2, 3, 0, 1]), Use::Index)?;
    let places = copied(&floats(&[-0.75, -0.75, -0.5, 0.75, 0.625, -0.5, 0.75, 0.8125]), Use::Constant)?;
    k.plain("v_color", "p_color")?;
    k.cell([0, 0, 16, 16]);
    k.push(Command::Vertices { slot: 0, address: corners.memory.address, size: corners.size as u32, stride: COLOR_BYTES });
    k.push(Command::Indices { address: order.memory.address, size: order.size as u32, wide: true });
    k.push(Command::DrawIndexed { indices: 4, instances: 1, first: 0, base: 0, first_instance: 0 });
    k.plain("v_pull", "p_color")?;
    k.cell([16, 0, 16, 16]);
    k.list.root_address(false, 8, places.memory.address);
    let colors = k.buffer(&floats([RED, GREEN, BLUE, GOLD].map(|c| [0.0, 0.0, c[0], c[1], c[2], c[3]]).as_flattened()))?;
    k.view(&[ViewDesc::Buffer { buffer: colors, stride: 24, format: Format::Unknown, write: false, counter: None }])?;
    k.draw(4, 1);
    Ok(())
}

/// How many samples passed, whether any did, and what the pipeline counted.
fn queries(k: &mut Kit) -> Done {
    let z = k.texture(&flat(Format::D32Float, 64, 32, usage::DEPTH))?;
    let t = k.target.clone();
    k.list.targets(&[&t], Some(&z));
    k.push(Command::ClearDepth { target: attach(&z, 0, 0, 1), depth: Some(0.5), stencil: None, areas: Vec::new() });
    let results = k.room(512)?;
    let at = |offset, size| Buffer { memory: results.memory.clone(), offset, size };
    let mut d = k.plan("v_screen", "p_ramp");
    d.depth_format = Format::D32Float;
    d.depth.test = Some(Compare::Less);
    k.set(&d)?;
    k.reals(4, &[0.0, 1.0]);
    for (n, (depth, kind)) in [(0.25, QueryKind::Samples), (0.75, QueryKind::Samples), (0.25, QueryKind::AnySample), (0.75, QueryKind::AnySample)].into_iter().enumerate() {
        let to = at(8 * n as u64, 8);
        k.push(Command::QueryBegin { kind, to: to.clone() });
        k.reals(2, &[depth]);
        k.cell(inner([16 * n as u32, 0, 16, 16]));
        if depth > 0.5 {
            k.unseen("it is hidden");
        }
        k.quad();
        k.push(Command::QueryEnd { kind, to });
    }
    let all = at(128, 88);
    k.push(Command::QueryBegin { kind: QueryKind::Statistics, to: all.clone() });
    d = k.plan("v_color", "p_color");
    d.topology = Topology::Triangles;
    d.depth_format = Format::D32Float;
    d.raster.cull = Cull::Back;
    k.set(&d)?;
    k.corners(&[
        corner(-0.875, -0.75, RED), corner(-0.75, 0.75, GREEN), corner(-0.125, -0.625, BLUE),
        corner(0.875, -0.75, RED), corner(0.75, 0.75, GREEN), corner(0.125, -0.625, BLUE),
        corner(-0.25, 0.125, GOLD), corner(-0.125, 0.875, GOLD), corner(0.25, 0.25, GOLD),
    ])?;
    k.cell([0, 16, 32, 16]);
    k.draw(9, 2);
    k.compute("c_draws")?;
    let some = k.room(512)?;
    k.view(&[raw(&some, true)])?;
    k.given(4, &[3]);
    k.unseen("only that it ran is counted");
    k.push(Command::Dispatch { groups: [1; 3] });
    k.push(Command::QueryEnd { kind: QueryKind::Statistics, to: all });
    k.turns(&results, Use::CopyTo, Use::CopyFrom);
    // The low words, but how often pixel shaders ran, which is a device's own.
    let shown = k.buffer(&[0xcc; 256])?;
    let picked = [(0, 0), (8, 1), (16, 2), (24, 3), (128, 4), (136, 5), (144, 6), (152, 7), (160, 8), (168, 9), (176, 10), (192, 11), (200, 12), (208, 13)];
    for (from, to) in picked {
        k.push(Command::CopyBuffer { from: at(from, 4), to: Buffer { memory: shown.memory.clone(), offset: 4 * to, size: 4 } });
    }
    k.turns(&shown, Use::CopyTo, Use::Sampled);
    k.home();
    k.bytes([40, 18, 7, 2], &shown, 7)
}

/// Draws that a number in memory lets happen, or not; the number may be a
/// query's or a time.
fn conditions(k: &mut Kit) -> Done {
    let known = k.buffer(&words(&[0, 0, 0, 1, 7, 0]))?;
    let asked = k.room(16)?;
    let at = |b: &Buffer, offset| Buffer { memory: b.memory.clone(), offset, size: 8 };
    k.push(Command::QueryEnd { kind: QueryKind::Time, to: at(&asked, 0) });
    k.plain("v_screen", "p_ramp")?;
    k.reals(4, &[0.0, 1.0]);
    k.push(Command::QueryBegin { kind: QueryKind::AnySample, to: at(&asked, 8) });
    k.cell(inner(grid(0, 4, 16)));
    k.quad();
    k.push(Command::QueryEnd { kind: QueryKind::AnySample, to: at(&asked, 8) });
    k.turns(&asked, Use::CopyTo, Use::Indirect);
    // Nothing, a number beyond 32 bits, a small one, a time, what was seen.
    let all = [(&known, 0, false), (&known, 8, true), (&known, 16, true), (&asked, 0, true), (&asked, 8, true), (&known, 0, true), (&known, 8, false)];
    for (n, (b, offset, equal_zero)) in all.into_iter().enumerate() {
        k.push(Command::Predicate { from: Some(at(b, offset)), equal_zero });
        k.cell(inner(grid(n as u32 + 1, 4, 16)));
        if n >= 5 {
            k.unseen("the condition holds it back, and would show it if it did not");
        }
        k.quad();
        k.push(Command::Predicate { from: None, equal_zero: false });
    }
    // What else a condition holds back, and what it lets happen.
    let texels = k.buffer(&noise(40, 1024))?;
    let t = k.picture(&flat(Format::Rgba8Unorm, 16, 16, usage::SAMPLED | usage::STORAGE), |_| [90, 30, 60, 255])?;
    k.becomes(&t, Use::Sampled, Use::CopyTo);
    let bytes = k.buffer(&noise(41, 256))?;
    let some = |b: &Buffer, offset, size| Buffer { memory: b.memory.clone(), offset, size };
    for (row, equal_zero) in [(0, true), (8, false)] {
        k.push(Command::Predicate { from: Some(at(&known, 0)), equal_zero });
        let y = row as i32;
        let all = [
            Command::Upload { from: texels.clone(), row: 64, slice: 0, to: part(&t, 0, 0), area: Area { x0: 1, y0: row + 1, z0: 0, x1: 9, y1: row + 7, z1: 1 } },
            Command::FillBuffer { to: some(&bytes, u64::from(8 * row), 24), value: 0xff20_c040 },
            Command::CopyBuffer { from: some(&texels, 512, 24), to: some(&bytes, u64::from(8 * row) + 32, 24) },
            Command::ClearColor { target: attach(&k.target.clone(), 0, 0, 1), color: GOLD, areas: vec![[50, y + 17, 62, y + 23]] },
        ];
        for command in all {
            if equal_zero {
                k.unseen("the condition holds it back");
            }
            k.push(command);
        }
        k.push(Command::Predicate { from: None, equal_zero: false });
    }
    k.becomes(&t, Use::CopyTo, Use::Sampled);
    k.show([1, 32, 16, 16], &whole(&t), "p_show", [0; 3], 1.0)?;
    k.turns(&bytes, Use::CopyTo, Use::Sampled);
    k.bytes([20, 33, 16, 4], &bytes, 16)
}

/// Draws whose numbers, and how many there are, a compute shader wrote;
/// then plain ones, with indices and without.
fn indirect(k: &mut Kit) -> Done {
    let args = k.room(512)?;
    k.compute("c_draws")?;
    k.view(&[raw(&args, true)])?;
    k.given(4, &[5]);
    k.push(Command::Dispatch { groups: [1; 3] });
    k.turns(&args, Use::Storage, Use::Indirect);
    let mut d = k.plan("v_instances", "p_color");
    d.elements = COLOR.to_vec();
    d.elements.push(Element { instances: 1, ..element(1, Format::Rg32Float, 0, 2) });
    d.elements.push(Element { instances: 1, ..element(1, Format::Rgba32Float, 8, 3) });
    k.set(&d)?;
    k.corners(&[corner(-0.9375, 0.125, [1.0; 4]), corner(-0.9375, 0.875, GOLD), corner(-0.6875, 0.125, [1.0; 4]), corner(-0.6875, 0.875, GOLD)])?;
    let places: Vec<f32> = (0..12).flat_map(|n| [(n % 6) as f32 * 0.3125, -((n / 6) as f32), 0.25 + 0.125 * (n % 6) as f32, 1.0 - 0.125 * (n % 6) as f32, 1.0, 1.0]).collect();
    k.vertices(1, 24, &places)?;
    let at = |b: &Buffer, offset, size| Buffer { memory: b.memory.clone(), offset, size };
    k.push(Command::Indirect { layout: Arc::from([IndirectArg::Draw]), args: at(&args, 0, 256), stride: 16, most: 8, counter: Some(at(&args, 256, 4)) });
    // Each with a word between them.
    let known = k.buffer(&words(&[4, 1, 0, 7, 99, 3, 2, 1, 9, 99, 6, 1, 0, 0, 6, 99]))?;
    k.push(Command::Indirect { layout: Arc::from([IndirectArg::Draw]), args: at(&known, 0, 40), stride: 20, most: 2, counter: None });
    k.indices(&[0, 0, 0, 1, 2, 3])?;
    k.push(Command::Indirect { layout: Arc::from([IndirectArg::DrawIndexed]), args: at(&known, 40, 20), stride: 0, most: 1, counter: None });
    Ok(())
}

/// Commands that also set root words, vertices and indices; and groups.
fn indirect_sets(k: &mut Kit) -> Done {
    let low = |b: &Buffer| [b.memory.address as u32, (b.memory.address >> 32) as u32];
    let shape = |x: f32| [corner(x, -0.75, RED), corner(x, 0.75, RED), corner(x + 0.375, -0.75, RED), corner(x + 0.375, 0.5, RED)];
    let all = [-0.875, -0.375, 0.125, 0.5625].map(shape);
    let mut corners = Vec::new();
    for s in &all {
        corners.push(k.buffer(&floats(s.as_flattened()))?);
    }
    let mut args = Vec::new();
    for (n, b) in corners[..2].iter().enumerate() {
        args.extend([RED, GREEN][n].map(f32::to_bits));
        args.extend(low(b));
        args.extend([128, COLOR_BYTES, 4, 1, 0, 0]);
    }
    let args = k.buffer(&words(&args))?;
    let mut d = k.plan("v_color", "p_const");
    k.set(&d)?;
    k.cell([0, 0, 64, 16]);
    k.push(Command::Indirect { layout: Arc::from([IndirectArg::Root { compute: false, first: 4, count: 4 }, IndirectArg::Vertices { slot: 0 }, IndirectArg::Draw]), args, stride: 48, most: 2, counter: None });

    // DXGI's number says how wide the indices are.
    let narrow = k.buffer(&[3_u16, 2, 1, 0].iter().flat_map(|i| i.to_le_bytes()).collect::<Vec<u8>>())?;
    let wide = k.buffer(&words(&[0, 1, 2, 3]))?;
    let mut args = Vec::new();
    for (b, (indices, size, format)) in corners[2..].iter().zip([(&narrow, 8, Format::R16Uint), (&wide, 16, Format::R32Uint)]) {
        args.extend(low(b));
        args.extend([128, COLOR_BYTES]);
        args.extend(low(indices));
        args.extend([size, format as u32, 4, 1, 0, 0, 0]);
    }
    let args = k.buffer(&words(&args))?;
    d.pixel = Some(shader("p_ramp"));
    d.vertex = shader("v_color");
    k.set(&d)?;
    k.reals(4, &[0.0, 1.0]);
    k.push(Command::Indirect { layout: Arc::from([IndirectArg::Vertices { slot: 0 }, IndirectArg::Indices, IndirectArg::DrawIndexed]), args, stride: 52, most: 2, counter: None });

    let t = k.picture(&flat(Format::Rgba8Unorm, 32, 8, usage::STORAGE | usage::SAMPLED), |_| [70, 50, 90, 255])?;
    k.becomes(&t, Use::Sampled, Use::Storage);
    k.compute("c_fill")?;
    k.view(&[written(&t, 0)])?;
    let args = k.buffer(&words(&[0, 0.5f32.to_bits(), 3, 1, 1, 0.5f32.to_bits(), 1.0f32.to_bits(), 1, 1, 1]))?;
    k.push(Command::Indirect { layout: Arc::from([IndirectArg::Root { compute: true, first: 4, count: 2 }, IndirectArg::Dispatch]), args, stride: 20, most: 2, counter: None });
    k.becomes(&t, Use::Storage, Use::Sampled);
    k.show([1, 20, 32, 8], &whole(&t), "p_show", [0; 3], 1.0)
}
