//! Draws a case as a Direct3D 9 on OpOS would: shaders translated, the two
//! stages joined, and the software GPU's rasterizer.

use super::case::{Case, FLOATS, POINTS, STRIP, TRIANGLES, Tex};
use opos_gputypes::front::{Binding, Class, Places, Refused, Where, slot};
use opos_gputypes::shader::{Op, Shader};
use opos_gputypes::*;
use opos_raster::{Drawing, Plane, Stream};
use opos_shader::run::interpret;
use opos_sm3::device::format;
use opos_sm3::{Linked, Shape, State, fixed_pixel, fixed_vertex, join, parse};
use std::sync::Arc;

/// Root words 0 and 1: the vertex shader's constants, 2 and 3 its state, 4 to
/// 7 the pixel shader's (addresses of two words each); 8 views, 9 samplers.
pub fn bindings(first: u32, sampler: u32) -> [Binding; 4] {
    let block = |register: u32, word: u32| Binding { class: Class::Constants, space: 0, first: register, count: 1, to: Where::Address { word, bytes: 0 } };
    let table = |class, word| Binding { class, space: 0, first: 0, count: 16, to: Where::Table { word, first: sampler } };
    [block(0, first), block(1, first + 2), table(Class::View, 8), table(Class::Sampler, 9)]
}

pub fn places(bindings: &[Binding]) -> Places<'_> {
    Places { bindings, zero: None, data: None, fused: false }
}

/// The rasterizer has 32 slots: what tells it something moves to the last.
fn packed(mut s: Shader) -> Shader {
    const HOMES: [(u32, u32); 4] = [(slot::POSITION, 28), (slot::CLIP, 29), (slot::CLIP + 1, 30), (slot::POINT_SIZE, 31)];
    for i in s.blocks.iter_mut().flatten() {
        if let Op::Output { slot, .. } = &mut i.op {
            *slot = HOMES.iter().find(|h| h.0 == *slot).map_or(*slot, |h| h.1);
        }
    }
    for (from, to) in HOMES.map(|(from, to)| (from as usize, to as usize)) {
        if let Some(io) = s.outputs.get(from).copied() {
            s.outputs[to] = io;
        }
    }
    s.outputs.truncate(32);
    s
}

fn sampler(c: &Case, n: u32) -> SamplerDesc {
    let get = |k: u32, or: u32| c.samplers.get(&(n, k)).copied().unwrap_or(or);
    let filter = |v: u32| if v >= 2 { Filter::Linear } else { Filter::Point };
    let wrap = |k: u32| match get(k, 1) {
        2 => Wrap::Mirror,
        3 => Wrap::Clamp,
        4 => Wrap::Border,
        5 => Wrap::MirrorOnce,
        _ => Wrap::Repeat,
    };
    let mip = get(7, 0);
    SamplerDesc {
        mag: filter(get(5, 1)),
        min: filter(get(6, 1)),
        mip: filter(mip),
        anisotropy: 1,
        wrap: [wrap(1), wrap(2), wrap(3)],
        bias: f32::from_bits(get(8, 0)),
        min_lod: 0.0,
        max_lod: if mip == 0 { 0.0 } else { 1000.0 },
        compare: None,
        border: opos_sm3::device::color(get(4, 0)),
    }
}

/// A texture's memory and its view.
fn texture(t: &Tex) -> (Vec<u128>, [u8; VIEW_BYTES]) {
    let (dimension, layers) = match t.shape {
        Shape::Flat => (Dimension::D2, 1),
        Shape::Cube => (Dimension::Cube, 6),
        Shape::Volume => (Dimension::D3, 1),
    };
    let (format, swizzle) = match t.format {
        FLOATS => (Format::Rgba32Float, [0, 1, 2, 3]),
        115 => (Format::Rg32Float, [0, 1, 5, 5]),
        114 => (Format::R32Float, [0, 5, 5, 5]),
        63 => (Format::Rgba8Snorm, [0, 1, 2, 3]),
        _ => (Format::Bgra8Unorm, [0, 1, 2, 3]),
    };
    let desc = TextureDesc { dimension, format, width: t.size[0], height: t.size[1], depth: if t.shape == Shape::Volume { t.size[2] } else { 1 }, layers, mips: t.mips, samples: 1, usage: usage::SAMPLED };
    let layout = opos_texture::layout(&desc).unwrap();
    let mut memory = vec![0u128; layout.size.div_ceil(16) as usize];
    let base: *mut u8 = memory.as_mut_ptr().cast();
    let mut words = t.words.iter();
    for (layer, (m, place)) in (0..layers).flat_map(|l| layout.mips.iter().enumerate().map(move |m| (l, m))) {
        let [w, h, d] = [desc.width, desc.height, desc.depth].map(|s| (s >> m).max(1));
        for (z, y) in (0..d).flat_map(|z| (0..h).map(move |y| (z, y))) {
            for x in 0..w * Tex::texel(t.format) / 4 {
                let at = u64::from(layer) * layout.layer + place.offset + u64::from(z) * place.slice + u64::from(y * place.row + 4 * x);
                assert!(at + 4 <= layout.size);
                // SAFETY: inside the memory, as just asked.
                unsafe { base.add(at as usize).cast::<u32>().write(*words.next().expect("a texture has too few words")) };
            }
        }
    }
    assert!(words.next().is_none(), "a texture has too many words");
    let memory_of = Memory { handle: 0, size: layout.size, cpu: base, address: base as u64, owner: None };
    let layers = if t.shape == Shape::Volume { t.size[2] } else { layers };
    let whole = Texture { memory: Arc::new(memory_of), offset: 0, desc, layout: Arc::new(layout) };
    let view = ViewDesc::Texture { texture: whole, format, dimension, mip: 0, mips: t.mips, layer: 0, layers, plane: 0, swizzle, write: false };
    (memory, opos_texture::pack_view(&view).unwrap())
}

fn compare(n: u32) -> Compare {
    use Compare::*;
    [Never, Less, Equal, LessEqual, Greater, NotEqual, GreaterEqual, Always][n as usize - 1]
}

fn words(address: u64) -> [u32; 2] {
    [address as u32, (address >> 32) as u32]
}

/// The two shaders of a case, not joined yet. Without words they are those of
/// the fixed functions.
pub fn shaders(c: &Case) -> Result<(Linked, Linked, Vec<Element>), Refused> {
    let points = c.draws.first().is_some_and(|d| d.0 == POINTS);
    let bound = bindings(0, 16);
    let (vertex, inputs) = match &c.vertex {
        Some(words) => {
            let program = parse(words)?;
            let inputs = program.inputs();
            let key = c.device.vertex_key(&inputs, &c.elements, points);
            (program.translate(&State::Vertex(key), &places(&bound))?, inputs)
        }
        None => {
            let key = c.device.fixed_vertex_key(&c.elements, points);
            (fixed_vertex(&key, &places(&bound))?, key.inputs())
        }
    };
    let mut elements = Vec::new();
    for (register, semantic) in &inputs {
        if let Some(e) = c.elements.iter().find(|e| opos_sm3::device::same(e.semantic, *semantic)) {
            let format = format(e.kind).unwrap().0;
            elements.push(Element { slot: e.stream.into(), format, offset: e.offset.into(), instances: 0, input: (*register).into() });
        }
    }
    let bound = bindings(4, 0);
    let pixel = match &c.pixel {
        Some(words) => parse(words)?.translate(&State::Pixel(c.device.pixel_key(points)), &places(&bound))?,
        None => fixed_pixel(&c.device.fixed_pixel_key(points), &places(&bound))?,
    };
    Ok((vertex, pixel, elements))
}

/// The case's picture, row by row.
pub fn draw(c: &Case) -> Result<Vec<[f32; 4]>, Refused> {
    let (vertex, pixel, elements) = shaders(c)?;
    let joined = join(&vertex, &pixel);
    opos_shader::check(&joined).expect("joined");
    let joined = Arc::new(packed(joined));
    let pixel = Arc::new(pixel.front.shader);

    let mut vertex_constants = c.vertex_constants;
    if let Some(p) = &c.vertex {
        parse(p)?.define(&mut vertex_constants.floats);
    }
    let (vertex_state, pixel_state, fixed_state) = (c.device.vertex_state(), c.device.pixel_state(), c.device.fixed_state());
    let vertex_state = if c.vertex.is_some() { &raw const vertex_state as u64 } else { &raw const *fixed_state as u64 };
    let mut root = [0; ROOT_WORDS];
    let blocks = [&raw const vertex_constants as u64, vertex_state, &raw const c.pixel_constants as u64, &raw const pixel_state as u64];
    root[..8].copy_from_slice(blocks.map(words).as_flattened());
    // 0 to 15 are the pixel shader's, 16 to 19 the vertex shader's.
    let mut views = vec![0u8; 32 * VIEW_BYTES];
    let mut samplers = vec![0u8; 32 * SAMPLER_BYTES];
    let mut memories = Vec::new();
    for (&n, t) in &c.textures {
        let at = if n > 256 { n as usize - 257 + 16 } else { n as usize };
        let (memory, view) = texture(t);
        memories.push(memory);
        views[at * VIEW_BYTES..][..VIEW_BYTES].copy_from_slice(&view);
        let desc = sampler(c, n);
        let border = opos_texture::borders().add(desc.border);
        samplers[at * SAMPLER_BYTES..][..SAMPLER_BYTES].copy_from_slice(&opos_texture::pack_sampler(&desc, border));
    }

    let [width, height] = c.size;
    let mut picture = vec![c.clear; (width * height) as usize];
    let plane = |base: *mut u8, bytes: u32, format| Plane { base, row: width * bytes, layer: 0, layers: 1, width, height, samples: 1, format };
    let color = plane(picture.as_mut_ptr().cast(), 16, Format::Rgba32Float);
    let mut depths = vec![1.0f32; (width * height) as usize];
    let depth = c.depth.then(|| plane(depths.as_mut_ptr().cast(), 4, Format::D32Float));
    let mut streams = [None; 32];
    for (n, (stride, words)) in c.streams.iter().enumerate() {
        streams[n] = Some(Stream { base: words.as_ptr().cast(), size: 4 * words.len() as u32, stride: *stride });
    }
    let other = |state: usize, or: u32| c.other.get(&state).copied().unwrap_or(or);
    let keep = StencilFace { fail: StencilOp::Keep, depth_fail: StencilOp::Keep, pass: StencilOp::Keep, test: Compare::Always };
    let [x, y, w, h, ..] = c.device.viewport;
    let [near, far] = c.device.depths(&c.elements);
    for &(kind, count) in &c.draws {
        let (topology, vertices) = match kind {
            POINTS => (Topology::Points, count),
            TRIANGLES => (Topology::Triangles, 3 * count),
            STRIP => (Topology::TriangleStrip, count + 2),
            _ => panic!("no such primitive"),
        };
        let cull = match other(22, 1) {
            2 => Cull::Front,
            3 => Cull::Back,
            _ => Cull::None,
        };
        let state = GraphicsDesc {
            vertex: joined.clone(),
            middle: None,
            pixel: Some(pixel.clone()),
            elements: elements.clone(),
            topology,
            strip_cut: false,
            raster: Raster { wire: false, cull, front_ccw: false, bias: 0, bias_clamp: 0.0, bias_slope: 0.0, clip_depth: true },
            depth: Depth { test: (c.depth && other(7, 0) != 0).then(|| compare(other(23, 4))), write: other(14, 1) != 0, stencil: false, read_mask: 0, write_mask: 0, front: keep, back: keep },
            depth_format: if c.depth { Format::D32Float } else { Format::Unknown },
            targets: vec![Target { format: Format::Rgba32Float, blend: None, logic: None, mask: 15 }],
            alpha_to_coverage: false,
            samples: 1,
            sample_mask: !0,
        };
        for shader in [&*joined, &*pixel] {
            opos_shader::plain(shader).expect("every back end has it");
        }
        let (run_vertex, run_pixel) = (interpret(&joined), interpret(&pixel));
        let mut colors = [None; 8];
        colors[0] = Some(color);
        let d = Drawing {
            state: &state,
            topology: state.topology,
            vertex: &*run_vertex,
            pixel: Some(&*run_pixel),
            color: colors,
            depth,
            viewports: &[Viewport { x, y, width: w, height: h, near, far }],
            scissors: &[[0, 0, width as i32, height as i32]],
            blend: [0.0; 4],
            stencil: 0,
            streams,
            indices: None,
            first: 0,
            count: vertices,
            base: 0,
            first_instance: 0,
            instances: 1,
            root: &{
                let mut r = root;
                // Tables that begin at the heaps' first entries.
                (r[8], r[9]) = (0, 0);
                r
            },
            views: views.as_ptr(),
            samplers: samplers.as_ptr(),
            help: &opos_texture::HELP,
            stop: &opos_shader::run::NEVER,
        };
        // SAFETY: all of it lives until the end of this function.
        unsafe { opos_raster::draw(&d, &*opos_crew::alone()) };
    }
    drop(memories);
    Ok(picture)
}
