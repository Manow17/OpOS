//! virtio-gpu as a screen (`gui::screen::Screen`): a scan-out of any size,
//! and its cursor plane. It has no vertical blank and cannot flip.
//!
//! What `canvas` gave before a change of the size stays valid until the next
//! `flush`: by then the console and the display draw on the new one.

use super::{CURSOR_SIZE, CursorPlane, EVENT_DISPLAY, Gpu, GpuError, Mode, Scanout};
use crate::gui::screen::{CURSOR, Canvas, MODES, Picture, Screen, ScreenMode};
use crate::ntstatus::*;
use crate::sched::Mutex;
use crate::sync::SpinLock;
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use opos_winabi::gui::FORMAT_BGRX;

/// The sizes `set_mode` takes.
pub const MIN_SIZE: [u32; 2] = [640, 480];
pub const MAX_SIZE: [u32; 2] = [7680, 4320];
/// virtio-gpu says nothing of a refresh rate.
const REFRESH_MHZ: u32 = 60_000;
/// Offered besides what the host and the EDID name.
const USUAL: [[u32; 2]; 14] = [
    [640, 480],
    [800, 600],
    [1024, 768],
    [1280, 720],
    [1280, 800],
    [1280, 1024],
    [1366, 768],
    [1600, 900],
    [1920, 1080],
    [1920, 1200],
    [2560, 1440],
    [2560, 1600],
    [3440, 1440],
    [3840, 2160],
];

pub struct VirtioScreen {
    pub gpu: &'static Gpu,
    index: u32,
    shown: Mutex<Shown>,
    /// The canvas and its size, for whoever must not sleep.
    canvas: SpinLock<(Canvas, ScreenMode)>,
    /// The resource shown (low half), its width and its height, for a panic.
    resource: AtomicU64,
    cursor: Option<Mutex<Cursor>>,
    /// The sizes the EDID names, the preferred one first.
    edid: Vec<ScreenMode>,
    /// The size the host last asked for.
    host: SpinLock<Option<ScreenMode>>,
}

struct Shown {
    now: Scanout,
    /// The one before a change, until nobody draws on it any more.
    before: Option<Scanout>,
}

struct Cursor {
    plane: CursorPlane,
    shown: bool,
    x: i32,
    y: i32,
}

fn mode(width: u32, height: u32) -> ScreenMode {
    ScreenMode { width, height, refresh_mhz: REFRESH_MHZ }
}

/// The size a display of the host asks for, as near as it can be had.
fn wanted(m: &Mode) -> Option<ScreenMode> {
    let fit = |v: u32, i: usize| v.clamp(MIN_SIZE[i], MAX_SIZE[i]);
    (m.enabled && m.width > 0 && m.height > 0).then(|| mode(fit(m.width, 0), fit(m.height, 1)))
}

fn canvas_of(s: &Scanout) -> (Canvas, ScreenMode) {
    let canvas = Canvas { base: s.pixels(), stride: s.width, format: FORMAT_BGRX, masks: [0xFF_0000, 0xFF00, 0xFF] };
    (canvas, mode(s.width, s.height))
}

fn packed(s: &Scanout) -> u64 {
    u64::from(s.resource) | u64::from(s.width) << 32 | u64::from(s.height) << 48
}

/// STATUS_* for a failed device command.
fn status_of(e: GpuError) -> NtStatus {
    match e {
        GpuError::NoMemory | GpuError::Response { resp: super::RESP_ERR_OUT_OF_MEMORY, .. } => INSUFFICIENT_RESOURCES,
        GpuError::Invalid => INVALID_PARAMETER,
        _ => IO_DEVICE_ERROR,
    }
}

impl VirtioScreen {
    /// The first display of `gpu` that is on, in the size `size`, else in
    /// the one the host asks for.
    pub fn new(gpu: &'static Gpu, size: Option<[u32; 2]>) -> Result<VirtioScreen, GpuError> {
        let displays = gpu.display_info()?;
        let on = displays.iter().take(gpu.scanouts as usize).position(|m| wanted(m).is_some());
        let index = on.unwrap_or(0);
        let host = wanted(&displays[index]);
        let [w, h] = size.or(host.map(|m| [m.width, m.height])).unwrap_or([1024, 768]);
        let now = Scanout::new(gpu, index as u32, w, h)?;
        now.show()?;
        let cursor = match CursorPlane::new(gpu, index as u32) {
            Ok(plane) => Some(Mutex::new(Cursor { plane, shown: false, x: 0, y: 0 })),
            Err(e) => {
                kwarn!("virtio-gpu {}: no cursor plane ({:?})", gpu.function.addr, e);
                None
            }
        };
        let edid = gpu.edid(index as u32).unwrap_or_else(|e| {
            kwarn!("virtio-gpu {}: EDID: {:?}", gpu.function.addr, e);
            Vec::new()
        });
        let edid = opos_edid::edid_modes(&edid).into_iter().map(|(width, height, refresh_mhz)| ScreenMode { width, height, refresh_mhz }).collect();
        Ok(VirtioScreen {
            gpu,
            index: index as u32,
            canvas: SpinLock::new(canvas_of(&now)),
            resource: AtomicU64::new(packed(&now)),
            shown: Mutex::new(Shown { now, before: None }),
            cursor,
            edid,
            host: SpinLock::new(host),
        })
    }

    /// After a display event: the size the host asks for, if it is another
    /// than before.
    pub fn host_changed(&self) -> Option<ScreenMode> {
        if self.gpu.take_events() & EVENT_DISPLAY == 0 {
            return None;
        }
        let displays = match self.gpu.display_info() {
            Ok(d) => d,
            Err(e) => {
                kwarn!("virtio-gpu: display information after an event: {:?}", e);
                return None;
            }
        };
        let new = wanted(&displays[self.index as usize])?;
        let old = self.host.lock().replace(new);
        old.is_none_or(|o| (o.width, o.height) != (new.width, new.height)).then_some(new)
    }

    /// How many pieces the scan-out's memory has (for the self-tests).
    pub fn pieces(&self) -> usize {
        self.shown.lock().now.pieces()
    }
}

impl Screen for VirtioScreen {
    fn caps(&self) -> u32 {
        MODES | if self.cursor.is_some() { CURSOR } else { 0 }
    }

    fn mode(&self) -> ScreenMode {
        self.canvas.lock().1
    }

    /// The host's size, the EDID's, the usual ones, and the one in use.
    fn modes(&self) -> Vec<ScreenMode> {
        let host = *self.host.lock();
        let usual = USUAL.map(|[w, h]| mode(w, h));
        let mut out: Vec<ScreenMode> = Vec::new();
        for m in host.into_iter().chain(self.edid.iter().copied()).chain(usual).chain([self.mode()]) {
            let fits = (MIN_SIZE[0]..=MAX_SIZE[0]).contains(&m.width) && (MIN_SIZE[1]..=MAX_SIZE[1]).contains(&m.height);
            if fits && !out.iter().any(|o| (o.width, o.height) == (m.width, m.height)) {
                out.push(m);
            }
        }
        out
    }

    fn canvas(&self) -> Canvas {
        self.canvas.lock().0
    }

    fn flush(&self, rects: &[[i32; 4]]) -> Result<(), NtStatus> {
        let mut shown = self.shown.lock();
        shown.before = None;
        shown.now.flush_rects(rects).map_err(status_of)
    }

    fn flip(&self, _: &Picture) -> Result<(), NtStatus> {
        Err(NOT_SUPPORTED)
    }

    fn flipped(&self) -> bool {
        true
    }

    /// Nothing is ever flipped: this is for a panic. The whole canvas goes
    /// to the screen by polling.
    fn unflip(&self) {
        let r = self.resource.load(Ordering::Acquire);
        self.gpu.panic_flush(r as u32, (r >> 32) as u32 & 0xFFFF, (r >> 48) as u32);
    }

    /// Any size within [`MIN_SIZE`] and [`MAX_SIZE`]. What was on the screen
    /// stays, at the top left; if anything fails, the old size does.
    fn set_mode(&self, to: ScreenMode) -> Result<(), NtStatus> {
        let within = |v: u32, i: usize| (MIN_SIZE[i]..=MAX_SIZE[i]).contains(&v);
        if !within(to.width, 0) || !within(to.height, 1) {
            return Err(INVALID_PARAMETER);
        }
        let mut shown = self.shown.lock();
        // The one before the last change, if nothing was flushed since.
        shown.before = None;
        let old = &shown.now;
        let new = Scanout::new(self.gpu, self.index, to.width, to.height).map_err(status_of)?;
        for y in 0..u64::from(old.height.min(new.height)) {
            let row = |s: &Scanout| s.pixels() + y * u64::from(s.width) * 4;
            // SAFETY: a row's common part lies in both backings, which are
            // apart; the display lets nobody else present meanwhile.
            unsafe { core::ptr::copy_nonoverlapping(row(old) as *const u32, row(&new) as *mut u32, old.width.min(new.width) as usize) };
        }
        if let Err(e) = new.show() {
            if let Err(e) = old.show() {
                kwarn!("virtio-gpu: going back to {}x{}: {:?}", old.width, old.height, e);
            }
            return Err(status_of(e));
        }
        old.replaced();
        self.resource.store(packed(&new), Ordering::Release);
        *self.canvas.lock() = canvas_of(&new);
        shown.before = Some(core::mem::replace(&mut shown.now, new));
        Ok(())
    }

    fn vblank(&self, _: bool) {}

    /// Shown where `move_cursor` last put it.
    fn cursor(&self, image: Option<&[u32; 4096]>, hot: [u32; 2]) -> Result<(), NtStatus> {
        let mut c = self.cursor.as_ref().ok_or(NOT_SUPPORTED)?.lock();
        let Some(image) = image else {
            return if core::mem::take(&mut c.shown) { c.plane.hide().map_err(status_of) } else { Ok(()) };
        };
        let mut straight = vec![0u32; (CURSOR_SIZE * CURSOR_SIZE) as usize];
        for (to, &p) in straight.iter_mut().zip(image) {
            *to = unpremultiply(p);
        }
        // UPDATE_CURSOR makes the device read the image again.
        c.plane.set_image(&straight).and_then(|()| c.plane.show(c.x, c.y, hot[0], hot[1])).map_err(status_of)?;
        c.shown = true;
        Ok(())
    }

    fn move_cursor(&self, x: i32, y: i32) {
        static WARNED: AtomicBool = AtomicBool::new(false);
        let Some(c) = &self.cursor else { return };
        let mut c = c.lock();
        (c.x, c.y) = (x, y);
        if c.shown
            && let Err(e) = c.plane.move_to(x, y)
            && !WARNED.swap(true, Ordering::Relaxed)
        {
            kwarn!("virtio-gpu: moving the cursor plane: {:?}", e);
        }
    }
}

/// A straight-alpha pixel from a premultiplied one (what virtio-gpu's
/// cursor images hold).
fn unpremultiply(p: u32) -> u32 {
    let a = p >> 24;
    if a == 0 {
        return 0;
    }
    let ch = |s: u32| ((((p >> s) & 0xFF) * 255 + a / 2) / a).min(255) << s;
    (a << 24) | ch(16) | ch(8) | ch(0)
}
