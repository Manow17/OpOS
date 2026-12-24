//! Scenes of compute shaders and of what shaders can work out.

use crate::Case;
use crate::kit::*;
use alloc::vec;
use alloc::vec::Vec;
use opos_gputypes::*;

pub fn cases() -> Vec<Case> {
    vec![
        scene!("groups", 32 x 18, Rgba8Unorm, groups),
        scene!("atomics", 16 x 8, Rgba8Unorm, atomics, exact),
        scene!("counters", 16 x 8, Rgba8Unorm, counters, exact),
        scene!("memory", 32 x 16, Rgba8Unorm, memory, exact),
        scene!("storage", 64 x 32, Rgba8Unorm, storage),
        scene!("written-by-pixels", 64 x 32, Rgba8Unorm, written_by_pixels),
        scene!("floats", 18 x 30, Rgba32Float, floats_),
        scene!("whole", 18 x 13, Rgba32Uint, |k: &mut Kit| numbers(k, "p_whole", opos_scene_shaders::arith::WHOLE), exact),
        scene!("wide", 18 x 11, Rgba32Uint, |k: &mut Kit| numbers(k, "p_wide", opos_scene_shaders::arith::WIDE), exact),
        scene!("flow", 34 x 34, Rgba8Unorm, flow),
        scene!("mandelbrot", 64 x 64, Rgba8Unorm, mandelbrot),
        scene!("slopes", 64 x 32, Rgba8Unorm, slopes),
    ]
}

fn dispatch(k: &mut Kit, groups: [u32; 3]) {
    k.push(Command::Dispatch { groups });
}

fn stored(width: u32, height: u32) -> TextureDesc {
    flat(Format::Rgba8Unorm, width, height, usage::STORAGE | usage::SAMPLED)
}

/// A texture of one colour, for shaders that do not write all of it.
fn begun(k: &mut Kit, d: &TextureDesc) -> Result<opos_gpu::Texture, opos_gpu::Error> {
    let t = k.picture(d, |_| [70, 50, 90, 255])?;
    k.becomes(&t, Use::Sampled, Use::Storage);
    Ok(t)
}

/// Every thread's numbers; groups that hand each other's threads something
/// behind a barrier.
fn groups(k: &mut Kit) -> Done {
    let t = k.texture(&stored(8, 16))?;
    k.compute("c_numbers")?;
    k.view(&[written(&t, 0)])?;
    dispatch(k, [2, 2, 2]);
    k.becomes(&t, Use::Storage, Use::Sampled);
    k.show([1, 1, 8, 16], &whole(&t), "p_show", [0; 3], 1.0)?;
    let t = k.texture(&stored(16, 16))?;
    k.compute("c_mirror")?;
    k.view(&[written(&t, 0)])?;
    dispatch(k, [2, 2, 1]);
    k.becomes(&t, Use::Storage, Use::Sampled);
    k.show([13, 1, 16, 16], &whole(&t), "p_show", [0; 3], 1.0)
}

/// Every operation in memory reached in four ways: a view, an address, the
/// group's own, a texture.
fn atomics(k: &mut Kit) -> Done {
    let start = words(&[0, !0, 0, 0, 0, 0, !0, 0, 0, 0]);
    let (a, b, c) = (k.buffer(&start)?, k.buffer(&start)?, k.buffer(&start)?);
    k.compute("c_atomics")?;
    k.view(&[raw(&a, true)])?;
    k.list.root_address(true, 8, b.memory.address);
    dispatch(k, [1; 3]);
    k.compute("c_atomics_shared")?;
    k.view(&[raw(&c, true)])?;
    dispatch(k, [1; 3]);
    let t = k.texture(&flat(Format::R32Uint, 16, 2, usage::STORAGE | usage::SAMPLED))?;
    let mut rows = start.clone();
    rows.resize(64, 0x11);
    rows = [rows.clone(), rows].concat();
    k.upload(part(&t, 0, 0), &rows)?;
    k.becomes(&t, Use::CopyTo, Use::Storage);
    k.compute("c_atomics_texel")?;
    k.view(&[written(&t, 0)])?;
    k.given(4, &[1]);
    dispatch(k, [1; 3]);
    k.becomes(&t, Use::Storage, Use::CopyFrom);
    let d = k.room(128)?;
    k.push(Command::Download { from: part(&t, 0, 0), area: area(&t, 0), to: d.clone(), row: 64, slice: 0 });
    k.turns(&d, Use::CopyTo, Use::Sampled);
    k.push(Command::Barrier { buffer: None, texture: None, before: Use::Storage, after: Use::Sampled });
    for (n, b) in [&a, &b, &c].into_iter().enumerate() {
        k.turns(b, Use::Storage, Use::Sampled);
        k.bytes([1, 1 + n as u32, 10, 1], b, 10)?;
    }
    k.bytes([0, 5, 16, 2], &d, 16)
}

/// A counter beside a structured view: up three groups, down one.
fn counters(k: &mut Kit) -> Done {
    let pile = k.room(128)?;
    let count = k.buffer(&words(&[0, 5, 0, 0]))?;
    let counter = Buffer { memory: count.memory.clone(), offset: 4, size: 4 };
    k.view(&[ViewDesc::Buffer { buffer: pile.clone(), stride: 4, format: Format::Unknown, write: true, counter: Some(counter) }])?;
    k.compute("c_push")?;
    k.given(4, &[0xff40_80c0]);
    dispatch(k, [3, 1, 1]);
    k.push(Command::Barrier { buffer: None, texture: None, before: Use::Storage, after: Use::Storage });
    k.compute("c_pop")?;
    k.given(4, &[0xff20_e010]);
    dispatch(k, [1; 3]);
    k.turns(&pile, Use::Storage, Use::Sampled);
    k.turns(&count, Use::Storage, Use::Sampled);
    k.bytes([1, 1, 14, 3], &pile, 11)?;
    k.bytes([1, 5, 4, 1], &count, 4)
}

/// Structures, a lane's own memory, bare addresses, and what lies outside a
/// view.
fn memory(k: &mut Kit) -> Done {
    let from = k.buffer(&noise(50, 384))?;
    let to = k.room(384)?;
    k.compute("c_structures")?;
    k.view(&[ViewDesc::Buffer { buffer: from.clone(), stride: 24, format: Format::Unknown, write: false, counter: None }, raw(&to, true)])?;
    dispatch(k, [2, 1, 1]);
    k.turns(&to, Use::Storage, Use::Sampled);
    k.bytes([1, 1, 12, 8], &to, 12)?;

    let there = k.room(256)?;
    k.compute("c_addresses")?;
    k.list.root_address(true, 8, from.memory.address);
    k.list.root_address(true, 10, there.memory.address);
    dispatch(k, [1; 3]);
    k.turns(&there, Use::Storage, Use::Sampled);
    k.bytes([14, 1, 8, 8], &there, 8)?;

    // The bytes behind the view are there, but not for the shader.
    let whole_one = k.buffer(&noise(51, 768))?;
    let copied = k.room(256)?;
    k.compute("c_edges")?;
    k.view(&[raw(&Buffer { size: 256, ..whole_one.clone() }, true), raw(&copied, true)])?;
    dispatch(k, [1; 3]);
    k.turns(&whole_one, Use::Storage, Use::Sampled);
    k.turns(&copied, Use::Storage, Use::Sampled);
    k.bytes([23, 1, 8, 8], &copied, 8)?;
    k.bytes([1, 10, 30, 5], &whole_one, 30)
}

/// Volumes, lines, layers, mips and typed buffers written; a texture read
/// through a sampler.
fn storage(k: &mut Kit) -> Done {
    let volume = begun(k, &TextureDesc { dimension: Dimension::D3, depth: 16, mips: 2, ..stored(16, 16) })?;
    k.compute("c_fill_volume")?;
    // Slices 2 to 5 of the second mip.
    let ViewDesc::Texture { texture, format, dimension, plane, swizzle, .. } = whole(&volume) else { unreachable!() };
    k.view(&[ViewDesc::Texture { texture, format, dimension, mip: 1, mips: 1, layer: 2, layers: 4, plane, swizzle, write: true }])?;
    dispatch(k, [2, 1, 1]);
    k.becomes(&volume, Use::Storage, Use::Sampled);
    for n in 0..4 {
        k.cell(inner([16 * n, 0, 16, 16]));
        k.plain("v_screen", "p_volume")?;
        k.view(&[whole(&volume)])?;
        k.sampler(&[POINT])?;
        k.reals(4, &[1.0, 1.0, ASIDE, ASIDE, (n + 2) as f32 * 0.125 + 0.0625, 1.0]);
        k.quad();
    }
    // The first mip is as it was.
    k.cell([40, 24, 7, 7]);
    k.plain("v_screen", "p_volume")?;
    k.view(&[whole(&volume)])?;
    k.sampler(&[POINT])?;
    k.reals(4, &[1.0, 1.0, ASIDE, ASIDE, 0.25, 0.0]);
    k.quad();
    let lines = k.texture(&TextureDesc { dimension: Dimension::D1, layers: 3, ..stored(8, 1) })?;
    k.compute("c_fill_line")?;
    k.view(&[written(&lines, 0)])?;
    dispatch(k, [1, 3, 1]);
    k.becomes(&lines, Use::Storage, Use::Sampled);
    k.cell([0, 17, 16, 14]);
    k.plain("v_screen", "p_line")?;
    k.view(&[whole(&lines)])?;
    k.sampler(&[POINT])?;
    k.reals(8, &[3.0]);
    k.quad();

    let texels = k.room(256 * 4)?;
    k.compute("c_texels")?;
    k.view(&[ViewDesc::Buffer { buffer: Buffer { offset: 64, size: 512, ..texels.clone() }, stride: 0, format: Format::Rgba8Unorm, write: true, counter: None }])?;
    dispatch(k, [8, 1, 1]);
    k.turns(&texels, Use::Storage, Use::Sampled);
    k.bytes([17, 17, 14, 14], &texels, 14)?;

    // Two mips of two layers, each through a view of its own.
    let array = k.texture(&TextureDesc { layers: 2, mips: 2, ..stored(16, 16) })?;
    k.compute("c_fill")?;
    for mip in 0..2 {
        k.view(&[written(&array, mip)])?;
        k.given(4, &[(0.25 * mip as f32).to_bits(), 1.0f32.to_bits()]);
        dispatch(k, [2 >> mip, 2 >> mip, 2]);
    }
    k.becomes(&array, Use::Storage, Use::Sampled);
    k.show([32, 16, 14, 7], &whole(&array), "p_show", [0, 1, 0], 1.0)?;
    k.show([32, 24, 7, 7], &whole(&array), "p_show", [1, 0, 0], 1.0)?;

    let half = k.texture(&stored(16, 16))?;
    let speckled = k.picture(&flat(Format::Rgba8Unorm, 32, 32, usage::SAMPLED), |[x, y, ..]| *noise(60 + x + 41 * y, 8).last_chunk().unwrap())?;
    k.compute("c_sample")?;
    k.view(&[whole(&speckled), written(&half, 0)])?;
    k.sampler(&[LINEAR])?;
    k.given(4, &[0]);
    dispatch(k, [2, 2, 1]);
    k.becomes(&half, Use::Storage, Use::Sampled);
    k.show([48, 16, 15, 15], &whole(&half), "p_show", [0; 3], 1.0)
}

/// A pixel shader that writes a texture beside its target.
fn written_by_pixels(k: &mut Kit) -> Done {
    let t = begun(k, &stored(32, 32))?;
    k.home();
    k.plain("v_screen", "p_writes")?;
    // The first view is another's: this shader only knows the second.
    k.view(&[ViewDesc::Null(Dimension::D2), written(&t, 0)])?;
    k.words(4, &[0, 0]);
    k.cell([2, 4, 24, 26]);
    k.quad();
    k.becomes(&t, Use::Storage, Use::Sampled);
    k.show([32, 0, 32, 32], &whole(&t), "p_show", [0; 3], 1.0)
}

fn numbers(k: &mut Kit, name: &str, rows: u32) -> Done {
    k.cell([1, 1, 16, rows]);
    k.plain("v_screen", name)?;
    k.words(4, &[1, 1]);
    k.quad();
    Ok(())
}

fn floats_(k: &mut Kit) -> Done {
    numbers(k, "p_floats", opos_scene_shaders::arith::FLOATS)
}

fn flow(k: &mut Kit) -> Done {
    k.cell([1, 1, 32, 32]);
    k.plain("v_screen", "p_flow")?;
    k.words(4, &[1, 1]);
    k.quad();
    Ok(())
}

fn mandelbrot(k: &mut Kit) -> Done {
    k.cell([1, 1, 62, 62]);
    k.plain("v_screen", "p_mandelbrot")?;
    k.words(4, &[0, 0]);
    k.quad();
    Ok(())
}

/// How a value changes from pixel to pixel, coarse and fine; and which of
/// the pixels a shader runs for count.
fn slopes(k: &mut Kit) -> Done {
    k.cell([1, 1, 30, 30]);
    k.plain("v_screen", "p_slopes")?;
    k.quad();
    let mut d = k.plan("v_ways", "p_alive");
    d.elements = vec![element(0, Format::Rgba32Float, 0, 0), element(0, Format::Rg32Float, 16, 1)];
    d.topology = Topology::Triangles;
    k.set(&d)?;
    k.vertices(0, 24, &[-0.875, -0.75, 0.5, 1.0, 0.0, 0.0, -0.25, 0.875, 0.5, 1.0, 0.5, 0.0, 0.8125, -0.5, 0.5, 1.0, 1.0, 0.0])?;
    k.cell([32, 0, 32, 32]);
    k.draw(3, 1);
    Ok(())
}
