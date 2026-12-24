//! A frame's commands: uploads, the backdrops its glass needs, the picture.

use crate::glass::{self, Job};
use crate::parts::{How, Part as Drawn, parts};
use crate::shaders::{Kind, Paint, Way, root};
use crate::tables::{Table, side};
use crate::{Renderer, Work, address, pictures};
use alloc::vec;
use alloc::vec::Vec;
use opos_gfx::{Content, Layer, Rect, Region, Scene, blur, shadow};
use opos_gpu::{Finished, List};
use opos_gputypes::*;

/// The root's words, as they are filled in for a draw.
struct Words([u32; root::WORDS]);

impl Words {
    fn new() -> Words {
        Words([0; root::WORDS])
    }

    fn set<const N: usize>(&mut self, at: u32, words: [i32; N]) {
        (at as usize..).zip(words).for_each(|(i, w)| self.0[i] = w as u32);
    }

    fn floats<const N: usize>(&mut self, at: u32, floats: [f32; N]) {
        self.set(at, floats.map(|f| f.to_bits() as i32));
    }

    fn address(&mut self, at: u32, address: u64) {
        self.set(at, [address as i32, (address >> 32) as i32]);
    }

    /// The pixels in memory that the shader reads, `row` to a row.
    fn pixels(&mut self, b: &Buffer, row: u32) {
        self.address(root::PIXELS, address(b));
        self.set(root::ROW, [row as i32]);
    }
}

/// A pixel's red, green, blue and alpha.
fn channels(p: u32) -> [f32; 4] {
    [16, 8, 0, 24].map(|shift| (p >> shift & 0xFF) as f32)
}

pub struct Recorder<'a> {
    r: &'a mut Renderer,
    scene: &'a Scene,
    list: List,
    stale: &'a Region,
    jobs: Vec<Job>,
    screen: Texture,
    /// What is drawn into now.
    target: Texture,
}

impl<'a> Recorder<'a> {
    /// Begins the frame that draws `stale` into `screen` after making
    /// `jobs`' backdrops: the pictures it needs are brought up to date, and
    /// its views made.
    pub fn new(r: &'a mut Renderer, scene: &'a Scene, stale: &'a Region, jobs: Vec<Job>, screen: Texture) -> Result<Recorder<'a>, Error> {
        let layers = scene.layers();
        let mut used = vec![false; layers.len()];
        let mut mark = |parts: Vec<Drawn>| parts.iter().filter_map(|p| p.layer).for_each(|i| used[i] = true);
        mark(parts(scene, layers.len(), stale.rects()));
        jobs.iter().for_each(|j| mark(parts(scene, j.below, &[source(scene, j)])));
        let mut list = r.list();
        let drawn = || layers.iter().zip(&used).enumerate().filter(|(_, (_, used))| **used).map(|(i, (l, _))| (i, l));
        r.pictures.upload(&r.device, &mut list, scene.bounds(), drawn().map(|(_, l)| l))?;
        // Views change only between frames, when nothing reads them.
        let views = layers.len() as u32;
        if r.room < views {
            r.room = views.next_power_of_two();
            r.views = r.device.views(r.room)?;
        }
        for (i, l) in drawn() {
            if let Some(s) = r.pictures.source(l) {
                r.views.set(i as u32, &view(s.texture, pictures::has_alpha(&l.content)))?;
            }
        }
        list.push(Command::Heaps { views: r.views.address(), samplers: 0 });
        Ok(Recorder { r, scene, list, stale, jobs, target: screen.clone(), screen })
    }

    pub fn finish(self) -> Result<Finished, Error> {
        self.list.finish()
    }

    /// Makes the backdrops.
    pub fn backdrops(&mut self) -> Result<(), Error> {
        let (radius, half) = (self.scene.blur_radius(), glass::half_screen(self.scene));
        let reach = 3 * radius as i32;
        for job in &core::mem::take(&mut self.jobs) {
            let Some(Work { below, half: halved, pixels }) = &self.r.work else { return Ok(()) };
            let (below, halved, pixels) = (below.clone(), halved.clone(), pixels.clone());
            let Some(b) = self.r.backdrops.of(&self.scene.layers()[job.below]) else { continue };
            let (behind, first, row) = (b.pixels.clone(), b.half, b.row);
            let from = source(self.scene, job);
            self.into(&below);
            self.stack(job.below, &[from])?;
            self.keep(&below, &from, &pixels, below.desc.width, [0, 0]);

            let q = glass::halves(&job.rect, &half);
            let around = q.inflate(reach).intersect(&half);
            let mut words = Words::new();
            words.pixels(&pixels, below.desc.width);
            words.set(root::END, [below.desc.width as i32 - 1, below.desc.height as i32 - 1]);
            self.into(&halved);
            self.paint(Paint::Halve, &words, &[around])?;
            self.keep(&halved, &around, &pixels, halved.desc.width, [0, 0]);

            let rows = Rect::from_edges(q.x0, around.y0, q.x1, around.y1);
            let words = self.line(half.x1, half.y1)?;
            self.into(&halved);
            self.paint(Paint::Blur(Way::Across, radius), &words, &[rows])?;
            self.keep(&halved, &rows, &pixels, halved.desc.width, [0, 0]);

            let words = self.line(half.y1, half.x1)?;
            self.into(&halved);
            self.paint(Paint::Blur(Way::Down, radius), &words, &[q])?;
            self.keep(&halved, &q, &behind, row, [first.x0, first.y0]);
        }
        Ok(())
    }

    /// Moves pixels that were drawn to memory that shaders read, `row` to a
    /// row, of which the first is pixel `first`.
    fn keep(&mut self, from: &Texture, area: &Rect, to: &Buffer, row: u32, first: [i32; 2]) {
        let at = u64::from((area.y0 - first[1]) as u32 * row + (area.x0 - first[0]) as u32) * 4;
        let part = Part { texture: from.clone(), mip: 0, layer: 0, plane: 0 };
        let place = Buffer { memory: to.memory.clone(), offset: to.offset + at, size: to.size - at };
        let buffer = |before, after| Command::Barrier { buffer: Some(to.clone()), texture: None, before, after };
        let texture = |before, after| Command::Barrier { buffer: None, texture: Some(from.clone()), before, after };
        let steps = [
            buffer(Use::Sampled, Use::CopyTo),
            texture(Use::Target, Use::CopyFrom),
            Command::Download { from: part, area: flat(area), to: place, row: row * 4, slice: 0 },
            texture(Use::CopyFrom, Use::Target),
            buffer(Use::CopyTo, Use::Sampled),
        ];
        steps.into_iter().for_each(|c| self.list.push(c));
    }

    /// The words for one way of the blur, along `lines` lines of `n` half
    /// pixels.
    fn line(&mut self, n: i32, lines: i32) -> Result<Words, Error> {
        let radius = self.scene.blur_radius();
        let near = n.min(6 * radius as i32 + 1);
        let mut words = Words::new();
        if let Some(w) = &self.r.work {
            words.pixels(&w.pixels, w.half.desc.width);
        }
        words.set(root::END, [n - near, n - 1]);
        words.set(root::LAST_LINE, [lines - 1]);
        words.address(root::WEIGHTS, self.r.tables.address(&self.r.device, Table::Weights(radius, near as u32))?);
        Ok(words)
    }

    /// Draws the picture.
    pub fn picture(&mut self) -> Result<(), Error> {
        self.into(&self.screen.clone());
        self.stack(self.scene.layers().len(), self.stale.rects())
    }

    /// Draws into a texture from here on.
    fn into(&mut self, texture: &Texture) {
        self.list.targets(&[texture], None);
        self.target = texture.clone();
    }

    /// Draws layers `[0, upto)` in `rects`.
    fn stack(&mut self, upto: usize, rects: &[Rect]) -> Result<(), Error> {
        let parts = parts(self.scene, upto, rects);
        self.copies(&parts);
        for part in &parts {
            let (glass, plain) = match part.how {
                // A picture that is missing is drawn as a colour.
                How::Copied if part.layer.is_none_or(|i| self.r.pictures.source(&self.scene.layers()[i]).is_some()) => continue,
                How::Copied => (false, true),
                How::Plain { glass } => (glass, true),
                How::Shaded { glass } => (glass, false),
            };
            let (kind, words) = match part.layer {
                Some(i) => self.layer(i, glass)?,
                None => self.color(self.scene.background(), &self.scene.bounds())?,
            };
            self.paint(Paint::Layer { kind, glass, plain }, &words, &part.rects)?;
        }
        Ok(())
    }

    /// Copies what parts copy. The rest is drawn beside or over it.
    fn copies(&mut self, parts: &[Drawn]) {
        let (r, scene, target) = (&*self.r, self.scene, self.target.clone());
        let whole = |texture: &Texture| Part { texture: texture.clone(), mip: 0, layer: 0, plane: 0 };
        let copied = parts.iter().filter(|p| p.how == How::Copied).filter_map(|p| p.layer.map(|i| (&scene.layers()[i], &p.rects)));
        let commands: Vec<Command> = copied
            .filter_map(|(l, rects)| r.pictures.source(l).and_then(|s| Some((s.at?, whole(s.texture), rects))))
            .flat_map(|((left, top), from, rects)| {
                let to = whole(&target);
                rects.iter().map(move |r| {
                    let (own, [x, y]) = (r.offset(-left, -top), [r.x0 as u32, r.y0 as u32]);
                    Command::CopyTexture { from: from.clone(), area: flat(&own), to: to.clone(), at: [x, y, 0] }
                })
            })
            .collect();
        if commands.is_empty() {
            return;
        }
        let barrier = |before, after| Command::Barrier { buffer: None, texture: Some(target.clone()), before, after };
        self.list.push(barrier(Use::Target, Use::CopyTo));
        commands.into_iter().for_each(|c| self.list.push(c));
        self.list.push(barrier(Use::CopyTo, Use::Target));
    }

    /// The words for a colour over all of `place`.
    fn color(&mut self, color: u32, place: &Rect) -> Result<(Kind, Words), Error> {
        let mut words = Words::new();
        words.set(root::PLACE, [place.x0, place.y0, place.width(), place.height()]);
        words.set(root::ROUND, [place.x0, place.y0, place.width(), place.height()]);
        words.floats(root::OPACITY, [255.0]);
        words.address(root::CORNER, self.r.tables.address(&self.r.device, Table::Corner(0))?);
        words.floats(root::COLOR, channels(color));
        Ok((Kind::Color, words))
    }

    fn layer(&mut self, i: usize, glass: bool) -> Result<(Kind, Words), Error> {
        let l: &Layer = &self.scene.layers()[i];
        let color = if let Content::Solid(c) = l.content { c } else { 0 };
        let (mut kind, mut words) = self.color(color, &l.screen_rect())?;
        let (round, radius) = l.corners();
        words.set(root::ROUND, [round.x0, round.y0, round.width(), round.height()]);
        words.floats(root::OPACITY, [f32::from(l.opacity)]);
        words.set(root::RADIUS, [radius as i32]);
        words.address(root::CORNER, self.r.tables.address(&self.r.device, Table::Corner(radius))?);
        words.set(root::PICTURE, [i as i32]);
        let size = match &l.content {
            Content::Image(i) => Some([i.width as i32, i.height as i32]),
            Content::Frame(f) => Some([f.width as i32, f.height as i32]),
            Content::Solid(_) => None,
            Content::Shadow(s) => {
                kind = Kind::Shadow;
                let (radius, hole) = (shadow::shape_radius(s), shadow::hole_radius(s));
                // A shape of nothing casts none.
                let alpha = if s.shape.is_empty() { 0 } else { s.alpha };
                words.set(root::SHAPE, [s.shape.x0, s.shape.y0, s.shape.x1, s.shape.y1]);
                words.set(root::HOLE, if s.hole.is_empty() { [0; 4] } else { [s.hole.x0, s.hole.y0, s.hole.x1, s.hole.y1] });
                words.set(root::HOLE_RADIUS, [hole as i32]);
                words.address(root::HOLE_CORNER, self.r.tables.address(&self.r.device, Table::Corner(hole))?);
                words.floats(root::ALPHA, [f32::from(alpha)]);
                words.set(root::REACH, [3 * s.blur as i32, side(radius, s.blur) as i32]);
                words.address(root::SHADOW, self.r.tables.address(&self.r.device, Table::Shadow(radius, s.blur))?);
                None
            }
        };
        if let Some(size) = size {
            match self.r.pictures.source(l).map(|s| s.at) {
                Some(Some((x, y))) => {
                    kind = Kind::Picture;
                    words.set(root::PLACE, [x, y]);
                }
                Some(None) => {
                    kind = Kind::Scaled;
                    words.set(root::FROM, size);
                }
                None => words.floats(root::COLOR, channels(pictures::instead(l))),
            }
        }
        if glass && let Some(b) = self.r.backdrops.of(l) {
            words.pixels(&b.pixels, b.row);
            words.set(root::HALF, [b.half.x0, b.half.y0]);
            words.set(root::LAST, [b.half.x1 - 1, b.half.y1 - 1]);
        }
        Ok((kind, words))
    }

    /// Paints rectangles of the target, all with the same words.
    fn paint(&mut self, paint: Paint, words: &Words, rects: &[Rect]) -> Result<(), Error> {
        let pipeline = self.r.pipeline(paint)?;
        self.list.push(Command::Pipeline(pipeline));
        self.list.root(false, 0, &words.0);
        let (width, height) = (self.target.desc.width as f32, self.target.desc.height as f32);
        for r in rects.iter().filter(|r| !r.is_empty()) {
            let (x, y) = (|x: i32| x as f32 * 2.0 / width - 1.0, |y: i32| 1.0 - y as f32 * 2.0 / height);
            self.list.root(false, root::RECT, &[x(r.x0), y(r.y0), x(r.x1), y(r.y1)].map(f32::to_bits));
            self.list.push(Command::Draw { vertices: 4, instances: 1, first: 0, first_instance: 0 });
        }
        Ok(())
    }
}

fn flat(r: &Rect) -> Area {
    Area { x0: r.x0 as u32, y0: r.y0 as u32, z0: 0, x1: r.x1 as u32, y1: r.y1 as u32, z1: 1 }
}

/// What of the screen a backdrop depends on.
fn source(scene: &Scene, job: &Job) -> Rect {
    blur::source_rect(job.rect, scene.blur_radius(), scene.bounds())
}

/// A texture as shaders read it; without alpha, that is one.
fn view(t: &Texture, alpha: bool) -> ViewDesc {
    let swizzle = [0, 1, 2, if alpha { 3 } else { 5 }];
    ViewDesc::Texture { texture: t.clone(), format: t.desc.format, dimension: Dimension::D2, mip: 0, mips: 1, layer: 0, layers: 1, plane: 0, swizzle, write: false }
}
