//! Every rule, each with something that breaks it.

use super::Make;
use super::rig::*;
use super::shaders;
use crate::{Finished, Hold};
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use opos_gputypes::backend::Purpose;
use opos_gputypes::shader::{Io, Stage, Sys};
use opos_gputypes::usage::*;
use opos_gputypes::*;
use opos_winabi::gpu::{MAX_BUFFERS, QUEUE_COMPUTE, QUEUE_COPY, QUEUE_GRAPHICS};

/// Collects the rules that were broken as they should be.
#[derive(Default)]
struct Broken(Vec<&'static str>);

impl Broken {
    #[track_caller]
    fn by<T>(&mut self, why: &'static str, result: Result<T, Error>) {
        assert_eq!(result.err(), Some(Error::Invalid(why)));
        self.0.push(why);
    }
}

#[track_caller]
fn fine<T>(result: Result<T, Error>) -> T {
    result.unwrap_or_else(|e| panic!("{e:?}"))
}

const fn barrier(buffer: Option<Buffer>, texture: Option<Texture>, before: Use, after: Use) -> Command {
    Command::Barrier { buffer, texture, before, after }
}

/// Lists and descriptions that break nothing.
pub fn good(make: Make) {
    let r = &Rig::new(make);
    let at = r.bytes.memory.address;
    // Everything set by hand, then drawn in every way.
    fine(r.drawn(|l| {
        l.push(DRAW_INDEXED);
        l.push(Command::BlendConstant([1.0; 4]));
        l.push(Command::StencilRef(7));
        l.push(Command::Marker("a marker".into()));
        let layout: Arc<[_]> = Arc::new([IndirectArg::Root { compute: false, first: 0, count: 4 }, IndirectArg::Vertices { slot: 0 }, IndirectArg::Indices, IndirectArg::DrawIndexed]);
        l.push(Command::Indirect { layout, args: r.cut(4096, 4096), stride: 68, most: 60, counter: Some(r.cut(8192, 4)) });
        // The layout's words are zero again.
        r.set(l);
    }));
    fine(r.dispatched(|l| {
        l.push(barrier(Some(r.cut(32768, 4096)), None, Use::Storage, Use::Indirect));
        l.push(Command::Indirect { layout: Arc::new([IndirectArg::Dispatch]), args: r.cut(32768, 12), stride: 0, most: 1, counter: None });
    }));
    // Depth, samples, several targets.
    let with_depth = fine(r.graphics(|d| {
        d.depth = Depth { test: Some(Compare::Less), write: true, stencil: true, ..NO_DEPTH };
        d.depth_format = Format::D24UnormS8;
    }));
    fine(r.drawn(|l| {
        l.push(Command::ClearDepth { target: attachment(&r.depth, 0, 0), depth: Some(1.0), stencil: Some(0), areas: vec![[0, 0, 64, 32]] });
        l.push(Command::ClearColor { target: attachment(&r.color, 0, 0), color: [0.5; 4], areas: Vec::new() });
        l.push(Command::Pipeline(with_depth));
        l.targets(&[&r.color], Some(&r.depth));
    }));
    let sampled = fine(r.graphics(|d| d.samples = 4));
    let single = fine(r.device.texture(&flat(Format::Rgba8Unorm, 64, 64, SAMPLED)));
    fine(r.drawn(|l| {
        l.push(Command::Pipeline(sampled));
        l.targets(&[&r.samples], None);
        l.push(DRAW);
        l.push(barrier(None, Some(r.samples.clone()), Use::Target, Use::CopyFrom));
        l.push(Command::Resolve { from: part(&r.samples, 0, 0), to: part(&single, 0, 0), format: Format::Rgba8Unorm });
        r.set(l);
    }));
    // A slice of a volume.
    fine(r.drawn(|l| {
        l.push(Command::Targets { color: vec![Some(attachment(&r.volume, 0, 5))], depth: None });
    }));
    // The mips of a texture, each made of the one before.
    fine(r.list(QUEUE_COPY, |l| {
        l.push(Command::Upload { from: r.cut(0, 16384), row: 256, slice: 0, to: part(&r.color, 0, 0), area: area(0, 0, 64, 64) });
        for mip in 1..7 {
            l.push(barrier(None, Some(r.color.clone()), Use::CopyTo, Use::CopyFrom));
            let size = 64 >> mip;
            l.push(Command::CopyTexture { from: part(&r.color, mip - 1, 0), area: area(0, 0, size, size), to: part(&r.color, mip, 0), at: [0; 3] });
        }
        l.push(Command::QueryEnd { kind: QueryKind::Time, to: r.cut(20480, 8) });
    }));
    // The small mips of blocks, and stencil by itself.
    fine(r.list(QUEUE_COPY, |l| {
        for mip in 0..5 {
            let size = 16 >> mip;
            let area = area(0, 0, size, size);
            l.push(Command::Upload { from: r.cut(0, 128), row: 32, slice: 0, to: part(&r.blocks, mip, 0), area });
        }
        l.push(Command::Download { from: Part { plane: 1, ..part(&r.depth, 0, 0) }, area: area(0, 0, 64, 64), to: r.cut(4096, 4096), row: 64, slice: 0 });
    }));
    // Queries, and draws that depend on one.
    fine(r.drawn(|l| {
        for (i, kind) in [QueryKind::Samples, QueryKind::AnySample, QueryKind::Statistics].into_iter().enumerate() {
            let to = r.cut(40960 + i as u64 * 128, 88);
            l.push(Command::QueryBegin { kind, to: to.clone() });
            l.push(DRAW);
            l.push(Command::QueryEnd { kind, to });
        }
        l.push(barrier(Some(r.cut(40960, 8)), None, Use::CopyTo, Use::Indirect));
        l.push(Command::Predicate { from: Some(r.cut(40960, 8)), equal_zero: true });
        l.push(DRAW);
        l.push(Command::Predicate { from: None, equal_zero: false });
    }));
    // No bytes unbind; the root takes many words at once.
    fine(r.one(Command::Vertices { slot: 31, address: 0, size: 0, stride: 0 }));
    fine(r.list(QUEUE_GRAPHICS, |l| {
        l.root(false, 0, &[1; ROOT_WORDS]);
        l.root(true, 78, &[1, 2]);
        l.root(true, 80, &[]);
    }));
    // Views of every sort.
    let views = &r.views;
    fine(views.set(2, &ViewDesc::Null(Dimension::D2)));
    fine(views.set(3, &ViewDesc::Buffer { buffer: r.cut(16, 160), stride: 16, format: Format::Unknown, write: true, counter: Some(r.cut(0, 4)) }));
    fine(views.set(4, &ViewDesc::Buffer { buffer: r.cut(16, 160), stride: 0, format: Format::Rgba32Float, write: false, counter: None }));
    let ViewDesc::Texture { texture, .. } = texture_view(&r.depth, Format::X24G8Uint) else { unreachable!() };
    let stencil = |format, plane| ViewDesc::Texture { texture: texture.clone(), format, dimension: Dimension::D2, mip: 0, mips: 1, layer: 0, layers: 1, plane, swizzle: [0, 4, 5, 3], write: false };
    fine(views.set(5, &stencil(Format::X24G8Uint, 1)));
    fine(views.set(5, &stencil(Format::R24UnormX8, 0)));
    fine(views.set(6, &texture_view(&r.volume, Format::Rgba8Unorm)));
    views.copy(6, views, 0, 100);
    r.samplers.copy(1, &r.samplers, 0, 2);
    // Placed textures: two in one memory.
    let desc = flat(Format::R8Unorm, 100, 100, SAMPLED);
    let size = fine(r.device.layout(&desc)).size;
    let memory = fine(r.device.memory(size * 2));
    let second = fine(r.device.place(&desc, &memory, size));
    assert_eq!((second.offset, second.memory.size), (size, (size * 2).next_multiple_of(4096)));
    assert!(at.is_multiple_of(4096) && r.bytes.memory.size == 65536);
    r.watch.assert_well();
}

/// Each rule broken once. On the host the list of rules is taken from the
/// source, so that none is forgotten.
pub fn broken(make: Make) {
    let r = &Rig::new(make);
    let mut b = Broken::default();
    let (other, _) = watched(make);
    descriptions(r, &mut b, &other);
    pipelines(r, &mut b);
    commands(r, &mut b, &other);
    draws(r, &mut b, &other);
    copies(r, &mut b);
    r.watch.assert_well();
    #[cfg(test)]
    complete(b.0);
}

/// All messages in the source are among those met here or in other tests.
#[cfg(test)]
fn complete(met: Vec<&'static str>) {
    let sources = [
        include_str!("../base.rs"),
        include_str!("../check.rs"),
        include_str!("../desc.rs"),
        include_str!("../device.rs"),
        include_str!("../heap.rs"),
        include_str!("../list.rs"),
        include_str!("../pipeline.rs"),
        include_str!("../pool.rs"),
    ];
    let mut count = 0;
    for line in sources.iter().flat_map(|s| s.lines()).filter(|l| !l.trim_start().starts_with("//")) {
        for message in line.split('"').skip(1).step_by(2).filter(|m| m.contains(' ')) {
            assert!(met.contains(&message), "no test breaks the rule: {message}");
            count += 1;
        }
    }
    assert!(count > 150, "only {count} rules found");
}

fn descriptions(r: &Rig, b: &mut Broken, other: &crate::Device) {
    let d = &r.device;
    b.by("memory of no bytes", d.memory(0));
    b.by("a heap without room", d.views(0));
    b.by("a heap without room", d.samplers(0));
    b.by("a chain of two pictures or more, but not more than fit", d.chain(1, 8, 8, Format::Bgra8Unorm, MAX_BUFFERS as u32 + 1));
    b.by("a heap holds views or samplers", d.plain_heap(Purpose::Data, 4096));
    b.by("a format no window shows", d.chain(1, 8, 8, Format::R8Unorm, 2));

    let base = flat(Format::Rgba8Unorm, 16, 16, SAMPLED);
    let mut t = |why, desc: TextureDesc| b.by(why, d.texture(&desc));
    t("no format", TextureDesc { format: Format::Unknown, ..base });
    t("a usage the layer does not know", TextureDesc { usage: 32, ..base });
    t("a texture of nothing", TextureDesc { height: 0, ..base });
    t("a texture larger than the adapter takes", TextureDesc { width: 1 << 20, ..base });
    t("1, 2, 4 or 8 samples", TextureDesc { samples: 3, ..base });
    t("a line has one row", TextureDesc { dimension: Dimension::D1, ..base });
    t("only a volume has depth", TextureDesc { depth: 2, ..base });
    t("a volume has one layer", TextureDesc { dimension: Dimension::D3, layers: 2, ..base });
    t("a cube has six square sides", TextureDesc { dimension: Dimension::Cube, layers: 5, ..base });
    t("more mips than halvings", TextureDesc { mips: 6, ..base });
    t("only flat textures of one mip have samples", TextureDesc { samples: 2, mips: 2, usage: TARGET, ..base });
    t("a texture with samples is a target", TextureDesc { samples: 2, ..base });
    t("blocks in a line", TextureDesc { format: Format::Bc1Unorm, dimension: Dimension::D1, height: 1, ..base });
    t("blocks need whole blocks", TextureDesc { format: Format::Bc7Unorm, width: 18, ..base });
    t("blocks can only be sampled", TextureDesc { format: Format::Bc7Unorm, usage: TARGET, ..base });
    t("depth in a format of colour", TextureDesc { usage: DEPTH, ..base });
    let deep = TextureDesc { format: Format::D32Float, usage: DEPTH, ..base };
    t("depth is no target of colour", TextureDesc { usage: DEPTH | TARGET, ..deep });
    t("depth in a volume", TextureDesc { dimension: Dimension::D3, ..deep });
    t("the screen takes one flat picture", TextureDesc { usage: SCREEN, mips: 2, ..base });
    t("memory less aligned than the back end's textures", TextureDesc { width: ODD, ..base });
    assert_eq!(d.texture(&TextureDesc { format: Format::Rgb9e5, usage: TARGET, ..base }).err(), Some(Error::Unsupported));

    let memory = d.memory(65536).unwrap();
    b.by("a texture at an odd place", d.place(&base, &memory, 1));
    b.by("a texture outside its memory", d.place(&base, &memory, 65536));
    b.by("a texture of another device", d.place(&base, &other.memory(65536).unwrap(), 0));

    // Memory of another device, imported only to be read.
    let source = other.buffer(4096).unwrap();
    let seen = Buffer { memory: d.import(source.memory.handle, 4096, false).unwrap(), offset: 0, size: 4096 };
    b.by("a write into memory that is only read", r.one(Command::FillBuffer { to: seen.clone(), value: 0 }));
    let small = flat(Format::Rgba8Unorm, 8, 8, SAMPLED | TARGET | STORAGE);
    let target = attachment(&d.place(&small, &seen.memory, 0).unwrap(), 0, 0);
    b.by("a write into memory that is only read", r.one(Command::ClearColor { target, color: [0.0; 4], areas: Vec::new() }));
    b.by("a write into memory that is only read", r.views.set(0, &ViewDesc::Buffer { buffer: seen.clone(), stride: 0, format: Format::Unknown, write: true, counter: None }));
    fine(r.one(Command::CopyBuffer { from: seen, to: r.cut(0, 4096) }));

    // Views of buffers.
    let mut v = |why, desc: ViewDesc| b.by(why, r.views.set(0, &desc));
    let view = |buffer, stride, format, write, counter| ViewDesc::Buffer { buffer, stride, format, write, counter };
    v("a buffer outside its memory", view(r.cut(65532, 8), 0, Format::Unknown, false, None));
    v("a buffer outside its memory", view(r.cut(0, 0), 0, Format::Unknown, false, None));
    v("a buffer outside its memory", view(r.cut(u64::MAX, 8), 0, Format::Unknown, false, None));
    v("a buffer of another device", view(other.buffer(64).unwrap(), 0, Format::Unknown, false, None));
    v("only a structured view one writes counts", view(r.cut(0, 64), 0, Format::Unknown, true, Some(r.cut(64, 4))));
    v("a counter is a word", view(r.cut(0, 64), 4, Format::Unknown, true, Some(r.cut(66, 4))));
    v("a structured view has no format", view(r.cut(0, 64), 4, Format::R32Uint, false, None));
    v("a stride of whole words up to 2048 bytes", view(r.cut(0, 64), 6, Format::Unknown, false, None));
    v("a view of whole structures", view(r.cut(0, 64), 12, Format::Unknown, false, None));
    v("a raw view of whole words", view(r.cut(2, 64), 0, Format::Unknown, false, None));
    v("a buffer in a format only textures have", view(r.cut(0, 64), 0, Format::Bc1Unorm, false, None));
    v("a view of whole elements", view(r.cut(4, 64), 0, Format::Rgba32Float, false, None));

    // Views of textures.
    let v = &mut |why, texture: &Texture, format, change: &dyn Fn(&mut ViewDesc)| {
        let mut desc = texture_view(texture, format);
        change(&mut desc);
        b.by(why, r.views.set(0, &desc));
    };
    macro_rules! set {
        ($($field:ident = $to:expr),*) => {
            &|d: &mut ViewDesc| {
                let ViewDesc::Texture { $($field,)* .. } = d else { unreachable!() };
                $(*$field = $to;)*
            }
        };
    }
    let same = &|_: &mut ViewDesc| {};
    let (color, unorm) = (&r.color, Format::Rgba8Unorm);
    v("a texture of another device", &other.texture(&base).unwrap(), unorm, same);
    v("depth is read as R32Float, R32FloatX8, R24UnormX8 or R16Unorm", &r.depth, Format::D24UnormS8, same);
    v("a view in a format of another family", color, Format::Rg16Float, same);
    v("stencil is plane 1, read as X24G8Uint or X32G8Uint", &r.depth, Format::X24G8Uint, same);
    for (of, seen) in [(Format::R24UnormX8, Format::X24G8Uint), (Format::R32FloatX8, Format::X32G8Uint)] {
        let without = d.texture(&flat(of, 16, 16, SAMPLED)).unwrap();
        v("a view of stencil its texture has not", &without, seen, set!(plane = 1));
    }
    v("a view its texture was not made for", &r.samples, unorm, same);
    v("mips the texture lacks", color, unorm, set!(mip = 3, mips = 5));
    v("mips the texture lacks", color, unorm, set!(mip = u32::MAX));
    v("layers the texture lacks", color, unorm, set!(layer = 1, layers = 2));
    v("a volume is sampled as a whole", &r.volume, unorm, set!(layers = 2));
    v("a view of another dimension", color, unorm, set!(dimension = Dimension::D3));
    v("a cube has six square sides", color, unorm, set!(dimension = Dimension::Cube));
    v("a swizzle is a channel, zero or one", color, unorm, set!(swizzle = [0, 1, 2, 6]));
    v("one writes one mip, as it is", color, unorm, set!(write = true));

    b.by("a slot outside its heap", r.views.set(8, &ViewDesc::Null(Dimension::D1)));
    b.by("a slot outside its heap", r.samplers.set(4, &SAMPLER));
    b.by("anisotropy of 1 to 16", r.samplers.set(0, &SamplerDesc { anisotropy: 17, ..SAMPLER }));
    b.by("a bias of -16 to 16", r.samplers.set(0, &SamplerDesc { bias: f32::NAN, ..SAMPLER }));
    b.by("levels of detail from the least to the most", r.samplers.set(0, &SamplerDesc { min_lod: 16.0, ..SAMPLER }));
}

fn pipelines(r: &Rig, b: &mut Broken) {
    const BLEND: Blend = Blend { src: Factor::One, dst: Factor::Zero, op: BlendOp::Add, src_alpha: Factor::One, dst_alpha: Factor::Zero, op_alpha: BlendOp::Add };
    let vertex = shaders::vertex();
    let nothing = Io { mask: 0, kind: opos_gputypes::shader::Interpolate::Flat, system: None };
    let g = &mut |why, change: &dyn Fn(&mut GraphicsDesc)| b.by(why, r.graphics(change));
    g("a shader of another stage", &|d| d.vertex = shaders::pixel(1));
    g("a vertex shader gives a position", &|d| d.vertex = shaders::with(&vertex, |s| s.outputs[0].system = None));
    g("a pixel shader reads what no vertex gives", &|d| d.pixel = Some(shaders::with(&shaders::pixel(1), |s| s.inputs[1].mask = 7)));
    g("more than 32 elements", &|d| d.elements = (0..33).map(|input| Element { input, ..d.elements[0] }).collect());
    g("vertices in a format only textures have", &|d| d.elements[0].format = Format::Rgb9e5);
    g("one of 32 slots of vertices", &|d| d.elements[0].slot = 32);
    g("one of 32 inputs", &|d| d.elements.push(Element { input: 32, ..d.elements[0] }));
    g("an element at an odd place", &|d| d.elements[0].offset = 2);
    g("two elements for one input", &|d| d.elements.push(d.elements[0]));
    g("a vertex shader reads what no element gives", &|d| d.elements[0].input = 1);
    g("1, 2, 4 or 8 samples", &|d| d.samples = 0);
    g("a depth bias that is no number", &|d| d.raster.bias_slope = f32::INFINITY);
    g("more than eight targets", &|d| d.targets = vec![d.targets[0]; 9]);
    g("a mask of four channels", &|d| d.targets[0].mask = 16);
    g("blending without a target", &|d| d.targets[0] = Target { format: Format::Unknown, blend: Some(BLEND), logic: None, mask: 0 });
    g("either blending or a logic operation", &|d| d.targets[0] = Target { blend: Some(BLEND), logic: Some(1), ..d.targets[0] });
    g("whole numbers do not blend", &|d| d.targets[0] = Target { format: Format::Rgba8Uint, blend: Some(BLEND), logic: None, mask: 15 });
    g("one of sixteen logic operations", &|d| d.targets[0].logic = Some(16));
    g("logic operations need whole numbers without a sign", &|d| d.targets[0].logic = Some(3));
    g("alpha blends with alpha", &|d| d.targets[0].blend = Some(Blend { src_alpha: Factor::Dst, ..BLEND }));
    let two = Blend { dst: Factor::Src1, ..BLEND };
    g("two sources blend into one target", &|d| {
        d.targets = vec![d.targets[0]; 2];
        d.targets[0].blend = Some(two);
    });
    g("blending with a second source the shader does not give", &|d| d.targets[0].blend = Some(two));
    fine(r.graphics(|d| {
        d.pixel = Some(shaders::pixel(2));
        d.targets[0].blend = Some(two);
    }));
    let tested = Depth { test: Some(Compare::Less), ..NO_DEPTH };
    g("a depth test without a format", &|d| d.depth = tested);
    g("depth in a format of colour", &|d| d.depth_format = Format::R32Float);
    let deep = |d: &mut GraphicsDesc, depth| (d.depth_format, d.depth) = (Format::D32Float, depth);
    g("a stencil test in a format without stencil", &|d| deep(d, Depth { stencil: true, ..NO_DEPTH }));
    g("depth is written by its test", &|d| deep(d, Depth { write: true, ..NO_DEPTH }));
    assert_eq!(r.graphics(|d| d.targets[0].format = Format::Rgb9e5).err(), Some(Error::Unsupported));
    // An input that is not read needs no element.
    fine(r.graphics(|d| d.vertex = shaders::with(&vertex, |s| s.inputs.push(nothing))));

    let c = &mut |why, shader| b.by(why, r.device.compute(&ComputeDesc { shader }));
    c("a shader of another stage", vertex.clone());
    let hull = shaders::with(&vertex, |s| (s.stage, s.outputs[0].system) = (Stage::Hull, Some(Sys::Position)));
    c("a shader of another stage", hull);
    // What the form demands is said by its own check.
    let bad = [shaders::compute([1, 1, 65]), shaders::past_the_root(0, 79), shaders::past_the_root(1, 80), shaders::past_the_root(2, u32::MAX)];
    for shader in bad {
        assert!(matches!(r.device.compute(&ComputeDesc { shader }), Err(Error::Shader(_))));
    }
}

fn commands(r: &Rig, b: &mut Broken, other: &crate::Device) {
    let at = r.bytes.memory.address;
    let c = &mut |why, command| b.by(why, r.one(command));
    c("words outside the root", Command::Root { compute: false, first: 79, count: 2, words: [0; 16] });
    c("words outside the root", Command::Root { compute: false, first: 0, count: 17, words: [0; 16] });
    c("one of 32 slots of vertices", Command::Vertices { slot: 32, address: at, size: 4, stride: 4 });
    c("a stride of up to 2048 bytes", Command::Vertices { slot: 0, address: at, size: 4, stride: 2049 });
    c("an address outside the device's memory", Command::Vertices { slot: 0, address: at + 65536 - 4, size: 5, stride: 4 });
    c("an address outside the device's memory", Command::Vertices { slot: 0, address: u64::MAX, size: 4, stride: 4 });
    c("an address at an odd place", Command::Indices { address: at + 2, size: 4, wide: true });
    let v = Viewport { x: 0.0, y: 0.0, width: 1.0, height: 1.0, near: 0.0, far: 1.0 };
    c("up to 16 viewports", Command::Viewports(vec![v; 17]));
    c("a viewport outside -32768 to 32767", Command::Viewports(vec![Viewport { x: f32::NAN, ..v }]));
    c("a viewport of negative size", Command::Viewports(vec![Viewport { width: -1.0, ..v }]));
    c("a viewport's depth outside 0 to 1", Command::Viewports(vec![Viewport { far: 1.5, ..v }]));
    c("up to 16 scissors", Command::Scissors(vec![[0; 4]; 17]));
    c("a rectangle turned inside out", Command::Scissors(vec![[1, 0, 0, 1]]));
    c("an address that is no heap's", Command::Heaps { views: at, samplers: 0 });
    c("an address that is no heap's", Command::Heaps { views: r.samplers.address(), samplers: 0 });
    let plain = r.device.plain_heap(Purpose::Views, 4096).unwrap();
    c("a plain heap in a list that holds what it uses", Command::Heaps { views: plain.address, samplers: 0 });

    // Clears.
    let color = |change: &dyn Fn(&mut Attachment)| {
        let mut target = attachment(&r.color, 0, 0);
        change(&mut target);
        Command::ClearColor { target, color: [0.0; 4], areas: Vec::new() }
    };
    c("a mip the texture lacks", color(&|t| t.part.mip = 7));
    c("a layer the texture lacks", color(&|t| t.part.layer = 2));
    c("a layer the texture lacks", color(&|t| t.layers = 3));
    c("a layer the texture lacks", color(&|t| t.layers = 0));
    c("a layer the texture lacks", color(&|t| t.part = part(&r.volume, 0, 8)));
    c("a plane the texture lacks", color(&|t| t.part.plane = 1));
    c("a texture that was not made as a target", color(&|t| t.part = part(&r.picture, 0, 0)));
    c("a target in a format of another family", color(&|t| t.format = Format::R32Uint));
    c("an area outside the picture", Command::ClearColor { target: attachment(&r.color, 1, 0), color: [0.0; 4], areas: vec![[0, 0, 33, 1]] });
    let deep = |change: &dyn Fn(&mut Attachment), depth, stencil| {
        let mut target = attachment(&r.depth, 0, 0);
        change(&mut target);
        Command::ClearDepth { target, depth, stencil, areas: Vec::new() }
    };
    let same = &|_: &mut Attachment| {};
    c("a clear of nothing", deep(same, None, None));
    c("a depth outside 0 to 1", deep(same, Some(f32::NAN), None));
    c("a target is a texture's first plane", deep(&|t| t.part.plane = 1, None, Some(1)));
    c("a texture that was not made for depth", deep(&|t| *t = attachment(&r.color, 0, 0), Some(0.0), None));
    c("depth in another format than its texture's", deep(&|t| t.format = Format::D32Float, Some(0.0), None));
    let shallow = r.device.texture(&flat(Format::D16Unorm, 8, 8, DEPTH)).unwrap();
    c("stencil in a format without it", deep(&|t| *t = attachment(&shallow, 0, 0), None, Some(1)));

    // What a view shows, cleared.
    let clear = |view: &ViewDesc, value, areas: &[[i32; 4]]| Command::ClearStorage { view: view.clone(), value, areas: areas.to_vec() };
    let (float, bits) = (ClearValue::Float([0.5; 4]), ClearValue::Bits([1, 2, 3, 4]));
    let view = |stride, format, write| ViewDesc::Buffer { buffer: r.cut(0, 64), stride, format, write, counter: None };
    c("a clear of a view that is only read", clear(&view(0, Format::R32Float, false), float, &[]));
    c("whole numbers and words are cleared by their bits", clear(&view(0, Format::R32Uint, true), float, &[]));
    c("whole numbers and words are cleared by their bits", clear(&view(0, Format::Unknown, true), float, &[]));
    c("a view of whole structures", clear(&view(12, Format::Unknown, true), bits, &[]));
    c("an area outside the picture", clear(&view(16, Format::Unknown, true), bits, &[[0, 0, 5, 1]]));
    c("an area outside the picture", clear(&view(0, Format::Rgba8Unorm, true), bits, &[[0, 0, 4, 2]]));
    c("a view its texture was not made for", clear(&stored(&r.picture, 0), float, &[]));
    c("an area outside the picture", clear(&stored(&r.color, 2), float, &[[0, 0, 17, 16]]));
    let good = [clear(&ViewDesc::Null(Dimension::D2), float, &[[5, 5, 9, 9]]), clear(&view(16, Format::Unknown, true), bits, &[[1, 0, 4, 1]]), clear(&stored(&r.color, 2), float, &[[0, 0, 16, 16]])];
    good.into_iter().for_each(|c| _ = fine(r.list(QUEUE_COMPUTE, |l| l.push(c))));

    // Topologies.
    b.by("a topology without a pipeline", r.one(Command::Topology(Topology::Lines)));
    b.by("a topology of another kind than its pipeline's", r.drawn(|l| l.push(Command::Topology(Topology::LineStrip))));
    fine(r.drawn(|l| l.push(Command::Topology(Topology::TriangleFan))));
    // (Piece 10.)
    assert_eq!(r.drawn(|l| l.push(Command::Topology(Topology::TrianglesAdjacent))).err(), Some(Error::Unsupported));
    let c = &mut |why, command| b.by(why, r.one(command));

    // Queries and conditions.
    let begin = |kind, to| Command::QueryBegin { kind, to };
    c("a query that is not ended", begin(QueryKind::Samples, r.cut(0, 8)));
    c("a time is only taken at the end", begin(QueryKind::Time, r.cut(0, 8)));
    c("room for a query's result", begin(QueryKind::Statistics, r.cut(0, 80)));
    c("room for a query's result", begin(QueryKind::Samples, r.cut(4, 8)));
    c("a query that was not begun", Command::QueryEnd { kind: QueryKind::AnySample, to: r.cut(0, 8) });
    c("a condition of eight bytes", Command::Predicate { from: Some(r.cut(0, 4)), equal_zero: true });
    let twice = r.list(QUEUE_GRAPHICS, |l| (0..2).for_each(|_| l.push(begin(QueryKind::Samples, r.cut(0, 8)))));
    b.by("a query begun twice", twice);

    // Pipelines of others.
    let foreign = other.compute(&ComputeDesc { shader: shaders::compute([1; 3]) }).unwrap();
    b.by("a pipeline of another device", r.one(Command::Pipeline(foreign)));
    struct Stranger;
    impl Pipeline for Stranger {
        fn any(&self) -> &dyn core::any::Any {
            self
        }
    }
    b.by("a pipeline that no device made", r.one(Command::Pipeline(Arc::new(Stranger))));
    b.by("words outside the root", r.list(QUEUE_GRAPHICS, |l| l.root(false, 70, &[0; 11])));
    // The first mistake is the one told.
    let two = r.list(QUEUE_GRAPHICS, |l| {
        l.push(Command::Pipeline(Arc::new(Stranger)));
        l.root(false, 80, &[0]);
    });
    b.by("a pipeline that no device made", two);
    b.by("a queue of no kind", r.device.queue(3));
    b.by("a command its queue does not run", r.list(QUEUE_COPY, |l| l.push(DRAW)));

    // Barriers.
    let c = &mut |why, command| b.by(why, r.one(command));
    c("a use the texture was not made for", barrier(None, Some(r.picture.clone()), Use::Common, Use::Target));
    c("a use the texture was not made for", barrier(None, Some(r.picture.clone()), Use::Common, Use::Vertex));
    c("a use only textures have", barrier(Some(r.bytes.clone()), None, Use::Common, Use::Screen));
    b.by("a use its queue does not know", r.list(QUEUE_COPY, |l| l.push(barrier(None, None, Use::CopyTo, Use::Sampled))));
    b.by("a use its queue does not know", r.list(QUEUE_COMPUTE, |l| l.push(barrier(None, None, Use::CopyTo, Use::Target))));
}

/// A mip of a texture, to be written.
fn stored(t: &Texture, level: u32) -> ViewDesc {
    let mut view = texture_view(t, t.desc.format);
    if let ViewDesc::Texture { mip, mips, write, .. } = &mut view {
        (*mip, *mips, *write) = (level, 1, true);
    }
    view
}

fn draws(r: &Rig, b: &mut Broken, other: &crate::Device) {
    let at = r.bytes.memory.address;
    b.by("a draw without a pipeline", r.one(DRAW));
    b.by("a dispatch without a pipeline", r.one(Command::Dispatch { groups: [1; 3] }));
    b.by("up to 65535 groups a side", r.dispatched(|l| l.push(Command::Dispatch { groups: [1, 65536, 1] })));
    b.by("a shader reads a heap that is not set", r.dispatched(|l| l.push(Command::Heaps { views: 0, samplers: 0 })));
    b.by("a shader reads past its heap", r.dispatched(|l| l.root(true, 2, &[8])));
    let d = &mut |why, change: &dyn Fn(&mut crate::List)| b.by(why, r.drawn(change));
    d("a draw past the last number", &|l| l.push(Command::Draw { vertices: 2, instances: 1, first: u32::MAX, first_instance: 0 }));
    d("a draw past the last number", &|l| l.push(Command::DrawIndexed { indices: 1, instances: 2, first: 0, base: -5, first_instance: u32::MAX }));
    d("a draw without viewports and as many scissors", &|l| l.push(Command::Viewports(Vec::new())));
    d("a draw without viewports and as many scissors", &|l| l.push(Command::Scissors(Vec::new())));
    d("a draw without its indices", &|l| {
        l.push(Command::Indices { address: 0, size: 0, wide: false });
        l.push(DRAW);
        l.push(DRAW_INDEXED);
    });
    d("a shader reads a heap that is not set", &|l| l.push(Command::Heaps { views: r.views.address(), samplers: 0 }));
    // The shader reads the slot after the table's first.
    d("a shader reads past its heap", &|l| l.root(false, 2, &[7]));
    d("a shader reads past its heap", &|l| l.root(false, 3, &[u32::MAX]));
    d("an address outside the device's memory", &|l| l.root_address(false, 0, 0));
    d("an address at an odd place", &|l| l.root_address(false, 0, at + 2));

    // Targets, against each other and against the pipeline.
    let small = r.device.texture(&flat(Format::D24UnormS8, 64, 32, DEPTH)).unwrap();
    let targets = |color: &[&Texture]| Command::Targets { color: color.iter().map(|t| Some(attachment(t, 0, 0))).collect(), depth: None };
    d("more than eight targets", &|l| l.push(targets(&[&r.color; 9])));
    d("targets of different sizes, layers or samples", &|l| l.push(targets(&[&r.color, &r.volume])));
    d("depth smaller than its targets, or of other layers or samples", &|l| l.push(Command::Targets { color: vec![Some(attachment(&r.color, 0, 0))], depth: Some(attachment(&small, 0, 0)) }));
    d("one picture as two targets", &|l| l.push(targets(&[&r.color, &r.color])));
    d("a texture of another device", &|l| l.push(targets(&[&other.texture(&r.color.desc).unwrap()])));
    d("a pipeline of other samples than its targets", &|l| l.push(targets(&[&r.samples])));
    let linear = Attachment { format: Format::Rgba8Srgb, ..attachment(&r.color, 0, 0) };
    d("a pipeline of another format than its target", &|l| l.push(Command::Targets { color: vec![Some(linear.clone())], depth: None }));
    let tested = |format| r.graphics(|d| (d.depth_format, d.depth) = (format, Depth { test: Some(Compare::Less), ..NO_DEPTH })).unwrap();
    d("a depth test without depth", &|l| l.push(Command::Pipeline(tested(Format::D32Float))));
    d("a pipeline of another format than its depth", &|l| {
        l.push(Command::Pipeline(tested(Format::D32Float)));
        l.targets(&[&r.color], Some(&r.depth));
    });

    // Indirect commands.
    let i = |layout: &[IndirectArg], stride, most, args| Command::Indirect { layout: layout.into(), args, stride, most, counter: None };
    use IndirectArg::{Dispatch, Draw, DrawIndexed, Indices, Root, Vertices};
    let some = || r.cut(4096, 4096);
    d("an indirect command of nothing", &|l| l.push(i(&[], 16, 1, some())));
    d("an indirect command ends with its one draw or dispatch", &|l| l.push(i(&[Draw, Draw], 32, 1, some())));
    d("an indirect command ends with its one draw or dispatch", &|l| l.push(i(&[Draw, Indices], 32, 1, some())));
    d("root words of the other kind of pipeline", &|l| l.push(i(&[Root { compute: true, first: 0, count: 1 }, Draw], 32, 1, some())));
    d("words outside the root", &|l| l.push(i(&[Root { compute: false, first: 80, count: 1 }, Draw], 32, 1, some())));
    d("one of 32 slots of vertices", &|l| l.push(i(&[Vertices { slot: 32 }, Draw], 32, 1, some())));
    d("one of 32 slots of vertices", &|l| l.push(i(&[Vertices { slot: 0 }, Dispatch], 32, 1, some())));
    d("indices for a draw without them", &|l| l.push(i(&[Indices, Draw], 32, 1, some())));
    d("an indirect command that never runs", &|l| l.push(i(&[Draw], 16, 0, some())));
    d("a stride of whole words, no shorter than a command", &|l| l.push(i(&[DrawIndexed], 16, 2, some())));
    d("room for the most commands", &|l| l.push(i(&[Draw], 16, 257, some())));
    d("room for the most commands", &|l| l.push(i(&[Draw], 0xFFFF_FFFC, u32::MAX, some())));
    let odd = Command::Indirect { layout: Arc::new([Draw]), args: some(), stride: 16, most: 1, counter: Some(r.cut(2, 4)) };
    d("a counter is a word", &|l| l.push(odd.clone()));
    // After an indirect command its root words are gone.
    d("an address outside the device's memory", &|l| l.push(i(&[Root { compute: false, first: 0, count: 2 }, Draw], 24, 1, some())));
}

fn copies(r: &Rig, b: &mut Broken) {
    let c = &mut |why, command| b.by(why, r.one(command));
    c("a fill of whole words", Command::FillBuffer { to: r.cut(0, 6), value: 0 });
    c("a copy between buffers of two sizes", Command::CopyBuffer { from: r.cut(0, 4), to: r.cut(8, 8) });
    c("a copy onto itself", Command::CopyBuffer { from: r.cut(0, 8), to: r.cut(7, 8) });

    let copy = |from: Part, area, to: Part, at| Command::CopyTexture { from, area, to, at };
    let (color, blocks) = (|mip| part(&r.color, mip, 0), |mip| part(&r.blocks, mip, 0));
    let all = area(0, 0, 64, 64);
    c("a copy between formats of two families", copy(color(0), area(0, 0, 4, 4), blocks(0), [0; 3]));
    c("a copy between textures of different samples", copy(part(&r.samples, 0, 0), all, color(0), [0; 3]));
    c("a copy onto itself", copy(color(0), area(0, 0, 4, 4), color(0), [8, 8, 0]));
    c("an area outside the picture", copy(color(0), area(4, 0, 4, 4), color(1), [0; 3]));
    c("an area outside the picture", copy(color(0), area(0, 0, 4, 4), color(1), [29, 0, 0]));
    c("an area outside the picture", copy(color(0), area(0, 0, 4, 4), color(1), [u32::MAX, 0, 0]));
    c("an area of parts of blocks", copy(blocks(0), area(0, 0, 6, 4), blocks(1), [0; 3]));
    c("an area of parts of blocks", copy(blocks(3), area(0, 0, 2, 2), blocks(0), [2, 0, 0]));
    let other = r.device.texture(&r.samples.desc).unwrap();
    c("depth and samples are copied whole", copy(part(&r.samples, 0, 0), area(0, 0, 8, 8), part(&other, 0, 0), [0; 3]));

    let up = |from, row, slice, to, area| Command::Upload { from, row, slice, to, area };
    c("samples are resolved, not copied to a buffer", up(r.cut(0, 16384), 256, 0, part(&r.samples, 0, 0), all));
    c("rows of whole texels", up(r.cut(2, 16384), 256, 0, color(0), all));
    c("rows of whole texels", up(r.cut(0, 16384), 258, 0, color(0), all));
    c("a row shorter than its texels", up(r.cut(0, 16384), 252, 0, color(0), all));
    c("a buffer too small for the area", up(r.cut(0, 16380), 256, 0, color(0), all));
    let deep = Area { z1: 2, ..area(0, 0, 32, 32) };
    c("a slice shorter than its rows", up(r.cut(0, 16384), 128, 4092, part(&r.volume, 0, 0), deep));
    c("a buffer too small for the area", up(r.cut(0, 16384), 128, 0xFFFF_FFFC, part(&r.volume, 0, 0), deep));
    c("an area outside the picture", Command::Download { from: color(1), area: all, to: r.cut(0, 16384), row: 256, slice: 0 });

    let resolve = |from: Part, to: Part, format| Command::Resolve { from, to, format };
    let samples = || part(&r.samples, 0, 0);
    c("a resolve goes from samples to none", resolve(color(0), color(1), Format::Rgba8Unorm));
    c("a resolve between two sizes", resolve(samples(), color(1), Format::Rgba8Unorm));
    c("a resolve in a format of another family", resolve(samples(), color(0), Format::Rg16Float));
    c("whole numbers do not resolve", resolve(samples(), color(0), Format::Rgba8Uint));
    let deep = |samples| part(&r.device.texture(&TextureDesc { samples, ..flat(Format::D32Float, 64, 64, DEPTH) }).unwrap(), 0, 0);
    c("depth does not resolve", resolve(deep(4), deep(1), Format::R32Float));
    let plain = |samples| part(&r.device.texture(&TextureDesc { samples, ..flat(Format::R32Float, 64, 64, TARGET) }).unwrap(), 0, 0);
    c("depth does not resolve", resolve(plain(4), deep(1), Format::R32Float));
    // Areas of them, one of several samples or all in one.
    let some = |from: Part, area, to: Part, at, format, how| Command::ResolveArea { from, area, to, at, format, how };
    use ResolveHow::{Average, First, Max, Min};
    let (small, unorm) = (area(8, 8, 16, 24), Format::Rgba8Unorm);
    c("a resolve goes from samples to none", some(color(0), small, color(1), [0; 2], unorm, Average));
    c("a resolve of a flat picture", some(samples(), Area { z1: 2, ..small }, color(0), [0; 2], unorm, Average));
    c("a resolve of a flat picture", some(samples(), small, part(&r.volume, 0, 0), [0; 2], unorm, Average));
    c("an area outside the picture", some(samples(), area(60, 0, 65, 1), color(0), [0; 2], unorm, Average));
    c("an area outside the picture", some(samples(), small, color(0), [57, 0], unorm, Average));
    c("an area outside the picture", some(samples(), small, color(1), [0, 17], unorm, Average));
    c("an area outside the picture", some(samples(), small, color(0), [0, u32::MAX], unorm, Average));
    c("a resolve in a format of another family", some(samples(), small, color(0), [0; 2], Format::Rg16Float, Average));
    c("whole numbers have no middle", some(samples(), small, color(0), [0; 2], Format::Rgba8Uint, Average));
    let both = |samples| r.device.texture(&TextureDesc { samples, ..flat(Format::D24UnormS8, 64, 64, DEPTH) }).unwrap();
    let (many, one) = (both(4), both(1));
    let stencil = |t| Part { plane: 1, ..part(t, 0, 0) };
    c("a resolve between two planes", some(stencil(&many), small, part(&one, 0, 0), [0; 2], Format::D24UnormS8, Min));
    c("depth resolves in its own format", some(part(&many, 0, 0), small, part(&one, 0, 0), [0; 2], Format::R24UnormX8, Min));
    c("whole numbers have no middle", some(stencil(&many), small, stencil(&one), [0; 2], Format::D24UnormS8, Average));
    for good in [
        some(samples(), small, color(1), [24, 16], unorm, Average),
        some(samples(), small, color(0), [56, 48], Format::Rgba8Uint, Max),
        some(part(&many, 0, 0), small, part(&one, 0, 0), [0; 2], Format::D24UnormS8, Average),
        some(stencil(&many), small, stencil(&one), [0; 2], Format::D24UnormS8, First),
    ] {
        fine(r.one(good));
    }
    c("depth and samples are copied whole", copy(plain(1), area(0, 0, 8, 8), deep(1), [0; 3]));
    c("depth and samples are copied whole", copy(deep(1), area(0, 0, 8, 8), plain(1), [0; 3]));
    fine(r.one(copy(plain(1), all, deep(1), [0; 3])));
}

/// Accesses that need a barrier, without and with it.
pub fn barriers(make: Make) {
    const UNSEEN: Error = Error::Invalid("reads what was written without a barrier between");
    const OVER: Error = Error::Invalid("writes what was written in another way without a barrier between");
    const EARLY: Error = Error::Invalid("writes what was read without a barrier between");
    const WRONG: Error = Error::Invalid("a barrier's `before` is not how the resource was used");
    let r = &Rig::new(make);
    let run = |commands: &[Command]| r.list(QUEUE_GRAPHICS, |l| commands.iter().for_each(|c| l.push(c.clone()))).err();
    let fill = |offset, size| Command::FillBuffer { to: r.cut(offset, size), value: 1 };
    let copy = |from, to| Command::CopyBuffer { from: r.cut(from, 256), to: r.cut(to, 256) };
    let on = |offset, size, before, after| barrier(Some(r.cut(offset, size)), None, before, after);
    use Use::*;

    assert_eq!(run(&[fill(0, 256), copy(0, 512)]), Some(UNSEEN));
    assert_eq!(run(&[fill(0, 256), on(0, 256, CopyTo, CopyFrom), copy(0, 512)]), None);
    // Other bytes of the same buffer are not concerned, a part of them is.
    assert_eq!(run(&[fill(256, 256), copy(0, 512)]), None);
    assert_eq!(run(&[fill(252, 256), copy(0, 512)]), Some(UNSEEN));
    assert_eq!(run(&[fill(0, 256), on(0, 128, CopyTo, CopyFrom), copy(0, 512)]), Some(UNSEEN));
    assert_eq!(run(&[copy(0, 512), fill(0, 4)]), Some(EARLY));
    assert_eq!(run(&[copy(0, 512), on(0, 256, CopyFrom, CopyTo), fill(0, 4)]), None);
    // Two reads need none, nor do two writes of the same kind.
    assert_eq!(run(&[copy(0, 512), copy(0, 1024), fill(512, 256)]), None);
    // A barrier must say what happened.
    assert_eq!(run(&[fill(0, 256), on(0, 256, Storage, CopyFrom)]), Some(WRONG));
    // What the list did not name, a shader may have written through a heap.
    assert_eq!(run(&[fill(0, 256), on(0, 512, Storage, CopyFrom)]), None);
    assert_eq!(run(&[fill(0, 256), on(0, 512, Storage, CopyFrom), copy(0, 512)]), Some(UNSEEN));
    assert_eq!(run(&[fill(0, 256), on(0, 512, Storage, Sampled), copy(256, 512)]), Some(UNSEEN));
    // A read that did not happen is no mistake: Direct3D 12's states are
    // several at once. It carries nothing, though.
    assert_eq!(run(&[fill(0, 256), on(0, 256, Vertex, CopyFrom)]), None);
    assert_eq!(run(&[fill(0, 256), on(0, 256, Vertex, CopyFrom), copy(0, 512)]), Some(UNSEEN));
    assert_eq!(run(&[copy(0, 512), on(0, 256, Vertex, CopyTo), fill(0, 4)]), Some(EARLY));
    for (one, two) in [(Vertex, CopyFrom), (CopyFrom, Vertex)] {
        assert_eq!(run(&[copy(0, 512), on(0, 256, one, CopyTo), on(0, 256, two, CopyTo), fill(0, 4)]), None);
    }
    assert_eq!(run(&[on(0, 256, Vertex, CopyFrom), copy(0, 512)]), None);
    // Seen by one use is not seen by all; one after another is.
    assert_eq!(run(&[fill(0, 256), on(0, 256, CopyTo, Vertex), copy(0, 512)]), Some(UNSEEN));
    assert_eq!(run(&[fill(0, 256), on(0, 256, CopyTo, Vertex), on(0, 256, Vertex, CopyFrom), copy(0, 512)]), None);
    // What shaders do is taken as done.
    assert_eq!(run(&[on(0, 256, Common, Storage), copy(0, 512)]), Some(UNSEEN));
    assert_eq!(run(&[on(0, 256, Common, Sampled), fill(0, 256)]), Some(EARLY));
    assert_eq!(run(&[on(0, 256, Common, Storage), on(0, 256, Storage, Storage), on(0, 256, Storage, CopyFrom), copy(0, 512)]), None);
    // One for everything, and one that ends all.
    assert_eq!(run(&[fill(0, 256), barrier(None, None, CopyTo, CopyFrom), copy(0, 512)]), None);
    assert_eq!(run(&[fill(0, 256), on(0, 256, CopyTo, Common), copy(0, 512), on(0, 256, CopyFrom, Common), fill(0, 4)]), None);

    // Textures, by their parts.
    let mip = |from, to| Command::CopyTexture { from: part(&r.color, from, 0), area: area(0, 0, 1, 1), to: part(&r.color, to, 0), at: [0; 3] };
    let whole = |before, after| barrier(None, Some(r.color.clone()), before, after);
    let clear = |m| Command::ClearColor { target: attachment(&r.color, m, 0), color: [0.0; 4], areas: Vec::new() };
    assert_eq!(run(&[mip(0, 1), mip(1, 2)]), Some(UNSEEN));
    assert_eq!(run(&[mip(0, 1), whole(CopyTo, CopyFrom), mip(1, 2)]), None);
    assert_eq!(run(&[mip(0, 1), clear(1)]), Some(OVER));
    assert_eq!(run(&[mip(0, 1), clear(0)]), Some(EARLY));
    assert_eq!(run(&[mip(0, 1), clear(2)]), None);
    assert_eq!(run(&[clear(0), whole(CopyTo, Sampled)]), Some(WRONG));
    assert_eq!(run(&[mip(0, 1), whole(CopyTo, Sampled), whole(Storage, Sampled)]), None);
    assert_eq!(run(&[mip(0, 1), whole(Storage, Sampled), mip(3, 4)]), Some(UNSEEN));

    // What draws read and write.
    let drawn = |before: &[Command], after: &[Command]| {
        let list = r.list(QUEUE_GRAPHICS, |l| {
            before.iter().for_each(|c| l.push(c.clone()));
            r.set(l);
            l.push(DRAW);
            after.iter().for_each(|c| l.push(c.clone()));
        });
        list.err()
    };
    assert_eq!(drawn(&[fill(0, 256)], &[]), Some(UNSEEN));
    assert_eq!(drawn(&[fill(0, 512), on(0, 512, CopyTo, Vertex)], &[fill(0, 4)]), Some(EARLY));
    assert_eq!(drawn(&[fill(1024, 4)], &[]), Some(UNSEEN)); // the address in the root
    assert_eq!(drawn(&[fill(1024, 4), on(1024, 4, CopyTo, Constant)], &[]), None);
    let reads_and = |after: &[Command]| drawn(&[], after);
    assert_eq!(reads_and(&[fill(1024, 4)]), Some(EARLY));
    assert_eq!(reads_and(&[fill(1028, 4)]), None);
    for as_it_was in [Constant, Sampled, Storage] {
        assert_eq!(reads_and(&[on(1024, 4, as_it_was, CopyTo), fill(1024, 4)]), None);
    }
    assert_eq!(reads_and(&[on(1024, 4, Vertex, CopyTo), fill(1024, 4)]), Some(EARLY));
    assert_eq!(drawn(&[fill(512, 4)], &[]), None); // indices, not used
    assert_eq!(drawn(&[fill(512, 4)], &[DRAW_INDEXED]), Some(UNSEEN));
    assert_eq!(drawn(&[], &[mip(0, 1)]), Some(UNSEEN));
    assert_eq!(drawn(&[], &[whole(Target, CopyFrom), mip(0, 1)]), None);
    assert_eq!(drawn(&[], &[whole(Target, Sampled), DRAW]), Some(EARLY));
    assert_eq!(drawn(&[], &[whole(Target, Sampled), whole(Sampled, Target), DRAW]), None);
}

/// Depth that is written, only tested, and larger than the colour.
pub fn depth(make: Make) {
    const EARLY: Error = Error::Invalid("writes what was read without a barrier between");
    let r = &Rig::new(make);
    let pipeline = |write| {
        r.graphics(|d| {
            d.depth = Depth { test: Some(Compare::Less), write, ..NO_DEPTH };
            d.depth_format = Format::D24UnormS8;
        })
    };
    let [tests, writes] = [false, true].map(|write| Command::Pipeline(pipeline(write).unwrap()));
    let clear = Command::ClearDepth { target: attachment(&r.depth, 0, 0), depth: Some(1.0), stencil: Some(0), areas: Vec::new() };
    let on = |before, after| barrier(None, Some(r.depth.clone()), before, after);
    let run = |commands: &[&Command]| {
        let list = r.list(QUEUE_GRAPHICS, |l| {
            r.set(l);
            l.targets(&[&r.color], Some(&r.depth));
            commands.iter().for_each(|&c| l.push(c.clone()));
        });
        list.err()
    };
    use Use::{DepthRead, DepthWrite, Sampled};
    // What is only tested may be so while it is written.
    assert_eq!(run(&[&clear, &writes, &DRAW, &tests, &DRAW, &writes, &DRAW]), None);
    assert_eq!(run(&[&tests, &DRAW, &writes, &DRAW]), None);
    assert_eq!(run(&[&clear, &on(DepthWrite, DepthRead), &tests, &DRAW]), None);
    assert_eq!(run(&[&clear, &on(DepthWrite, DepthRead), &tests, &DRAW, &writes, &DRAW]), Some(EARLY));
    assert_eq!(run(&[&clear, &on(DepthWrite, DepthRead), &on(DepthRead, DepthWrite), &writes, &DRAW]), None);
    // The use that wrote still sees it, but may not write again.
    assert_eq!(run(&[&clear, &on(DepthWrite, Sampled), &tests, &DRAW]), None);
    assert_eq!(run(&[&clear, &on(DepthWrite, Sampled), &writes, &DRAW]), Some(EARLY));
    // Other uses are as after any read.
    let over = Command::CopyTexture { from: part(&fine(r.device.texture(&r.depth.desc)), 0, 0), area: area(0, 0, 64, 64), to: part(&r.depth, 0, 0), at: [0; 3] };
    assert_eq!(run(&[&tests, &DRAW, &over]), Some(EARLY));
    for as_it_was in [DepthRead, DepthWrite] {
        assert_eq!(run(&[&tests, &DRAW, &on(as_it_was, Use::CopyTo), &over]), None);
    }
    // Depth larger than the colour, whose size counts.
    let small = Attachment { part: part(&r.color, 1, 0), ..attachment(&r.color, 0, 0) };
    let targets = Command::Targets { color: vec![Some(small)], depth: Some(attachment(&r.depth, 0, 0)) };
    assert_eq!(run(&[&targets, &writes, &DRAW]), None);
}

/// Elements of twelve bytes, blocks in volumes and in the smallest mips.
pub fn sizes(make: Make) {
    let r = &Rig::new(make);
    // Direct3D 12's rows are multiples of 256 bytes, and its buffers begin
    // anywhere in a heap.
    let three = r.device.texture(&flat(Format::Rgb32Float, 10, 4, SAMPLED)).unwrap();
    let (from, all) = (r.cut(256, 4096), area(0, 0, 10, 4));
    fine(r.list(QUEUE_COPY, |l| {
        l.push(Command::Upload { from: from.clone(), row: 256, slice: 1024, to: part(&three, 0, 0), area: all });
        l.push(barrier(None, Some(three.clone()), Use::CopyTo, Use::CopyFrom));
        l.push(Command::Download { from: part(&three, 0, 0), area: all, to: r.cut(8192, 4096), row: 256, slice: 1024 });
    }));
    let odd = Command::Upload { from, row: 258, slice: 1032, to: part(&three, 0, 0), area: all };
    assert_eq!(r.one(odd).err(), Some(Error::Invalid("rows of whole texels")));
    let view = |offset, size| ViewDesc::Buffer { buffer: r.cut(offset, size), stride: 0, format: Format::Rgb32Float, write: false, counter: None };
    fine(r.views.set(2, &view(4096, 120)));
    for wrong in [view(4098, 120), view(4096, 128)] {
        assert_eq!(r.views.set(2, &wrong), Err(Error::Invalid("a view of whole elements")));
    }

    let deep = TextureDesc { dimension: Dimension::D3, depth: 4, mips: 3, ..flat(Format::Bc1Unorm, 16, 16, SAMPLED) };
    let deep = fine(r.device.texture(&deep));
    fine(r.views.set(2, &texture_view(&deep, Format::Bc1Unorm)));
    fine(r.one(Command::Upload { from: r.cut(0, 1024), row: 64, slice: 256, to: part(&deep, 0, 0), area: Area { z1: 4, ..area(0, 0, 16, 16) } }));

    // The whole block of a mip smaller than one, to and from a larger mip.
    let mip = |mip| part(&r.blocks, mip, 0);
    for (from, side, to, at) in [(3, 2, 0, 0), (4, 1, 0, 12), (0, 4, 3, 0), (0, 4, 4, 0)] {
        fine(r.one(Command::CopyTexture { from: mip(from), area: area(0, 0, side, side), to: mip(to), at: [at, at, 0] }));
    }
}

/// A shader that writes through an address in the root.
pub fn root_writes(make: Make) {
    let r = &Rig::new(make);
    let store = r.device.compute(&ComputeDesc { shader: shaders::store() }).unwrap();
    let run = |address, before: &[Command], after: &[Command]| {
        let list = r.list(QUEUE_COMPUTE, |l| {
            before.iter().for_each(|c| l.push(c.clone()));
            l.push(Command::Pipeline(store.clone()));
            l.root_address(true, 0, address);
            l.push(Command::Dispatch { groups: [1; 3] });
            after.iter().for_each(|c| l.push(c.clone()));
        });
        list.err()
    };
    let at = r.bytes.memory.address;
    assert_eq!(run(at, &[], &[]), None);
    // Neither into memory that is only read, nor into the layer's heaps.
    const READ_ONLY: Option<Error> = Some(Error::Invalid("a write into memory that is only read"));
    let (other, _) = watched(make);
    let source = other.buffer(4096).unwrap();
    let seen = r.device.import(source.memory.handle, 4096, false).unwrap();
    for address in [seen.address, r.views.address(), r.samplers.address()] {
        assert_eq!(run(address, &[], &[]), READ_ONLY);
    }
    // It is a write like any other.
    let copy = [Command::CopyBuffer { from: r.cut(0, 256), to: r.cut(512, 256) }];
    let on = |before, after| barrier(Some(r.cut(0, 256)), None, before, after);
    assert_eq!(run(at, &[], &copy), Some(Error::Invalid("reads what was written without a barrier between")));
    assert_eq!(run(at, &[], &[on(Use::Storage, Use::CopyFrom), copy[0].clone()]), None);
    assert_eq!(run(at, &copy, &[]), Some(Error::Invalid("writes what was read without a barrier between")));
    assert_eq!(run(at, &[copy[0].clone(), on(Use::CopyFrom, Use::Storage)], &[]), None);
}

/// Which queue runs what.
pub fn queues(make: Make) {
    const NOT: Option<Error> = Some(Error::Invalid("a command its queue does not run"));
    let r = &Rig::new(make);
    let one = |queue, command: &Command| r.list(queue, |l| l.push(command.clone())).err();
    let clear = Command::ClearColor { target: attachment(&r.color, 0, 0), color: [0.0; 4], areas: Vec::new() };
    let fill = Command::FillBuffer { to: r.cut(0, 4), value: 0 };
    let resolve = Command::Resolve { from: part(&r.samples, 0, 0), to: part(&r.color, 0, 0), format: Format::Rgba8Unorm };
    let begin = Command::QueryBegin { kind: QueryKind::Samples, to: r.cut(0, 8) };
    for c in [&clear, &resolve, &begin, &DRAW, &Command::StencilRef(0), &Command::Pipeline(r.draw.clone())] {
        assert_eq!((one(QUEUE_COMPUTE, c), one(QUEUE_COPY, c)), (NOT, NOT));
    }
    for c in [&Command::Dispatch { groups: [1; 3] }, &Command::Pipeline(r.dispatch.clone())] {
        assert_eq!(one(QUEUE_COPY, c), NOT);
        assert_ne!(one(QUEUE_COMPUTE, c), NOT);
    }
    for queue in [QUEUE_GRAPHICS, QUEUE_COMPUTE, QUEUE_COPY] {
        assert_eq!(one(queue, &fill), None);
        assert_eq!(one(queue, &Command::QueryEnd { kind: QueryKind::Time, to: r.cut(0, 8) }), None);
        for from in [None, Some(r.cut(0, 8))] {
            assert_eq!(one(queue, &Command::Predicate { from, equal_zero: true }), None);
        }
    }
    // A list runs on its own kind of queue, of its own device.
    let list = r.list(QUEUE_COPY, |l| l.push(fill.clone())).unwrap();
    let refused = |queue: crate::Queue| queue.submit(&[&list], &[], &[]).err();
    assert_eq!(refused(r.device.queue(QUEUE_COPY).unwrap()), None);
    assert_eq!(refused(r.device.queue(QUEUE_GRAPHICS).unwrap()), Some(Error::Invalid("a list for another kind of queue")));
    assert_eq!(refused(watched(make).0.queue(QUEUE_COPY).unwrap()), Some(Error::Invalid("a list of another device")));
}

/// Commands at random, most of them wrong: an error or a list, no panic.
pub fn random(make: Make) {
    let r = &Rig::new(make);
    let mut n = Random(0x9E37_79B9_7F4A_7C15);
    let (mut good, mut bad) = (0, 0);
    for _ in 0..3000 {
        let queue = n.below(8).saturating_sub(5) as u32;
        let commands = 1 + n.below(12);
        let result: Result<Finished, Error> = r.list(queue, |l| {
            if n.below(2) == 0 && queue == QUEUE_GRAPHICS {
                r.set(l);
            }
            (0..commands).for_each(|_| l.push(command(r, &mut n)));
        });
        if result.is_ok() { good += 1 } else { bad += 1 }
    }
    assert!(good > 100 && bad > 1000, "{good} good, {bad} bad");
    let mut nothing = r.device.list(QUEUE_GRAPHICS, Hold::Nothing);
    nothing.push(DRAW);
    assert!(nothing.finish().is_err());
    r.watch.assert_well();
}

/// Descriptions at random, with sizes and offsets at every edge: no sum
/// wraps, and what is accepted lies inside its memory.
pub fn random_descriptions(make: Make) {
    const FORMATS: [Format; 9] =
        [Format::Rgba8Unorm, Format::Rgba32Float, Format::Rgb32Float, Format::R8Unorm, Format::Bc1Unorm, Format::Bc7Unorm, Format::D24UnormS8, Format::D32Float, Format::R32Uint];
    const DIMENSIONS: [Dimension; 4] = [Dimension::D1, Dimension::D2, Dimension::D3, Dimension::Cube];
    let r = &Rig::new(make);
    let d = &r.device;
    let mut n = Random(0x1234_5678_9ABC_DEF1);
    let wide = |n: &mut Random| match n.below(6) {
        0 => u64::MAX - n.below(70000) as u64,
        1 => 1 << (31 + n.below(33)),
        2 => 65536 - n.below(20) as u64 * 4,
        _ => n.below(1024) as u64 * 64,
    };
    let size = |n: &mut Random| if n.below(8) == 0 { number(n) } else { 1 << n.below(15) };
    let textures = [&r.color, &r.picture, &r.depth, &r.samples, &r.volume, &r.blocks];
    let memory = d.memory(1 << 20).unwrap();
    let (mut placed, mut seen) = (0, 0);
    for _ in 0..20_000 {
        let few = |n: &mut Random| if n.below(4) == 0 { number(n) } else { 1 };
        let desc = TextureDesc {
            dimension: *n.one(&DIMENSIONS),
            format: *n.one(&FORMATS),
            width: size(&mut n),
            height: size(&mut n),
            depth: few(&mut n),
            layers: few(&mut n),
            mips: few(&mut n),
            samples: few(&mut n),
            usage: 1 << n.below(5),
        };
        // (Only the layout: a large texture would take the machine's memory.)
        let offset = wide(&mut n);
        if let Ok(t) = d.place(&desc, &memory, offset) {
            assert!(u128::from(t.offset) + u128::from(t.layout.size) <= u128::from(memory.size), "{desc:?} at {offset:#x}");
            placed += 1;
        }
        let buffer = Buffer { offset: wide(&mut n), size: wide(&mut n), ..r.bytes.clone() };
        let counter = (n.below(4) == 0).then(|| Buffer { offset: wide(&mut n), size: wide(&mut n), ..r.bytes.clone() });
        let view = if n.below(2) == 0 {
            ViewDesc::Buffer { buffer: buffer.clone(), stride: number(&mut n) & !3, format: *n.one(&[Format::Unknown, Format::Rgb32Float, Format::R32Uint]), write: n.below(2) == 0, counter }
        } else {
            let texture = (*n.one(&textures)).clone();
            let (format, dimension) = (texture.desc.format, texture.desc.dimension);
            ViewDesc::Texture { texture, format, dimension, mip: few(&mut n).wrapping_sub(1), mips: few(&mut n), layer: few(&mut n).wrapping_sub(1), layers: few(&mut n), plane: 0, swizzle: [0, 1, 2, 3], write: false }
        };
        if r.views.set(number(&mut n) % 9, &view).is_ok() {
            seen += 1;
            if let ViewDesc::Buffer { buffer: b, .. } = &view {
                assert!(u128::from(b.offset) + u128::from(b.size) <= u128::from(b.memory.size), "a view at {:#x}", b.offset);
            }
        }
        r.views.copy(number(&mut n), &r.views, number(&mut n), number(&mut n));
        r.samplers.copy(number(&mut n), &r.samplers, number(&mut n), number(&mut n));
        _ = d.layout(&desc);
        // Sizes that no machine has.
        assert!(d.memory(u64::MAX - n.below(5000) as u64).is_err());
        assert!(d.import(r.bytes.memory.handle, wide(&mut n).saturating_add(65537), true).is_err());
    }
    assert!(placed > 100 && seen > 500, "{placed} placed, {seen} seen");
    r.watch.assert_well();
}

/// A number: mostly a small one, sometimes one at an edge.
fn number(n: &mut Random) -> u32 {
    match n.below(12) {
        0 => u32::MAX,
        1 => 0x8000_0000,
        2 => n.next() as u32,
        3 => 65536,
        4..7 => 0,
        _ => n.below(40) as u32,
    }
}

/// Any command, now and then a good one.
pub fn command(r: &Rig, n: &mut Random) -> Command {
    const USES: [Use; 13] =
        [Use::Common, Use::Target, Use::DepthWrite, Use::DepthRead, Use::Sampled, Use::Storage, Use::CopyFrom, Use::CopyTo, Use::Vertex, Use::Index, Use::Constant, Use::Indirect, Use::Screen];
    let textures = [&r.color, &r.picture, &r.depth, &r.samples, &r.volume, &r.blocks];
    let buffer = |n: &mut Random| match n.below(8) {
        0 => r.cut(n.next() << 8, n.next() << 8),
        _ => r.cut(n.below(1024) as u64 * 64, 1 << n.below(15)),
    };
    let part = |n: &mut Random| Part { texture: (*n.one(&textures)).clone(), mip: number(n) & 0x8000_0003, layer: number(n) & 0x8000_0001, plane: n.below(16).saturating_sub(13) as u8 };
    let attachment = |n: &mut Random| {
        let part = part(n);
        Attachment { format: if n.below(8) == 0 { Format::R16Uint } else { part.texture.desc.format }, part, layers: 1 + number(n) / 2 % 3 }
    };
    let area = |n: &mut Random| {
        if n.below(4) == 0 {
            return Area { x0: number(n), y0: number(n), z0: number(n), x1: number(n), y1: number(n), z1: number(n) };
        }
        area(0, 0, 4 << n.below(5), 4 << n.below(5))
    };
    let at = |n: &mut Random| if n.below(6) == 0 { n.next() << 8 | n.next() } else { r.bytes.memory.address + n.below(1024) as u64 * 64 };
    match n.below(30) {
        0 => Command::Pipeline(if n.below(3) == 0 { r.dispatch.clone() } else { r.draw.clone() }),
        1 => Command::Heaps { views: r.views.address(), samplers: r.samplers.address() },
        2 => Command::Root { compute: n.below(2) == 0, first: number(n) as u8, count: 1 + n.below(17) as u8, words: [number(n); 16] },
        3 => Command::Vertices { slot: number(n), address: at(n), size: number(n), stride: number(n) },
        4 => Command::Indices { address: at(n), size: number(n), wide: n.below(2) == 0 },
        5 => Command::Viewports(vec![Viewport { x: f32::from_bits(number(n)), y: 0.0, width: number(n) as f32, height: 1.0, near: 0.0, far: 1.0 }; n.below(18)]),
        6 => Command::Scissors(vec![[0, 0, number(n) as i32, 9]; n.below(18)]),
        7 => Command::Targets { color: (0..n.below(4)).map(|_| Some(attachment(n))).collect(), depth: None },
        8 => Command::ClearColor { target: attachment(n), color: [0.0; 4], areas: vec![[0, 0, number(n) as i32, 1]; n.below(2)] },
        9 => Command::ClearDepth { target: attachment(n), depth: Some(0.0), stencil: Some(0), areas: Vec::new() },
        10 => Command::Draw { vertices: number(n), instances: number(n), first: number(n), first_instance: number(n) },
        11 => Command::DrawIndexed { indices: number(n), instances: number(n), first: number(n), base: number(n) as i32, first_instance: number(n) },
        12 => Command::Dispatch { groups: [number(n); 3] },
        13 => {
            let all = [IndirectArg::Draw, IndirectArg::DrawIndexed, IndirectArg::Dispatch, IndirectArg::Root { compute: false, first: number(n) as u8, count: number(n) as u8 }, IndirectArg::Vertices { slot: number(n) as u8 }, IndirectArg::Indices];
            let layout = (0..1 + n.below(3)).map(|_| *n.one(&all)).collect::<Vec<_>>().into();
            Command::Indirect { layout, args: buffer(n), stride: number(n), most: number(n), counter: (n.below(2) == 0).then(|| buffer(n)) }
        }
        14 => Command::FillBuffer { to: buffer(n), value: 0 },
        15 => Command::CopyBuffer { from: buffer(n), to: buffer(n) },
        16 => Command::CopyTexture { from: part(n), area: area(n), to: part(n), at: [number(n), number(n), number(n)] },
        17 => Command::Upload { from: buffer(n), row: number(n) % 256 * 16, slice: number(n), to: part(n), area: area(n) },
        18 => Command::Download { from: part(n), area: area(n), to: buffer(n), row: 256, slice: number(n) },
        19 => Command::Resolve { from: part(n), to: part(n), format: Format::Rgba8Unorm },
        20..23 => {
            let (buffer, texture) = ((n.below(2) == 0).then(|| buffer(n)), (n.below(2) == 0).then(|| (*n.one(&textures)).clone()));
            Command::Barrier { buffer, texture, before: *n.one(&USES), after: *n.one(&USES) }
        }
        23 => Command::QueryBegin { kind: QueryKind::Samples, to: buffer(n) },
        24 => Command::QueryEnd { kind: *n.one(&[QueryKind::Time, QueryKind::Samples]), to: buffer(n) },
        25 => Command::Predicate { from: Some(buffer(n)), equal_zero: true },
        26 => Command::Topology(*n.one(&[Topology::Points, Topology::Lines, Topology::Triangles, Topology::TriangleStrip, Topology::TrianglesAdjacent, Topology::Patches(3)])),
        27 => {
            let view = match n.below(3) {
                0 => ViewDesc::Buffer { buffer: buffer(n), stride: number(n) & !3, format: *n.one(&[Format::Unknown, Format::R32Uint, Format::Rgba8Unorm]), write: n.below(8) != 0, counter: None },
                1 => ViewDesc::Null(Dimension::D2),
                _ => {
                    let Part { texture, mip, layer, plane } = part(n);
                    let (format, dimension) = (texture.desc.format, texture.desc.dimension);
                    ViewDesc::Texture { texture, format, dimension, mip, mips: 1, layer, layers: 1 + number(n) / 2 % 3, plane, swizzle: [0, 1, 2, 3], write: n.below(8) != 0 }
                }
            };
            let value = if n.below(2) == 0 { ClearValue::Float([0.5; 4]) } else { ClearValue::Bits([number(n); 4]) };
            Command::ClearStorage { view, value, areas: (0..n.below(3)).map(|_| [number(n) as i32, number(n) as i32, 1 + n.below(64) as i32, 1 + n.below(64) as i32]).collect() }
        }
        28 => {
            let (from, to) = if n.below(2) == 0 { (super::rig::part(&r.samples, 0, 0), super::rig::part(&r.color, 0, 0)) } else { (part(n), part(n)) };
            let how = *n.one(&[ResolveHow::Average, ResolveHow::Min, ResolveHow::Max, ResolveHow::First]);
            Command::ResolveArea { from, area: area(n), to, at: [number(n), number(n)], format: Format::Rgba8Unorm, how }
        }
        _ => Command::StencilRef(0),
    }
}
