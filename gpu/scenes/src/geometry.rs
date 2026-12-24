//! Scenes of vertices and shapes: from the input assembler to the
//! rasterizer. Corners lie on the grid of 1/256 pixel, so that coverage has
//! one right answer.

use crate::Case;
use crate::kit::*;
use alloc::vec;
use alloc::vec::Vec;
use opos_gputypes::*;

pub fn cases() -> Vec<Case> {
    vec![
        scene!("triangle", 64 x 64, Rgba8Unorm, triangle),
        scene!("strips", 64 x 64, Rgba8Unorm, strips),
        scene!("fan", 64 x 64, Rgba8Unorm, fan),
        scene!("lines", 64 x 64, Rgba8Unorm, lines),
        scene!("points", 64 x 64, Rgba8Unorm, points),
        scene!("wire", 64 x 64, Rgba8Unorm, wire),
        scene!("sides", 96 x 64, Rgba8Unorm, sides),
        scene!("instances", 64 x 64, Rgba8Unorm, instances),
        scene!("numbers", 64 x 64, Rgba8Unorm, numbers),
        scene!("behind", 64 x 64, Rgba8Unorm, behind),
        scene!("distances", 64 x 32, Rgba8Unorm, distances),
        scene!("ways", 64 x 64, Rgba8Unorm, ways),
        scene!("viewports", 64 x 64, Rgba8Unorm, viewports),
        scene!("layers", 64 x 64, Rgba8Unorm, layers),
        scene!("primitives", 64 x 64, Rgba8Unorm, primitives),
        scene!("bias", 64 x 64, Rgba8Unorm, bias),
        scene!("pull", 64 x 64, Rgba8Unorm, pull),
        scene!("height", 64 x 64, Rgba8Unorm, height),
        scene!("position", 64 x 64, Rgba8Unorm, position),
    ]
}

fn triangle(k: &mut Kit) -> Done {
    let mut d = k.plan("v_color", "p_color");
    d.topology = Topology::Triangles;
    k.set(&d)?;
    k.corners(&[corner(-0.875, -0.75, RED), corner(0.125, 0.875, GREEN), corner(0.8125, -0.6875, BLUE)])?;
    k.draw(3, 1);
    Ok(())
}

/// Two strips in one draw, by the highest index: of triangles with 16 bits,
/// of lines with 32.
fn strips(k: &mut Kit) -> Done {
    let zigzag: Vec<_> = (0..8).map(|n| corner(n as f32 * 0.25 - 0.875, if n % 2 == 0 { -0.75 } else { 0.625 }, [RED, GOLD, GREEN, BLUE][n % 4])).collect();
    k.corners(&zigzag)?;
    let mut d = k.plan("v_color", "p_color");
    d.strip_cut = true;
    k.set(&d)?;
    k.cell([0, 0, 64, 32]);
    k.indices(&[0, 1, 2, 3, 0xffff, 4, 5, 6, 7])?;
    k.push(Command::DrawIndexed { indices: 9, instances: 1, first: 0, base: 0, first_instance: 0 });
    d.topology = Topology::LineStrip;
    k.set(&d)?;
    k.cell([0, 32, 64, 32]);
    // One more at the front, which `first` leaves out; `base` takes 2 off.
    k.wide_indices(&[9, 2, 3, 4, !0, 6, 7, 8, 9])?;
    k.push(Command::DrawIndexed { indices: 8, instances: 1, first: 1, base: -2, first_instance: 0 });
    Ok(())
}

/// Direct3D 11 has none: the reference is a list of the same triangles.
fn fan(k: &mut Kit) -> Done {
    let ring = [[-0.75, -0.875], [-0.875, 0.25], [-0.125, 0.875], [0.75, 0.5], [0.8125, -0.625]];
    let colors = [GOLD, RED, GREEN, BLUE, [1.0; 4]];
    let all: Vec<_> = ring.iter().zip(colors).map(|(p, c)| corner(p[0], p[1], c)).collect();
    k.corners(&all)?;
    let mut d = k.plan("v_color", "p_color");
    d.topology = Topology::TriangleFan;
    k.set(&d)?;
    k.cell([0, 0, 64, 32]);
    k.draw(5, 1);
    // Each triangle's colour is that of its first corner.
    d.pixel = Some(shader("p_flat"));
    k.set(&d)?;
    k.cell([0, 32, 64, 32]);
    k.indices(&[4, 3, 2, 1, 0])?;
    k.push(Command::DrawIndexed { indices: 5, instances: 1, first: 0, base: 0, first_instance: 0 });
    Ok(())
}

/// A pixel's middle in clip space, of a side of 64.
fn middle(n: f32) -> f32 {
    (n + 0.5) / 32.0 - 1.0
}

fn lines(k: &mut Kit) -> Done {
    // From middle to middle: where they end is not in doubt. Nor may one
    // pass exactly between two pixels: across an odd number none does.
    let ends = [([4, 4], [58, 4]), ([4, 8], [4, 58]), ([8, 58], [58, 8]), ([10, 12], [55, 23]), ([14, 60], [22, 14]), ([60, 60], [60, 30])];
    let mut all = Vec::new();
    for (n, (a, b)) in ends.into_iter().enumerate() {
        let at = |[x, y]: [i32; 2]| (middle(x as f32), -middle(y as f32));
        let ((ax, ay), (bx, by)) = (at(a), at(b));
        all.extend([corner(ax, ay, [RED, GREEN, BLUE][n % 3]), corner(bx, by, GOLD)]);
    }
    k.corners(&all)?;
    let mut d = k.plan("v_color", "p_color");
    d.topology = Topology::Lines;
    k.set(&d)?;
    k.draw(12, 1);
    Ok(())
}

/// Points of one pixel, and points with a size.
fn points(k: &mut Kit) -> Done {
    let mut d = k.plan("v_color", "p_color");
    d.topology = Topology::Points;
    k.set(&d)?;
    let row: Vec<_> = (0..14).map(|n| corner(middle(n as f32 * 4.0 + 5.0), -middle(3.0 + (n % 3) as f32), [RED, GREEN, GOLD][n % 3])).collect();
    k.corners(&row)?;
    k.draw(14, 1);

    d = k.plan("v_points", "p_color");
    d.topology = Topology::Points;
    d.elements = vec![COLOR[0], COLOR[1], element(1, Format::R32Float, 0, 2)];
    k.set(&d)?;
    k.reals(6, &[64.0, 64.0]);
    let places = [[-0.6875, 0.5], [-0.1875, 0.46875], [0.5, 0.375], [-0.46875, -0.28125], [0.375, -0.5], [0.96875, -0.96875]];
    let some: Vec<_> = places.iter().enumerate().map(|(n, p)| corner(p[0], p[1], [BLUE, GOLD, RED][n % 3])).collect();
    k.corners(&some)?;
    k.vertices(1, 4, &[1.0, 5.0, 12.5, 16.0, 23.25, 9.0])?;
    k.draw(6, 1);
    Ok(())
}

fn wire(k: &mut Kit) -> Done {
    let mut d = k.plan("v_color", "p_color");
    d.raster.wire = true;
    k.set(&d)?;
    let at = |x: f32, y: f32, c| corner(middle(x), -middle(y), c);
    k.corners(&[at(6.0, 57.0, RED), at(6.0, 6.0, GREEN), at(57.0, 57.0, BLUE), at(57.0, 6.0, GOLD)])?;
    k.draw(4, 1);
    Ok(())
}

/// One triangle each way round, for each way to cull and each front.
fn sides(k: &mut Kit) -> Done {
    k.corners(&[
        corner(-0.875, -0.75, RED), corner(-0.5, 0.75, RED), corner(-0.125, -0.75, GOLD), // clockwise
        corner(0.875, -0.75, GREEN), corner(0.5, 0.75, GREEN), corner(0.125, -0.75, GOLD),
    ])?;
    for n in 0..6 {
        let mut d = k.plan("v_color", "p_face");
        d.topology = Topology::Triangles;
        d.raster.cull = [Cull::None, Cull::Front, Cull::Back][n as usize % 3];
        d.raster.front_ccw = n >= 3;
        k.set(&d)?;
        k.cell(grid(n, 3, 32));
        k.draw(6, 1);
    }
    Ok(())
}

/// A place for each instance and a tint for every second, from the third on.
fn instances(k: &mut Kit) -> Done {
    let mut d = k.plan("v_instances", "p_color");
    d.elements = COLOR.to_vec();
    d.elements.push(Element { instances: 1, ..element(1, Format::Rg32Float, 0, 2) });
    d.elements.push(Element { instances: 2, ..element(2, Format::Rgba32Float, 0, 3) });
    k.set(&d)?;
    k.corners(&[corner(-0.9375, 0.5625, [1.0; 4]), corner(-0.9375, 0.9375, GOLD), corner(-0.5625, 0.5625, [1.0; 4]), corner(-0.5625, 0.9375, GOLD)])?;
    let places: Vec<f32> = (0..11).flat_map(|n| [(n % 4) as f32 * 0.5, -((n / 3) as f32) * 0.4375]).collect();
    k.vertices(1, 8, &places)?;
    let tints: Vec<f32> = [[0.0; 4], RED, GREEN, BLUE, GOLD, RED].concat();
    k.vertices(2, 16, &tints)?;
    k.push(Command::Draw { vertices: 4, instances: 8, first: 0, first_instance: 2 });
    Ok(())
}

/// Neither `first` nor `base` nor the first instance counts in the numbers
/// a shader sees.
fn numbers(k: &mut Kit) -> Done {
    let mut d = k.plan("v_numbers", "p_flat");
    d.elements = vec![COLOR[0]];
    d.topology = Topology::Triangles;
    k.set(&d)?;
    let all: Vec<_> = (0..12)
        .map(|n| {
            let (t, c) = (n / 3, n % 3);
            corner(t as f32 * 0.4375 - 0.875 + [0.0, 0.1875, 0.375][c], [0.5, 0.875, 0.5][c], RED)
        })
        .collect();
    k.corners(&all)?;
    k.cell([0, 0, 64, 32]);
    k.push(Command::Draw { vertices: 9, instances: 3, first: 3, first_instance: 5 });
    k.cell([0, 32, 64, 32]);
    k.indices(&[0, 1, 2, 5, 4, 3, 6, 7, 8])?;
    k.push(Command::DrawIndexed { indices: 9, instances: 2, first: 0, base: 3, first_instance: 1 });
    Ok(())
}

/// Triangles that reach behind the eye, and depth beyond the ends: cut off
/// there, or not. What `w` does to colours.
fn behind(k: &mut Kit) -> Done {
    let mut d = k.plan("v_color", "p_color");
    d.topology = Topology::Triangles;
    k.set(&d)?;
    k.cell([0, 0, 64, 32]);
    k.corners(&[
        corner4([-0.875, -0.875, 0.25, 1.0], RED), corner4([0.0, 1.5, 1.0, 4.0], GREEN), corner4([0.875, -0.875, 0.25, 1.0], BLUE),
        corner4([0.25, 0.5, 0.5, 1.0], GOLD), corner4([0.75, 0.875, 0.5, 1.0], GOLD), corner4([3.0, -0.5, -0.5, -1.0], RED),
    ])?;
    k.draw(6, 1);
    // From before the nearest to behind the farthest.
    let slope = [
        corner4([-0.875, -0.75, -0.5, 1.0], RED), corner4([-0.875, 0.75, -0.5, 1.0], GOLD), corner4([0.875, -0.75, 1.5, 1.0], BLUE),
        corner4([0.875, -0.75, 1.5, 1.0], BLUE), corner4([-0.875, 0.75, -0.5, 1.0], GOLD), corner4([0.875, 0.75, 1.5, 1.0], GREEN),
    ];
    k.corners(&slope)?;
    for (n, clip) in [true, false].into_iter().enumerate() {
        d.raster.clip_depth = clip;
        k.set(&d)?;
        k.cell([32 * n as u32, 32, 32, 32]);
        k.draw(6, 1);
    }
    Ok(())
}

fn distances(k: &mut Kit) -> Done {
    k.corners(&[corner(-0.875, -0.875, RED), corner(-0.875, 0.875, GREEN), corner(0.875, -0.875, BLUE), corner(0.875, 0.875, GOLD)])?;
    // Clipping cuts a corner off twice; culling takes the triangle whose
    // three corners all lie outside of one.
    k.vertices(1, 8, &[1.0, 1.0, -0.5, 1.0, 1.0, -0.25, 1.0, 1.0])?;
    k.vertices(2, 8, &[1.0, 1.0, 1.0, -1.0, 1.0, -1.0, 1.0, -1.0])?;
    for (n, name) in ["v_clip", "v_cull"].into_iter().enumerate() {
        let mut d = k.plan(name, "p_color");
        d.elements = vec![COLOR[0], COLOR[1], element(1 + n as u32, Format::Rg32Float, 0, 2)];
        k.set(&d)?;
        k.cell([32 * n as u32, 0, 32, 32]);
        k.draw(4, 1);
    }
    Ok(())
}

/// Every way to interpolate, in perspective, over pixels that are covered
/// in part.
fn ways(k: &mut Kit) -> Done {
    let several = k.texture(&TextureDesc { samples: 4, ..flat(Format::Rgba8Unorm, 64, 64, usage::TARGET | usage::SAMPLED) })?;
    k.list.targets(&[&several], None);
    k.push(Command::ClearColor { target: attach(&several, 0, 0, 1), color: [0.5, 0.125, 0.375, 1.0], areas: Vec::new() });
    let mut d = k.plan("v_ways", "p_ways");
    d.elements = vec![element(0, Format::Rgba32Float, 0, 0), element(0, Format::Rg32Float, 16, 1)];
    d.samples = 4;
    d.topology = Topology::Triangles;
    k.set(&d)?;
    k.vertices(0, 24, &[
        -0.75, -0.75, 0.5, 1.0, 0.0, 0.125,
        -1.5, 1.6875, 1.0, 2.0, 0.25, 1.0,
        0.8125, -0.375, 0.5, 1.0, 1.0, 0.5,
    ])?;
    for n in 0..7 {
        k.words(4, &[n]);
        k.cell(grid(n, 3, 21));
        k.draw(3, 1);
    }
    k.becomes(&several, Use::Target, Use::CopyFrom);
    let mean = k.texture(&flat(Format::Rgba8Unorm, 64, 64, usage::SAMPLED))?;
    k.push(Command::Resolve { from: part(&several, 0, 0), to: part(&mean, 0, 0), format: Format::Rgba8Unorm });
    k.becomes(&mean, Use::CopyTo, Use::Sampled);
    k.home();
    k.show([0, 0, 64, 62], &whole(&mean), "p_show", [0; 3], 1.0)
}

/// Four at once, one for each instance, each with its scissor and depths.
fn viewports(k: &mut Kit) -> Done {
    let port = |x: f32, y: f32, width, height, near, far| Viewport { x, y, width, height, near, far };
    k.push(Command::Viewports(vec![port(1.0, 1.0, 30.0, 30.0, 0.0, 1.0), port(33.5, 0.25, 28.25, 30.5, 0.5, 0.75), port(-8.0, 34.0, 40.0, 28.0, 0.0, 1.0), port(34.0, 34.0, 60.0, 60.0, 1.0, 0.0)]));
    k.push(Command::Scissors(vec![[4, 0, 32, 28], [0, 0, 64, 64], [2, 32, 24, 64], [32, 40, 60, 60]]));
    k.plain("v_viewports", "p_viewport")?;
    k.reals(2, &[0.5]);
    k.words(8, &[0]);
    k.draw(4, 3);
    // And the last alone.
    k.words(8, &[3]);
    k.draw(4, 1);
    // What depth became of it.
    k.plain("v_viewports", "p_position")?;
    k.push(Command::Scissors(vec![[0; 4], [52, 8, 64, 20], [4, 40, 14, 50], [40, 44, 50, 54]]));
    k.words(8, &[1]);
    k.reals(2, &[0.25]);
    k.draw(4, 3);
    Ok(())
}

/// Each instance into a layer: of an array, from its second on, and of a
/// volume.
fn layers(k: &mut Kit) -> Done {
    let color = |dimension, layers, depth| TextureDesc { dimension, layers, depth, ..flat(Format::Rgba8Unorm, 16, 16, usage::TARGET | usage::SAMPLED) };
    let array = k.texture(&color(Dimension::D2, 4, 1))?;
    let volume = k.texture(&color(Dimension::D3, 1, 4))?;
    for (n, t) in [&array, &volume].into_iter().enumerate() {
        let n = n as u32;
        k.push(Command::ClearColor { target: attach(t, 0, 0, 4), color: GOLD, areas: Vec::new() });
        k.push(Command::Targets { color: vec![Some(attach(t, 0, 1, 3))], depth: None });
        k.port([2.0, 1.0, 12.0, 14.0], [0, 0, 16, 16]);
        k.plain("v_layers", "p_layer")?;
        k.words(8, &[n]);
        k.draw(4, 3 - n);
        k.becomes(t, Use::Target, Use::Sampled);
    }
    k.home();
    for layer in 0..4 {
        k.show(inner(grid(layer, 4, 16)), &whole(&array), "p_show", [0, layer, 0], 1.0)?;
    }
    for slice in 0..4 {
        k.cell(inner(grid(4 + slice, 4, 16)));
        k.plain("v_screen", "p_volume")?;
        k.view(&[whole(&volume)])?;
        k.sampler(&[POINT])?;
        k.reals(4, &[1.0, 1.0, ASIDE, ASIDE, slice as f32 * 0.25 + 0.125, 0.0]);
        k.quad();
    }
    Ok(())
}

/// Numbers of triangles: on after a cut, from 0 in each instance.
fn primitives(k: &mut Kit) -> Done {
    let all: Vec<_> = (0..10).map(|n| corner((n / 2) as f32 * 0.4375 - 0.875, if n % 2 == 0 { -0.75 } else { 0.75 }, RED)).collect();
    k.corners(&all)?;
    let mut d = k.plan("v_color", "p_primitive");
    d.strip_cut = true;
    k.set(&d)?;
    k.cell([0, 0, 64, 32]);
    k.indices(&[0, 1, 2, 3, 0xffff, 4, 5, 6, 7, 8, 9])?;
    k.push(Command::DrawIndexed { indices: 11, instances: 1, first: 0, base: 0, first_instance: 0 });
    d = k.plan("v_numbers", "p_primitive");
    d.elements = vec![COLOR[0]];
    d.topology = Topology::Triangles;
    k.set(&d)?;
    k.cell([0, 32, 64, 32]);
    k.corners(&[corner(-0.75, 0.0, RED), corner(-0.5, 0.875, RED), corner(-0.25, 0.0, RED), corner(0.25, 0.0, RED), corner(0.5, 0.875, RED), corner(0.75, 0.0, RED)])?;
    k.draw(6, 2);
    Ok(())
}

/// Slopes of the same place, moved by each part of the bias in turn before
/// or behind the first one.
fn bias(k: &mut Kit) -> Done {
    let formats = [Format::D16Unorm, Format::D24UnormS8, Format::D32Float, Format::D32FloatS8];
    let slope = |top, color| [corner4([-0.875, -0.875, 0.25, 1.0], color), corner4([-0.875, top, 0.25, 1.0], color), corner4([0.875, -0.875, 0.75, 1.0], color), corner4([0.875, top, 0.75, 1.0], color)];
    for (row, format) in formats.into_iter().enumerate() {
        let z = k.texture(&flat(format, 64, 64, usage::DEPTH))?;
        let t = k.target.clone();
        k.list.targets(&[&t], Some(&z));
        k.push(Command::ClearDepth { target: attach(&z, 0, 0, 1), depth: Some(1.0), stencil: None, areas: Vec::new() });
        // The constant, the slope, and both held back by the clamp.
        for (column, (constant, by, clamp)) in [(-64, 0.0, 0.0), (64, 0.0, 0.0), (0, -1.0, 0.0), (-65536 * 64, -2.0, -0.0078125)].into_iter().enumerate() {
            k.cell(grid((row * 4 + column) as u32, 4, 16));
            let mut d = k.plan("v_color", "p_color");
            d.depth_format = format;
            d.depth.test = Some(Compare::Less);
            d.depth.write = true;
            k.set(&d)?;
            k.corners(&slope(0.875, RED))?;
            k.draw(4, 1);
            d.raster.bias = constant;
            d.raster.bias_slope = by;
            d.raster.bias_clamp = clamp;
            k.set(&d)?;
            k.corners(&slope(0.5, GREEN))?;
            if constant > 0 {
                k.unseen("it lies behind the first, which is what the scene shows");
            }
            k.draw(4, 1);
        }
        k.home();
    }
    Ok(())
}

/// The vertex shader takes its corners from memory itself.
fn pull(k: &mut Kit) -> Done {
    let places = k.buffer(&floats(&[-0.75, -0.75, -0.5, 0.75, 0.625, -0.5, 0.75, 0.8125]))?;
    let mut colors = Vec::new();
    for c in [RED, GREEN, BLUE, GOLD] {
        colors.extend([0.0, 0.0]);
        colors.extend(c);
    }
    let colors = k.buffer(&floats(&colors))?;
    k.plain("v_pull", "p_color")?;
    k.list.root_address(false, 8, places.memory.address);
    k.view(&[ViewDesc::Buffer { buffer: colors, stride: 24, format: Format::Unknown, write: false, counter: None }])?;
    k.draw(4, 1);
    Ok(())
}

/// The vertex shader reads a texture.
fn height(k: &mut Kit) -> Done {
    let t = k.picture(&flat(Format::Rgba8Unorm, 4, 1, usage::SAMPLED), |[x, ..]| [[255, 64, 128, 255], [102, 255, 0, 255], [204, 0, 255, 255], [51, 200, 200, 255]][x as usize])?;
    let mut d = k.plan("v_height", "p_color");
    d.elements = vec![COLOR[0]];
    k.set(&d)?;
    k.view(&[whole(&t)])?;
    k.sampler(&[POINT])?;
    k.corners(&[corner(-0.9375, 0.0, RED), corner(-0.9375, 0.875, RED), corner(-0.5625, 0.0, RED), corner(-0.5625, 0.875, RED)])?;
    k.draw(4, 4);
    Ok(())
}

/// The pixel's place, depth and w.
fn position(k: &mut Kit) -> Done {
    k.plain("v_color", "p_position")?;
    k.corners(&[corner4([-0.875, -0.875, 0.0, 1.0], RED), corner4([-1.75, 1.75, 1.0, 2.0], RED), corner4([0.875, -0.875, 1.0, 1.0], RED), corner4([2.625, 2.625, 1.5, 3.0], RED)])?;
    k.draw(4, 1);
    Ok(())
}
