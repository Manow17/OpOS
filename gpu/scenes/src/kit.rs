//! The words scenes are written with. A [`Kit`] is a list with what most
//! scenes need beside it: heaps, a pipeline to start from, and small ways to
//! make textures, vertices and views.
//!
//! What every scene must keep to, so that a missing command shows:
//! * its background stays visible somewhere, and so does that of each
//!   picture it draws on the way;
//! * a command that may leave no trace says so with [`Kit::unseen`].

use crate::Keep;
use alloc::boxed::Box;
use alloc::format;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use opos_gpu::{Device, List, SamplerHeap, ViewHeap};
use opos_gputypes::shader::Shader;
use opos_gputypes::*;

pub type Done = Result<(), Error>;
/// x, y, width, height.
pub type Cell = [u32; 4];

/// The rows of `cases()`: a function over a [`Kit`] as a scene.
macro_rules! scene {
    ($name:literal, $width:literal x $height:literal, $format:ident, $draw:expr) => {
        scene!($name, $width x $height, $format, $draw, 1, 0, "")
    };
    // Whole numbers, which are right or wrong.
    ($name:literal, $width:literal x $height:literal, $format:ident, $draw:expr, exact) => {
        scene!($name, $width x $height, $format, $draw, 0, 0, "")
    };
    ($name:literal, $width:literal x $height:literal, $format:ident, $draw:expr, $steps:literal, $pixels:literal, $why:literal) => {
        $crate::Case {
            name: $name,
            size: [$width, $height],
            format: opos_gputypes::Format::$format,
            tolerance: $crate::Tolerance { channel: $steps, pixels: $pixels, why: $why },
            draw: |device, list, target| {
                let mut k = $crate::kit::Kit::new(device, list, target)?;
                $draw(&mut k)?;
                Ok(k.keep())
            },
        }
    };
}
pub(crate) use scene;

pub const BACK: [f32; 4] = [0.125, 0.1875, 0.3125, 1.0];
pub const RED: [f32; 4] = [0.875, 0.125, 0.25, 1.0];
pub const GREEN: [f32; 4] = [0.25, 0.75, 0.125, 1.0];
pub const BLUE: [f32; 4] = [0.125, 0.375, 1.0, 1.0];
pub const GOLD: [f32; 4] = [1.0, 0.75, 0.25, 1.0];

/// Added to u and v, so that no pixel reads exactly between two texels,
/// where either is right.
pub const ASIDE: f32 = 0.01;

/// Place and colour, both of four floats, in slot 0.
pub const COLOR: [Element; 2] = [element(0, Format::Rgba32Float, 0, 0), element(0, Format::Rgba32Float, 16, 1)];
pub const COLOR_BYTES: u32 = 32;

pub const fn element(slot: u32, format: Format, offset: u32, input: u32) -> Element {
    Element { slot, format, offset, instances: 0, input }
}

/// A corner for [`COLOR`].
pub fn corner(x: f32, y: f32, color: [f32; 4]) -> [f32; 8] {
    corner4([x, y, 0.5, 1.0], color)
}

pub fn corner4(at: [f32; 4], [r, g, b, a]: [f32; 4]) -> [f32; 8] {
    [at[0], at[1], at[2], at[3], r, g, b, a]
}

/// A linear sampler that repeats.
pub const LINEAR: SamplerDesc = SamplerDesc {
    min: Filter::Linear,
    mag: Filter::Linear,
    mip: Filter::Linear,
    anisotropy: 1,
    wrap: [Wrap::Repeat; 3],
    bias: 0.0,
    min_lod: 0.0,
    max_lod: 1000.0,
    compare: None,
    border: [0.0; 4],
};
pub const POINT: SamplerDesc = SamplerDesc { min: Filter::Point, mag: Filter::Point, mip: Filter::Point, wrap: [Wrap::Clamp; 3], ..LINEAR };

pub fn flat(format: Format, width: u32, height: u32, usage: u32) -> TextureDesc {
    TextureDesc { dimension: Dimension::D2, format, width, height, depth: 1, layers: 1, mips: 1, samples: 1, usage }
}

/// All of a texture, in its own format.
pub fn whole(t: &Texture) -> ViewDesc {
    seen_as(t, t.desc.format)
}

pub fn seen_as(t: &Texture, format: Format) -> ViewDesc {
    let d = &t.desc;
    let layers = if d.dimension == Dimension::D3 { d.depth } else { d.layers };
    let plane = u8::from(matches!(format, Format::X24G8Uint | Format::X32G8Uint));
    ViewDesc::Texture { texture: t.clone(), format, dimension: d.dimension, mip: 0, mips: d.mips, layer: 0, layers, plane, swizzle: [0, 1, 2, 3], write: false }
}

/// The same, to be written: one mip.
pub fn written(t: &Texture, at_mip: u32) -> ViewDesc {
    let ViewDesc::Texture { texture, format, dimension, plane, swizzle, layers, .. } = whole(t) else { unreachable!() };
    let layers = if dimension == Dimension::D3 { (layers >> at_mip).max(1) } else { layers };
    let dimension = if dimension == Dimension::Cube { Dimension::D2 } else { dimension };
    ViewDesc::Texture { texture, format, dimension, mip: at_mip, mips: 1, layer: 0, layers, plane, swizzle, write: true }
}

pub fn raw(buffer: &Buffer, write: bool) -> ViewDesc {
    ViewDesc::Buffer { buffer: buffer.clone(), stride: 0, format: Format::Unknown, write, counter: None }
}

pub fn part(t: &Texture, mip: u32, layer: u32) -> Part {
    Part { texture: t.clone(), mip, layer, plane: 0 }
}

pub fn attach(t: &Texture, mip: u32, layer: u32, layers: u32) -> Attachment {
    Attachment { part: part(t, mip, layer), format: t.desc.format, layers }
}

/// All of a mip.
pub fn area(t: &Texture, mip: u32) -> Area {
    let side = |n: u32| (n >> mip).max(1);
    Area { x0: 0, y0: 0, z0: 0, x1: side(t.desc.width), y1: side(t.desc.height), z1: side(t.desc.depth) }
}

/// Bytes of a texel, or of a block.
pub fn texel(format: Format) -> u32 {
    use Format::*;
    match format {
        Unknown => 0,
        Rgba32Float | Rgba32Uint | Rgba32Sint | Bc2Unorm | Bc2Srgb | Bc3Unorm | Bc3Srgb | Bc5Unorm | Bc5Snorm | Bc6hUf16 | Bc6hSf16 | Bc7Unorm | Bc7Srgb => 16,
        Rgb32Float | Rgb32Uint | Rgb32Sint => 12,
        Rgba16Float | Rgba16Unorm | Rgba16Uint | Rgba16Snorm | Rgba16Sint | Rg32Float | Rg32Uint | Rg32Sint | Bc1Unorm | Bc1Srgb | Bc4Unorm | Bc4Snorm => 8,
        Rg8Unorm | Rg8Uint | Rg8Snorm | Rg8Sint | R16Float | D16Unorm | R16Unorm | R16Uint | R16Snorm | R16Sint | B5g6r5Unorm | B5g5r5a1Unorm | Bgra4Unorm => 2,
        R8Unorm | R8Uint | R8Snorm | R8Sint | A8Unorm => 1,
        _ => 4,
    }
}

/// Texels on a side of a block.
pub fn block(format: Format) -> u32 {
    let n = format as u32;
    if (71..=84).contains(&n) || (95..=99).contains(&n) { 4 } else { 1 }
}

pub fn halves(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|f| half(*f).to_le_bytes()).collect()
}

/// For numbers a half holds exactly.
fn half(f: f32) -> u16 {
    if f == 0.0 {
        return 0;
    }
    let bits = f.to_bits();
    ((bits >> 16 & 0x8000) + ((bits >> 23 & 255) - 112 << 10) + (bits >> 13 & 0x3ff)) as u16
}

pub fn floats(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|f| f.to_le_bytes()).collect()
}

pub fn words(v: &[u32]) -> Vec<u8> {
    v.iter().flat_map(|w| w.to_le_bytes()).collect()
}

/// Bytes at random, always the same.
pub fn noise(seed: u32, count: usize) -> Vec<u8> {
    let mut state = seed.wrapping_mul(0x9e37_79b9) | 1;
    (0..count)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            (state >> 24) as u8
        })
        .collect()
}

pub struct Kit<'a> {
    pub device: &'a Device,
    pub list: &'a mut List,
    pub target: Texture,
    views: ViewHeap,
    samplers: SamplerHeap,
    /// Slots in use of either heap.
    next: [u32; 2],
    keep: Keep,
}

impl<'a> Kit<'a> {
    /// The heaps are set and the background is there.
    pub fn new(device: &'a Device, list: &'a mut List, target: &Texture) -> Result<Kit<'a>, Error> {
        let (views, samplers) = (device.views(512)?, device.samplers(128)?);
        list.push(Command::Heaps { views: views.address(), samplers: samplers.address() });
        let mut k = Kit { device, list, target: target.clone(), views, samplers, next: [0; 2], keep: Vec::new() };
        let color = if target.desc.format == Format::Rgba32Uint { [1.0, 2.0, 3.0, 4.0] } else { BACK };
        k.push(Command::ClearColor { target: attach(target, 0, 0, 1), color, areas: Vec::new() });
        k.home();
        Ok(k)
    }

    pub fn keep(self) -> Keep {
        let mut keep = self.keep;
        keep.push(Box::new((self.views, self.samplers)));
        keep
    }

    pub fn push(&mut self, c: Command) {
        self.list.push(c);
    }

    /// The next command may be missing or shifted and nobody sees it.
    pub fn unseen(&mut self, why: &str) {
        self.push(Command::Marker(format!("{}{why}", crate::change::UNSEEN)));
    }

    // -------------------------------------------------- pipelines ----

    /// A strip without culling, depth or blending into the scene's format.
    pub fn plan(&self, vertex: &str, pixel: &str) -> GraphicsDesc {
        let keep = StencilFace { fail: StencilOp::Keep, depth_fail: StencilOp::Keep, pass: StencilOp::Keep, test: Compare::Always };
        GraphicsDesc {
            vertex: shader(vertex),
            middle: None,
            pixel: (!pixel.is_empty()).then(|| shader(pixel)),
            elements: if vertex == "v_color" { COLOR.to_vec() } else { Vec::new() },
            topology: Topology::TriangleStrip,
            strip_cut: false,
            raster: Raster { wire: false, cull: Cull::None, front_ccw: false, bias: 0, bias_clamp: 0.0, bias_slope: 0.0, clip_depth: true },
            depth: Depth { test: None, write: false, stencil: false, read_mask: 255, write_mask: 255, front: keep, back: keep },
            depth_format: Format::Unknown,
            targets: vec![plain(self.target.desc.format)],
            alpha_to_coverage: false,
            samples: 1,
            sample_mask: !0,
        }
    }

    pub fn set(&mut self, d: &GraphicsDesc) -> Done {
        let p = self.device.graphics(d)?;
        self.push(Command::Pipeline(p));
        Ok(())
    }

    /// A pipeline that is as `plan` says.
    pub fn plain(&mut self, vertex: &str, pixel: &str) -> Done {
        let d = self.plan(vertex, pixel);
        self.set(&d)
    }

    pub fn compute(&mut self, name: &str) -> Done {
        let p = self.device.compute(&ComputeDesc { shader: shader(name) })?;
        self.push(Command::Pipeline(p));
        Ok(())
    }

    // ----------------------------------------------- what is set ----

    /// Draws into the scene's picture again, all of it.
    pub fn home(&mut self) {
        let t = self.target.clone();
        self.list.targets(&[&t], None);
    }

    /// The viewport and the scissor.
    pub fn cell(&mut self, [x, y, w, h]: Cell) {
        self.port([x as f32, y as f32, w as f32, h as f32], [x, y, w, h]);
    }

    pub fn port(&mut self, [x, y, width, height]: [f32; 4], [sx, sy, sw, sh]: Cell) {
        self.push(Command::Viewports(vec![Viewport { x, y, width, height, near: 0.0, far: 1.0 }]));
        self.push(Command::Scissors(vec![[sx as i32, sy as i32, (sx + sw) as i32, (sy + sh) as i32]]));
    }

    pub fn words(&mut self, first: u32, words: &[u32]) {
        self.list.root(false, first, words);
    }

    pub fn reals(&mut self, first: u32, v: &[f32]) {
        let words: Vec<u32> = v.iter().map(|f| f.to_bits()).collect();
        self.words(first, &words);
    }

    /// The root words of a compute shader.
    pub fn given(&mut self, first: u32, words: &[u32]) {
        self.list.root(true, first, words);
    }

    /// Puts views into the heap and the first one's place into the root.
    pub fn view(&mut self, all: &[ViewDesc]) -> Done {
        let first = self.views_at(all)?;
        self.words(0, &[first]);
        self.given(0, &[first]);
        Ok(())
    }

    pub fn views_at(&mut self, all: &[ViewDesc]) -> Result<u32, Error> {
        let first = self.next[0];
        for d in all {
            self.views.set(self.next[0], d)?;
            self.next[0] += 1;
        }
        Ok(first)
    }

    pub fn sampler(&mut self, all: &[SamplerDesc]) -> Done {
        let first = self.next[1];
        for d in all {
            self.samplers.set(self.next[1], d)?;
            self.next[1] += 1;
        }
        self.words(1, &[first]);
        self.given(1, &[first]);
        Ok(())
    }

    // ---------------------------------------------------- memory ----

    pub fn buffer(&mut self, bytes: &[u8]) -> Result<Buffer, Error> {
        let b = self.device.buffer(bytes.len() as u64)?;
        // SAFETY: as many bytes of the new memory, which nobody else has.
        unsafe { core::ptr::copy_nonoverlapping(bytes.as_ptr(), b.memory.cpu, bytes.len()) };
        self.keep.push(Box::new(b.clone()));
        Ok(b)
    }

    /// Bytes that commands write; zero at first.
    pub fn room(&mut self, bytes: u32) -> Result<Buffer, Error> {
        self.buffer(&vec![0; bytes as usize])
    }

    pub fn vertices(&mut self, slot: u32, stride: u32, v: &[f32]) -> Done {
        self.vertices_of(slot, stride, &floats(v))
    }

    pub fn vertices_of(&mut self, slot: u32, stride: u32, bytes: &[u8]) -> Done {
        let b = self.buffer(bytes)?;
        self.push(Command::Vertices { slot, address: b.memory.address, size: b.size as u32, stride });
        Ok(())
    }

    pub fn corners(&mut self, v: &[[f32; 8]]) -> Done {
        self.vertices(0, COLOR_BYTES, v.as_flattened())
    }

    pub fn indices(&mut self, v: &[u16]) -> Done {
        let bytes: Vec<u8> = v.iter().flat_map(|i| i.to_le_bytes()).collect();
        let b = self.buffer(&bytes)?;
        self.push(Command::Indices { address: b.memory.address, size: b.size as u32, wide: false });
        Ok(())
    }

    pub fn wide_indices(&mut self, v: &[u32]) -> Done {
        let b = self.buffer(&words(v))?;
        self.push(Command::Indices { address: b.memory.address, size: b.size as u32, wide: true });
        Ok(())
    }

    pub fn texture(&mut self, d: &TextureDesc) -> Result<Texture, Error> {
        let t = self.device.texture(d)?;
        self.keep.push(Box::new(t.clone()));
        Ok(t)
    }

    /// Tight rows into one part.
    pub fn upload(&mut self, to: Part, bytes: &[u8]) -> Done {
        let f = to.texture.desc.format;
        let a = area(&to.texture, to.mip);
        let size = if to.plane == 1 { 1 } else { texel(f) };
        let row = a.x1.div_ceil(block(f)) * size;
        let slice = row * a.y1.div_ceil(block(f));
        debug_assert_eq!(bytes.len() as u32, slice * a.z1);
        let from = self.buffer(bytes)?;
        self.push(Command::Upload { from, row, slice, to, area: a });
        Ok(())
    }

    /// Fills every part of a texture and makes it readable. `texel` gives the
    /// bytes of one texel (or block): x, y, z, layer, mip.
    pub fn fill(&mut self, t: &Texture, texel: impl Fn([u32; 5]) -> Vec<u8>) -> Done {
        let b = block(t.desc.format);
        for (mip, layer) in (0..t.desc.mips).flat_map(|m| (0..t.desc.layers).map(move |l| (m, l))) {
            let a = area(t, mip);
            let (w, h) = (a.x1.div_ceil(b), a.y1.div_ceil(b));
            let bytes: Vec<u8> = (0..w * h * a.z1).flat_map(|n| texel([n % w, n / w % h, n / (w * h), layer, mip])).collect();
            self.upload(part(t, mip, layer), &bytes)?;
        }
        self.becomes(t, Use::CopyTo, Use::Sampled);
        Ok(())
    }

    /// A texture of four bytes a texel, filled.
    pub fn picture(&mut self, d: &TextureDesc, texel: impl Fn([u32; 5]) -> [u8; 4]) -> Result<Texture, Error> {
        let t = self.texture(d)?;
        self.fill(&t, |at| texel(at).to_vec())?;
        Ok(t)
    }

    pub fn becomes(&mut self, t: &Texture, before: Use, after: Use) {
        self.push(Command::Barrier { buffer: None, texture: Some(t.clone()), before, after });
    }

    pub fn turns(&mut self, b: &Buffer, before: Use, after: Use) {
        self.push(Command::Barrier { buffer: Some(b.clone()), texture: None, before, after });
    }

    // ---------------------------------------------------- drawing ----

    pub fn draw(&mut self, vertices: u32, instances: u32) {
        self.push(Command::Draw { vertices, instances, first: 0, first_instance: 0 });
    }

    /// The viewport full, by `v_screen`.
    pub fn quad(&mut self) {
        self.draw(4, 1);
    }

    /// Shows a texture's texels, `1 << zoom` pixels each, times `by`.
    /// `how`: "p_show", "p_show_u" (whole numbers) or "p_show_s" (signed).
    pub fn show(&mut self, at: Cell, view: &ViewDesc, how: &str, [mip, layer, zoom]: [u32; 3], by: f32) -> Done {
        self.cell(at);
        self.plain("v_screen", how)?;
        self.view(core::slice::from_ref(view))?;
        self.words(4, &[at[0], at[1], mip, by.to_bits(), zoom, layer]);
        self.quad();
        Ok(())
    }

    /// Shows the words of a buffer as colours, `row` of them in a row, one
    /// for each pixel.
    pub fn bytes(&mut self, at: Cell, b: &Buffer, row: u32) -> Done {
        self.cell(at);
        self.plain("v_screen", "p_words")?;
        self.view(&[raw(b, false)])?;
        self.words(4, &[at[0], at[1], row]);
        self.quad();
        Ok(())
    }
}

pub fn shader(name: &str) -> Arc<Shader> {
    Arc::new(opos_scene_shaders::shader(name).unwrap_or_else(|| panic!("no shader {name}")))
}

pub fn plain(format: Format) -> Target {
    Target { format, blend: None, logic: None, mask: 15 }
}

/// The `n`th cell of a grid.
pub fn grid(n: u32, columns: u32, side: u32) -> Cell {
    [n % columns * side, n / columns * side, side, side]
}

/// The cell without its border of a pixel, which shows what is behind it.
pub fn inner([x, y, w, h]: Cell) -> Cell {
    [x + 1, y + 1, w - 2, h - 2]
}
