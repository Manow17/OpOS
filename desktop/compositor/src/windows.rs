//! Windows of the kernel's window manager as layers of the scene.
//!
//! The kernel publishes the scene: the visible top-level windows that have
//! surfaces, bottom first, each with its rectangle on the screen, its
//! surface's generation (a new one after each resize), whether its program
//! has drawn into it yet, and the rectangles drawn since the last look
//! (`OpReadScene`, which waits for the scene to change). A window becomes a
//! layer once it has been drawn into; the compositor maps the surface
//! read-only (`OpMapSurface`) and keeps a copy of its pixels as the layer's
//! image, updated rectangle by rectangle as the program reports them.
//! GDI leaves the alpha byte of the pixels it draws at 0, so the copy makes
//! every pixel opaque. A resized window keeps showing its old pixels until
//! the new surface has been drawn into, so nothing flashes.

use crate::sys;
use alloc::collections::BTreeMap;
use alloc::vec;
use alloc::vec::Vec;
use opos_gfx::{Content, Image, Rect, Scene};
use opos_winabi::gui::{self as abi, SceneHeader, SceneSurface, SceneWindow};

/// Room for windows in the first scene read (the buffer grows when a
/// scene has more).
const MAX_WINDOWS: usize = 256;
const STATUS_TIMEOUT: i32 = 0x102;
const STATUS_BUFFER_TOO_SMALL: i32 = 0xC000_0023u32 as i32;

struct Win {
    layer: u32,
    generation: u32,
    view: SceneSurface,
    rect: [i32; 4],
}

pub struct Windows {
    display: usize,
    serial: u64,
    wins: BTreeMap<u64, Win>,
    buf: Vec<SceneWindow>,
}

fn rect_of(r: [i32; 4]) -> Rect {
    Rect::from_edges(r[0], r[1], r[2], r[3])
}

/// Copies rectangle `r` (surface coordinates) of a surface into `img`,
/// opaque.
fn copy(view: &SceneSurface, img: &mut Image, r: Rect) {
    let room = Rect::new(0, 0, view.width.min(img.width as i32), view.height.min(img.height as i32));
    let r = r.intersect(&room);
    if r.is_empty() {
        return;
    }
    let w = img.width as usize;
    for y in r.y0..r.y1 {
        // SAFETY: the view is mapped and holds `height` rows of `stride`
        // bytes; x and y lie inside it.
        let src = unsafe { core::slice::from_raw_parts((view.base + y as u64 * view.stride as u64) as *const u32, view.width as usize) };
        let dst = &mut img.pixels[y as usize * w..y as usize * w + w];
        for x in r.x0 as usize..r.x1 as usize {
            dst[x] = src[x] | 0xFF00_0000;
        }
    }
}

/// Maps the surface of `hwnd` into this process.
fn map(display: usize, hwnd: u64) -> Option<SceneSurface> {
    let mut v = SceneSurface::default();
    // SAFETY: a valid out structure.
    let s = unsafe { sys::OpMapSurface(display, hwnd as usize, (&raw mut v).cast()) };
    (s >= 0 && v.base != 0).then_some(v)
}

fn unmap(v: &SceneSurface) {
    sys::unmap_view(v.base);
}

impl Windows {
    pub fn new(display: usize) -> Windows {
        Windows { display, serial: 0, wins: BTreeMap::new(), buf: vec![SceneWindow::default(); MAX_WINDOWS] }
    }

    /// How many windows are layers now.
    pub fn count(&self) -> usize {
        self.wins.len()
    }

    /// The rectangle of the first window that is a layer
    /// `[left, top, right, bottom]`, as the scene last showed it.
    pub fn first_rect(&self) -> Option<[i32; 4]> {
        self.wins.values().next().map(|w| w.rect)
    }

    /// Reads the scene, waiting up to `timeout` (an NT interval; None: no
    /// wait) for it to change, and applies it to `scene`. Returns whether
    /// anything changed.
    pub fn update(&mut self, scene: &mut Scene, timeout: Option<i64>) -> bool {
        let mut h = SceneHeader::default();
        let t = timeout.unwrap_or(0);
        let mut s;
        loop {
            // SAFETY: the header, the buffer's entries and the timeout.
            s = unsafe { sys::OpReadScene(self.display, self.serial, (&raw mut h).cast(), self.buf.as_mut_ptr().cast(), self.buf.len() as u32, &t) };
            // More windows than room: a larger buffer (the kernel kept
            // their damage).
            if s == STATUS_BUFFER_TOO_SMALL && (h.count as usize) > self.buf.len() {
                self.buf.resize(h.count as usize + MAX_WINDOWS, SceneWindow::default());
                continue;
            }
            break;
        }
        if s < 0 || s == STATUS_TIMEOUT {
            return false;
        }
        self.serial = h.serial;
        let list: Vec<SceneWindow> = self.buf[..(h.count as usize).min(self.buf.len())].to_vec();
        let mut changed = false;
        for e in &list {
            let drawn = e.flags & abi::SCENE_DRAWN != 0;
            let rect = rect_of(e.rect);
            match self.wins.get_mut(&e.hwnd) {
                Some(w) if w.generation == e.generation => {
                    if w.rect != e.rect {
                        scene.set_rect(w.layer, rect);
                        w.rect = e.rect;
                        changed = true;
                    }
                    let n = (e.damage_count as usize).min(abi::SCENE_DAMAGE);
                    if n > 0 {
                        let (layer, view) = (w.layer, w.view);
                        if let Some(img) = scene.image_mut(layer) {
                            for d in &e.damage[..n] {
                                copy(&view, img, rect_of(*d));
                            }
                        }
                        for d in &e.damage[..n] {
                            scene.damage_content(layer, rect_of(*d));
                        }
                        changed = true;
                    }
                }
                Some(w) => {
                    // A new surface (the window changed size): shown once
                    // it has been drawn into; until then the old one, where
                    // the window is now.
                    if !drawn {
                        if w.rect[0] != e.rect[0] || w.rect[1] != e.rect[1] {
                            let r = Rect::new(e.rect[0], e.rect[1], w.rect[2] - w.rect[0], w.rect[3] - w.rect[1]);
                            scene.set_rect(w.layer, r);
                            w.rect = [r.x0, r.y0, r.x1, r.y1];
                            changed = true;
                        }
                        continue;
                    }
                    let Some(view) = map(self.display, e.hwnd) else { continue };
                    let mut img = Image::new(view.width as u32, view.height as u32, 0xFF00_0000);
                    copy(&view, &mut img, Rect::new(0, 0, view.width, view.height));
                    unmap(&w.view);
                    scene.set_content(w.layer, Content::Image(img));
                    scene.set_rect(w.layer, rect);
                    w.view = view;
                    w.generation = view.generation;
                    w.rect = e.rect;
                    changed = true;
                }
                None => {
                    if !drawn {
                        continue;
                    }
                    let Some(view) = map(self.display, e.hwnd) else { continue };
                    let mut img = Image::new(view.width as u32, view.height as u32, 0xFF00_0000);
                    copy(&view, &mut img, Rect::new(0, 0, view.width, view.height));
                    let layer = scene.add(rect, Content::Image(img), 255, 0);
                    self.wins.insert(e.hwnd, Win { layer, generation: view.generation, view, rect: e.rect });
                    changed = true;
                }
            }
        }
        // Windows that went.
        let gone: Vec<u64> = self.wins.keys().copied().filter(|h| !list.iter().any(|e| e.hwnd == *h)).collect();
        for h in gone {
            if let Some(w) = self.wins.remove(&h) {
                scene.remove(w.layer);
                unmap(&w.view);
                changed = true;
            }
        }
        // The z-order: the window layers in the scene's order.
        let want: Vec<u32> = list.iter().filter_map(|e| self.wins.get(&e.hwnd).map(|w| w.layer)).collect();
        let have: Vec<u32> = scene.layers().iter().map(|l| l.id).filter(|id| want.contains(id)).collect();
        if want != have {
            for id in want {
                scene.raise(id);
            }
            changed = true;
        }
        changed
    }

    /// Removes every window layer (the views are unmapped).
    pub fn clear(&mut self, scene: &mut Scene) {
        for (_, w) in core::mem::take(&mut self.wins) {
            scene.remove(w.layer);
            unmap(&w.view);
        }
    }
}
