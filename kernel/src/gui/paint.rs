//! Window surfaces, update regions, activation and the scene the
//! compositor shows (Phase 5 piece 4).
//!
//! * **Surfaces.** Each visible top-level window has a surface: a memory
//!   section of 32-bit pixels the size of its window rectangle, mapped
//!   read-write into the window's process (gdi32 draws there) and, on the
//!   compositor's request, read-only into the compositor. A new size gets
//!   a new section (a new generation); the old view stays mapped in the
//!   program for a while (a DC may still point at it) and is unmapped two
//!   generations later or with the window. Child windows draw into their
//!   top-level window's surface, clipped.
//! * **Update regions** are kept per window in client coordinates (an
//!   `opos_gdi::Rgn`), with flags for a pending WM_ERASEBKGND, WM_NCPAINT
//!   and internal paint. A thread whose windows need painting gets
//!   WM_PAINT from GetMessage after its posted messages and before its
//!   timers (the queue counts those windows; see [`super::queue`]).
//!   Hiding a window validates it.
//! * **Activation.** Each thread has an active and a focus window; the
//!   foreground window is the active window of the foreground thread.
//!   The kernel only keeps the state: user32 sends the messages.
//! * **The scene** is the visible top-level windows with surfaces, bottom
//!   first, with the damage gdi32 reported for each; a serial number
//!   counts its changes and the compositor waits for it to move.

use super::queue;
use super::wm::{self, DESKTOP, Rect, WM, Window, Wm};
use crate::mm::PAGE_SIZE;
use crate::mm::aspace::prot;
use crate::mm::section::{DataSection, View};
use crate::ntstatus::*;
use crate::sched::WaitQueue;
use alloc::sync::Arc;
use alloc::vec::Vec;
use crate::sync::SpinLock;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use opos_gdi::region::Op;
use opos_gdi::{Rect as GRect, Rgn};
use opos_winabi::gui::{SCENE_ACTIVE, SCENE_DAMAGE, SCENE_DRAWN, SCENE_LEGACY, SceneWindow};
use opos_winabi::user as abi;

/// Largest surface side (pixels).
const MAX_SIDE: i32 = 8192;
/// Damage rectangles kept per surface before they merge into one.
const MAX_KEPT: usize = SCENE_DAMAGE;

pub struct Surface {
    pub section: Arc<DataSection>,
    pub width: i32,
    pub height: i32,
    pub generation: u32,
    /// Where it is mapped in the window's process (0: not mapped).
    pub base: u64,
    pub pid: u64,
    /// Older views still mapped in the program, oldest first.
    retired: Vec<u64>,
    pub damage: Vec<[i32; 4]>,
    /// Drawn into at least once.
    pub drawn: bool,
}

impl Drop for Surface {
    fn drop(&mut self) {
        for b in self.retired.iter().copied().chain((self.base != 0).then_some(self.base)) {
            retire(self.pid, b);
        }
    }
}

/// Views of surfaces to unmap (process, base). Unmapping a view sends a
/// TLB shootdown, which other processors answer only with interrupts on:
/// one spinning for the window manager's lock (interrupts off) would never
/// answer a shootdown sent by the processor holding it. Surfaces go while
/// that lock is held, so their views wait here for [`unmap_retired`].
static TO_UNMAP: SpinLock<Vec<(u64, u64)>> = SpinLock::new(Vec::new());
static UNMAP_PENDING: AtomicBool = AtomicBool::new(false);

fn retire(pid: u64, base: u64) {
    let mut l = TO_UNMAP.lock();
    // (Out of memory: the view stays mapped until the process ends.)
    if l.try_reserve(1).is_ok() {
        l.push((pid, base));
        UNMAP_PENDING.store(true, Ordering::Release);
    }
}

/// Unmaps the views of surfaces that went. Called with no spinlock held:
/// after each GUI system call, and as a thread's windows go.
pub fn unmap_retired() {
    if !UNMAP_PENDING.load(Ordering::Acquire) {
        return;
    }
    loop {
        let batch = {
            let mut l = TO_UNMAP.lock();
            UNMAP_PENDING.store(false, Ordering::Release);
            core::mem::take(&mut *l)
        };
        if batch.is_empty() {
            return;
        }
        for (pid, b) in batch {
            if let Some(p) = crate::proc::find(pid) {
                drop(p.aspace.unmap_view(b));
            }
        }
    }
}

/// Per-thread activation state.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct ThreadUi {
    pub active: u32,
    pub focus: u32,
    /// The window that captured the mouse (SetCapture).
    pub capture: u32,
    /// The cursor shown over the thread's windows (SetCursor: 0 for none;
    /// None until it chose one) and ShowCursor's count, which
    /// hides it below 0.
    pub cursor: Option<u32>,
    pub show: i32,
}

static SERIAL: AtomicU64 = AtomicU64::new(1);
/// The desktop's settings (`DS_*`, NtUserShell SH_DESKTOP).
static SETTINGS: AtomicU32 = AtomicU32::new(0);
static SCENE_WAITERS: WaitQueue = WaitQueue::new();
static GENERATION: AtomicU64 = AtomicU64::new(1);
/// The desktop's compositor waiting for the scene or the cursor
/// (OpWaitDesktop); the raw input thread wakes it too.
pub static DESKTOP_WAITERS: WaitQueue = WaitQueue::new();

/// The scene changed: the compositor should look again.
pub fn changed() {
    SERIAL.fetch_add(1, Ordering::AcqRel);
    SCENE_WAITERS.wake_all();
    DESKTOP_WAITERS.wake_all();
}

/// Waits until the cursor's serial passes `cursor` or the scene's passes
/// `scene`, or `deadline` (TSC); returns whether either did.
pub fn wait_desktop(cursor: u64, scene: u64, deadline: Option<u64>) -> bool {
    let r = DESKTOP_WAITERS.wait_timeout(|| serial() > scene || super::router::cursor_serial() > cursor, deadline, crate::proc::current_killed);
    matches!(r, crate::sched::WaitResult::Satisfied)
}

/// The desktop's settings (`DS_*`).
pub fn desktop() -> u32 {
    SETTINGS.load(Ordering::Acquire)
}

/// Sets the desktop's settings; the compositor sees them with the next
/// scene. Returns them as they were.
pub fn set_desktop(v: u32) -> u32 {
    let old = SETTINGS.swap(v, Ordering::AcqRel);
    if old != v {
        changed();
    }
    old
}

pub fn serial() -> u64 {
    SERIAL.load(Ordering::Acquire)
}

/// Waits until the scene's serial passes `after`, or `deadline` (TSC).
pub fn wait_scene(after: u64, deadline: Option<u64>) -> bool {
    let r = SCENE_WAITERS.wait_timeout(|| serial() > after, deadline, crate::proc::current_killed);
    matches!(r, crate::sched::WaitResult::Satisfied)
}

fn grect(r: Rect) -> GRect {
    GRect::new(r[0], r[1], r[2], r[3])
}

fn arr(r: GRect) -> [i32; 4] {
    [r.left, r.top, r.right, r.bottom]
}

/// Whether a window needs WM_PAINT.
pub fn needs_paint(w: &Window) -> bool {
    !w.update.is_empty() || w.paint & abi::UPDATE_INTERNAL != 0
}

impl Wm {
    /// Whether `h` and all its ancestors are visible (message-only
    /// windows never are).
    pub fn visible(&self, h: u32) -> bool {
        let mut cur = h;
        loop {
            let Some(w) = self.get(u64::from(cur)) else { return false };
            if w.style & wm::WS_VISIBLE == 0 {
                return false;
            }
            if w.parent == DESKTOP {
                return true;
            }
            if w.parent == wm::MESSAGE_ROOT {
                return false;
            }
            cur = w.parent;
        }
    }

    /// Changes a window's paint state, keeping its queue's count of
    /// windows that need painting.
    pub fn paint_state(&mut self, h: u32, f: impl FnOnce(&mut Window)) {
        let Some(w) = self.get_mut(u64::from(h)) else { return };
        let before = needs_paint(w);
        f(w);
        let after = needs_paint(w);
        if before != after {
            queue::paint_need(&w.queue, after);
        }
    }

    /// Brings `h`'s surface and paint state in line with its visibility
    /// and size, after a change of either (or of the z-order).
    pub fn sync(&mut self, h: u32) {
        let visible = self.visible(h);
        if !visible {
            // A hidden window and its children are valid.
            for x in self.tree(h) {
                self.paint_state(x, |w| {
                    w.update = Rgn::empty();
                    w.paint = 0;
                });
            }
        }
        let Some(w) = self.get(u64::from(h)) else { return };
        if w.parent == DESKTOP && visible {
            let (cw, ch) = ((w.window[2] - w.window[0]).clamp(1, MAX_SIDE), (w.window[3] - w.window[1]).clamp(1, MAX_SIDE));
            let fits = w.surface.as_ref().is_some_and(|s| s.width == cw && s.height == ch);
            if !fits {
                let pid = w.pid;
                let old = self.get_mut(u64::from(h)).unwrap().surface.take();
                let s = new_surface(pid, cw, ch, old);
                self.get_mut(u64::from(h)).unwrap().surface = s;
            }
        }
        if self.get(u64::from(h)).is_some_and(|w| w.parent == DESKTOP) {
            self.announce(h, visible);
        }
        changed();
    }

    /// The client rectangle of `h` on the screen, and its window rectangle.
    fn rects_of(&self, h: u32) -> Option<(Rect, Rect)> {
        let w = self.get(u64::from(h))?;
        let (win, client) = self.screen_rects(w);
        Some((win, client))
    }

    /// The top-level window `h` belongs to.
    pub fn top_of(&self, h: u32) -> u32 {
        let mut cur = h;
        while let Some(w) = self.get(u64::from(cur)) {
            if w.parent == DESKTOP || w.parent == wm::MESSAGE_ROOT {
                return cur;
            }
            cur = w.parent;
        }
        cur
    }

    // --------------------------------------------------- update regions ----

    /// Adds `area` (client coordinates; None: the whole client area) to the
    /// update region of `h` and, as RedrawWindow decides, its children.
    pub fn invalidate(&mut self, h: u32, area: Option<Rgn>, flags: u32) {
        if !self.visible(h) {
            return;
        }
        let Some((_, client)) = self.rects_of(h) else { return };
        let full = GRect::new(0, 0, client[2] - client[0], client[3] - client[1]);
        let a = match area {
            Some(r) => r.clip_rect(&full),
            None => Rgn::rect(full),
        };
        let style = self.get(u64::from(h)).map_or(0, |w| w.style);
        let whole = !full.is_empty() && a.count() == 1 && a.bounds() == full;
        let a2 = a.clone();
        self.paint_state(h, |w| {
            w.update = Rgn::combine(&w.update, &a2, Op::Or);
            if whole {
                w.paint |= abi::UPDATE_WHOLE;
            }
            if flags & abi::RDW_ERASE != 0 && !a2.is_empty() {
                w.paint |= abi::UPDATE_ERASE;
            }
            if flags & abi::RDW_FRAME != 0 {
                w.paint |= abi::UPDATE_FRAME;
            }
            if flags & abi::RDW_INTERNALPAINT != 0 {
                w.paint |= abi::UPDATE_INTERNAL;
            }
        });
        let children = flags & abi::RDW_ALLCHILDREN != 0 || (flags & abi::RDW_NOCHILDREN == 0 && style & WS_CLIPCHILDREN == 0);
        if !children || a.is_empty() {
            return;
        }
        let kids: Vec<u32> = self.children(h).cloned().unwrap_or_default();
        for c in kids {
            let Some(cw) = self.get(u64::from(c)) else { continue };
            if cw.style & wm::WS_VISIBLE == 0 {
                continue;
            }
            // The child's client area in the parent's client coordinates.
            // A child invalidated through its parent is also erased and
            // gets its frame drawn (measured: WM_NCPAINT and
            // WM_ERASEBKGND in its BeginPaint even when the parent's
            // invalidation asked for neither).
            if !a.overlaps(&grect(cw.window)) {
                continue;
            }
            let cc = cw.client;
            let mut part = a.clip_rect(&grect(cc));
            part.offset(-cc[0], -cc[1]);
            self.invalidate(c, Some(part), flags | abi::RDW_ERASE | abi::RDW_FRAME);
        }
    }

    /// Takes `area` (None: all) out of the update region of `h`.
    pub fn validate(&mut self, h: u32, area: Option<Rgn>, flags: u32) {
        self.paint_state(h, |w| {
            match &area {
                None => w.update = Rgn::empty(),
                Some(r) => w.update = Rgn::combine(&w.update, r, Op::Diff),
            }
            // Validating any part (or all) ends "the whole client area".
            w.paint &= !abi::UPDATE_WHOLE;
            if w.update.is_empty() {
                w.paint &= !abi::UPDATE_ERASE;
            }
            if flags & abi::RDW_NOERASE != 0 {
                w.paint &= !abi::UPDATE_ERASE;
            }
            if flags & abi::RDW_NOFRAME != 0 {
                w.paint &= !abi::UPDATE_FRAME;
            }
            if flags & abi::RDW_NOINTERNALPAINT != 0 {
                w.paint &= !abi::UPDATE_INTERNAL;
            }
        });
        if flags & abi::RDW_ALLCHILDREN != 0 {
            let kids: Vec<u32> = self.children(h).cloned().unwrap_or_default();
            for c in kids {
                let sub = area.as_ref().map(|r| {
                    let mut r = r.clone();
                    if let Some(cw) = self.get(u64::from(c)) {
                        r.offset(-cw.client[0], -cw.client[1]);
                    }
                    r
                });
                self.validate(c, sub, flags);
            }
        }
    }

    /// The first window of thread `tid` (top-level windows in z-order,
    /// parents before children) that needs WM_PAINT and that `ok` accepts.
    pub fn paint_window(&self, tid: u64, ok: impl Fn(u32) -> bool) -> Option<u32> {
        let mut stack: Vec<u32> = self.children(DESKTOP).map(|v| v.iter().rev().copied().collect()).unwrap_or_default();
        while let Some(h) = stack.pop() {
            let Some(w) = self.get(u64::from(h)) else { continue };
            if w.style & wm::WS_VISIBLE == 0 {
                continue;
            }
            if w.tid == tid && needs_paint(w) && ok(h) {
                return Some(h);
            }
            stack.extend(w.children.iter().rev().copied());
        }
        None
    }

    // ------------------------------------------------- visible regions ----

    /// The visible part of `h` (its window or client area), in screen
    /// coordinates.
    pub fn visible_region(&self, h: u32, flags: u32) -> Rgn {
        if !self.visible(h) {
            return Rgn::empty();
        }
        let Some(w) = self.get(u64::from(h)) else { return Rgn::empty() };
        let (win, client) = self.screen_rects(w);
        let mut r = grect(if flags & abi::DCX_WINDOW != 0 { win } else { client });
        // Inside every ancestor's client area.
        let mut cur = w.parent;
        while let Some(p) = self.get(u64::from(cur)) {
            let (_, pc) = self.screen_rects(p);
            r = r.intersect(&grect(pc));
            cur = p.parent;
        }
        let mut rgn = Rgn::rect(r);
        if rgn.is_empty() {
            return rgn;
        }
        let style = if flags & abi::DCX_NO_STYLE != 0 { 0 } else { w.style };
        let clip_children = flags & abi::DCX_CLIPCHILDREN != 0 || (style & WS_CLIPCHILDREN != 0 && flags & abi::DCX_KEEP_CHILDREN == 0);
        if clip_children {
            for &c in &w.children {
                if let Some(cw) = self.get(u64::from(c)) {
                    if cw.style & wm::WS_VISIBLE != 0 {
                        rgn = Rgn::combine(&rgn, &Rgn::rect(grect(self.screen_rects(cw).0)), Op::Diff);
                    }
                }
            }
        }
        let clip_siblings = flags & abi::DCX_CLIPSIBLINGS != 0 || (style & wm::WS_CLIPSIBLINGS != 0 && w.parent != DESKTOP);
        if clip_siblings && w.parent != DESKTOP {
            if let Some(sibs) = self.children(w.parent) {
                for &s in sibs {
                    if s == h {
                        break;
                    }
                    if let Some(sw) = self.get(u64::from(s)) {
                        if sw.style & wm::WS_VISIBLE != 0 {
                            rgn = Rgn::combine(&rgn, &Rgn::rect(grect(self.screen_rects(sw).0)), Op::Diff);
                        }
                    }
                }
            }
        }
        rgn
    }

    // ----------------------------------------------------- activation ----

    pub fn thread_ui(&self, tid: u64) -> ThreadUi {
        self.threads.get(&tid).copied().unwrap_or_default()
    }

    pub fn set_thread_ui(&mut self, tid: u64, f: impl FnOnce(&mut ThreadUi)) {
        let mut t = self.thread_ui(tid);
        f(&mut t);
        if t == ThreadUi::default() {
            self.threads.remove(&tid);
        } else {
            self.threads.insert(tid, t);
        }
    }

    /// Forgets a window that is going (active, focus, foreground).
    pub fn forget_activation(&mut self, h: u32, tid: u64) {
        self.set_thread_ui(tid, |t| {
            if t.active == h {
                t.active = 0;
            }
            if t.focus == h {
                t.focus = 0;
            }
            if t.capture == h {
                t.capture = 0;
            }
        });
        if self.foreground == h {
            // Nobody has the foreground now: its thread must not keep it
            // (a dead thread would keep every other from taking it).
            self.foreground = 0;
            super::router::set_front(self, 0);
        }
        super::router::forget(self, h);
    }

    // ---------------------------------------------------------- scene ----

    /// The scene: visible top-level windows with surfaces, bottom first;
    /// their damage is taken. With more than `room` windows nothing is
    /// taken and the list is empty: Err(how many there are).
    pub fn scene(&mut self, room: usize) -> Result<Vec<SceneWindow>, usize> {
        let list: Vec<u32> = self.children(DESKTOP).map(|v| v.iter().rev().copied().collect()).unwrap_or_default();
        let shown = |m: &Self, h: u32| m.get(u64::from(h)).is_some_and(|w| w.style & wm::WS_VISIBLE != 0 && w.surface.is_some());
        let n = list.iter().filter(|&&h| shown(self, h)).count();
        if n > room {
            return Err(n);
        }
        // A window that came or went under a still cursor changes whose
        // cursor it is.
        super::router::cursor_owner(self);
        let fg = self.foreground;
        let mut out = Vec::new();
        for h in list {
            if !shown(self, h) {
                continue;
            }
            let Some(w) = self.get_mut(u64::from(h)) else { continue };
            let (rect, client, style, ex_style, text_serial, frame) = (w.window, w.client, w.style, w.ex_style, w.text_serial, w.frame);
            let (compose, min_rect, preview) = (w.compose, w.min_rect, w.preview);
            let legacy = w.flags & abi::LEGACY_FRAME != 0;
            let chain = w.chains.shown;
            let Some(s) = w.surface.as_mut() else { continue };
            let mut e = SceneWindow {
                hwnd: u64::from(h),
                rect,
                generation: s.generation,
                client,
                style,
                ex_style,
                text_serial,
                frame,
                compose,
                min_rect,
                preview,
                chain,
                ..Default::default()
            };
            if s.drawn || chain != 0 {
                e.flags |= SCENE_DRAWN;
            }
            if fg == h {
                e.flags |= SCENE_ACTIVE;
            }
            if legacy {
                e.flags |= SCENE_LEGACY;
            }
            for (i, d) in s.damage.drain(..).enumerate().take(SCENE_DAMAGE) {
                e.damage[i] = d;
                e.damage_count = i as u32 + 1;
            }
            out.push(e);
        }
        super::gamemode::full_screen(self);
        Ok(out)
    }
}

const WS_CLIPCHILDREN: u32 = 0x0200_0000;

/// A new surface for a window of process `pid`; the old one's view is
/// retired (and the oldest retired ones unmapped).
fn new_surface(pid: u64, w: i32, h: i32, old: Option<alloc::boxed::Box<Surface>>) -> Option<alloc::boxed::Box<Surface>> {
    let size = (w as u64) * (h as u64) * 4;
    let section = DataSection::memory(size, prot::READWRITE, false).ok()?;
    let pages = size.div_ceil(PAGE_SIZE);
    let base = crate::proc::find(pid)
        .and_then(|p| p.aspace.map_view(Arc::new(View { section: section.clone(), first: 0, prot: prot::READWRITE }), None, pages).ok())
        .unwrap_or(0);
    let mut retired = Vec::new();
    if let Some(mut o) = old {
        retired = core::mem::take(&mut o.retired);
        if o.base != 0 {
            retired.push(o.base);
            o.base = 0;
        }
        while retired.len() > 2 {
            retire(pid, retired.remove(0));
        }
    }
    let generation = GENERATION.fetch_add(1, Ordering::Relaxed) as u32;
    Some(alloc::boxed::Box::new(Surface { section, width: w, height: h, generation, base, pid, retired, damage: Vec::new(), drawn: false }))
}

/// Records damage (surface coordinates) for top-level window `h` of
/// process `pid`.
pub fn damage(h: u64, pid: u64, rects: &[[i32; 4]]) -> Result<(), NtStatus> {
    {
        let mut m = WM.lock();
        let w = m.window_mut(h)?;
        if w.pid != pid {
            return Err(ACCESS_DENIED);
        }
        let Some(s) = w.surface.as_mut() else { return Ok(()) };
        let room = GRect::new(0, 0, s.width, s.height);
        for r in rects {
            let c = grect(*r).ordered().intersect(&room);
            if c.is_empty() {
                continue;
            }
            s.drawn = true;
            if s.damage.len() >= MAX_KEPT {
                let b = s.damage.iter().fold(c, |acc, d| acc.union(&grect(*d)));
                s.damage.clear();
                s.damage.push(arr(b));
            } else {
                s.damage.push(arr(c));
            }
        }
    }
    changed();
    Ok(())
}
