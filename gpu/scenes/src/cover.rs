//! Which scene covers which state, for `warp/STATES.md`: every state the
//! layer has ([`all`]), what a scene really used ([`used`]), and where the
//! reference has a state from ([`reference`]).

use crate::kit::{block, texel};
use crate::record::{Made, Recording, made, record};
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::{Debug, Write};
use opos_gputypes::shader::*;
use opos_gputypes::*;

/// `kind: name` of every state that some scene must use.
pub fn all() -> Vec<String> {
    let mut out = Vec::new();
    let mut add = |kind: &str, names: &str| out.extend(names.split_whitespace().map(|n| format!("{kind}: {n}")));

    add("topology", "Points Lines LineStrip Triangles TriangleStrip TriangleFan");
    add("indices", "narrow wide narrow-cut wide-cut base first");
    add("elements", "of-vertices of-each-instance of-some-instances");
    let plain = "Rgba32Float Rgb32Float Rgba16Float Rgba16Unorm Rgba16Snorm Rg32Float Rgb10a2Unorm R11g11b10Float Rgba8Unorm Rgba8Snorm Rg16Float Rg16Unorm Rg16Snorm R32Float Rg8Unorm Rg8Snorm R16Float R16Unorm R16Snorm R8Unorm R8Snorm Bgra8Unorm Bgrx8Unorm";
    let whole = "Rgba32Uint Rgb32Uint Rgba16Uint Rg32Uint Rgb10a2Uint Rgba8Uint Rg16Uint R32Uint Rg8Uint R16Uint R8Uint Rgba32Sint Rgb32Sint Rgba16Sint Rg32Sint Rgba8Sint Rg16Sint R32Sint Rg8Sint R16Sint R8Sint";
    let linear = "A8Unorm B5g6r5Unorm B5g5r5a1Unorm Bgra4Unorm";
    let srgb = "Rgba8Srgb Bgra8Srgb Bgrx8Srgb";
    let blocks = "Bc1Unorm Bc1Srgb Bc2Unorm Bc2Srgb Bc3Unorm Bc3Srgb Bc4Unorm Bc4Snorm Bc5Unorm Bc5Snorm Bc6hUf16 Bc6hSf16 Bc7Unorm Bc7Srgb";
    let twins = "R32FloatX8 X32G8Uint R24UnormX8 X24G8Uint";
    let without = |names: &str| names.split_whitespace().filter(|n| !n.starts_with("Rgb32")).collect::<Vec<_>>().join(" ");
    add("vertex format", plain);
    add("vertex format", whole);
    for names in [plain, whole, linear, srgb, "Rgb9e5", blocks, twins] {
        add("sampled format", names);
    }
    for names in [&without(plain), &without(whole), linear, srgb] {
        add("target format", names);
    }
    for names in [&without(plain), &without(whole), linear] {
        add("storage format", names);
    }
    add("depth format", "D16Unorm D24UnormS8 D32Float D32FloatS8");
    add("buffer format", plain);
    add("buffer format", whole);

    add("raster", "wire cull-None cull-Front cull-Back front-ccw bias bias-clamp bias-slope clip-depth no-clip-depth");
    add("viewports", "many fractions from-far-to-near depth-range");
    add("scissors", "many");
    let compares = "Never Less Equal LessEqual Greater NotEqual GreaterEqual Always";
    add("depth test", compares);
    add("depth", "write read-only");
    add("stencil test", compares);
    add("stencil", "read-mask write-mask faces-differ");
    for when in ["stencil fails", "stencil: depth fails", "stencil passes"] {
        add(when, "Keep Zero Replace IncClamp DecClamp Invert IncWrap DecWrap");
    }

    let alphas = "Zero One SrcAlpha InvSrcAlpha DstAlpha InvDstAlpha SrcAlphaSat Constant InvConstant Src1Alpha InvSrc1Alpha";
    for place in ["blend new colour", "blend old colour"] {
        add(place, alphas);
        add(place, "Src InvSrc Dst InvDst Src1 InvSrc1");
    }
    add("blend new alpha", alphas);
    add("blend old alpha", alphas);
    add("blend colours", "Add Sub RevSub Min Max");
    add("blend alphas", "Add Sub RevSub Min Max");
    add("logic", "0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15");
    add("write mask", "0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15");
    add("targets", "none eight a-hole a-mip a-layer some-layers a-slice");
    add("samples", "1 2 4 8 mask alpha-to-coverage");

    add("command", "Pipeline Heaps Root Vertices Indices Viewports Scissors BlendConstant StencilRef Targets ClearColor ClearDepth Draw DrawIndexed Dispatch Indirect FillBuffer CopyBuffer CopyTexture Upload Download Resolve Barrier QueryBegin QueryEnd Predicate Marker");
    add("draw", "instances first first-instance");
    add("clear", "areas layers depth-alone stencil-alone depth-areas a-slice");
    add("copy", "between-mips between-layers a-slice of-blocks of-stencil of-samples of-lines rows-apart slices-apart from-within-a-buffer upload-stencil download-within");
    add("barrier before", "Target DepthWrite Storage CopyTo Sampled CopyFrom");
    add("barrier after", "Target DepthRead Sampled Storage CopyFrom CopyTo Vertex Index Constant Indirect");
    add("query", "Samples AnySample Time Statistics");
    add("predicate", "while-zero while-not-zero");
    add("indirect", "Draw DrawIndexed Dispatch Root-graphics Root-compute Vertices Indices counter no-counter");

    add("texture", "D1 D2 D3 Cube layers-of-D1 layers-of-D2 cubes mips samples");
    add("view", "null-D1 null-D2 null-D3 null-Cube raw typed structured raw-written typed-written structured-written counter D1 D2 D3 Cube D1-written D2-written D3-written some-mips some-layers a-cube-as-layers stencil a-mip-written some-slices-written");
    add("swizzle", "0 1 2 3 4 5");
    for f in ["min", "mag", "mip"] {
        add(f, "Point Linear");
    }
    for axis in ["wrap u", "wrap v", "wrap w"] {
        add(axis, "Repeat Mirror Clamp Border MirrorOnce");
    }
    add("sampler", "anisotropy bias min-lod max-lod border");
    add("sampler compares", compares);

    add("shader", "Vertex Pixel Compute early per-sample shared scratch double long discard none-for-pixels");
    add("input", "Flat Smooth Linear Centroid LinearCentroid Sample LinearSample");
    add("output", "Position ClipDistance CullDistance PointSize Layer ViewportIndex depth coverage second-colour");
    add("value", "VertexId InstanceId PositionX PositionY PositionZ PositionW FrontFace SampleIndex Coverage PrimitiveId GroupX GroupY GroupZ LocalX LocalY LocalZ LaneAlive");
    add("operation", "Neg Abs Not Sqrt Rsqrt Rcp Exp2 Log2 Sin Cos Fract Floor Ceil Trunc RoundEven Saturate CountBits FirstLow FirstHigh FirstHighSigned ReverseBits");
    add("operation", "Add Sub Mul MulLegacy MulHigh MulHighU Div DivU RemU Rem Min Max MinU MaxU And Or Xor Shl Shr ShrU");
    add("operation", "Mad Fma BitsU Bits Select");
    add("comparison", "Eq Ne Lt Le LtU LeU");
    add("conversion", "Bits FloatToInt FloatToUint IntToFloat UintToFloat Widen WidenU Narrow HalfToFloat FloatToHalf BoolToInt");
    for place in ["atomic in a view", "atomic behind an address", "atomic in shared memory", "atomic in a texture"] {
        add(place, "Add And Or Xor Min Max MinU MaxU Swap CompareSwap");
    }
    add("load", "View Root Shared Scratch");
    add("store", "View Root Shared Scratch");
    add("sample", "Auto Bias Exact Gradient compared moved");
    add("gather", "red green blue alpha compared moved");
    add("texel", "Fetch Write Counter-up Counter-down Size LodOf varying-view varying-sampler");
    add("slope", "x-coarse y-coarse x-fine y-fine");
    add("shader barrier", "group memory");
    add("flow", "If Else Loop Break Continue Return");
    out
}

struct Used(BTreeSet<String>);

impl Used {
    fn add(&mut self, kind: &str, name: impl Debug) {
        self.0.insert(format!("{kind}: {name:?}"));
    }

    /// `name` if `it` is so.
    fn when(&mut self, it: bool, kind: &str, name: &str) {
        if it {
            self.0.insert(format!("{kind}: {name}"));
        }
    }

    fn graphics(&mut self, d: &GraphicsDesc) {
        self.shader(&d.vertex);
        match &d.pixel {
            Some(p) => self.shader(p),
            None => self.when(true, "shader", "none-for-pixels"),
        }
        self.add("topology", d.topology);
        for e in &d.elements {
            self.add("vertex format", e.format);
            self.when(true, "elements", ["of-vertices", "of-each-instance", "of-some-instances"][e.instances.min(2) as usize]);
        }
        let r = &d.raster;
        self.when(r.wire, "raster", "wire");
        self.when(true, "raster", &format!("cull-{:?}", r.cull));
        self.when(r.front_ccw, "raster", "front-ccw");
        self.when(r.bias != 0, "raster", "bias");
        self.when(r.bias_clamp != 0.0, "raster", "bias-clamp");
        self.when(r.bias_slope != 0.0, "raster", "bias-slope");
        self.when(true, "raster", if r.clip_depth { "clip-depth" } else { "no-clip-depth" });
        if d.depth_format != Format::Unknown {
            self.add("depth format", d.depth_format);
            if let Some(test) = d.depth.test {
                self.add("depth test", test);
                self.when(true, "depth", if d.depth.write { "write" } else { "read-only" });
            }
        }
        if d.depth.stencil {
            for f in [&d.depth.front, &d.depth.back] {
                self.add("stencil test", f.test);
                self.add("stencil fails", f.fail);
                self.add("stencil: depth fails", f.depth_fail);
                self.add("stencil passes", f.pass);
            }
            self.when(d.depth.front != d.depth.back, "stencil", "faces-differ");
            self.when(d.depth.read_mask != 255, "stencil", "read-mask");
            self.when(d.depth.write_mask != 255, "stencil", "write-mask");
        }
        for t in d.targets.iter().filter(|t| t.format != Format::Unknown) {
            self.add("target format", t.format);
            self.add("write mask", t.mask);
            if let Some(op) = t.logic {
                self.add("logic", op);
            }
            if let Some(b) = t.blend {
                self.add("blend new colour", b.src);
                self.add("blend old colour", b.dst);
                self.add("blend colours", b.op);
                self.add("blend new alpha", b.src_alpha);
                self.add("blend old alpha", b.dst_alpha);
                self.add("blend alphas", b.op_alpha);
            }
        }
        self.when(d.targets.is_empty(), "targets", "none");
        self.when(d.targets.len() == 8, "targets", "eight");
        self.when(d.targets.iter().any(|t| t.format == Format::Unknown), "targets", "a-hole");
        self.add("samples", d.samples);
        self.when(d.samples > 1 && d.sample_mask != u32::MAX, "samples", "mask");
        self.when(d.alpha_to_coverage, "samples", "alpha-to-coverage");
    }

    fn shader(&mut self, s: &Shader) {
        self.add("shader", s.stage);
        self.when(s.early, "shader", "early");
        self.when(s.per_sample, "shader", "per-sample");
        self.when(s.shared > 0, "shader", "shared");
        self.when(s.scratch > 0, "shader", "scratch");
        self.when(s.values.contains(&Type::F64), "shader", "double");
        self.when(s.values.contains(&Type::I64), "shader", "long");
        if s.stage == Stage::Pixel {
            s.inputs.iter().filter(|i| i.mask != 0).for_each(|i| self.add("input", i.kind));
            for (slot, name) in [(8, "depth"), (9, "coverage"), (1, "second-colour")] {
                self.when(s.outputs.get(slot).is_some_and(|o| o.mask != 0), "output", name);
            }
        }
        s.outputs.iter().filter_map(|o| o.system).for_each(|o| self.add("output", o));
        s.blocks.iter().flatten().for_each(|i| self.op(&i.op));
    }

    fn op(&mut self, op: &Op) {
        let place = |p: &Place| match p {
            Place::View(_) => ("View", "atomic in a view"),
            Place::Root(_) => ("Root", "atomic behind an address"),
            Place::Shared => ("Shared", "atomic in shared memory"),
            Place::Scratch => ("Scratch", "atomic in scratch memory"),
        };
        match op {
            Op::Unary(o, _) => self.add("operation", o),
            Op::Binary(o, ..) => self.add("operation", o),
            Op::Ternary(o, ..) => self.add("operation", o),
            Op::Select(..) => self.when(true, "operation", "Select"),
            Op::Compare(o, ..) => self.add("comparison", o),
            Op::Convert(o, ..) => self.add("conversion", o),
            Op::System(v) => self.add("value", v),
            Op::Load { from, .. } => self.when(true, "load", place(from).0),
            Op::Store { to, .. } => self.when(true, "store", place(to).0),
            Op::Atomic { op, on, .. } => self.add(place(on).1, op),
            Op::AtomicTexel { op, .. } => self.add("atomic in a texture", op),
            Op::Sample { view, sampler, lod, offset, compare, .. } => {
                let how = match lod {
                    Lod::Auto => "Auto",
                    Lod::Bias(_) => "Bias",
                    Lod::Exact(_) => "Exact",
                    Lod::Gradient(..) => "Gradient",
                };
                self.when(true, "sample", how);
                self.when(compare.is_some(), "sample", "compared");
                self.when(*offset != [0; 3], "sample", "moved");
                self.when(view.varies, "texel", "varying-view");
                self.when(sampler.varies, "texel", "varying-sampler");
            }
            Op::Gather { channel, offset, compare, .. } => {
                self.when(true, "gather", ["red", "green", "blue", "alpha"][usize::from(*channel)]);
                self.when(compare.is_some(), "gather", "compared");
                self.when(*offset != [0; 3], "gather", "moved");
            }
            Op::Fetch { .. } => self.when(true, "texel", "Fetch"),
            Op::Write { .. } => self.when(true, "texel", "Write"),
            Op::Counter { add, .. } => self.when(true, "texel", if *add { "Counter-up" } else { "Counter-down" }),
            Op::Size { .. } => self.when(true, "texel", "Size"),
            Op::LodOf { .. } => self.when(true, "texel", "LodOf"),
            Op::Slope { y, fine, .. } => self.when(true, "slope", [["x-coarse", "x-fine"], ["y-coarse", "y-fine"]][usize::from(*y)][usize::from(*fine)]),
            Op::Barrier { group, memory } => {
                self.when(*group, "shader barrier", "group");
                self.when(*memory, "shader barrier", "memory");
            }
            Op::Discard(_) => self.when(true, "shader", "discard"),
            Op::If { other, .. } => {
                self.when(true, "flow", "If");
                self.when(other.is_some(), "flow", "Else");
            }
            Op::Loop(_) => self.when(true, "flow", "Loop"),
            Op::Break => self.when(true, "flow", "Break"),
            Op::Continue => self.when(true, "flow", "Continue"),
            Op::Return => self.when(true, "flow", "Return"),
            // No back end runs these yet, so no scene has them.
            Op::InputOf { .. } | Op::PointOf { .. } | Op::InputAt { .. } | Op::Samples { .. } => {}
            Op::Emit(_) | Op::Cut(_) | Op::Ballot(_) | Op::ReadLane { .. } => {}
            Op::Const(..) | Op::Input { .. } | Op::Output { .. } | Op::RootWord(_) | Op::Get(_) | Op::Set(..) => {}
        }
    }

    fn texture(&mut self, t: &TextureDesc) {
        self.add("texture", t.dimension);
        self.when(t.dimension == Dimension::D1 && t.layers > 1, "texture", "layers-of-D1");
        self.when(t.dimension == Dimension::D2 && t.layers > 1, "texture", "layers-of-D2");
        self.when(t.dimension == Dimension::Cube && t.layers > 6, "texture", "cubes");
        self.when(t.mips > 1, "texture", "mips");
        self.when(t.samples > 1, "texture", "samples");
    }

    fn view(&mut self, v: &ViewDesc) {
        match v {
            ViewDesc::Null(d) => self.when(true, "view", &format!("null-{d:?}")),
            ViewDesc::Buffer { stride, format, write, counter, .. } => {
                let kind = if *stride > 0 { "structured" } else if *format == Format::Unknown { "raw" } else { "typed" };
                self.when(true, "view", &format!("{kind}{}", if *write { "-written" } else { "" }));
                self.when(counter.is_some(), "view", "counter");
                if kind == "typed" {
                    self.add("buffer format", format);
                }
            }
            ViewDesc::Texture { texture, format, dimension, mip, mips, layer, layers, plane, swizzle, write } => {
                let d = &texture.desc;
                self.texture(d);
                self.add(if *write { "storage format" } else { "sampled format" }, format);
                self.when(true, "view", &format!("{dimension:?}{}", if *write { "-written" } else { "" }));
                self.when(!write && *mips < d.mips, "view", "some-mips");
                self.when(!write && *dimension != Dimension::D3 && *layers < d.layers, "view", "some-layers");
                self.when(d.dimension == Dimension::Cube && *dimension == Dimension::D2, "view", "a-cube-as-layers");
                self.when(*plane == 1, "view", "stencil");
                self.when(*write && *mip > 0, "view", "a-mip-written");
                self.when(*write && d.dimension == Dimension::D3 && *layer > 0, "view", "some-slices-written");
                swizzle.iter().enumerate().filter(|(n, s)| *n != usize::from(**s)).for_each(|(_, s)| self.add("swizzle", s));
            }
        }
    }

    fn sampler(&mut self, s: &SamplerDesc) {
        for (name, f) in [("min", s.min), ("mag", s.mag), ("mip", s.mip)] {
            self.add(name, f);
        }
        for (name, w) in ["wrap u", "wrap v", "wrap w"].into_iter().zip(s.wrap) {
            self.add(name, w);
            self.when(w == Wrap::Border, "sampler", "border");
        }
        self.when(s.anisotropy > 1, "sampler", "anisotropy");
        self.when(s.bias != 0.0, "sampler", "bias");
        self.when(s.min_lod > 0.0, "sampler", "min-lod");
        self.when(s.max_lod < 15.0, "sampler", "max-lod");
        if let Some(c) = s.compare {
            self.add("sampler compares", c);
        }
    }

    fn attachment(&mut self, a: &Attachment) {
        let d = &a.part.texture.desc;
        self.texture(d);
        self.when(a.part.mip > 0, "targets", "a-mip");
        self.when(a.part.layer > 0 && d.dimension != Dimension::D3, "targets", "a-layer");
        self.when(a.layers > 1, "targets", "some-layers");
        self.when(d.dimension == Dimension::D3, "targets", "a-slice");
    }

    fn copy(&mut self, from: &Part, to: &Part) {
        let d = &from.texture.desc;
        for (it, name) in [
            (from.mip != to.mip, "between-mips"),
            (from.layer != to.layer, "between-layers"),
            (to.texture.desc.dimension == Dimension::D3, "a-slice"),
            (block(d.format) > 1, "of-blocks"),
            (from.plane == 1, "of-stencil"),
            (d.samples > 1, "of-samples"),
            (d.dimension == Dimension::D1, "of-lines"),
        ] {
            self.when(it, "copy", name);
        }
    }

    fn command(&mut self, c: &Command) {
        let name = match c {
            Command::Pipeline(p) => {
                match made(p) {
                    Made::Graphics(d) => self.graphics(d),
                    Made::Compute(d) => self.shader(&d.shader),
                }
                "Pipeline"
            }
            Command::Heaps { .. } => "Heaps",
            Command::Root { .. } => "Root",
            Command::Vertices { .. } => "Vertices",
            Command::Indices { wide, .. } => {
                self.when(true, "indices", if *wide { "wide" } else { "narrow" });
                "Indices"
            }
            Command::Viewports(all) => {
                self.when(all.len() > 1, "viewports", "many");
                self.when(all.iter().any(|v| v.x.fract() != 0.0 || v.width.fract() != 0.0), "viewports", "fractions");
                self.when(all.iter().any(|v| v.near > v.far), "viewports", "from-far-to-near");
                self.when(all.iter().any(|v| v.near > 0.0 && v.near < v.far), "viewports", "depth-range");
                "Viewports"
            }
            Command::Scissors(all) => {
                self.when(all.len() > 1, "scissors", "many");
                "Scissors"
            }
            Command::BlendConstant(_) => "BlendConstant",
            Command::StencilRef(_) => "StencilRef",
            Command::Targets { color, depth } => {
                color.iter().flatten().chain(depth).for_each(|a| self.attachment(a));
                "Targets"
            }
            Command::ClearColor { target, areas, .. } => {
                self.attachment(target);
                self.when(!areas.is_empty(), "clear", "areas");
                self.when(target.layers > 1, "clear", "layers");
                self.when(target.part.texture.desc.dimension == Dimension::D3, "clear", "a-slice");
                "ClearColor"
            }
            Command::ClearDepth { depth, stencil, areas, .. } => {
                self.when(stencil.is_none(), "clear", "depth-alone");
                self.when(depth.is_none(), "clear", "stencil-alone");
                self.when(!areas.is_empty(), "clear", "depth-areas");
                "ClearDepth"
            }
            Command::Draw { instances, first, first_instance, .. } => {
                self.when(*instances > 1, "draw", "instances");
                self.when(*first > 0, "draw", "first");
                self.when(*first_instance > 0, "draw", "first-instance");
                "Draw"
            }
            Command::DrawIndexed { first, base, .. } => {
                self.when(*first > 0, "indices", "first");
                self.when(*base != 0, "indices", "base");
                "DrawIndexed"
            }
            Command::Dispatch { .. } => "Dispatch",
            Command::Indirect { layout, counter, .. } => {
                for arg in layout.iter() {
                    let name = match arg {
                        IndirectArg::Draw => "Draw",
                        IndirectArg::DrawIndexed => "DrawIndexed",
                        IndirectArg::Dispatch => "Dispatch",
                        IndirectArg::Root { compute: false, .. } => "Root-graphics",
                        IndirectArg::Root { compute: true, .. } => "Root-compute",
                        IndirectArg::Vertices { .. } => "Vertices",
                        IndirectArg::Indices => "Indices",
                    };
                    self.when(true, "indirect", name);
                }
                self.when(true, "indirect", if counter.is_some() { "counter" } else { "no-counter" });
                "Indirect"
            }
            Command::FillBuffer { .. } => "FillBuffer",
            Command::CopyBuffer { .. } => "CopyBuffer",
            Command::CopyTexture { from, to, .. } => {
                self.copy(from, to);
                "CopyTexture"
            }
            Command::Upload { from, row, slice, to, area } => {
                let tight = (area.x1 - area.x0).div_ceil(block(to.texture.desc.format)) * texel(to.texture.desc.format);
                self.texture(&to.texture.desc);
                self.when(area.y1 - area.y0 > 1 && *row > tight, "copy", "rows-apart");
                self.when(area.z1 - area.z0 > 1 && *slice > row * (area.y1 - area.y0), "copy", "slices-apart");
                self.when(from.offset > 0, "copy", "from-within-a-buffer");
                self.when(to.plane == 1, "copy", "upload-stencil");
                "Upload"
            }
            Command::Download { to, .. } => {
                self.when(to.offset > 0, "copy", "download-within");
                "Download"
            }
            Command::Resolve { .. } => "Resolve",
            Command::Barrier { before, after, .. } => {
                self.add("barrier before", before);
                self.add("barrier after", after);
                "Barrier"
            }
            Command::QueryBegin { kind, .. } => {
                self.add("query", kind);
                "QueryBegin"
            }
            Command::QueryEnd { kind, .. } => {
                self.add("query", kind);
                "QueryEnd"
            }
            Command::Predicate { from, equal_zero } => {
                self.when(from.is_some(), "predicate", if *equal_zero { "while-zero" } else { "while-not-zero" });
                "Predicate"
            }
            Command::Marker(_) => "Marker",
            Command::Topology(_) => "Topology",
            Command::Outputs(_) => "Outputs",
            Command::DrawFilled { .. } => "DrawFilled",
            Command::ClearStorage { .. } => "ClearStorage",
            Command::ResolveArea { .. } => "ResolveArea",
        };
        self.when(true, "command", name);
    }
}

/// The states a scene uses: of pipelines it sets, not only describes, and of
/// what stands in the heaps.
pub fn used(r: &Recording) -> BTreeSet<String> {
    let mut u = Used(BTreeSet::new());
    let mut cuts = false;
    for (n, c) in r.commands.iter().enumerate() {
        u.command(c);
        match c {
            Command::Pipeline(p) => {
                if let Made::Graphics(d) = made(p) {
                    cuts = d.strip_cut;
                }
            }
            Command::DrawIndexed { .. } if cuts => {
                let wide = r.commands[..n].iter().rev().find_map(|c| if let Command::Indices { wide, .. } = c { Some(*wide) } else { None });
                u.when(true, "indices", if wide == Some(true) { "wide-cut" } else { "narrow-cut" });
            }
            _ => {}
        }
    }
    r.views.values().flatten().for_each(|(_, v)| u.view(v));
    r.samplers.values().flatten().for_each(|(_, s)| u.sampler(s));
    u.0
}

/// Where a reference has a state from. Direct3D 11 lacks some: there
/// `warp.cpp`, or the shader in its language, does it by hand.
pub fn reference(state: &str) -> &'static str {
    let (kind, name) = state.split_once(": ").unwrap_or((state, ""));
    match (kind, name) {
        ("swizzle", _) => "by hand: the shader turns the channels round",
        ("topology", "TriangleFan") => "by hand: as a list of triangles",
        ("output", "PointSize") => "by hand: a geometry shader makes squares",
        ("samples", "alpha-to-coverage") => "by hand: the shader covers the first round(alpha * samples) samples",
        ("viewports", "from-far-to-near") => "by hand: the vertex shader turns depth round",
        ("clear", "depth-areas") => "by hand: drawn as rectangles",
        ("command", "FillBuffer") => "by hand: written by the processor",
        ("command", "CopyTexture" | "Upload" | "Download") | ("copy", _) => "by hand: copied by the processor (samples by WARP)",
        ("command", "Predicate" | "Indirect") | ("predicate" | "indirect", _) => "by hand: the processor reads the numbers, WARP draws",
        ("command", "Barrier") | ("barrier before" | "barrier after", _) => "WARP, which needs none",
        ("view", "structured" | "structured-written" | "counter") => "WARP, on a copy of the buffer",
        ("buffer format", "Rgb32Float" | "Rgb32Uint" | "Rgb32Sint") => "WARP, on a copy of the buffer",
        ("storage format", "Bgrx8Unorm") => "by hand: written as floats, then drawn",
        ("shader", "double" | "long") | ("conversion", "Widen" | "WidenU" | "Narrow") => "by hand: numbers of 64 bits in two halves",
        ("atomic in a texture", "Min" | "Max") => "by hand: a loop of CompareSwap",
        ("load" | "store", "Root") | ("atomic behind an address", _) => "WARP, through a raw view",
        _ => "WARP",
    }
}

/// `warp/STATES.md`, or the states without a scene.
pub fn text() -> Result<String, String> {
    let mut scenes: BTreeMap<String, Vec<&'static str>> = BTreeMap::new();
    for case in crate::cases() {
        let recording = record(&case).map_err(|e| format!("{}: {e:?}", case.name))?;
        for state in used(&recording) {
            scenes.entry(state).or_default().push(case.name);
        }
    }
    let all = all();
    let missing: Vec<&str> = all.iter().filter(|s| !scenes.contains_key(*s)).map(String::as_str).collect();
    let unknown: Vec<&str> = scenes.keys().filter(|s| !all.contains(s) && !IDLE.contains(&s.as_str())).map(String::as_str).collect();
    if !missing.is_empty() || !unknown.is_empty() {
        return Err(format!("without a scene: {missing:?}\nnot in the list: {unknown:?}"));
    }
    let mut out = String::from(HEAD);
    for state in &all {
        let (first, rest) = scenes[state].split_at(scenes[state].len().min(4));
        let more = if rest.is_empty() { String::new() } else { format!(" and {} more", rest.len()) };
        writeln!(out, "| {state} | {}{more} | {} |", first.join(", "), reference(state)).unwrap();
    }
    Ok(out)
}

/// What scenes use and no state of a picture is.
const IDLE: &[&str] = &[];

const HEAD: &str = "\
# Which scene covers which state

Made by `cargo xtask warp store` from what the scenes really use; a host test
says when it is out of date or a state has no scene. The reference of every
state is a picture WARP drew with Direct3D 11. \"By hand\" says what
`windows/warp.cpp` or its shaders do where Direct3D 11 lacks the state.

| State | Scenes | Reference |
| --- | --- | --- |
";
