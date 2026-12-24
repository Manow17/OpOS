//! Chains: the pictures that programs present whole for their windows
//! (`opos_winabi::gpu`: CHAIN, PRESENT; Phase 8, piece 15).
//!
//! A window that has one gets a layer just above its body's, over its client
//! area, whose content is the picture due (`Content::Frame`). SHOWN says
//! which that is and what changed, LOOK gives its section, which stays
//! mapped until the chain has gone. Nothing is copied: the renderer reads
//! the pictures where the program drew them, and RELEASE gives each back
//! once no renderer reads it and another shows.
//!
//! * A picture that has not the client area's size is stretched over it, as
//!   Windows does by default: a window can be sized faster than its program
//!   makes new pictures.
//! * The layer follows the body: its place, the scaling and fading of the
//!   animations, and whether it is seen. A window that closes takes its last
//!   picture along until its body is gone.
//! * The picture's alpha does not count, as in a window on Windows.
//! * A program that hangs or dies is nothing special: the kernel goes on
//!   showing the last picture that was ready, until the window goes.

mod check;
mod device;

use alloc::vec::Vec;
use check::{Check, Seen};
use device::{Device, View};
use opos_gfx::{Content, Frame, Rect, Scene};
use opos_winabi::gpu::{MAX_BUFFERS, Shown};

#[link(name = "win32u", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtUserWindowText(hwnd: usize, op: usize, buffer: usize, len: usize, out: usize) -> i32;
}

/// A window with a chain, as the kernel's scene last showed it.
pub struct Place {
    pub window: u64,
    #[allow(dead_code)] // SHOWN has the newest
    pub chain: u32,
    /// Its body's layer, whose place, scaling and opacity the picture
    /// follows (`Layer::rect`, `dest`, `opacity`).
    pub body: u32,
    /// Its client area on the screen.
    pub client: Rect,
}

/// A window's picture.
struct Over {
    window: u64,
    body: u32,
    layer: u32,
    /// The client area on the screen, and where its body was then.
    client: Rect,
    at: Rect,
    /// Of the picture.
    chain: u32,
    serial: u64,
    size: (u32, u32),
    /// The window went, or is hidden: its body is on its way out.
    leaves: bool,
}

/// A chain some of whose pictures the compositor has.
struct Known {
    chain: u32,
    views: [Option<View>; MAX_BUFFERS],
    /// Those not given back yet, oldest first.
    held: Vec<(Frame, Option<Seen>)>,
}

pub struct Chains {
    /// Opened with the first chain.
    device: Option<Device>,
    overs: Vec<Over>,
    known: Vec<Known>,
    check: Check,
}

/// Where `r` is while the layer at `rect` is drawn into `dest`.
fn through(r: Rect, rect: Rect, dest: Option<Rect>) -> Rect {
    let Some(d) = dest else { return r };
    let along = |v: i32, from: i32, size: i32, to: i32, new: i32| to + ((i64::from(v - from) * i64::from(new) + i64::from(size) / 2).div_euclid(i64::from(size.max(1)))) as i32;
    let x = |v| along(v, rect.x0, rect.width(), d.x0, d.width());
    let y = |v| along(v, rect.y0, rect.height(), d.y0, d.height());
    Rect::from_edges(x(r.x0), y(r.y0), x(r.x1), y(r.y1))
}

impl Known {
    /// The picture `s` names, mapped.
    fn frame(&mut self, device: &Device, s: &Shown) -> Option<Frame> {
        let view = self.views.get_mut(s.buffer as usize)?;
        if view.is_none() {
            *view = device.look(s.chain, s.buffer);
        }
        let v = view.as_ref()?;
        // (The kernel has checked it; a mistake here would read elsewhere.
        // The renderer draws formats of four bytes a pixel.)
        let rows = u64::from(s.stride) * u64::from(s.height.checked_sub(1)?);
        let end = s.offset.checked_add(rows)?.checked_add(u64::from(s.width) * 4)?;
        if end > v.size {
            return None;
        }
        // SAFETY: inside the view.
        let base = unsafe { v.base.add(s.offset as usize) }.cast();
        Some(Frame {
            base,
            width: s.width,
            height: s.height,
            stride: s.stride,
            format: s.format,
            section: v.section as u64,
            offset: s.offset,
            opaque: true,
            chain: s.chain,
            buffer: s.buffer,
            serial: s.serial,
        })
    }
}

impl Over {
    /// Puts the layer where the body is, just above it; whether anything
    /// moved. (Nothing is set that is so already: that would be damage.)
    fn follow(&self, scene: &mut Scene) -> bool {
        let Some(at) = scene.layers().iter().position(|l| l.id == self.body) else { return false };
        let body = &scene.layers()[at];
        let (dest, opacity, visible) = (body.dest, body.opacity, body.visible);
        // Not over the window's round lower corners, nor its border.
        let (around, radius) = body.corners();
        let clip = (radius > 0).then(|| (around.inflate(-1), radius - 1));
        // (A window on its way out may still move with its body.)
        let client = self.client.offset(body.rect.x0 - self.at.x0, body.rect.y0 - self.at.y0);
        let seen = through(client, body.rect, dest);
        let above = scene.layers().get(at + 1).map(|l| l.id);
        let rect = Rect::new(client.x0, client.y0, self.size.0 as i32, self.size.1 as i32);
        let dest = (seen != rect).then_some(seen);
        let Some(l) = scene.layer(self.layer) else { return false };
        let is = (l.rect == rect, l.dest == dest, l.opacity == opacity, l.visible == visible, l.clip == clip, above == Some(self.layer));
        if !is.0 {
            scene.set_rect(self.layer, rect);
        }
        if !is.1 {
            scene.set_dest(self.layer, dest);
        }
        if !is.2 {
            scene.set_opacity(self.layer, opacity);
        }
        if !is.3 {
            scene.set_visible(self.layer, visible);
        }
        if !is.4 {
            scene.set_clip(self.layer, clip);
        }
        if !is.5 {
            match above {
                Some(id) => scene.place_below(self.layer, id),
                None => scene.raise(self.layer),
            };
        }
        is != (true, true, true, true, true, true)
    }
}

/// Whether the kernel still has the window.
fn exists(window: u64) -> bool {
    let (mut text, mut len) = ([0u16; 2], 0u64);
    // SAFETY: a buffer of 2 units and an out length.
    unsafe { NtUserWindowText(window as usize, 0, text.as_mut_ptr() as usize, text.len(), (&raw mut len) as usize) >= 0 }
}

impl Chains {
    pub fn new() -> Chains {
        Chains { device: None, overs: Vec::new(), known: Vec::new(), check: Check::new() }
    }

    /// Shows each window's picture that is due and takes away the layers
    /// of windows that have no chain any more. `windows`: all that have
    /// one. Returns whether the scene changed.
    pub fn update(&mut self, scene: &mut Scene, windows: &[Place]) -> bool {
        if windows.is_empty() && self.overs.is_empty() {
            return false;
        }
        let mut changed = false;
        for w in windows {
            changed |= self.picture(scene, w);
        }
        // Those that are not in the scene any more go with their bodies; one
        // that only lost its chain shows what GDI drew.
        let mut i = 0;
        while i < self.overs.len() {
            let o = &mut self.overs[i];
            if !windows.iter().any(|w| w.window == o.window) {
                if !o.leaves {
                    let hidden = self.device.as_ref().is_some_and(|d| d.shown(o.window).is_some());
                    o.leaves = hidden || !exists(o.window);
                }
                if !o.leaves || scene.layer(o.body).is_none() {
                    scene.remove(o.layer);
                    self.overs.remove(i);
                    changed = true;
                    continue;
                }
            }
            changed |= self.overs[i].follow(scene);
            i += 1;
        }
        changed
    }

    /// Asks for the picture of one window, and shows it if it is another.
    fn picture(&mut self, scene: &mut Scene, w: &Place) -> bool {
        if self.device.is_none() {
            self.device = Device::open();
        }
        let Some(device) = &self.device else { return false };
        let at = scene.layer(w.body).map_or(Rect::EMPTY, |l| l.rect);
        let i = self.overs.iter().position(|o| o.window == w.window);
        if let Some(i) = i {
            let o = &mut self.overs[i];
            (o.body, o.client, o.at, o.leaves) = (w.body, w.client, at, false);
        }
        // (None: the chain went since the scene was read; the next one says
        // so.)
        let Some(s) = device.shown(w.window) else { return false };
        if i.is_some_and(|i| (self.overs[i].chain, self.overs[i].serial) == (s.chain, s.serial)) {
            return false;
        }
        let known = match self.known.iter().position(|k| k.chain == s.chain) {
            Some(k) => &mut self.known[k],
            None => {
                self.known.push(Known { chain: s.chain, views: Default::default(), held: Vec::new() });
                let last = self.known.len() - 1;
                &mut self.known[last]
            }
        };
        let Some(frame) = known.frame(device, &s) else { return false };
        known.held.push((frame, self.check.begin(&frame)));
        let size = (s.width, s.height);
        match i {
            Some(i) => {
                let o = &mut self.overs[i];
                // What changed is said of the chain's own pictures.
                let count = if o.chain == s.chain { s.count as usize } else { 0 };
                let damage: Vec<Rect> = s.damage[..count.min(s.damage.len())].iter().map(|r| Rect::from_edges(r[0], r[1], r[2], r[3])).collect();
                (o.chain, o.serial, o.size) = (s.chain, s.serial, size);
                scene.set_frame(o.layer, frame, &damage);
            }
            None => {
                let rect = Rect::new(w.client.x0, w.client.y0, s.width as i32, s.height as i32);
                let layer = scene.add(rect, Content::Frame(frame), 0, 0);
                self.overs.push(Over { window: w.window, body: w.body, layer, client: w.client, at, chain: s.chain, serial: s.serial, size, leaves: false });
            }
        }
        true
    }

    /// The layer of `window`'s picture, which stays just above its body.
    pub fn layer(&self, window: u64) -> Option<u32> {
        self.overs.iter().find(|o| o.window == window && !o.leaves).map(|o| o.layer)
    }

    /// After a frame: `released` tells the newest present of a chain that
    /// is no longer read; up to there, but never the one that shows, the
    /// kernel gets them back.
    pub fn release(&mut self, released: &dyn Fn(u32) -> u64) {
        let Some(device) = &self.device else { return };
        let had = !self.known.is_empty();
        let (overs, check) = (&self.overs, &mut self.check);
        self.known.retain_mut(|k| {
            let shows = overs.iter().find(|o| o.chain == k.chain).map(|o| o.serial);
            let free = released(k.chain).min(shows.map_or(u64::MAX, |s| s - 1));
            for (f, seen) in &mut k.held {
                check.on_screen(f, seen);
            }
            let n = k.held.iter().take_while(|(f, _)| f.serial <= free).count();
            let mut last = None;
            for (f, seen) in k.held.drain(..n) {
                check.end(&f, seen);
                last = Some(f.serial);
            }
            if let Some(serial) = last {
                device.release(k.chain, shows.map_or(serial, |s| free.min(s - 1)));
            }
            shows.is_some() || !k.held.is_empty()
        });
        if had && self.known.is_empty() {
            self.check.report();
        }
    }

    /// The desktop ends, perhaps while a closing window still shows its
    /// picture: what the checks have found is said now.
    pub fn end(&mut self) {
        self.check.report();
    }
}
