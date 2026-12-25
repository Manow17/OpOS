//! `opos-render-gpu`: draws the compositor's scene (`opos_gfx::Scene`)
//! through the graphics layer. ARCHITECTURE.md, "The compositor's
//! renderers", has the design. A library of its own, so that it is tested on
//! the host.
//!
//! * here: [`Renderer`], a frame from the scene's damage to a picture that
//!   can be shown;
//! * `record.rs`: the frame's commands; `parts.rs`: what of each layer it
//!   draws; `glass.rs`: which backdrops it needs;
//! * `pictures.rs`: the layers' pictures as textures, and uploads;
//! * `shaders.rs`, written with `pen.rs`, and the numbers they read,
//!   `tables.rs`.
//!
//! What it draws is what `Scene::compose` draws, to within 2 in 255 of any
//! channel. It never gives out a picture that a lost device may have left
//! unfinished: a frame is over, and the device well, before it is shown.

#![no_std]

extern crate alloc;

mod glass;
mod parts;
mod pen;
mod pictures;
mod record;
pub mod shaders;
mod tables;

use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use glass::Backdrops;
use opos_gfx::{Rect, Region, Scene};
use opos_gpu::{Device, Fence, Hold, Queue, ViewHeap};
use opos_gputypes::*;
use opos_shader::Shader;
use opos_winabi::gpu::QUEUE_GRAPHICS;
use pictures::Pictures;
use record::Recorder;
use shaders::Paint;
use tables::Tables;

/// Pictures for the screen: one is shown, one waits to be, one is drawn.
const SCREENS: usize = 3;
/// How long the screen may keep all of them, in units of 100 ns.
const PATIENCE: i64 = 20_000_000;

/// Views there is room for at first.
const ROOM: u32 = 64;

/// A picture for the screen.
struct Screen {
    texture: Texture,
    /// Where it is not the scene's picture.
    stale: Region,
    /// The fence's value once nothing shows it any more.
    gone: u64,
}

/// What glass needs while a frame is drawn: what is below it is drawn in
/// full pixels, then in half pixels; the next step reads them from `pixels`.
struct Work {
    below: Texture,
    half: Texture,
    pixels: Buffer,
}

/// A frame that is drawn and can be shown.
pub struct Drawn<'a> {
    pub picture: &'a Texture,
    /// To be raised to the value by whoever shows the picture, once it is
    /// read no more; it is not drawn into before.
    pub gone: (&'a Fence, u64),
    /// What differs from the frame before.
    pub damage: Region,
}

pub struct Renderer {
    device: Device,
    queue: Queue,
    gone: Fence,
    views: ViewHeap,
    /// Views it has room for.
    room: u32,
    vertex: Arc<Shader>,
    pipelines: BTreeMap<Paint, Arc<dyn Pipeline>>,
    tables: Tables,
    pictures: Pictures,
    backdrops: Backdrops,
    work: Option<Work>,
    size: (u32, u32),
    screens: Vec<Screen>,
    /// Frames given out, and the screen the last one is in.
    frames: u64,
    last: Option<usize>,
}

impl Renderer {
    /// A renderer on `device`, with all it needs but memory for pictures.
    pub fn new(device: Device) -> Result<Renderer, Error> {
        let mut r = Renderer {
            queue: device.queue(QUEUE_GRAPHICS)?,
            gone: device.fence(0)?,
            views: device.views(ROOM)?,
            room: ROOM,
            vertex: Arc::new(shaders::vertex()?),
            pipelines: BTreeMap::new(),
            tables: Tables::default(),
            pictures: Pictures::default(),
            backdrops: Backdrops::default(),
            work: None,
            size: (0, 0),
            screens: Vec::new(),
            frames: 0,
            last: None,
            device,
        };
        shaders::all(opos_gfx::scene::BLUR_RADIUS).into_iter().try_for_each(|p| r.pipeline(p).map(|_| ()))?;
        Ok(r)
    }

    pub fn device(&self) -> &Device {
        &self.device
    }

    /// Rises with each picture that the screen lets go of ([`Drawn::gone`]).
    pub fn gone(&self) -> &Fence {
        &self.gone
    }

    /// Draws the scene's damage; None if there is none. After an error the
    /// renderer is of no more use, and the scene's damage may be lost.
    pub fn frame(&mut self, scene: &mut Scene) -> Result<Option<Drawn<'_>>, Error> {
        if self.size != (scene.width, scene.height) {
            self.size = (scene.width, scene.height);
            (self.work, self.last) = (None, None);
            self.backdrops = Backdrops::default();
            self.screens.clear();
            scene.damage_all();
        }
        let damage = scene.take_damage();
        if damage.is_empty() && self.last.is_some() {
            return Ok(None);
        }
        self.pictures.follow(scene);
        self.backdrops.follow(&self.device, scene, &damage)?;
        scene.seen();
        self.screens.iter_mut().for_each(|s| s.stale.add_region(&damage));
        let screen = self.screen(scene.bounds())?;
        let drawn = core::mem::take(&mut self.screens[screen].stale);
        self.draw(scene, screen, &drawn)?;
        self.tables.trim();
        self.pictures.trim();
        self.frames += 1;
        self.screens[screen].gone = self.frames;
        self.last = Some(screen);
        Ok(Some(Drawn { picture: &self.screens[screen].texture, gone: (&self.gone, self.frames), damage }))
    }

    /// The last picture given out, row by row without gaps.
    pub fn picture(&self, out: &mut Vec<u32>) {
        out.clear();
        let Some(t) = self.last.map(|i| &self.screens[i].texture) else { return };
        let (width, row) = (t.desc.width as usize, t.layout.mips[0].row as usize);
        for y in 0..t.desc.height as usize {
            // SAFETY: the texture's rows lie in its memory, which is mapped,
            // and nothing draws into it now.
            let pixels = unsafe { core::slice::from_raw_parts(t.memory.cpu.add(t.offset as usize + y * row).cast::<u32>(), width) };
            out.extend_from_slice(pixels);
        }
    }

    /// A screen that nothing shows: of those the one with the least to draw.
    fn screen(&mut self, all: Rect) -> Result<usize, Error> {
        let free = |r: &Renderer| {
            let gone = r.gone.value();
            (0..r.screens.len()).filter(|&i| r.screens[i].gone <= gone).min_by_key(|&i| r.screens[i].stale.area())
        };
        if let Some(i) = free(self) {
            return Ok(i);
        }
        if self.screens.len() < SCREENS {
            let desc = surface(Format::Bgra8Unorm, self.size.0, self.size.1, usage::TARGET | usage::SCREEN);
            self.screens.push(Screen { texture: self.device.texture(&desc)?, stale: Region::from_rect(all), gone: 0 });
            return Ok(self.screens.len() - 1);
        }
        let first = self.screens.iter().map(|s| s.gone).min().unwrap_or(0);
        self.gone.wait(first, PATIENCE)?;
        free(self).ok_or(Error::Invalid("the screen keeps every picture"))
    }

    /// Draws what of the scene is `stale` into a screen, and waits until it
    /// is there.
    fn draw(&mut self, scene: &Scene, screen: usize, stale: &Region) -> Result<(), Error> {
        let jobs = self.backdrops.plan(scene, stale);
        if !jobs.is_empty() && self.work.is_none() {
            self.work = Some(self.new_work(glass::half_screen(scene))?);
        }
        let mut frame = Recorder::new(self, scene, stale, jobs, self.screens[screen].texture.clone())?;
        frame.backdrops()?;
        frame.picture()?;
        let list = frame.finish()?;
        self.queue.submit(&[&list], &[], &[])?;
        // A lost device's fences are reached like any other's; only this
        // tells whether the picture is there.
        self.queue.idle()
    }

    fn new_work(&self, half: Rect) -> Result<Work, Error> {
        let (w, h) = self.size;
        let texture = |w, h| self.device.texture(&surface(Format::Bgra8Unorm, w, h, usage::TARGET));
        Ok(Work { below: texture(w, h)?, half: texture(half.x1 as u32, half.y1 as u32)?, pixels: self.device.buffer(u64::from(w) * u64::from(h) * 4)? })
    }

    fn list(&self) -> opos_gpu::List {
        self.device.list(QUEUE_GRAPHICS, Hold::Everything)
    }

    /// The pipeline that paints so.
    fn pipeline(&mut self, paint: Paint) -> Result<Arc<dyn Pipeline>, Error> {
        if let Some(p) = self.pipelines.get(&paint) {
            return Ok(p.clone());
        }
        let keep = StencilFace { fail: StencilOp::Keep, depth_fail: StencilOp::Keep, pass: StencilOp::Keep, test: Compare::Always };
        let over = Blend { src: Factor::One, dst: Factor::InvSrcAlpha, op: BlendOp::Add, src_alpha: Factor::One, dst_alpha: Factor::InvSrcAlpha, op_alpha: BlendOp::Add };
        let blend = matches!(paint, Paint::Layer { .. }).then_some(over);
        let p = self.device.graphics(&GraphicsDesc {
            vertex: self.vertex.clone(),
            middle: None,
            pixel: Some(Arc::new(paint.shader()?)),
            elements: Vec::new(),
            topology: Topology::TriangleStrip,
            strip_cut: false,
            raster: Raster { wire: false, cull: Cull::None, front_ccw: false, bias: 0, bias_clamp: 0.0, bias_slope: 0.0, clip_depth: true },
            depth: Depth { test: None, write: false, stencil: false, read_mask: 0xFF, write_mask: 0xFF, front: keep, back: keep },
            depth_format: Format::Unknown,
            targets: vec![Target { format: Format::Bgra8Unorm, blend, logic: None, mask: 15 }],
            alpha_to_coverage: false,
            samples: 1,
            sample_mask: !0,
        })?;
        self.pipelines.insert(paint, p.clone());
        Ok(p)
    }
}

/// A flat texture of one mip.
fn surface(format: Format, width: u32, height: u32, usage: u32) -> TextureDesc {
    TextureDesc { dimension: Dimension::D2, format, width, height, depth: 1, layers: 1, mips: 1, samples: 1, usage }
}

/// A texture's side for so many pixels: with room for a few more, as windows
/// are sized.
fn rounded(side: u32) -> u32 {
    side.next_multiple_of(64)
}

fn address(b: &Buffer) -> u64 {
    b.memory.address + b.offset
}

/// Writes numbers at the start of a buffer that nothing uses.
fn put(b: &Buffer, numbers: &[u32]) {
    assert!(size_of_val(numbers) as u64 <= b.size);
    // SAFETY: inside the buffer, which is mapped.
    unsafe { numbers.as_ptr().copy_to_nonoverlapping(b.memory.cpu.add(b.offset as usize).cast(), numbers.len()) };
}

/// The pixels of a buffer that nothing uses.
#[allow(clippy::mut_from_ref)] // the memory is the GPU's and ours, not the buffer's
fn pixels(b: &Buffer) -> &mut [u32] {
    // SAFETY: the buffer's bytes, which are mapped and which nothing else
    // refers to meanwhile; its offset is a multiple of four.
    unsafe { core::slice::from_raw_parts_mut(b.memory.cpu.add(b.offset as usize).cast::<u32>(), b.size as usize / 4) }
}

/// Fills a buffer that nothing uses with rows of `width` pixels.
fn put_rows(b: &Buffer, width: usize, mut fill: impl FnMut(usize, &mut [u32])) {
    pixels(b).chunks_exact_mut(width.max(1)).enumerate().for_each(|(y, row)| fill(y, row));
}
