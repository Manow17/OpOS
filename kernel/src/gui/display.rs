//! The display device: the screen, its owner, its frame clock and its
//! cursor plane.
//!
//! * **The screen** is a [`Screen`]: the firmware's framebuffer
//!   (`framebuffer.rs`), virtio-gpu (`drivers::virtio_gpu`), or what a
//!   driver gives with [`use_screen`]. Nothing above this file knows which.
//!   It has a *canvas*, memory the kernel draws into and then flushes; some
//!   screens can also show other memory without a copy (a flip).
//! * **Which one.** The firmware's framebuffer comes first (at boot, from
//!   the loader). After PCI enumeration [`init_virtio`] moves the display
//!   to the first virtio-gpu when there is no firmware framebuffer (QEMU's
//!   `virtio-gpu-pci`, whose firmware display has no linear framebuffer)
//!   or when that framebuffer lies in the virtio-gpu's own BARs
//!   (`virtio-vga`: the same adapter); a virtio-gpu next to another
//!   adapter is left alone (the boot display stays the screen). If the
//!   virtio-gpu cannot be set up, the framebuffer stays (or there is no
//!   display, as without either).
//! * **Mode.** It starts in the firmware's mode, or in the one the host
//!   asks virtio-gpu for. [`set_mode`] changes it where the screen can, and
//!   so does the host (virtio-gpu's display event). The scene's serial and
//!   `DisplayInfo::mode_serial` then rise: the owner asks for the display's
//!   data again and draws everything. Until it has asked, its presents are
//!   taken as made for the size it knows.
//! * **Owner.** One process at a time may own the display (a compositor).
//!   While it does, the kernel console draws nothing; when the owner's
//!   handle goes (closed, or the process ended), the console clears the
//!   screen and continues.
//! * **Present.** The owner composes into a buffer of its own and presents
//!   rectangles of it: the kernel copies them, row by row, from user memory
//!   to the canvas, flushes them and returns when they are on the screen.
//!   No process maps the device. Or it draws in memory made for the screen
//!   and presents that (`present.rs`).
//! * **Frame clock** (`clock.rs`): 60 Hz on the TSC, or the screen's
//!   vertical blank. Waiting for a frame sleeps on the scheduler's deadline
//!   timer, so nothing ticks while nobody waits.
//! * **Cursor plane** (`plane.rs`), where the screen has one
//!   ([`abi::CURSOR_PLANE`]).
//! * **The console and the panic screen** draw on the canvas; the display
//!   thread flushes the rows they touched, and a panic flushes the whole
//!   screen by polling.
//!
//! Locks: `draw` (sleeping) is held by whoever draws on the canvas for the
//! owner, flushes the console or changes the screen; then the waiting
//! present's, `current` and the clock's, which are held for a moment.

mod clock;
mod framebuffer;
mod plane;
mod present;

pub use plane::{Image, SIZE as CURSOR_SIZE, cursor_changed};
pub use present::{Layout, Point, Present};

use super::screen::{CURSOR, Canvas, FLIP, MODES, Screen, ScreenMode, VBLANK};
use crate::arch::cpu;
use crate::drivers::pci::Bar;
use crate::drivers::virtio_gpu::{self, VirtioScreen};
use crate::mm::uaccess;
use crate::ntstatus::*;
use crate::proc::current_process;
use crate::sched::{Mutex, WaitQueue};
use crate::sync::SpinLock;
use crate::{boot, console, time};
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use clock::Clock;
use core::ops::Deref;
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicU64, Ordering};
use framebuffer::Framebuffer;
use opos_winabi::gui::{self as abi, DisplayInfo, DisplayStats, FrameInfo, PlaneInfo};
use present::Waiting;

/// Frames per second of a screen that does not say.
pub const REFRESH_HZ: u64 = 60;
/// How long after the last wait for a frame the screen reports its vertical
/// blank.
const VBLANK_US: u64 = 1_000_000;

/// The screen in use.
#[derive(Clone)]
pub struct Current {
    pub screen: Arc<dyn Screen>,
    pub canvas: Canvas,
    /// The screen again, if it is virtio-gpu.
    virtio: Option<Arc<VirtioScreen>>,
    name: &'static str,
}

impl Current {
    fn new(screen: Arc<dyn Screen>, virtio: Option<Arc<VirtioScreen>>, name: &'static str) -> Current {
        Current { canvas: screen.canvas(), screen, virtio, name }
    }
}

/// What the screen shows besides the canvas.
struct OnScreen {
    /// The picture last flipped to; None: the canvas.
    shown: Option<Present>,
    /// Those it reads until that flip has happened.
    leaving: Vec<Present>,
    /// A flip has not happened yet.
    flipping: bool,
    /// The canvas lacks something that was to be presented on it.
    missed: bool,
}

pub struct Device {
    current: SpinLock<Current>,
    /// Width (low half) and height.
    size: AtomicU64,
    /// `current` is being written.
    moving: AtomicBool,
    /// Counts the changes of the screen and its mode.
    mode_serial: AtomicU32,
    draw: Mutex<OnScreen>,
    waiting: Waiting,
    /// `OnScreen::flipping`, for the display thread.
    flipping: AtomicBool,
    clock: Clock,
    /// Until when (TSC) the screen reports its vertical blank; 0: it does
    /// not.
    vblank_until: AtomicU64,
    owned: AtomicBool,
    /// The owner's process; 0: none.
    owner: AtomicU64,
    /// When (TSC) the console got the screen back and has not been flushed
    /// since; 0: it has, or it draws on the screen itself.
    returned: AtomicU64,
    presents: AtomicU64,
    rects: AtomicU64,
    pixels: AtomicU64,
    late: AtomicU64,
    waits: AtomicU64,
    acquisitions: AtomicU64,
    last_frame: AtomicU64,
    /// This ownership's presents, for the figures printed when it ends:
    /// count, pixels, ticks copying, ticks waiting for the device, the
    /// longest, and the full-screen ones (count, ticks).
    session: [AtomicU64; 7],
}

static DEVICE: AtomicPtr<Device> = AtomicPtr::new(core::ptr::null_mut());
/// Threads waiting for a frame (each wakes by its own deadline).
static FRAME_WAITERS: WaitQueue = WaitQueue::new();

/// The display, with the size it has at the moment.
#[derive(Clone, Copy)]
pub struct Display {
    device: &'static Device,
    pub width: u32,
    pub height: u32,
}

impl Deref for Display {
    type Target = Device;

    fn deref(&self) -> &Device {
        self.device
    }
}

/// The display, if there is one.
pub fn get() -> Option<Display> {
    // SAFETY: set to a leaked Box, never freed.
    let device = unsafe { DEVICE.load(Ordering::Acquire).as_ref() }?;
    let [width, height] = device.size();
    Some(Display { device, width, height })
}

fn pack(size: [u32; 2]) -> u64 {
    u64::from(size[0]) | u64::from(size[1]) << 32
}

fn unpack(size: u64) -> [u32; 2] {
    [size as u32, (size >> 32) as u32]
}

/// The part of `(left, top, right, bottom)` that lies on a screen of `size`,
/// if any does.
fn clipped(r: &[i32; 4], size: [u32; 2]) -> Option<[u32; 4]> {
    let at = |v: i32, max: u32| (v.max(0) as u32).min(max);
    let c = [at(r[0], size[0]), at(r[1], size[1]), at(r[2], size[0]), at(r[3], size[1])];
    (c[0] < c[2] && c[1] < c[3]).then_some(c)
}

/// Sets the display up from the framebuffer the loader found (after the
/// TSC is calibrated). Returns it, or None without a framebuffer.
pub fn init() -> Option<Display> {
    let screen = Arc::new(Framebuffer::new()?);
    Some(start(Current::new(screen, None, "framebuffer")))
}

/// Makes the display, on `current`.
fn start(current: Current) -> Display {
    let mode = current.screen.mode();
    let device = Box::leak(Box::new(Device {
        current: SpinLock::new(current),
        size: AtomicU64::new(pack([mode.width, mode.height])),
        moving: AtomicBool::new(false),
        mode_serial: AtomicU32::new(0),
        draw: Mutex::new(OnScreen { shown: None, leaving: Vec::new(), flipping: false, missed: false }),
        waiting: Waiting::new(),
        flipping: AtomicBool::new(false),
        clock: Clock::new(cpu::rdtsc(), mode.refresh_mhz),
        vblank_until: AtomicU64::new(0),
        owned: AtomicBool::new(false),
        owner: AtomicU64::new(0),
        returned: AtomicU64::new(0),
        presents: AtomicU64::new(0),
        rects: AtomicU64::new(0),
        pixels: AtomicU64::new(0),
        late: AtomicU64::new(0),
        waits: AtomicU64::new(0),
        acquisitions: AtomicU64::new(0),
        last_frame: AtomicU64::new(0),
        session: Default::default(),
    }));
    DEVICE.store(device, Ordering::Release);
    Display { device, width: mode.width, height: mode.height }
}

/// After PCI enumeration and the virtio-gpu probe: moves the display to
/// virtio-gpu if the rules above say so (before anyone can own it).
/// Returns the display if it is on virtio-gpu now.
pub fn init_virtio() -> Option<Display> {
    let gpu = *virtio_gpu::devices().first()?;
    let old = get();
    if let Some(fb) = boot::data().framebuffer.filter(|_| old.is_some()) {
        let same = gpu.function.bars.iter().any(|b| matches!(*b, Bar::Memory { base, size, .. } if (base..base + size).contains(&fb.phys_base)));
        if !same {
            kprintln!("  virtio-gpu {}: a second display adapter; the screen stays on the firmware's framebuffer", gpu.function.addr);
            return None;
        }
    }
    let screen = match VirtioScreen::new(gpu, old.map(|d| [d.width, d.height])) {
        Ok(s) => Arc::new(s),
        Err(e) => {
            let fallback = if old.is_some() { "the firmware's framebuffer stays the screen" } else { "no display" };
            kwarn!("virtio-gpu {}: {:?}; {fallback}", gpu.function.addr, e);
            return None;
        }
    };
    switch_to(Current::new(screen.clone(), Some(screen), "virtio-gpu"));
    // The host may have asked for another size since it was read.
    kick(WORK_EVENT);
    get()
}

/// Takes `screen` in the place of the one in use.
pub fn use_screen(screen: Arc<dyn Screen>) {
    switch_to(Current::new(screen, None, "driver"));
}

/// Moves the display, and the console with it, to `new`; or makes it.
pub fn switch_to(new: Current) {
    CONSOLE_FLUSH.store(true, Ordering::Release);
    let done = match get() {
        Some(d) => d.change(|old| {
            old.screen.vblank(false);
            Ok(new)
        }),
        None => {
            let d = start(new);
            let _on = d.draw.lock();
            d.adopt(d.current());
            Ok(())
        }
    };
    debug_assert!(done.is_ok());
    start_thread();
    kick(WORK_CONSOLE);
}

/// The screen's vertical blank, at `time` (from an interrupt).
pub fn vblank(time: u64) {
    let Some(d) = get() else { return };
    d.clock.vblank(time);
    if d.flipping.load(Ordering::Acquire) {
        kick(WORK_PRESENT);
    }
}

/// The sizes the screen offers, the preferred one first.
pub fn modes() -> Vec<ScreenMode> {
    get().map_or_else(Vec::new, |d| d.screen().modes())
}

/// Changes the screen's size, then tells the window manager
/// (`wm::screen_changed`) and the owner. The one in use is no change. If it
/// fails, everything stays as it was.
pub fn set_mode(mode: ScreenMode) -> Result<(), NtStatus> {
    let d = get().ok_or(NO_SUCH_DEVICE)?;
    let current = d.screen().mode();
    if (current.width, current.height) == (mode.width, mode.height) {
        return Ok(());
    }
    d.change(|c| {
        c.screen.set_mode(mode)?;
        Ok(Current { canvas: c.screen.canvas(), ..c.clone() })
    })
}

/// The process that owns the display (None: nobody, or the kernel).
pub fn owner() -> Option<u64> {
    get().map(|d| d.owner.load(Ordering::Acquire)).filter(|&pid| pid != 0)
}

impl Display {
    /// Makes the caller the owner: the console stops drawing.
    pub fn acquire(self) -> Result<DisplayHandle, NtStatus> {
        if self.owned.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire).is_err() {
            return Err(SHARING_VIOLATION);
        }
        start_thread();
        self.owner.store(current_process().map_or(0, |p| p.pid), Ordering::Release);
        console::suspend();
        self.acquisitions.fetch_add(1, Ordering::Relaxed);
        for s in &self.session {
            s.store(0, Ordering::Relaxed);
        }
        Ok(DisplayHandle { device: self.device, owner: true, known: AtomicU64::new(pack(self.size())) })
    }

    /// A handle that may query and wait for frames, but not present.
    pub fn open(self) -> DisplayHandle {
        DisplayHandle { device: self.device, owner: false, known: AtomicU64::new(pack(self.size())) }
    }
}

impl Device {
    /// The screen's width and height.
    pub fn size(&self) -> [u32; 2] {
        unpack(self.size.load(Ordering::Acquire))
    }

    pub fn current(&self) -> Current {
        self.current.lock().clone()
    }

    pub fn screen(&self) -> Arc<dyn Screen> {
        self.current.lock().screen.clone()
    }

    /// What it is on (logs and figures): "virtio-gpu", "framebuffer", or
    /// "driver".
    pub fn backend_name(&self) -> &'static str {
        self.current.lock().name
    }

    /// The screen, if it is virtio-gpu.
    pub fn virtio(&self) -> Option<Arc<VirtioScreen>> {
        self.current.lock().virtio.clone()
    }

    /// Has `how` change the screen or its mode, and everything follow.
    fn change(&self, how: impl FnOnce(&Current) -> Result<Current, NtStatus>) -> Result<(), NtStatus> {
        {
            let mut on = self.draw.lock();
            let old = self.current();
            if on.shown.is_some() {
                self.fill_canvas(&on, &old);
                let _ = self.flush(&old, &[self.everything()]);
                self.leave_flip(&mut on, &old);
            }
            // The old screen reads nothing of the owner's any more.
            for _ in 0..100 {
                self.let_go(&mut on);
                if !on.flipping {
                    break;
                }
                crate::sched::sleep_ms(1);
            }
            let new = how(&old)?;
            self.adopt(new);
            on.missed = true;
        }
        super::wm::screen_changed();
        super::paint::changed();
        plane::again();
        Ok(())
    }

    /// The console and all else move to `new`. `draw` is held.
    fn adopt(&self, new: Current) {
        let mode = new.screen.mode();
        // The console leaves the old canvas before its memory goes (with
        // the old screen, or in the flush).
        console::attach(&new.canvas, mode.width as usize, mode.height as usize);
        let old = {
            let mut current = self.current.lock();
            self.moving.store(true, Ordering::SeqCst);
            let old = core::mem::replace(&mut *current, new.clone());
            self.moving.store(false, Ordering::SeqCst);
            old
        };
        self.size.store(pack([mode.width, mode.height]), Ordering::Release);
        self.clock.set_refresh(cpu::rdtsc(), mode.refresh_mhz);
        self.mode_serial.fetch_add(1, Ordering::AcqRel);
        self.vblank_until.store(0, Ordering::Release);
        let _ = self.flush(&new, &[self.everything()]);
        drop(old);
    }

    fn everything(&self) -> [u32; 4] {
        let [w, h] = self.size();
        [0, 0, w, h]
    }

    /// Shows what was drawn in `rects`. The first failure is logged.
    fn flush(&self, c: &Current, rects: &[[u32; 4]]) -> Result<(), NtStatus> {
        static WARNED: AtomicBool = AtomicBool::new(false);
        let rects: Vec<[i32; 4]> = rects.iter().map(|r| r.map(|v| v as i32)).collect();
        c.screen.flush(&rects).inspect_err(|&e| {
            if !WARNED.swap(true, Ordering::Relaxed) {
                kwarn!("Display ({}): a flush failed: {}", c.name, name(e));
            }
        })
    }

    pub fn is_owned(&self) -> bool {
        self.owned.load(Ordering::Acquire)
    }

    pub fn info(&self, owner: bool) -> DisplayInfo {
        // The serial first: a change meanwhile is noticed later.
        let mode_serial = self.mode_serial.load(Ordering::Acquire);
        let [width, height] = self.size();
        let c = self.current();
        let caps = c.screen.caps();
        let flag = |on: bool, bit: u32| if on { bit } else { 0 };
        let now = cpu::rdtsc();
        DisplayInfo {
            width,
            height,
            stride: c.canvas.stride,
            format: c.canvas.format,
            red_mask: c.canvas.masks[0],
            green_mask: c.canvas.masks[1],
            blue_mask: c.canvas.masks[2],
            refresh_mhz: c.screen.mode().refresh_mhz,
            frame_period: self.clock.period(),
            frequency: time::tsc_hz(),
            frame: self.clock.at(now),
            flags: flag(self.is_owned(), abi::OWNED)
                | flag(owner, abi::OWNER)
                | flag(caps & CURSOR != 0, abi::CURSOR_PLANE)
                | flag(caps & FLIP != 0, abi::FLIP)
                | flag(caps & VBLANK != 0, abi::VBLANK)
                | flag(caps & MODES != 0, abi::MODES),
            mode_serial,
        }
    }

    pub fn stats(&self) -> DisplayStats {
        let l = |a: &AtomicU64| a.load(Ordering::Relaxed);
        DisplayStats {
            presents: l(&self.presents),
            rects: l(&self.rects),
            pixels: l(&self.pixels),
            late: l(&self.late),
            frame_waits: l(&self.waits),
            acquisitions: l(&self.acquisitions),
            last_frame: l(&self.last_frame),
            reserved: 0,
        }
    }

    fn release(&self) {
        self.report_session();
        plane::off();
        self.waiting.cancel();
        {
            // Whoever draws for the owner ends first.
            let mut on = self.draw.lock();
            // The console takes the screen back before anyone else can
            // acquire it, so it can never draw over a new owner. Its rows
            // stay marked until the display thread flushes them.
            console::resume();
            let c = self.current();
            if on.shown.is_some() {
                let _ = self.flush(&c, &[self.everything()]);
                self.leave_flip(&mut on, &c);
            }
            on.missed = false;
            if CONSOLE_FLUSH.load(Ordering::Acquire) {
                self.returned.store(cpu::rdtsc().max(1), Ordering::Release);
            }
            self.owner.store(0, Ordering::Release);
            self.owned.store(false, Ordering::Release);
        }
        kick(WORK_PRESENT);
        console_written();
    }

    /// Prints the figures of the ownership that ends, if a program had it
    /// and presented.
    fn report_session(&self) {
        let s: [u64; 7] = core::array::from_fn(|i| self.session[i].load(Ordering::Relaxed));
        let [n, px, copy, device, max, full, full_ticks] = s;
        if n == 0 || self.owner.load(Ordering::Acquire) == 0 {
            return;
        }
        let us = time::ticks_to_us;
        let p = plane::figures();
        kprintln!(
            "OPOS-METRIC display_present backend={} presents={n} kpx_avg={} us_avg={} copy_us_avg={} device_us_avg={} us_max={} full_presents={full} full_us_avg={} plane_updates={} plane_moves={} plane_move_us_avg={} plane_move_us_max={} gpu_polled={}",
            self.backend_name(),
            px / n / 1000,
            us((copy + device) / n),
            us(copy / n),
            us(device / n),
            us(max),
            if full == 0 { 0 } else { us(full_ticks / full) },
            p.updates,
            p.moves,
            if p.latency_n == 0 { 0 } else { p.latency_us / p.latency_n },
            p.latency_max_us,
            // Since boot: device waits that ended by looking (no interrupt).
            self.virtio().map_or(0, |s| s.gpu.stats.polled.load(Ordering::Relaxed)),
        );
    }

    /// Counts a present of `rects` for `frame` that took so many ticks to
    /// copy and to reach the screen.
    fn count(&self, frame: u64, rects: &[[u32; 4]], [copy, device]: [u64; 2]) {
        let pixels: u64 = rects.iter().map(|r| u64::from(r[2] - r[0]) * u64::from(r[3] - r[1])).sum();
        self.presents.fetch_add(1, Ordering::Relaxed);
        self.rects.fetch_add(rects.len() as u64, Ordering::Relaxed);
        self.pixels.fetch_add(pixels, Ordering::Relaxed);
        self.last_frame.store(frame, Ordering::Relaxed);
        if self.current_frame() > frame {
            self.late.fetch_add(1, Ordering::Relaxed);
        }
        let s = &self.session;
        s[0].fetch_add(1, Ordering::Relaxed);
        s[1].fetch_add(pixels, Ordering::Relaxed);
        s[2].fetch_add(copy, Ordering::Relaxed);
        s[3].fetch_add(device, Ordering::Relaxed);
        s[4].fetch_max(copy + device, Ordering::Relaxed);
        let [w, h] = self.size();
        if pixels == u64::from(w) * u64::from(h) {
            s[5].fetch_add(1, Ordering::Relaxed);
            s[6].fetch_add(copy + device, Ordering::Relaxed);
        }
    }

    /// TSC value at which frame `n` begins.
    pub fn frame_start(&self, n: u64) -> u64 {
        self.clock.start(n)
    }

    /// The frame under way.
    pub fn current_frame(&self) -> u64 {
        self.clock.at(cpu::rdtsc())
    }

    /// Has the screen report its vertical blank for a while, if it can.
    fn want_vblank(&self) {
        let until = cpu::rdtsc() + time::us_to_ticks(VBLANK_US);
        let screen = self.screen();
        if screen.caps() & VBLANK != 0 && self.vblank_until.swap(until, Ordering::AcqRel) == 0 {
            screen.vblank(true);
            // The display thread turns it off.
            kick(WORK_VBLANK);
        }
    }

    /// Turns the reports off when nobody has waited for a while; when to
    /// look again.
    fn vblank_idle(&self) -> Option<u64> {
        let until = self.vblank_until.load(Ordering::Acquire);
        if until == 0 {
            return None;
        }
        let waits = self.flipping.load(Ordering::Acquire) || cpu::rdtsc() < until;
        if waits || self.vblank_until.compare_exchange(until, 0, Ordering::AcqRel, Ordering::Relaxed).is_err() {
            return Some(until.max(cpu::rdtsc() + time::us_to_ticks(1000)));
        }
        self.screen().vblank(false);
        // Someone may have asked again just before that.
        if self.vblank_until.load(Ordering::Acquire) != 0 {
            self.screen().vblank(true);
        }
        None
    }

    /// Waits until frame `after + 1` has begun (`after` = u64::MAX: the
    /// next frame from now), or until `deadline` (TSC) or `interrupted`.
    /// None if it returned before the frame began.
    pub fn wait_frame(&self, after: u64, deadline: Option<u64>, interrupted: impl Fn() -> bool) -> Option<FrameInfo> {
        self.waits.fetch_add(1, Ordering::Relaxed);
        self.want_vblank();
        let target = if after == u64::MAX { self.current_frame() + 1 } else { after.saturating_add(1) };
        let start = self.frame_start(target);
        let until = deadline.map_or(start, |d| d.min(start));
        let _ = FRAME_WAITERS.wait_timeout(|| cpu::rdtsc() >= start, Some(until), interrupted);
        let now = cpu::rdtsc();
        if now < start {
            return None;
        }
        let frame = self.clock.at(now).max(target);
        Some(FrameInfo { frame, start: self.frame_start(frame), skipped: frame - target, now })
    }

    /// Copies rectangles `(left, top, right, bottom)` of the user buffer at
    /// `src` (rows `pitch` bytes apart, laid out like a screen of the size
    /// `known`) to the canvas, and flushes them. Returns the pixels copied.
    pub fn present_user(&self, src: u64, pitch: u64, known: [u32; 2], rects: &[[i32; 4]], frame: u64) -> Result<u64, NtStatus> {
        if pitch < 4 * u64::from(known[0]) || pitch % 4 != 0 || pitch > 1 << 20 {
            return Err(INVALID_PARAMETER);
        }
        let mut on = self.draw.lock();
        // This is newer than a present from memory that waits.
        if self.waiting.cancel() {
            on.missed = true;
        }
        let (c, size) = (self.current(), self.size());
        let size = [size[0].min(known[0]), size[1].min(known[1])];
        let t0 = cpu::rdtsc();
        self.fill_canvas(&on, &c);
        let mut copied: Vec<[u32; 4]> = Vec::with_capacity(rects.len());
        let mut result = Ok(());
        'rects: for r in rects.iter().filter_map(|r| clipped(r, size)) {
            let [x0, y0, x1, y1] = r;
            for y in y0..y1 {
                let from = src.wrapping_add(u64::from(y) * pitch + 4 * u64::from(x0));
                let to = c.canvas.base + 4 * (u64::from(y) * u64::from(c.canvas.stride) + u64::from(x0));
                // SAFETY: the row lies on the canvas (x and y are clipped to
                // the screen; stride >= width), which stays while `draw` is
                // held.
                let dst = unsafe { core::slice::from_raw_parts_mut(to as *mut u8, 4 * (x1 - x0) as usize) };
                if let Err(e) = uaccess::copy_from_user(dst, from) {
                    result = Err(e);
                    break 'rects;
                }
            }
            copied.push(r);
        }
        let t1 = cpu::rdtsc();
        // What was copied reaches the screen even if a later row faulted.
        if on.shown.is_some() {
            result = result.and(self.flush(&c, &[self.everything()]));
            self.leave_flip(&mut on, &c);
        } else if !copied.is_empty() {
            result = result.and(self.flush(&c, &copied));
        }
        self.count(frame, &copied, [t1 - t0, cpu::rdtsc() - t1]);
        result.map(|()| copied.iter().map(|r| u64::from(r[2] - r[0]) * u64::from(r[3] - r[1])).sum())
    }

    /// The pixel at (x, y), as stored on the canvas (for the self-tests,
    /// while nobody changes the screen).
    pub fn read_pixel(&self, x: u32, y: u32) -> u32 {
        let [w, h] = self.size();
        assert!(x < w && y < h);
        let c = self.current().canvas;
        let at = c.base + 4 * (u64::from(y) * u64::from(c.stride) + u64::from(x));
        // SAFETY: on the canvas.
        unsafe { (at as *const u32).read_volatile() }
    }

    /// Flushes the console's rows that changed (nothing while a compositor
    /// owns the screen: they stay marked).
    fn flush_console(&self) {
        // The device part takes long: not every quarter of a second.
        if self.is_owned() || !CONSOLE_FLUSH.load(Ordering::Acquire) {
            return;
        }
        let _on = self.draw.lock();
        if self.is_owned() {
            return;
        }
        let Some((y0, y1)) = console::take_dirty() else { return };
        let t0 = cpu::rdtsc();
        let done = self.flush(&self.current(), &[[0, y0 as u32, self.size()[0], y1 as u32]]);
        if done.is_err() {
            // The next look tries again.
            console::mark_dirty(y0, y1);
            return;
        }
        // From `release` to the console's picture on the screen.
        let returned = self.returned.swap(0, Ordering::AcqRel);
        let late = time::ticks_to_us(cpu::rdtsc().saturating_sub(returned));
        if returned != 0 && late > CONSOLE_LATE_US {
            kwarn!("Display: the console got the screen back after {} ms, {} of them in the last flush", late / 1000, time::ticks_to_us(cpu::rdtsc() - t0) / 1000);
        }
    }

    /// How long ago the console got the screen back without being flushed
    /// since (for the self-tests): None if it has been.
    pub fn console_waits(&self) -> Option<u64> {
        let returned = self.returned.load(Ordering::Acquire);
        (returned != 0).then(|| time::ticks_to_us(cpu::rdtsc().saturating_sub(returned)))
    }

    /// Whether a present from memory waits (for the self-tests).
    pub fn present_waits(&self) -> bool {
        self.waiting.is_some()
    }

    /// Whether the screen may still read a picture that it is to leave (for
    /// the self-tests).
    pub fn reads_left_pictures(&self) -> bool {
        !self.draw.lock().leaving.is_empty()
    }

    /// A display event of the host: the screen takes the size it asks for.
    fn display_event(&self) {
        let Some(mode) = self.virtio().and_then(|s| s.host_changed()) else { return };
        match set_mode(mode) {
            Ok(()) => kprintln!("virtio-gpu: the host's display is now {}x{}, and so is the screen", mode.width, mode.height),
            Err(e) => kwarn!("virtio-gpu: the host asks for {}x{}: {}", mode.width, mode.height, name(e)),
        }
    }

    /// OpSetCursorPlane: shows `image` as the hardware cursor, or hides the
    /// plane (None).
    pub fn set_cursor_plane(&self, image: Option<Image>) -> Result<(), NtStatus> {
        plane::set(self, image)
    }

    /// The cursor plane as the screen has it.
    pub fn plane_info(&self) -> PlaneInfo {
        plane::info(self)
    }
}

/// A console that took longer than this to come back is worth a line.
const CONSOLE_LATE_US: u64 = 1_500_000;

/// The console draws into memory that must be flushed (not the firmware's
/// framebuffer).
static CONSOLE_FLUSH: AtomicBool = AtomicBool::new(false);
/// Work for the display thread.
static PENDING: AtomicU32 = AtomicU32::new(0);
static WORK: WaitQueue = WaitQueue::new();
const WORK_CONSOLE: u32 = 1;
const WORK_CURSOR: u32 = 2;
const WORK_EVENT: u32 = 4;
const WORK_PRESENT: u32 = 8;
const WORK_VBLANK: u32 = 16;

fn kick(bits: u32) {
    PENDING.fetch_or(bits, Ordering::AcqRel);
    WORK.wake_all();
}

/// The console wrote (called after printing, with no lock held). Wakes
/// the display thread where the canvas must be flushed, unless interrupts
/// are off (an interrupt handler, a spin lock, a panic): then the thread
/// finds the rows within a quarter of a second.
pub fn console_written() {
    if CONSOLE_FLUSH.load(Ordering::Acquire) && cpu::interrupts_enabled() && !crate::panic::is_panicking() {
        kick(WORK_CONSOLE);
    }
}

/// A virtio-gpu raised an event (interrupt context).
pub fn device_event() {
    if CONSOLE_FLUSH.load(Ordering::Acquire) {
        kick(WORK_EVENT);
    }
}

/// The panic screen: the canvas, with the report on it, is shown without
/// sleeping or waiting for locks, whatever a present or a flip was doing.
pub fn panic_flush() {
    let Some(d) = get().filter(|d| !d.moving.load(Ordering::SeqCst)) else { return };
    if crate::panic::is_panicking() {
        // SAFETY: whoever has it never runs again, and was only reading.
        unsafe { d.current.force_unlock() };
    }
    if let Some(c) = d.current.try_lock() {
        c.screen.unflip();
    }
}

/// Starts the display thread, once.
fn start_thread() {
    static STARTED: AtomicBool = AtomicBool::new(false);
    if !STARTED.swap(true, Ordering::AcqRel) {
        crate::sched::spawn_with("display", crate::sched::SERVICE_PRIORITY, None, display_thread);
    }
}

/// Flushes the console's rows, moves the cursor plane, shows presents from
/// memory, handles display events.
fn display_thread() {
    let Some(d) = get() else { return };
    loop {
        // While the console shows, look for rows printed with interrupts
        // off four times a second; while a compositor owns the screen,
        // once a second (so a missed wake-up costs at most that).
        let wait = if d.flipping.load(Ordering::Acquire) {
            2_000 // a screen without a vertical blank must be asked
        } else if console::is_suspended() || !CONSOLE_FLUSH.load(Ordering::Acquire) {
            1_000_000
        } else {
            250_000
        };
        let deadline = cpu::rdtsc() + time::us_to_ticks(wait);
        let deadline = d.vblank_idle().map_or(deadline, |v| v.min(deadline));
        let _ = WORK.wait_timeout(|| PENDING.load(Ordering::Acquire) != 0, Some(deadline), || false);
        let work = PENDING.swap(0, Ordering::AcqRel);
        if work & WORK_EVENT != 0 {
            d.display_event();
        }
        if work & WORK_CURSOR != 0 {
            let _ = plane::sync(&d); // it says so once
        }
        if work & WORK_PRESENT != 0 || d.flipping.load(Ordering::Acquire) {
            d.show_ready();
        }
        d.flush_console();
    }
}

/// An open handle to the display; the owner's gives the display back when
/// it goes.
pub struct DisplayHandle {
    pub device: &'static Device,
    pub owner: bool,
    /// The screen's size when the holder last asked for it.
    known: AtomicU64,
}

impl DisplayHandle {
    /// The display's data; from now on the holder knows its size.
    pub fn info(&self) -> DisplayInfo {
        let info = self.device.info(self.owner);
        self.known.store(pack([info.width, info.height]), Ordering::Release);
        info
    }

    /// The size the holder's presents are made for.
    pub fn known(&self) -> [u32; 2] {
        unpack(self.known.load(Ordering::Acquire))
    }
}

impl Drop for DisplayHandle {
    fn drop(&mut self) {
        if self.owner {
            self.device.release();
        }
    }
}
