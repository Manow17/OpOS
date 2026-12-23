//! With the real shaders and formats of pieces 5 and 7.

mod common;
use common::*;
use opos_gputypes::shader::*;
use opos_gputypes::*;
use opos_shader::Builder;
use opos_shader::run::interpret;
use std::sync::Arc;

const SIDE: u32 = 16;

/// Colours of all kinds, a pixel each.
fn colours() -> Vec<[f32; 4]> {
    let mut r = Random(8);
    let odd = [0.0, -0.0, 1.0, -1.0, 0.5, 2.0, -7.5, 1e-7, 70000.0, 1e30, f32::INFINITY, f32::NEG_INFINITY, f32::NAN];
    (0..SIDE * SIDE).map(|i| std::array::from_fn(|_| if i % 4 == 0 { r.pick(&odd) } else { r.unit() * 1.2 - 0.1 })).collect()
}

/// Draws one point a pixel with the colours as `format` in a vertex buffer
/// into a target of `target`.
fn points(format: Format, texels: &[u8], bytes: usize, target: Target, size: usize) -> Image {
    let of = |slot, format, input| Element { slot, format, offset: 0, instances: 0, input };
    let (vs, v) = pass(&[Interpolate::Flat]);
    let (ps, p) = native(shader(Stage::Pixel, vec![io(Interpolate::Flat); 2], vec![io(Interpolate::Flat)]), |r| {
        for l in r.lanes() {
            (0..4).for_each(|c| r.set(0, c, l, r.word(1, c, l)));
        }
    });
    let mut state = desc(&vs, Some(&ps), vec![of(0, Format::Rgba32Float, 0), of(1, format, 1)], target.format, 1);
    state.topology = Topology::Points;
    state.targets[0] = target;
    let mut image = Image::new(SIDE, SIDE, 1, 1, target.format, size);
    image.all().fill(0x55);
    let places: Vec<[f32; 4]> = (0..SIDE * SIDE).map(|i| at((i % SIDE) as f32 + 0.5, (i / SIDE) as f32 + 0.5, SIDE as f32, SIDE as f32, 0.5)).collect();
    let view = [full(SIDE, SIDE)];
    let mut d = drawing(&state, &v, Some(&p), Some(&image), &view, stream(&places, 16), SIDE * SIDE);
    d.streams[1] = Some(stream(texels, bytes));
    assert_eq!(draw(&d, 1).samples, (SIDE * SIDE) as u64);
    image
}

const TARGETS: [(Format, usize); 22] = [
    (Format::Rgba32Float, 16),
    (Format::Rgba16Float, 8),
    (Format::Rgba16Unorm, 8),
    (Format::Rgba16Snorm, 8),
    (Format::Rg32Float, 8),
    (Format::Rgb10a2Unorm, 4),
    (Format::R11g11b10Float, 4),
    (Format::Rgba8Unorm, 4),
    (Format::Rgba8Srgb, 4),
    (Format::Rgba8Snorm, 4),
    (Format::Bgra8Unorm, 4),
    (Format::Bgra8Srgb, 4),
    (Format::Bgrx8Unorm, 4),
    (Format::Rg16Float, 4),
    (Format::Rg16Unorm, 4),
    (Format::R32Float, 4),
    (Format::Rg8Unorm, 2),
    (Format::R16Float, 2),
    (Format::R8Unorm, 1),
    (Format::A8Unorm, 1),
    (Format::B5g6r5Unorm, 2),
    (Format::B5g5r5a1Unorm, 2),
];

#[test]
#[ignore = "waits: 7"]
fn every_format_is_stored_and_fetched() {
    let colours = colours();
    let raw: Vec<u8> = colours.iter().flatten().flat_map(|v| v.to_le_bytes()).collect();
    for (format, bytes) in TARGETS {
        let plain = Target { format, blend: None, logic: None, mask: 15 };
        let image = points(Format::Rgba32Float, &raw, 16, plain, bytes);
        let mut texels = Vec::new();
        for (i, c) in colours.iter().enumerate() {
            let mut want = vec![0; bytes];
            opos_texture::store(format, c.map(f32::to_bits), &mut want);
            let got = image.at(0, i as u32 % SIDE, i as u32 / SIDE, 0);
            assert_eq!(got, want, "{format:?} {c:?}");
            texels.extend(want);
        }
        // The same texels as a vertex buffer.
        let plain = Target { format: Format::Rgba32Float, ..plain };
        let image = points(format, &texels, bytes, plain, 16);
        for (i, t) in texels.chunks(bytes).enumerate() {
            let want: Vec<u8> = opos_texture::load(format, t).iter().flat_map(|v| v.to_le_bytes()).collect();
            assert_eq!(image.at(0, i as u32 % SIDE, i as u32 / SIDE, 0), want, "{format:?} {t:?}");
        }
        // Added to what is there: loaded, added and stored.
        let add = Blend { src: Factor::One, dst: Factor::One, op: BlendOp::Add, src_alpha: Factor::One, dst_alpha: Factor::One, op_alpha: BlendOp::Add };
        let half: Vec<u8> = std::iter::repeat_n(0.25f32.to_le_bytes(), raw.len() / 4).flatten().collect();
        let image = points(Format::Rgba32Float, &half, 16, Target { format, blend: Some(add), logic: None, mask: 15 }, bytes);
        let old = opos_texture::load(format, &[0x55; 16][..bytes]).map(f32::from_bits);
        let mut want = vec![0; bytes];
        opos_texture::store(format, old.map(|v| (v + 0.25).to_bits()), &mut want);
        assert_eq!(image.at(0, 3, 3, 0), want, "{format:?} blended");
    }
}

#[test]
#[ignore = "waits: 5"]
fn interpreted_shaders_draw_the_same() {
    let mut b = Builder::new(Stage::Vertex);
    for c in 0..4 {
        let (at, colour) = (b.input(0, c, Interpolate::Flat), b.input(1, c, Interpolate::Flat));
        b.output(0, c, Some(Sys::Position), at);
        b.output(1, c, None, colour);
    }
    let vertex = Arc::new(b.finish().unwrap());
    let mut b = Builder::new(Stage::Pixel);
    let limit = b.f32(0.8);
    let red = b.input(1, 0, Interpolate::Smooth);
    let hidden = b.op(1, Op::Compare(Cmp::Lt, limit, red))[0];
    b.op(0, Op::Discard(hidden));
    let system = [SysValue::PositionX, SysValue::PositionZ, SysValue::PositionW].map(|v| b.op(1, Op::System(v))[0]);
    for c in 0..4 {
        let v = b.input(1, c, Interpolate::Smooth);
        let v = if c < 3 { b.op(1, Op::Binary(Bin::Add, v, system[c as usize]))[0] } else { v };
        b.output(0, c, None, v);
    }
    let pixel = Arc::new(b.finish().unwrap());

    let (vs, v) = pass(&[Interpolate::Smooth]);
    let inputs = vec![io(Interpolate::Flat), io(Interpolate::Smooth)];
    let mut same = asking(shader(Stage::Pixel, inputs, vec![io(Interpolate::Flat)]), &[SysValue::PositionX, SysValue::PositionZ, SysValue::PositionW]);
    same.blocks[0].push(Inst { first: Value(0), count: 0, op: Op::Discard(Value(0)) });
    let (ps, p) = native(same, |r| {
        for l in r.lanes() {
            let of = [SysValue::PositionX, SysValue::PositionZ, SysValue::PositionW].map(|v| f32::from_bits(r.system(v, l)));
            if r.f(1, 0, l) > 0.8 {
                r.call.killed |= 1 << l;
            }
            r.set4(0, l, [r.f(1, 0, l) + of[0], r.f(1, 1, l) + of[1], r.f(1, 2, l) + of[2], r.f(1, 3, l)]);
        }
    });

    let mut r = Random(31);
    let vertices: Vec<[[f32; 4]; 2]> = (0..300)
        .map(|_| {
            let w = 0.5 + r.unit() * 2.0;
            [[(r.unit() * 2.6 - 1.3) * w, (r.unit() * 2.6 - 1.3) * w, r.unit() * w, w], std::array::from_fn(|_| r.unit())]
        })
        .collect();
    let view = [full(100, 70)];
    let paint = |state: &GraphicsDesc, v: &dyn opos_shader::run::Program, p: &dyn opos_shader::run::Program| {
        let mut image = Image::new(100, 70, 1, state.samples, Format::Rgba32Float, 16);
        let counts = draw(&drawing(state, v, Some(p), Some(&image), &view, stream(&vertices, 32), 300), 2);
        assert!(counts.samples > 5000);
        (image.all().to_vec(), counts)
    };
    for samples in [1, 4] {
        let real = desc(&vertex, Some(&pixel), elements(2), Format::Rgba32Float, samples);
        let ours = desc(&vs, Some(&ps), elements(2), Format::Rgba32Float, samples);
        assert!(paint(&real, &*interpret(&vertex), &*interpret(&pixel)) == paint(&ours, &v, &p), "{samples} samples");
    }
}
