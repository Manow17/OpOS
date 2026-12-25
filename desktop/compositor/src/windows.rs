//! Windows of the kernel's window manager as layers of the scene, in the
//! dark glass theme.
//!
//! The kernel publishes the scene: the visible top-level windows that have
//! surfaces, bottom first, each with its window and client rectangles,
//! styles, what its frame shows (active, a caption button held down), a
//! serial of its text, its surface's generation (a new one after each
//! resize), whether its program has drawn into it yet, and the rectangles
//! drawn since the last look (`OpReadScene`, which waits for the scene to
//! change). A window becomes layers once it has been drawn into: its
//! shadow and its body (see `theme.rs`). The compositor maps the surface
//! read-only (`OpMapSurface`) and copies what lies inside the frame into
//! the body, rectangle by rectangle as the program reports them; GDI leaves
//! the alpha byte at 0, so the copy (which the compositor's threads share)
//! makes those pixels opaque. The frame
//! and caption are drawn by the theme. A resized window keeps showing its
//! old pixels until the new surface has been drawn into, so nothing
//! flashes.
//!
//! The compositor also does what the theme does on its own: it lights the
//! caption button under the cursor (as Windows's DWM does, without telling
//! the program), and it animates: a window opens (grows from 94 % and
//! fades in), closes or hides (shrinks and fades out, its last pixels
//! kept for that), minimizes (flies to the dock's place and fades) and is
//! restored (the reverse). Animations are counted in frames of the frame
//! clock (`opos_gfx::anim`), so frame `n` of one always looks the same.
//!
//! The desktop shell's windows (opshell.exe: the dock, the launcher,
//! toasts) are ordinary windows that ask to be shown differently
//! (NtUserShell SH_SET_COMPOSE, as a layered window with DWM attributes
//! would on Windows): their pixels keep their own alpha
//! (premultiplied), what is behind them is blurred, they have rounded
//! corners and a shadow of that radius, and they appear and go their own
//! way (rise from the bottom edge, slide in from the right, pop). A window
//! minimizes to and is restored from where the dock says its icon is
//! (SH_SET_MIN_RECT), and while user32's move loop drags a window to a
//! snap zone the compositor shows where it would go: a glass preview
//! under the window that grows from it.

use crate::chains::{Chains, Root};
use crate::cpu;
use crate::display::Display;
use crate::sys;
use crate::theme::{self, Geometry, Look, Painter, rect_of};
use alloc::vec;
use alloc::vec::Vec;
use core::mem;
use opos_gfx::anim::{self, Anim, Ease, ONE};
use opos_gfx::share::{self, Parts};
use opos_gfx::{Content, Image, Rect, Scene, pixel};
use opos_winabi::gui::{self as abi, SceneHeader, SceneSurface, SceneWindow};
use opos_winabi::theme as t;
use opos_winabi::user as ua;

/// Room for windows in the first scene read (the buffer grows when a
/// scene has more).
const MAX_WINDOWS: usize = 256;
const STATUS_TIMEOUT: i32 = 0x102;
const STATUS_BUFFER_TOO_SMALL: i32 = 0xC000_0023u32 as i32;
const WS_DISABLED: u32 = 0x0800_0000;

#[link(name = "win32u", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtUserWindowText(hwnd: usize, op: usize, buffer: usize, len: usize, out: usize) -> i32;
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Open,
    Minimize,
    Restore,
}

#[derive(Clone, Copy, Debug)]
struct Motion {
    kind: Kind,
    anim: Anim,
}

struct Win {
    hwnd: u64,
    body: u32,
    shadow: Option<u32>,
    generation: u32,
    view: SceneSurface,
    /// The scene entry last applied, and what it makes.
    e: SceneWindow,
    geo: Geometry,
    look: Look,
    title: Vec<u16>,
    text_serial: Option<u32>,
    hover: u8,
    motion: Option<Motion>,
    /// Shown minimized: its layers are hidden (after the animation).
    minimized: bool,
    /// The snap preview shown under it while it is dragged.
    preview: Option<Preview>,
    /// How many times the program's pixels were copied in (the test
    /// scenes wait for a window to be drawn again).
    updates: u32,
}

/// A snap preview: a glass layer growing from the window to where it
/// would go.
struct Preview {
    layer: u32,
    to: Rect,
    from: Rect,
    /// It fades in (a new preview; a moved one is shown already).
    fade: bool,
    anim: Anim,
}

/// A window that went, closing.
struct Ghost {
    body: u32,
    shadow: Option<u32>,
    visible: Rect,
    /// The corner radius of its shadow (None: it casts none).
    shadow_r: Option<u32>,
    cast: Cast,
    /// How it goes (`user::TRANSITION_*`).
    transition: u32,
    anim: Anim,
}

/// The transition of compose value `c` (`user::TRANSITION_*`).
fn transition(c: u32) -> u32 {
    (c >> ua::CA_TRANSITION_SHIFT) & 0xFF
}

/// The corner radius a window's body is drawn with.
fn body_radius(g: &Geometry, c: u32) -> u32 {
    match (c >> ua::CA_RADIUS_SHIFT) & 0xFF {
        0 => g.radius(),
        r => r,
    }
}

/// The corner radius of the shadow a window casts (None: it casts none).
fn shadow_radius(g: &Geometry, c: u32) -> Option<u32> {
    if c & ua::CA_SHADOW != 0 {
        Some(body_radius(g, c))
    } else {
        g.rounded.then_some(t::WINDOW_RADIUS)
    }
}

/// Frames of opening and of closing with transition `tr`.
fn frames(tr: u32, opening: bool) -> u32 {
    match (tr, opening) {
        (ua::TRANSITION_RISE, _) => t::RISE_FRAMES,
        (ua::TRANSITION_SLIDE, true) => t::SLIDE_IN_FRAMES,
        (ua::TRANSITION_SLIDE, false) => t::SLIDE_OUT_FRAMES,
        (ua::TRANSITION_POP, true) => t::POP_IN_FRAMES,
        (ua::TRANSITION_POP, false) => t::POP_OUT_FRAMES,
        (_, true) => t::OPEN_FRAMES,
        (_, false) => t::CLOSE_FRAMES,
    }
}

/// How a shell window of transition `tr` is drawn `t_` of the way in (0:
/// gone, ONE: in place) on `screen`: risen from below the bottom edge,
/// slid in from the right edge, or popped (grown a little and risen a
/// little); faded in.
fn appear(tr: u32, visible: Rect, screen: Rect, t_: u32) -> (Rect, u8) {
    let op = anim::mix(0, 255, t_) as u8;
    let rest = u64::from(ONE - t_.min(ONE));
    let by = |d: i32| ((d.max(0) as u64 * rest) >> 16) as i32;
    match tr {
        ua::TRANSITION_RISE => (visible.offset(0, by(screen.y1 - visible.y0)), op),
        ua::TRANSITION_SLIDE => (visible.offset(by(screen.x1 - visible.x0), 0), op),
        _ => {
            let s = t::POP_SCALE + (((ONE - t::POP_SCALE) as u64 * u64::from(t_)) >> 16) as u32;
            let (cx, cy) = ((visible.x0 + visible.x1) / 2, (visible.y0 + visible.y1) / 2);
            (anim::scale_about(visible, s, cx, cy).offset(0, by(t::POP_RISE)), op)
        }
    }
}

pub struct Windows {
    display: usize,
    serial: u64,
    wins: Vec<Win>,
    ghosts: Vec<Ghost>,
    buf: Vec<SceneWindow>,
    painter: Painter,
    screen: Rect,
    /// The frame the animations are at.
    frame: u64,
    /// The cursor: where, and whether a button is held.
    cursor: Option<(i32, i32, bool)>,
    /// The desktop's settings (`user::DS_*`) as the last scene had them.
    desktop: u32,
    /// The pictures windows present whole, over their bodies.
    chains: Chains,
}

/// Copies rectangle `r` (surface coordinates) of a surface into `img` at
/// `r` moved by (dx, dy), within `room` (image coordinates): opaque, or
/// with the pixels' own alpha if `alpha`.
fn copy(view: &SceneSurface, img: &mut Image, r: Rect, dx: i32, dy: i32, room: Rect, alpha: bool) {
    let r = r.intersect(&Rect::new(0, 0, view.width, view.height)).intersect(&room.offset(-dx, -dy));
    let r = r.intersect(&Rect::new(-dx, -dy, img.width as i32, img.height as i32));
    if r.is_empty() {
        return;
    }
    let w = img.width as usize;
    let fill = if alpha { 0 } else { 0xFF00_0000 };
    let (rows, columns) = (r.height() as usize, (r.x0 + dx) as usize..(r.x1 + dx) as usize);
    let crew = cpu::crew();
    let n = share::jobs(crew, r.area()).min(rows);
    let bands: Parts<_> = share::cut(&mut img.pixels[(r.y0 + dy) as usize * w..], (0..n).map(|i| share::piece(rows, i, n)), w).collect();
    let first = view.base + r.y0 as u64 * view.stride as u64 + r.x0 as u64 * 4;
    crew.run(n, &|i| {
        let (rows, pixels) = bands.take(i);
        for (y, row) in rows.zip(pixels.chunks_exact_mut(w)) {
            // SAFETY: the view is mapped and holds `height` rows of `stride`
            // bytes; the rectangle lies inside it.
            unsafe { pixel::read(&mut row[columns.clone()], (first + y as u64 * view.stride as u64) as *const u32, fill) };
        }
    });
}

/// How a shadow looks: the active window's (else an inactive one's), in
/// the light mode's strength (else the dark mode's).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Cast {
    active: bool,
    light: bool,
}

impl Win {
    /// Its shadow: the active window's (the shell's floating windows
    /// always cast that one), in its look's mode.
    fn cast(&self) -> Cast {
        Cast { active: self.look.active || self.e.compose & ua::CA_SHADOW != 0, light: self.look.light }
    }

    fn alpha(&self) -> bool {
        self.e.compose & ua::CA_ALPHA != 0
    }
}

/// Maps the surface of `hwnd` into this process.
fn map(display: usize, hwnd: u64) -> Option<SceneSurface> {
    let mut v = SceneSurface::default();
    // SAFETY: a valid out structure.
    let s = unsafe { sys::OpMapSurface(display, hwnd as usize, (&raw mut v).cast()) };
    if s < 0 || v.base == 0 {
        return None;
    }
    // Its pages come with their first touch, one at a time for the whole
    // process: threads that copy from it at once would only wait for each
    // other.
    for at in (0..v.height as u64 * v.stride as u64).step_by(4096) {
        // SAFETY: inside the view, which is mapped.
        unsafe { ((v.base + at) as *const u32).read_volatile() };
    }
    Some(v)
}

fn unmap(v: &SceneSurface) {
    sys::unmap_view(v.base);
}

/// The window's text (its caption).
fn window_text(hwnd: u64) -> Vec<u16> {
    let mut buf = vec![0u16; 256];
    let mut len = 0u64;
    // SAFETY: a buffer of 256 units and an out length.
    let s = unsafe { NtUserWindowText(hwnd as usize, 0, buf.as_mut_ptr() as usize, buf.len(), (&raw mut len) as usize) };
    if s < 0 {
        return Vec::new();
    }
    buf.truncate((len as usize).min(256));
    buf
}

/// Where a window is drawn at progress `t` of a motion from `a` to `b`,
/// and how opaque (`tr`: its transition; `screen`: where it comes from).
fn pose(kind: Kind, tr: u32, visible: Rect, dock: Rect, screen: Rect, a: &Anim, frame: u64) -> (Rect, u8) {
    let raw = Anim { ease: Ease::Linear, ..*a }.at(frame);
    let t_ = a.at(frame);
    match kind {
        Kind::Open if tr != ua::TRANSITION_WINDOW => appear(tr, visible, screen, t_),
        Kind::Open => {
            let s = t::OPEN_SCALE + (((ONE - t::OPEN_SCALE) as u64 * u64::from(t_)) >> 16) as u32;
            let (cx, cy) = ((visible.x0 + visible.x1) / 2, (visible.y0 + visible.y1) / 2);
            (anim::scale_about(visible, s, cx, cy), anim::mix(0, 255, t_) as u8)
        }
        Kind::Minimize => {
            let fade = ((u64::from(raw) * u64::from(raw)) >> 16) as u32;
            (anim::mix_rect(visible, dock, t_), anim::mix(255, 0, fade) as u8)
        }
        Kind::Restore => (anim::mix_rect(dock, visible, t_), anim::mix(0, 255, raw) as u8),
    }
}

/// Poses a window's layers: drawn into `dest` (its visible rectangle:
/// unscaled) at `opacity`, its shadow (of corner radius `shadow_r`)
/// following.
#[allow(clippy::too_many_arguments)]
fn place(scene: &mut Scene, body: u32, shadow: Option<u32>, visible: Rect, shadow_r: Option<u32>, cast: Cast, dest: Rect, opacity: u8) {
    let d = if dest == visible { None } else { Some(dest) };
    if scene.layer(body).is_some_and(|l| l.dest != d) {
        scene.set_dest(body, d);
    }
    if scene.layer(body).is_some_and(|l| l.opacity != opacity) {
        scene.set_opacity(body, opacity);
    }
    if let Some(sid) = shadow {
        set_shadow(scene, sid, dest, shadow_r, cast);
        if scene.layer(sid).is_some_and(|l| l.opacity != opacity) {
            scene.set_opacity(sid, opacity);
        }
    }
}

/// Gives a shadow layer the shadow of a window drawn at `visible`.
fn set_shadow(scene: &mut Scene, sid: u32, visible: Rect, shadow_r: Option<u32>, cast: Cast) {
    let Some((r, sh)) = theme::shadow(visible, shadow_r, cast.active, cast.light) else {
        if scene.layer(sid).is_some_and(|l| l.visible) {
            scene.set_visible(sid, false);
        }
        return;
    };
    let same = scene.layer(sid).is_some_and(|l| l.rect == r && matches!(l.content, Content::Shadow(s) if s == sh));
    if !same {
        scene.set_rect(sid, r);
        scene.set_content(sid, Content::Shadow(sh));
    }
    if scene.layer(sid).is_some_and(|l| !l.visible) {
        scene.set_visible(sid, true);
    }
}

impl Windows {
    pub fn new(display: usize, screen: Rect) -> Windows {
        Windows {
            display,
            serial: 0,
            wins: Vec::new(),
            ghosts: Vec::new(),
            buf: vec![SceneWindow::default(); MAX_WINDOWS],
            painter: Painter::new(),
            screen,
            frame: 0,
            cursor: None,
            desktop: 0,
            chains: Chains::new(),
        }
    }

    /// The screen has another size: the next update places every window
    /// on it.
    #[allow(dead_code)] // The change of the mode's (Phase 8, piece 23).
    pub fn resize(&mut self, screen: [i32; 4]) {
        self.screen = rect_of(screen);
        self.serial = 0;
    }

    /// After a frame: gives back the chains' pictures `d`'s renderer no
    /// longer reads.
    pub fn release(&mut self, d: &Display) {
        self.chains.release(&|chain| d.released(chain));
    }

    /// Frames of an animation that takes `n` frames: one when the
    /// desktop's settings say windows go without animations.
    fn quick(&self) -> impl Fn(u32) -> u32 + use<> {
        let off = self.desktop & ua::DS_NO_ANIMATIONS != 0;
        move |n| if off { 1 } else { n }
    }

    /// The serial of the scene last read (OpWaitDesktop waits for the
    /// next).
    pub fn serial(&self) -> u64 {
        self.serial
    }

    /// How many windows are layers now.
    pub fn count(&self) -> usize {
        self.wins.len()
    }

    /// The rectangle of the first window that is a layer
    /// `[left, top, right, bottom]`, as the scene last showed it.
    pub fn first_rect(&self) -> Option<[i32; 4]> {
        self.wins.first().map(|w| w.e.rect)
    }

    /// The window rectangle (the kernel's, its sizing border included) of
    /// the window whose text starts with `title`.
    pub fn rect_of(&self, title: &str) -> Option<[i32; 4]> {
        self.find(title).map(|w| w.e.rect)
    }

    /// The window whose text starts with `title`.
    fn find(&self, title: &str) -> Option<&Win> {
        self.wins.iter().find(|w| {
            let t: Vec<u16> = title.encode_utf16().collect();
            w.title.starts_with(&t)
        })
    }

    /// The style of the window whose text starts with `title`.
    pub fn style_of(&self, title: &str) -> Option<u32> {
        self.find(title).map(|w| w.e.style)
    }

    /// The caption buttons drawn lit (hover) and pressed in the window
    /// whose text starts with `title` (hit-test codes).
    pub fn look_of(&self, title: &str) -> Option<(u8, u8)> {
        self.find(title).map(|w| (w.look.hover, w.look.pressed))
    }

    /// The middle of caption button `code` (HTMINBUTTON, HTMAXBUTTON,
    /// HTCLOSE) of the window whose text starts with `title`, on the
    /// screen.
    pub fn button_center(&self, title: &str, code: u8) -> Option<(i32, i32)> {
        let w = self.find(title)?;
        let b = match code {
            theme::HTMINBUTTON => w.geo.buttons.minimize,
            theme::HTMAXBUTTON => w.geo.buttons.maximize,
            _ => w.geo.buttons.close,
        }?;
        Some((w.geo.visible.x0 + (b[0] + b[2]) / 2, w.geo.visible.y0 + (b[1] + b[3]) / 2))
    }

    /// Whether a window is opening, closing, minimizing or being restored
    /// (or a snap preview growing).
    pub fn animating(&self) -> bool {
        !self.ghosts.is_empty() || self.wins.iter().any(|w| w.motion.is_some() || w.preview.as_ref().is_some_and(|p| !p.anim.done(self.frame)))
    }

    /// Whether the window whose text starts with `title` is being shown a
    /// snap preview, and where (what is seen of the window there).
    pub fn preview_of(&self, title: &str) -> Option<[i32; 4]> {
        self.find(title).and_then(|w| w.preview.as_ref()).map(|p| [p.to.x0, p.to.y0, p.to.x1, p.to.y1])
    }

    /// Whether a window whose text starts with `title` is shown (not
    /// minimized).
    pub fn shown(&self, title: &str) -> bool {
        self.find(title).is_some_and(|w| !w.minimized)
    }

    /// What is seen of the window whose text starts with `title` (the
    /// screen rectangle its body is drawn in), as the scene last showed
    /// it.
    pub fn visible_of(&self, title: &str) -> Option<Rect> {
        self.find(title).map(|w| w.geo.visible)
    }

    /// Where the window whose text starts with `title` minimizes to, as
    /// the dock said (empty: the default place).
    pub fn min_rect_of(&self, title: &str) -> Option<[i32; 4]> {
        self.find(title).map(|w| w.e.min_rect)
    }

    /// The client area's size of the window whose text starts with
    /// `title`, as the scene last showed it.
    pub fn client_size_of(&self, title: &str) -> Option<(i32, i32)> {
        self.find(title).map(|w| (w.e.client[2] - w.e.client[0], w.e.client[3] - w.e.client[1]))
    }

    /// The client area, on the screen, of the window whose text starts
    /// with `title`, as the scene last showed it.
    pub fn client_of(&self, title: &str) -> Option<[i32; 4]> {
        self.find(title).map(|w| w.e.client)
    }

    /// How many times the pixels of the window whose text starts with
    /// `title` were copied in since it appeared (each damage reported, and
    /// each new surface when its size changed).
    pub fn updates_of(&self, title: &str) -> Option<u32> {
        self.find(title).map(|w| w.updates)
    }

    /// The desktop's settings (`user::DS_*`) as the last scene had them.
    pub fn desktop(&self) -> u32 {
        self.desktop
    }

    /// The whole text of the window whose text starts with `title`.
    pub fn title_of(&self, title: &str) -> Option<alloc::string::String> {
        self.find(title).map(|w| alloc::string::String::from_utf16_lossy(&w.title))
    }

    /// Where minimized windows go by default: the middle of the bottom
    /// edge.
    fn dock(&self) -> Rect {
        let (w, h) = t::MINIMIZED_SIZE;
        let s = self.screen;
        Rect::new((s.x0 + s.x1) / 2 - w / 2, s.y1 - t::MINIMIZED_FROM_BOTTOM - h / 2, w, h)
    }

    /// Where window entry `e` minimizes to: its icon in the dock, or the
    /// default place.
    fn dock_of(&self, e: &SceneWindow) -> Rect {
        let r = rect_of(e.min_rect);
        if r.is_empty() { self.dock() } else { r }
    }

    /// Reads the scene, waiting up to `timeout` (an NT interval; None: no
    /// wait) for it to change, applies it to `scene`, and moves the
    /// animations to `frame`. Returns whether anything changed.
    pub fn update(&mut self, scene: &mut Scene, timeout: Option<i64>, frame: u64) -> bool {
        self.frame = frame;
        let mut changed = false;
        if let Some(list) = self.read(timeout) {
            changed |= self.apply(scene, &list);
            self.chains.read();
        }
        changed |= self.hover(scene);
        changed |= self.animate(scene);
        let root = |w: &Win| Root { window: w.hwnd, chain: w.e.chain != 0, body: w.body, rect: rect_of(w.e.rect), client: rect_of(w.e.client), minimized: w.minimized };
        let roots: Vec<Root> = self.wins.iter().map(root).collect();
        changed |= self.chains.update(scene, &roots);
        changed
    }

    /// The scene if it changed since the last look.
    fn read(&mut self, timeout: Option<i64>) -> Option<Vec<SceneWindow>> {
        let mut h = SceneHeader::default();
        let t_ = timeout.unwrap_or(0);
        let mut s;
        loop {
            // SAFETY: the header, the buffer's entries and the timeout.
            s = unsafe { sys::OpReadScene(self.display, self.serial, (&raw mut h).cast(), self.buf.as_mut_ptr().cast(), self.buf.len() as u32, &t_) };
            // More windows than room: a larger buffer (the kernel kept
            // their damage).
            if s == STATUS_BUFFER_TOO_SMALL && (h.count as usize) > self.buf.len() {
                self.buf.resize(h.count as usize + MAX_WINDOWS, SceneWindow::default());
                continue;
            }
            break;
        }
        if s < 0 || s == STATUS_TIMEOUT {
            return None;
        }
        self.serial = h.serial;
        self.desktop = h.desktop;
        Some(self.buf[..(h.count as usize).min(self.buf.len())].to_vec())
    }

    /// A clear body image for a window that has another size, in the memory
    /// of the one it shows where that is enough: a window being sized needs
    /// one each frame, and fresh memory costs more than drawing into it.
    fn recycled(scene: &mut Scene, body: u32, geo: &Geometry) -> Image {
        let (width, height) = (geo.visible.width().max(0) as u32, geo.visible.height().max(0) as u32);
        let n = width as usize * height as usize;
        let mut pixels = scene.image_mut(body).map(|img| mem::take(&mut img.pixels)).unwrap_or_default();
        if pixels.capacity() < n || pixels.capacity() / 4 > n {
            // Some more than it needs now: it may be growing.
            pixels = Vec::with_capacity(n + n / 4);
        }
        pixels.truncate(n);
        pixel::fill(&mut pixels, 0);
        pixels.resize(n, 0);
        Image { width, height, pixels, opaque: false }
    }

    /// Draws a window into `img`, its clear body image, from its surface:
    /// the frame drawn, the inside copied (with its own alpha if `alpha`).
    fn build(mut img: Image, painter: &mut Painter, geo: &Geometry, look: &Look, title: &[u16], view: &SceneSurface, alpha: bool) -> Image {
        let (dx, dy) = (geo.window.x0 - geo.visible.x0, geo.window.y0 - geo.visible.y0);
        copy(view, &mut img, Rect::new(0, 0, view.width, view.height), dx, dy, geo.inner, alpha);
        painter.frame(&mut img, geo, look, title);
        let all = Rect::new(0, 0, img.width as i32, img.height as i32);
        painter.rim_inside(&mut img, geo, look, all);
        img
    }

    /// Gives the body and shadow layers of `w` its geometry and how it is
    /// composed.
    fn shape(scene: &mut Scene, w: &Win) {
        let g = &w.geo;
        let c = w.e.compose;
        if scene.layer(w.body).is_some_and(|l| l.rect != g.visible) {
            scene.set_rect(w.body, g.visible);
        }
        let radius = body_radius(g, c);
        if scene.layer(w.body).is_some_and(|l| l.radius != radius) {
            scene.set_radius(w.body, radius);
        }
        let glass = if c & ua::CA_GLASS != 0 { Rect::new(0, 0, g.visible.width(), g.visible.height()) } else { g.caption };
        if scene.layer(w.body).is_some_and(|l| l.glass != glass) {
            scene.set_glass(w.body, glass);
        }
        scene.set_opaque(w.body, Some(if c & ua::CA_ALPHA != 0 { Rect::EMPTY } else { g.inner }));
        if let Some(sid) = w.shadow
            && w.motion.is_none()
        {
            set_shadow(scene, sid, g.visible, shadow_radius(g, c), w.cast());
        }
    }

    /// Shows, moves or takes away the snap preview of window `i` as entry
    /// `e` asks.
    fn preview(&mut self, scene: &mut Scene, i: usize, e: &SceneWindow) -> bool {
        let frame = self.frame;
        let quick = self.quick();
        let w = &mut self.wins[i];
        let want = rect_of(e.preview);
        match (&mut w.preview, want.is_empty()) {
            (None, true) => false,
            (Some(p), true) => {
                scene.remove(p.layer);
                w.preview = None;
                true
            }
            (Some(p), false) if p.to == want => false,
            (p, false) => {
                let from = match p {
                    Some(p) => scene.layer(p.layer).map_or(w.geo.visible, |l| l.screen_rect()),
                    None => w.geo.visible,
                };
                let layer = match p {
                    Some(p) => p.layer,
                    None => {
                        let id = scene.add(want, Content::Solid(pixel::premultiply(t::PREVIEW_TINT)), 0, t::WINDOW_RADIUS);
                        scene.place_below(id, w.shadow.unwrap_or(w.body));
                        id
                    }
                };
                scene.set_rect(layer, want);
                scene.set_glass(layer, Rect::new(0, 0, want.width(), want.height()));
                let fade = p.is_none();
                *p = Some(Preview { layer, to: want, from, fade, anim: Anim::new(frame, quick(t::PREVIEW_FRAMES), Ease::OutCubic) });
                true
            }
        }
    }

    fn apply(&mut self, scene: &mut Scene, list: &[SceneWindow]) -> bool {
        let mut changed = false;
        let frame = self.frame;
        let quick = self.quick();
        let screen = self.screen;
        for e in list {
            let dock = self.dock_of(e);
            let drawn = e.flags & abi::SCENE_DRAWN != 0;
            let geo = Geometry::of(e, screen);
            let Some(i) = self.wins.iter().position(|w| w.hwnd == e.hwnd) else {
                if !drawn || geo.minimized {
                    continue;
                }
                // A new window: it opens.
                let Some(view) = map(self.display, e.hwnd) else { continue };
                let title = window_text(e.hwnd);
                let look = Look::of(e, 0, self.desktop);
                let alpha = e.compose & ua::CA_ALPHA != 0;
                let img = Self::build(theme::body_image(&geo), &mut self.painter, &geo, &look, &title, &view, alpha);
                let body = scene.add(geo.visible, Content::Image(img), 0, body_radius(&geo, e.compose));
                let tr = transition(e.compose);
                let shadow = shadow_radius(&geo, e.compose).is_some().then(|| {
                    let sid = scene.add(geo.visible, Content::Solid(0), 0, 0);
                    scene.place_below(sid, body);
                    sid
                });
                let mut w = Win {
                    hwnd: e.hwnd,
                    body,
                    shadow,
                    generation: view.generation,
                    view,
                    e: *e,
                    geo,
                    look,
                    title,
                    text_serial: Some(e.text_serial),
                    hover: 0,
                    motion: (tr != ua::TRANSITION_NONE).then(|| Motion { kind: Kind::Open, anim: Anim::new(frame, quick(frames(tr, true)), Ease::OutCubic) }),
                    minimized: false,
                    preview: None,
                    updates: 0,
                };
                Self::shape(scene, &w);
                // Opening: drawn from the first frame of the motion.
                let (dest, op) = match w.motion {
                    Some(m) => pose(Kind::Open, tr, geo.visible, dock, screen, &m.anim, frame),
                    None => (geo.visible, 255),
                };
                place(scene, w.body, w.shadow, geo.visible, shadow_radius(&geo, e.compose), w.cast(), dest, op);
                w.generation = view.generation;
                self.wins.push(w);
                let last = self.wins.len() - 1;
                self.preview(scene, last, e);
                changed = true;
                continue;
            };
            changed |= self.preview(scene, i, e);
            let w = &mut self.wins[i];
            w.e.min_rect = e.min_rect;
            w.e.chain = e.chain;
            if w.e.compose != e.compose {
                w.e.compose = e.compose;
                Self::shape(scene, w);
                changed = true;
            }
            if geo.minimized {
                // Minimized: it flies to the dock (its last pixels).
                if !w.minimized {
                    w.minimized = true;
                    w.hover = 0;
                    w.motion = Some(Motion { kind: Kind::Minimize, anim: Anim::new(frame, quick(t::MINIMIZE_FRAMES), Ease::InOutCubic) });
                    changed = true;
                }
                w.e.style = e.style;
                continue;
            }
            let restoring = w.minimized;
            if restoring && (e.generation != w.generation && !drawn) {
                // Back from minimized: shown once its new surface is drawn.
                continue;
            }
            let text_changed = w.text_serial != Some(e.text_serial);
            if text_changed {
                w.title = window_text(e.hwnd);
                w.text_serial = Some(e.text_serial);
            }
            let look = Look::of(e, w.hover, self.desktop);
            if e.generation != w.generation {
                if !drawn {
                    // A new surface (the window changed size): until it is
                    // drawn into, the old pixels where the window is now.
                    let (dx, dy) = (e.rect[0] - w.e.rect[0], e.rect[1] - w.e.rect[1]);
                    if dx != 0 || dy != 0 {
                        let v = w.geo.visible.offset(dx, dy);
                        w.geo.visible = v;
                        w.geo.window = w.geo.window.offset(dx, dy);
                        w.e.rect = [w.e.rect[0] + dx, w.e.rect[1] + dy, w.e.rect[2] + dx, w.e.rect[3] + dy];
                        Self::shape(scene, w);
                        changed = true;
                    }
                    continue;
                }
                let Some(view) = map(self.display, e.hwnd) else { continue };
                unmap(&w.view);
                w.view = view;
                w.generation = view.generation;
                // The program's picture at its new size.
                w.updates = w.updates.wrapping_add(1);
                w.e = *e;
                w.geo = geo;
                w.look = look;
                let img = Self::build(Self::recycled(scene, w.body, &geo), &mut self.painter, &geo, &look, &w.title, &view, w.alpha());
                scene.set_content(w.body, Content::Image(img));
                Self::shape(scene, w);
                if restoring {
                    w.minimized = false;
                    w.motion = Some(Motion { kind: Kind::Restore, anim: Anim::new(frame, quick(t::RESTORE_FRAMES), Ease::OutCubic) });
                    scene.set_visible(w.body, true);
                    if let Some(s) = w.shadow {
                        scene.set_visible(s, true);
                    }
                }
                changed = true;
                continue;
            }
            if restoring {
                // Restored to the same size: the same surface.
                w.minimized = false;
                w.motion = Some(Motion { kind: Kind::Restore, anim: Anim::new(frame, quick(t::RESTORE_FRAMES), Ease::OutCubic) });
                scene.set_visible(w.body, true);
                if let Some(s) = w.shadow {
                    scene.set_visible(s, true);
                }
                changed = true;
            }
            // The same surface: a new place, frame, caption, or pixels.
            let moved = w.geo.visible != geo.visible || w.e.rect != e.rect || w.e.client != e.client || w.e.style != e.style || w.e.ex_style != e.ex_style;
            let same_size = geo.visible.width() == w.geo.visible.width() && geo.visible.height() == w.geo.visible.height();
            if moved || text_changed || look != w.look {
                let redraw = text_changed || look != w.look || w.geo.inner != geo.inner || w.geo.caption != geo.caption || w.geo.maximized != geo.maximized;
                w.e.rect = e.rect;
                w.e.client = e.client;
                w.e.style = e.style;
                w.e.ex_style = e.ex_style;
                w.e.frame = e.frame;
                if !same_size {
                    let img = Self::build(Self::recycled(scene, w.body, &geo), &mut self.painter, &geo, &look, &w.title, &w.view, w.alpha());
                    w.geo = geo;
                    w.look = look;
                    scene.set_content(w.body, Content::Image(img));
                } else if redraw {
                    w.geo = geo;
                    w.look = look;
                    let (painter, title) = (&mut self.painter, &w.title);
                    let (dx, dy) = (geo.window.x0 - geo.visible.x0, geo.window.y0 - geo.visible.y0);
                    let corners = theme::rim_corners(&geo);
                    if let Some(img) = scene.image_mut(w.body) {
                        painter.frame(img, &geo, &look, title);
                        // The program's pixels under the corners' rim:
                        // copied again and the rim drawn once over them in
                        // the new look (not over the old rim).
                        for c in corners {
                            copy(&w.view, img, c.offset(-dx, -dy), dx, dy, geo.inner, w.e.compose & ua::CA_ALPHA != 0);
                            painter.rim_inside(img, &geo, &look, c);
                        }
                    }
                    let all = Rect::new(0, 0, geo.visible.width(), geo.visible.height());
                    let mut nc = Vec::new();
                    all.subtract(&geo.inner, |r| nc.push(r));
                    nc.extend(corners.iter().map(|c| c.intersect(&geo.inner)).filter(|c| !c.is_empty()));
                    for r in nc {
                        scene.damage_content(w.body, r);
                    }
                } else {
                    w.geo = geo;
                }
                Self::shape(scene, &self.wins[i]);
                changed = true;
            }
            // Damage inside the frame.
            let w = &mut self.wins[i];
            let n = (e.damage_count as usize).min(abi::SCENE_DAMAGE);
            if n > 0 {
                w.updates = w.updates.wrapping_add(1);
                let (dx, dy) = (w.geo.window.x0 - w.geo.visible.x0, w.geo.window.y0 - w.geo.visible.y0);
                let (body, view, inner, alpha) = (w.body, w.view, w.geo.inner, w.alpha());
                if let Some(img) = scene.image_mut(body) {
                    for d in &e.damage[..n] {
                        copy(&view, img, rect_of(*d), dx, dy, inner, alpha);
                        // The rim over the corners' new pixels.
                        self.painter.rim_inside(img, &w.geo, &w.look, rect_of(*d).offset(dx, dy));
                    }
                }
                for d in &e.damage[..n] {
                    scene.damage_content(body, rect_of(*d).offset(dx, dy).intersect(&inner));
                }
                changed = true;
            }
        }
        // Windows that went close.
        let gone: Vec<usize> = (0..self.wins.len()).filter(|&i| !list.iter().any(|e| e.hwnd == self.wins[i].hwnd)).collect();
        for &i in gone.iter().rev() {
            let w = self.wins.remove(i);
            unmap(&w.view);
            if let Some(p) = &w.preview {
                scene.remove(p.layer);
            }
            let tr = transition(w.e.compose);
            if w.minimized || tr == ua::TRANSITION_NONE {
                scene.remove(w.body);
                if let Some(s) = w.shadow {
                    scene.remove(s);
                }
            } else {
                self.ghosts.push(Ghost {
                    body: w.body,
                    shadow: w.shadow,
                    visible: w.geo.visible,
                    shadow_r: shadow_radius(&w.geo, w.e.compose),
                    cast: w.cast(),
                    transition: tr,
                    anim: Anim::new(frame, quick(frames(tr, false)), Ease::InCubic),
                });
            }
            changed = true;
        }
        // The z-order: the windows' layers in the scene's order (each
        // shadow just below its window), the closing ones above.
        let order: Vec<u64> = list.iter().map(|e| e.hwnd).collect();
        self.wins.sort_by_key(|w| order.iter().position(|&h| h == w.hwnd).unwrap_or(usize::MAX));
        // (A window flying to the dock stays above the others: a
        // minimized window goes to the bottom of the z-order.)
        let flying = |w: &Win| w.minimized;
        let order_wins = self.wins.iter().filter(|w| !flying(w)).chain(self.wins.iter().filter(|w| flying(w)));
        let want: Vec<u32> = order_wins.flat_map(|w| w.preview.as_ref().map(|p| p.layer).into_iter().chain(w.shadow).chain(core::iter::once(w.body)).chain(self.chains.layers(w.hwnd))).collect();
        let have: Vec<u32> = scene.layers().iter().map(|l| l.id).filter(|id| want.contains(id)).collect();
        if want != have {
            for id in want {
                scene.raise(id);
            }
            for g in &self.ghosts {
                if let Some(s) = g.shadow {
                    scene.raise(s);
                }
                scene.raise(g.body);
            }
            changed = true;
        }
        changed
    }

    /// Tells the windows where the cursor is (and whether a button is
    /// held): the caption button under it lights up. Returns whether a
    /// caption changed.
    pub fn pointer(&mut self, scene: &mut Scene, x: i32, y: i32, held: bool) -> bool {
        self.cursor = Some((x, y, held));
        self.hover(scene)
    }

    /// Lights the caption button under the cursor, in the topmost window
    /// there (none while a button is held).
    fn hover(&mut self, scene: &mut Scene) -> bool {
        let Some((x, y, held)) = self.cursor else { return false };
        let top = self.wins.iter().rposition(|w| !w.minimized && w.geo.window.contains_point(x, y));
        let mut changed = false;
        for (i, w) in self.wins.iter_mut().enumerate() {
            let want = match top {
                Some(j) if j == i && !held && w.e.style & WS_DISABLED == 0 && w.motion.is_none() => w.geo.button_at(x - w.geo.visible.x0, y - w.geo.visible.y0),
                _ => 0,
            };
            if want == w.hover {
                continue;
            }
            w.hover = want;
            let look = Look { hover: want, ..w.look };
            w.look = look;
            let (geo, title) = (w.geo, &w.title);
            let painter = &mut self.painter;
            if let Some(img) = scene.image_mut(w.body) {
                painter.caption(img, &geo, &look, title);
            }
            scene.damage_content(w.body, geo.caption);
            changed = true;
        }
        changed
    }

    /// Moves the animations to the current frame.
    fn animate(&mut self, scene: &mut Scene) -> bool {
        let frame = self.frame;
        let (default_dock, screen) = (self.dock(), self.screen);
        let mut changed = false;
        for w in &mut self.wins {
            if let Some(p) = &w.preview {
                let t_ = p.anim.at(frame);
                let r = anim::mix_rect(p.from, p.to, t_);
                let dest = if r == p.to { None } else { Some(r) };
                let op = if p.fade { anim::mix(0, 255, t_) as u8 } else { 255 };
                if scene.layer(p.layer).is_some_and(|l| l.dest != dest || l.opacity != op) {
                    scene.set_dest(p.layer, dest);
                    scene.set_opacity(p.layer, op);
                    changed = true;
                }
            }
            let Some(m) = w.motion else { continue };
            let dock = match rect_of(w.e.min_rect) {
                r if r.is_empty() => default_dock,
                r => r,
            };
            let (shadow_r, cast) = (shadow_radius(&w.geo, w.e.compose), w.cast());
            let (dest, op) = pose(m.kind, transition(w.e.compose), w.geo.visible, dock, screen, &m.anim, frame);
            let before = scene.layer(w.body).map(|l| (l.dest, l.opacity));
            place(scene, w.body, w.shadow, w.geo.visible, shadow_r, cast, dest, op);
            if m.anim.done(frame) {
                w.motion = None;
                place(scene, w.body, w.shadow, w.geo.visible, shadow_r, cast, w.geo.visible, 255);
                if let Some(s) = w.shadow {
                    set_shadow(scene, s, w.geo.visible, shadow_r, cast);
                }
                if m.kind == Kind::Minimize {
                    scene.set_visible(w.body, false);
                    if let Some(s) = w.shadow {
                        scene.set_visible(s, false);
                    }
                }
            }
            changed |= scene.layer(w.body).map(|l| (l.dest, l.opacity)) != before || w.motion.is_none();
        }
        let mut i = 0;
        while i < self.ghosts.len() {
            let g = &self.ghosts[i];
            if g.anim.done(frame) {
                scene.remove(g.body);
                if let Some(s) = g.shadow {
                    scene.remove(s);
                }
                self.ghosts.remove(i);
                changed = true;
                continue;
            }
            let t_ = g.anim.at(frame);
            let v = g.visible;
            let (dest, op) = if g.transition == ua::TRANSITION_WINDOW {
                let s = ONE - (((ONE - t::OPEN_SCALE) as u64 * u64::from(t_)) >> 16) as u32;
                (anim::scale_about(v, s, (v.x0 + v.x1) / 2, (v.y0 + v.y1) / 2), anim::mix(255, 0, t_) as u8)
            } else {
                appear(g.transition, v, screen, ONE - t_)
            };
            place(scene, g.body, g.shadow, v, g.shadow_r, g.cast, dest, op);
            changed = true;
            i += 1;
        }
        changed
    }

    /// Removes every window layer (the views are unmapped).
    pub fn clear(&mut self, scene: &mut Scene) {
        self.chains.update(scene, &[]);
        self.chains.end();
        for w in core::mem::take(&mut self.wins) {
            scene.remove(w.body);
            if let Some(s) = w.shadow {
                scene.remove(s);
            }
            if let Some(p) = &w.preview {
                scene.remove(p.layer);
            }
            unmap(&w.view);
        }
        for g in core::mem::take(&mut self.ghosts) {
            scene.remove(g.body);
            if let Some(s) = g.shadow {
                scene.remove(s);
            }
        }
    }
}
