//! What the tests share: random scenes and changes to them, and pictures
//! compared with the CPU renderer's.
#![allow(dead_code)] // each test program uses a part

pub mod plain;

use opos_gfx::shadow::Shadow;
use opos_gfx::{Content, Image, Rect, Region, Scene, Target, pixel};
use opos_gpu::Device;
use opos_render_gpu::Renderer;

/// How far a channel may be from the CPU renderer's.
pub const NEAR: u32 = 2;

/// The software GPU, on the host.
pub fn software() -> Device {
    let adapter = opos_gpu::adapters().pop().expect("the software adapter is always there");
    Device::open(adapter.id).expect("the software adapter opens")
}

/// The whole scene as the CPU draws it. The scene's own damage is as before.
pub struct Cpu {
    pub pixels: Vec<u32>,
}

impl Cpu {
    pub fn new(scene: &Scene) -> Cpu {
        Cpu { pixels: vec![0; (scene.width * scene.height) as usize] }
    }

    pub fn draw(&mut self, scene: &mut Scene) -> &[u32] {
        let damage = scene.pending_damage().clone();
        scene.compose_full(&mut Target::new(scene.width, scene.height, scene.width as usize, &mut self.pixels));
        damage.rects().iter().for_each(|r| scene.damage(*r));
        &self.pixels
    }
}

/// The furthest that two pictures' colours are apart, and how many pixels
/// differ at all.
pub fn apart(a: &[u32], b: &[u32]) -> (u32, usize) {
    assert_eq!(a.len(), b.len(), "two sizes");
    let channel = |p: u32, i: u32| p >> (8 * i) & 0xFF;
    let far = |(&p, &q): (&u32, &u32)| (0..3).map(|i| channel(p, i).abs_diff(channel(q, i))).max().unwrap_or(0);
    let all = a.iter().zip(b).map(far);
    (all.clone().max().unwrap_or(0), all.filter(|&d| d > 0).count())
}

/// Draws a frame, says that nothing shows it any more, and gives the
/// picture.
pub fn frame(r: &mut Renderer, scene: &mut Scene) -> Vec<u32> {
    if let Some(drawn) = r.frame(scene).expect("a frame") {
        drawn.gone.0.signal(drawn.gone.1).unwrap();
    }
    let mut out = Vec::new();
    r.picture(&mut out);
    out
}

/// xorshift64*: the same numbers every time.
pub struct Random(pub u64);

impl Random {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Below `n`.
    pub fn below(&mut self, n: u32) -> u32 {
        (((self.next() >> 32) * u64::from(n)) >> 32) as u32
    }

    /// `from..to`.
    pub fn from(&mut self, from: i32, to: i32) -> i32 {
        from + self.below((to - from).max(1) as u32) as i32
    }

    pub fn pick<T: Copy>(&mut self, list: &[T]) -> T {
        list[self.below(list.len() as u32) as usize]
    }

    pub fn color(&mut self) -> u32 {
        let c = self.next() as u32;
        if self.below(3) == 0 { 0xFF00_0000 | c } else { pixel::premultiply(c) }
    }

    /// A rectangle that may reach over the screen's edges.
    pub fn rect(&mut self, s: &Scene) -> Rect {
        let (w, h) = (s.width as i32, s.height as i32);
        Rect::new(self.from(-10, w), self.from(-10, h), self.from(1, (w * 2 / 3).max(2)), self.from(1, (h * 2 / 3).max(2)))
    }

    pub fn image(&mut self, w: i32, h: i32) -> Image {
        let opaque = self.below(2) == 0;
        let (w, h) = ((w + self.from(-4, 5)).max(1) as u32, (h + self.from(-4, 5)).max(1) as u32);
        let mut image = Image::new(w, h, 0);
        let (a, b, noise) = (self.color(), self.next() as u32, self.below(4) == 0);
        for p in 0..w * h {
            let (x, y) = (p % w, p / w);
            let c = match (x / 3 + y / 5) % 2 {
                _ if noise => pixel::premultiply(self.next() as u32),
                0 => a,
                _ => pixel::premultiply((x * 255 / w) << 24 | b & 0xFF_FFFF),
            };
            image.put(x, y, if opaque { c | 0xFF00_0000 } else { c });
        }
        image.opaque = opaque;
        image
    }

    pub fn content(&mut self, w: i32, h: i32) -> Content {
        match self.below(5) {
            0 => Content::Solid(self.color()),
            1 | 2 => {
                let blur = 1 + self.below(8);
                let m = 3 * blur as i32;
                let shape = Rect::from_edges(m, m, w - m, h - m);
                Content::Shadow(Shadow { shape, radius: self.below(13), blur, alpha: 40 + self.below(200) as u8, hole: shape.offset(0, -self.from(0, 7)), hole_radius: self.below(13) })
            }
            _ => Content::Image(self.image(w, h)),
        }
    }

    /// A new layer on top.
    pub fn layer(&mut self, s: &mut Scene) -> u32 {
        let r = self.rect(s);
        let content = self.content(r.width(), r.height());
        let opacity = self.pick(&[255, 255, 180, 90, 3]);
        let id = s.add(r, content, opacity, self.below(16));
        if self.below(3) == 0 {
            self.glass(s, id);
        }
        if self.below(4) == 0 {
            self.clip(s, id);
        }
        if self.below(5) == 0 {
            self.within(s, id);
        }
        id
    }

    /// Only inside a rounded rectangle, or all of it.
    fn clip(&mut self, s: &mut Scene, id: u32) {
        let clip = if self.below(3) == 0 { None } else { Some((self.rect(s), self.below(20))) };
        s.set_clip(id, clip);
    }

    /// Only in some parts of the screen, or everywhere.
    fn within(&mut self, s: &mut Scene, id: u32) {
        let mut parts = Region::from_rect(self.rect(s).bounds(&self.rect(s)));
        for _ in 0..self.below(4) {
            let r = self.rect(s);
            parts.subtract(r);
        }
        let within = (self.below(3) > 0).then(|| Region::exactly(parts.rects().to_vec()));
        s.set_within(id, within);
    }

    fn glass(&mut self, s: &mut Scene, id: u32) {
        let Some(l) = s.layer(id).map(|l| l.rect) else { return };
        let glass = match self.below(4) {
            0 => Rect::EMPTY,
            1 => Rect::new(0, 0, l.width(), l.height()),
            _ => Rect::new(self.from(0, 5), 0, l.width() - self.from(0, 5), self.from(1, l.height() + 1)),
        };
        s.set_glass(id, glass);
    }

    /// Changes something of the scene, whose layers are `ids`.
    pub fn change(&mut self, s: &mut Scene, ids: &mut Vec<u32>) {
        if ids.len() < 3 || self.below(4) == 0 && ids.len() < 12 {
            ids.push(self.layer(s));
            return;
        }
        let id = self.pick(ids);
        match self.below(16) {
            0 => {
                let r = self.rect(s);
                s.move_to(id, r.x0, r.y0);
            }
            1 => _ = s.set_opacity(id, self.pick(&[0, 40, 128, 200, 255])),
            2 => _ = s.set_radius(id, self.below(20)),
            3 => _ = if self.below(2) == 0 { s.raise(id) } else { s.lower(id) },
            4 => _ = s.set_visible(id, self.below(3) != 0),
            5 => {
                s.remove(id);
                ids.retain(|&i| i != id);
            }
            6..=8 => {
                let (r, c) = (Rect::new(self.from(0, 40), self.from(0, 30), self.from(1, 30), self.from(1, 25)), self.color());
                if let Some(image) = s.image_mut(id) {
                    image.fill_rect(r, if image.opaque { c | 0xFF00_0000 } else { c });
                    s.damage_content(id, r);
                }
            }
            9 => {
                let r = self.rect(s);
                let content = self.content(r.width(), r.height());
                s.set_rect(id, r);
                s.set_content(id, content);
            }
            10 | 11 => self.glass(s, id),
            12 => self.clip(s, id),
            14 => self.within(s, id),
            13 => _ = s.set_dest(id, if self.below(3) == 0 { None } else { Some(self.rect(s)) }),
            _ => {
                let r = self.rect(s);
                s.set_dest(id, None);
                s.set_rect(id, r);
            }
        }
    }
}
