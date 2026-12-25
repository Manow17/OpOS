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
//! * A window inside another has its layer above that of the top-level window
//!   it is in, drawn only where the window is to be seen: its siblings above
//!   it and its own children keep what GDI drew. PLACES says where that is;
//!   it is asked whenever the scene was read.
//! * A picture that has not the client area's size is stretched over it, as
//!   Windows does by default: a window can be sized faster than its program
//!   makes new pictures.
//! * The layer follows the body: its place, the scaling and fading of the
//!   animations, and whether it is seen. A window that closes takes its last
//!   picture along until its body is gone.
//! * The picture's alpha does not count, as in a window on Windows.
//! * A program that hangs or dies is nothing special: the kernel goes on
//!   showing the last picture that was ready, until the window goes.

pub mod check;
pub mod device;

use alloc::vec::Vec;
use check::{Check, Seen};
use device::{Device, View};
use opos_gfx::{Content, Frame, Rect, Region, Scene};
use opos_winabi::gpu::{self as abi, MAX_BUFFERS, Shown};

#[link(name = "win32u", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtUserWindowText(hwnd: usize, op: usize, buffer: usize, len: usize, out: usize) -> i32;
}

/// A top-level window, as the kernel's scene last showed it.
pub struct Root {
    pub window: u64,
    /// It has a chain itself.
    pub chain: bool,
    /// Its body's layer, whose place, scaling and opacity the pictures
    /// follow (`Layer::rect`, `dest`, `opacity`).
    pub body: u32,
    /// The window, and its client area, on the screen.
    pub rect: Rect,
    pub client: Rect,
    pub minimized: bool,
}

/// Where a window's picture belongs.
#[derive(Clone)]
struct Place {
    window: u64,
    /// The top-level window it is in, or is.
    root: u64,
    body: u32,
    /// The client area on the screen, and where the body was then.
    client: Rect,
    at: Rect,
    /// What is seen of a window inside another; None: all.
    within: Option<Vec<Rect>>,
}

/// A window's picture.
struct Over {
    place: Place,
    layer: u32,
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
    device: Option<Device>,
    /// The windows inside others that have one.
    children: Vec<(abi::Place, Vec<[i32; 4]>)>,
    /// Those of a top-level window before those inside it.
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
    /// Puts the layer where the body is, just above the layer `below`;
    /// whether anything moved. (Nothing is set that is so already: that would
    /// be damage.)
    fn follow(&self, scene: &mut Scene, below: u32) -> bool {
        let place = &self.place;
        let Some(at) = scene.layers().iter().position(|l| l.id == below) else { return false };
        let Some(body) = scene.layer(place.body) else { return false };
        let (dest, opacity, visible) = (body.dest, body.opacity, body.visible);
        // Not over the window's round lower corners, nor its border.
        let (around, radius) = body.corners();
        let clip = (radius > 0).then(|| (around.inflate(-1), radius - 1));
        // (A window on its way out may still move with its body.)
        let on_screen = |r: &Rect| through(r.offset(body.rect.x0 - place.at.x0, body.rect.y0 - place.at.y0), body.rect, dest);
        let client = place.client.offset(body.rect.x0 - place.at.x0, body.rect.y0 - place.at.y0);
        let seen = on_screen(&place.client);
        let within = place.within.as_ref().map(|w| Region::exactly(w.iter().map(on_screen).collect()));
        let above = scene.layers().get(at + 1).map(|l| l.id);
        let rect = Rect::new(client.x0, client.y0, self.size.0 as i32, self.size.1 as i32);
        let dest = (seen != rect).then_some(seen);
        let Some(l) = scene.layer(self.layer) else { return false };
        let is = (l.rect == rect, l.dest == dest, l.opacity == opacity, l.visible == visible, l.clip == clip, l.within == within, above == Some(self.layer));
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
            scene.set_within(self.layer, within);
        }
        if !is.6 {
            match above {
                Some(id) => scene.place_below(self.layer, id),
                None => scene.raise(self.layer),
            };
        }
        is != (true, true, true, true, true, true, true)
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
        Chains { device: None, children: Vec::new(), overs: Vec::new(), known: Vec::new(), check: Check::new() }
    }

    /// The kernel's scene was read: so are the places inside its windows.
    pub fn read(&mut self) {
        if self.device.is_none() {
            self.device = Device::open();
        }
        self.children = self.device.as_ref().map(Device::places).unwrap_or_default();
    }

    /// Where pictures belong now: of `roots`, and inside them.
    fn places(&self, scene: &Scene, roots: &[Root]) -> Vec<Place> {
        let at = |body| scene.layer(body).map_or(Rect::EMPTY, |l| l.rect);
        let tops = roots.iter().filter(|r| r.chain);
        let mut all: Vec<Place> = tops.map(|r| Place { window: r.window, root: r.window, body: r.body, client: r.client, at: at(r.body), within: None }).collect();
        for (p, rects) in &self.children {
            let Some(r) = roots.iter().find(|r| r.window == p.root && !r.minimized) else { continue };
            let there = |r4: &[i32; 4]| Rect::from_edges(r4[0], r4[1], r4[2], r4[3]).offset(r.rect.x0, r.rect.y0);
            let client = there(&p.client);
            let seen: Vec<Rect> = rects.iter().map(there).collect();
            let within = (seen[..] != [client]).then_some(seen);
            all.push(Place { window: p.window, root: p.root, body: r.body, client, at: at(r.body), within });
        }
        all
    }

    /// Shows each window's picture that is due and takes away the layers
    /// of windows that have no chain any more. `roots`: the top-level
    /// windows. Returns whether the scene changed.
    pub fn update(&mut self, scene: &mut Scene, roots: &[Root]) -> bool {
        let places = self.places(scene, roots);
        if places.is_empty() && self.overs.is_empty() {
            return false;
        }
        let mut changed = false;
        for p in &places {
            changed |= self.picture(scene, p);
        }
        // (A stable order: each lies on the one before it on the same body.)
        self.overs.sort_by_key(|o| o.place.window != o.place.root);
        // Those that are not in the scene any more go with their bodies; one
        // that only lost its chain shows what GDI drew.
        let mut i = 0;
        while i < self.overs.len() {
            let o = &mut self.overs[i];
            if !places.iter().any(|p| p.window == o.place.window) {
                let window = o.place.window;
                if !o.leaves {
                    o.leaves = if window == o.place.root {
                        let hidden = self.device.as_ref().is_some_and(|d| d.shown(window).is_some());
                        hidden || !exists(window)
                    } else {
                        // It goes with the window it is in, or alone at once.
                        roots.iter().find(|r| r.window == o.place.root).is_none_or(|r| r.minimized)
                    };
                }
                if !o.leaves || scene.layer(o.place.body).is_none() {
                    scene.remove(o.layer);
                    self.overs.remove(i);
                    changed = true;
                    continue;
                }
            }
            let body = self.overs[i].place.body;
            let below = self.overs[..i].iter().rfind(|o| o.place.body == body).map_or(body, |o| o.layer);
            changed |= self.overs[i].follow(scene, below);
            i += 1;
        }
        changed
    }

    /// Asks for the picture of one window, and shows it if it is another.
    fn picture(&mut self, scene: &mut Scene, p: &Place) -> bool {
        let Some(device) = &self.device else { return false };
        let i = self.overs.iter().position(|o| o.place.window == p.window);
        if let Some(i) = i {
            let o = &mut self.overs[i];
            (o.place, o.leaves) = (p.clone(), false);
        }
        // (None: the chain went since the scene was read; the next one says
        // so.)
        let Some(s) = device.shown(p.window) else { return false };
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
                let rect = Rect::new(p.client.x0, p.client.y0, s.width as i32, s.height as i32);
                let layer = scene.add(rect, Content::Frame(frame), 0, 0);
                self.overs.push(Over { place: p.clone(), layer, chain: s.chain, serial: s.serial, size, leaves: false });
            }
        }
        true
    }

    /// The layers of the pictures in the top-level window `root`, which stay
    /// just above its body, the lowest first.
    pub fn layers(&self, root: u64) -> impl Iterator<Item = u32> + '_ {
        self.overs.iter().filter(move |o| o.place.root == root && !o.leaves).map(|o| o.layer)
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
