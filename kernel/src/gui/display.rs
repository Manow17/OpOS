//! The display device: the screen, its owner, its frame clock and its
//! cursor plane, over one of two back ends.
//!
//! * **Back ends.** The UEFI GOP framebuffer (the loader's linear
//!   framebuffer, mapped write-combining), or virtio-gpu in 2D mode
//!   (`drivers::virtio_gpu`): a scan-out resource the size of the screen
//!   whose backing (cached RAM) the kernel writes, then transfers and
//!   flushes rectangle by rectangle. Nothing above this file knows which
//!   one it is, except that only virtio-gpu has a cursor plane
//!   ([`abi::CURSOR_PLANE`]).
//! * **Which one.** The firmware's framebuffer comes first (at boot, from
//!   the loader). After PCI enumeration [`init_virtio`] moves the display
//!   to the first virtio-gpu when there is no firmware framebuffer (QEMU's
//!   `virtio-gpu-pci`, whose firmware display has no linear framebuffer)
//!   or when that framebuffer lies in the virtio-gpu's own BARs
//!   (`virtio-vga`: the same adapter); a virtio-gpu next to another
//!   adapter is left alone (the boot display stays the screen). If the
//!   virtio-gpu cannot be set up, the framebuffer stays (or there is no
//!   display, as without either).
//! * **Mode.** The screen keeps one size from boot: the firmware's mode,
//!   or virtio-gpu's preferred mode of its first enabled scan-out. When
//!   the host changes the displays (virtio-gpu's display event) the new
//!   preferred mode is read and logged, and the screen stays as it is;
//!   changing the mode while a compositor owns the screen needs telling
//!   it, which comes with the display settings (Phase 5 piece 14).
//! * **Owner.** One process at a time may own the display (a compositor).
//!   While it does, the kernel console draws nothing; when the owner's
//!   handle goes (closed, or the process ended), the console clears the
//!   screen and continues.
//! * **Present.** The owner composes into a buffer of its own and presents
//!   rectangles of it: the kernel copies them, row by row, from user memory
//!   to the framebuffer or the scan-out's backing; on virtio-gpu it then
//!   transfers and flushes those rectangles and returns when the device
//!   has done so. No process maps the device.
//! * **Frame clock.** A virtual vblank at 60 Hz: frame `n` begins at
//!   `epoch + n * period` on the TSC, on both back ends (virtio-gpu has no
//!   vblank). Waiting for a frame sleeps on the scheduler's deadline timer,
//!   so nothing ticks while nobody waits.
//! * **Cursor plane** (virtio-gpu). The owner gives an image
//!   (`OpSetCursorPlane`); from then on the kernel moves the hardware
//!   cursor wherever the raw input thread puts the cursor, and hides it
//!   while the cursor's shape is 0, without the compositor (as win32k
//!   moves a hardware pointer). The owner's handle going hides it.
//! * **The console and the panic screen on virtio-gpu** draw into the
//!   scan-out's backing like into a framebuffer; the display thread
//!   transfers and flushes the rows they touched, and a panic flushes the
//!   whole screen by polling.

use crate::arch::cpu;
use crate::drivers::pci::Bar;
use crate::drivers::virtio_gpu::{self, CursorPlane, GpuError, Scanout};
use crate::mm::{uaccess, vmm};
use crate::ntstatus::*;
use crate::proc::current_process;
use crate::sched::{Mutex, WaitQueue};
use super::screen::{Screen, ScreenMode};
use crate::{boot, console, time};
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicU64, Ordering};
use opos_winabi::gui::{self as abi, DisplayInfo, DisplayStats, FrameInfo, PlaneInfo};

/// Frames per second of the frame clock.
pub const REFRESH_HZ: u64 = 60;

/// Where presented pixels go.
pub enum Backend {
    /// The firmware's linear framebuffer.
    Framebuffer,
    /// virtio-gpu: a scan-out (and its cursor plane, if it could be made).
    Virtio { scanout: Scanout, plane: Option<CursorPlane> },
}

pub struct Device {
    pub width: u32,
    pub height: u32,
    /// Pixels per row.
    pub stride: u32,
    pub format: u32,
    pub masks: [u32; 3],
    /// Kernel address of the first pixel: the framebuffer (write-combining)
    /// or the scan-out's backing.
    base: u64,
    pub backend: Backend,
    /// TSC value at which frame 0 began.
    epoch: u64,
    /// TSC ticks per frame.
    period: u64,
    owned: AtomicBool,
    /// The owner's process; 0: none.
    owner: AtomicU64,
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

/// Sets the display up from the framebuffer the loader found (after the
/// TSC is calibrated). Returns it, or None without a framebuffer.
pub fn init() -> Option<&'static Device> {
    let fb = boot::data().framebuffer?;
    let base = vmm::framebuffer_virt()?;
    let format = match fb.format {
        opos_bootinfo::PixelFormat::BGRX => abi::FORMAT_BGRX,
        opos_bootinfo::PixelFormat::RGBX => abi::FORMAT_RGBX,
        _ => abi::FORMAT_MASKS,
    };
    let d = Device::new(fb.width, fb.height, fb.stride, format, [fb.red_mask, fb.green_mask, fb.blue_mask], base, Backend::Framebuffer);
    DEVICE.store(d as *const Device as *mut Device, Ordering::Release);
    Some(d)
}

/// After PCI enumeration and the virtio-gpu probe: moves the display to
/// virtio-gpu if the rules above say so (before anyone can own it).
/// Returns the display if it is on virtio-gpu now.
pub fn init_virtio() -> Option<&'static Device> {
    let gpu = *virtio_gpu::devices().first()?;
    let current = get();
    if let Some(fb) = boot::data().framebuffer.filter(|_| current.is_some()) {
        let same = gpu.function.bars.iter().any(|b| matches!(*b, Bar::Memory { base, size, .. } if (base..base + size).contains(&fb.phys_base)));
        if !same {
            kprintln!("  virtio-gpu {}: a second display adapter; the screen stays on the firmware's framebuffer", gpu.function.addr);
            return None;
        }
    }
    let fallback = if current.is_some() { "the firmware's framebuffer stays the screen" } else { "no display" };
    let modes = match gpu.display_info() {
        Ok(m) => m,
        Err(e) => {
            kwarn!("virtio-gpu {}: display information: {:?}; {fallback}", gpu.function.addr, e);
            return None;
        }
    };
    let index = modes.iter().take(gpu.scanouts as usize).position(|m| m.enabled && m.width > 0 && m.height > 0).unwrap_or(0);
    let (w, h) = match current {
        Some(d) => (d.width, d.height),
        None if modes[index].width > 0 && modes[index].height > 0 => (modes[index].width.clamp(640, 3840), modes[index].height.clamp(480, 2160)),
        None => (1024, 768),
    };
    let scanout = match Scanout::new(gpu, index as u32, w, h) {
        Ok(s) => s,
        Err(e) => {
            kwarn!("virtio-gpu {}: scan-out {index} at {w}x{h}: {:?}; {fallback}", gpu.function.addr, e);
            return None;
        }
    };
    let plane = match CursorPlane::new(gpu, index as u32) {
        Ok(p) => Some(p),
        Err(e) => {
            kwarn!("virtio-gpu {}: no cursor plane ({:?})", gpu.function.addr, e);
            None
        }
    };
    let base = scanout.pixels();
    let masks = [0xFF_0000, 0xFF00, 0xFF];
    let d = Device::new(w, h, w, abi::FORMAT_BGRX, masks, base, Backend::Virtio { scanout, plane });
    // The console moves onto the scan-out's backing (keeping what it shows
    // when it was on the same adapter's framebuffer) before the display
    // changes, so that it never draws on a screen nobody shows.
    console::attach(base, w as usize, h as usize, w as usize, masks);
    DEVICE.store(d as *const Device as *mut Device, Ordering::Release);
    CONSOLE_FLUSH.store(true, Ordering::Release);
    d.flush_console();
    crate::sched::spawn_with("display", crate::sched::SERVICE_PRIORITY, None, move || display_thread(d));
    Some(d)
}

/// The display, if there is one.
pub fn get() -> Option<&'static Device> {
    // SAFETY: set to leaked Boxes, never freed.
    unsafe { DEVICE.load(Ordering::Acquire).as_ref() }
}

/// STATUS_* for a failed device command.
fn status_of(e: GpuError) -> NtStatus {
    match e {
        GpuError::NoMemory | GpuError::Response { resp: virtio_gpu::RESP_ERR_OUT_OF_MEMORY, .. } => INSUFFICIENT_RESOURCES,
        GpuError::Invalid => INVALID_PARAMETER,
        _ => IO_DEVICE_ERROR,
    }
}

impl Device {
    #[allow(clippy::too_many_arguments)]
    fn new(width: u32, height: u32, stride: u32, format: u32, masks: [u32; 3], base: u64, backend: Backend) -> &'static Device {
        // A display that replaces another keeps its clock.
        let (epoch, period) = get().map_or_else(|| (cpu::rdtsc(), (time::tsc_hz() / REFRESH_HZ).max(1)), |d| (d.epoch, d.period));
        Box::leak(Box::new(Device {
            width,
            height,
            stride,
            format,
            masks,
            base,
            backend,
            epoch,
            period,
            owned: AtomicBool::new(false),
            owner: AtomicU64::new(0),
            presents: AtomicU64::new(0),
            rects: AtomicU64::new(0),
            pixels: AtomicU64::new(0),
            late: AtomicU64::new(0),
            waits: AtomicU64::new(0),
            acquisitions: AtomicU64::new(0),
            last_frame: AtomicU64::new(0),
            session: Default::default(),
        }))
    }

    /// "virtio-gpu" or "framebuffer" (logs and figures).
    pub fn backend_name(&self) -> &'static str {
        match self.backend {
            Backend::Framebuffer => "framebuffer",
            Backend::Virtio { .. } => "virtio-gpu",
        }
    }

    /// The scan-out, on virtio-gpu.
    pub fn scanout(&self) -> Option<&Scanout> {
        match &self.backend {
            Backend::Virtio { scanout, .. } => Some(scanout),
            Backend::Framebuffer => None,
        }
    }

    fn plane(&self) -> Option<&CursorPlane> {
        match &self.backend {
            Backend::Virtio { plane, .. } => plane.as_ref(),
            Backend::Framebuffer => None,
        }
    }

    /// The frame under way at TSC value `tsc`.
    pub fn frame_at(&self, tsc: u64) -> u64 {
        tsc.saturating_sub(self.epoch) / self.period
    }

    /// TSC value at which frame `n` begins.
    pub fn frame_start(&self, n: u64) -> u64 {
        self.epoch.saturating_add(n.saturating_mul(self.period))
    }

    pub fn current_frame(&self) -> u64 {
        self.frame_at(cpu::rdtsc())
    }

    pub fn is_owned(&self) -> bool {
        self.owned.load(Ordering::Acquire)
    }

    pub fn info(&self, owner: bool) -> DisplayInfo {
        DisplayInfo {
            width: self.width,
            height: self.height,
            stride: self.stride,
            format: self.format,
            red_mask: self.masks[0],
            green_mask: self.masks[1],
            blue_mask: self.masks[2],
            refresh_mhz: (REFRESH_HZ * 1000) as u32,
            frame_period: self.period,
            frequency: time::tsc_hz(),
            frame: self.current_frame(),
            flags: if self.is_owned() { abi::OWNED } else { 0 }
                | if owner { abi::OWNER } else { 0 }
                | if self.plane().is_some() { abi::CURSOR_PLANE } else { 0 },
            mode_serial: 0,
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

    /// Makes the caller the owner: the console stops drawing.
    pub fn acquire(&'static self) -> Result<DisplayHandle, NtStatus> {
        if self.owned.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire).is_err() {
            return Err(SHARING_VIOLATION);
        }
        self.owner.store(current_process().map_or(0, |p| p.pid), Ordering::Release);
        console::suspend();
        self.acquisitions.fetch_add(1, Ordering::Relaxed);
        for s in &self.session {
            s.store(0, Ordering::Relaxed);
        }
        Ok(DisplayHandle { device: self, owner: true })
    }

    /// A handle that may query and wait for frames, but not present.
    pub fn open(&'static self) -> DisplayHandle {
        DisplayHandle { device: self, owner: false }
    }

    fn release(&self) {
        self.report_session();
        // The display thread hides the cursor plane.
        if PLANE_ON.swap(false, Ordering::AcqRel) {
            kick(WORK_CURSOR);
        }
        // The console takes the screen back before anyone else can acquire
        // it, so it can never draw over a new owner.
        console::resume();
        self.owner.store(0, Ordering::Release);
        self.owned.store(false, Ordering::Release);
        console_written();
    }

    /// Prints the figures of the ownership that ends (if it presented).
    fn report_session(&self) {
        let s: [u64; 7] = core::array::from_fn(|i| self.session[i].load(Ordering::Relaxed));
        let [n, px, copy, device, max, full, full_ticks] = s;
        if n == 0 {
            return;
        }
        let us = time::ticks_to_us;
        let p = PLANE.lock();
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
            self.scanout().map_or(0, |s| s.gpu.stats.polled.load(Ordering::Relaxed)),
        );
    }

    /// Waits until frame `after + 1` has begun (`after` = u64::MAX: the
    /// next frame from now), or until `deadline` (TSC) or `interrupted`.
    /// None if it returned before the frame began.
    pub fn wait_frame(&self, after: u64, deadline: Option<u64>, interrupted: impl Fn() -> bool) -> Option<FrameInfo> {
        self.waits.fetch_add(1, Ordering::Relaxed);
        let target = if after == u64::MAX { self.current_frame() + 1 } else { after.saturating_add(1) };
        let start = self.frame_start(target);
        let until = deadline.map_or(start, |d| d.min(start));
        let _ = FRAME_WAITERS.wait_timeout(|| cpu::rdtsc() >= start, Some(until), interrupted);
        let now = cpu::rdtsc();
        if now < start {
            return None;
        }
        let frame = self.frame_at(now).max(target);
        Some(FrameInfo { frame, start: self.frame_start(frame), skipped: frame - target, now })
    }

    /// Copies rectangles `(left, top, right, bottom)` of the user buffer
    /// at `src` (rows `pitch` bytes apart, laid out like the screen) to
    /// the screen; on virtio-gpu, transfers and flushes them too. Returns
    /// the pixels copied.
    pub fn present_user(&self, src: u64, pitch: u64, rects: &[[i32; 4]], frame: u64) -> Result<u64, NtStatus> {
        let (w, h) = (i64::from(self.width), i64::from(self.height));
        if pitch < 4 * w as u64 || pitch % 4 != 0 || pitch > 1 << 20 {
            return Err(INVALID_PARAMETER);
        }
        let t0 = cpu::rdtsc();
        let mut pixels = 0u64;
        let mut copied: Vec<[u32; 4]> = Vec::with_capacity(rects.len());
        let mut result = Ok(());
        'rects: for r in rects {
            let (x0, y0) = (i64::from(r[0]).clamp(0, w), i64::from(r[1]).clamp(0, h));
            let (x1, y1) = (i64::from(r[2]).clamp(x0, w), i64::from(r[3]).clamp(y0, h));
            if x0 == x1 || y0 == y1 {
                continue;
            }
            let bytes = (4 * (x1 - x0)) as usize;
            for y in y0..y1 {
                let from = src.wrapping_add(y as u64 * pitch + 4 * x0 as u64);
                let to = self.base + 4 * (y as u64 * u64::from(self.stride) + x0 as u64);
                // SAFETY: the row lies inside the framebuffer or backing (x
                // and y are clipped to the screen; stride >= width).
                let dst = unsafe { core::slice::from_raw_parts_mut(to as *mut u8, bytes) };
                if let Err(e) = uaccess::copy_from_user(dst, from) {
                    result = Err(e);
                    break 'rects;
                }
            }
            copied.push([x0 as u32, y0 as u32, x1 as u32, y1 as u32]);
            pixels += ((x1 - x0) * (y1 - y0)) as u64;
        }
        let t1 = cpu::rdtsc();
        // What was copied reaches the screen even if a later row faulted.
        if let (Backend::Virtio { scanout, .. }, false) = (&self.backend, copied.is_empty()) {
            if let Err(e) = scanout.flush_rects(&copied) {
                result = result.and(Err(status_of(e)));
            }
        }
        let t2 = cpu::rdtsc();
        self.presents.fetch_add(1, Ordering::Relaxed);
        self.rects.fetch_add(copied.len() as u64, Ordering::Relaxed);
        self.pixels.fetch_add(pixels, Ordering::Relaxed);
        self.last_frame.store(frame, Ordering::Relaxed);
        if self.current_frame() > frame {
            self.late.fetch_add(1, Ordering::Relaxed);
        }
        let s = &self.session;
        s[0].fetch_add(1, Ordering::Relaxed);
        s[1].fetch_add(pixels, Ordering::Relaxed);
        s[2].fetch_add(t1 - t0, Ordering::Relaxed);
        s[3].fetch_add(t2 - t1, Ordering::Relaxed);
        s[4].fetch_max(t2 - t0, Ordering::Relaxed);
        if pixels == u64::from(self.width) * u64::from(self.height) {
            s[5].fetch_add(1, Ordering::Relaxed);
            s[6].fetch_add(t2 - t0, Ordering::Relaxed);
        }
        result.map(|_| pixels)
    }

    /// The pixel at (x, y), as stored in the framebuffer or the scan-out's
    /// backing (for the self-tests).
    pub fn read_pixel(&self, x: u32, y: u32) -> u32 {
        assert!(x < self.width && y < self.height);
        let at = self.base + 4 * (u64::from(y) * u64::from(self.stride) + u64::from(x));
        // SAFETY: inside the framebuffer mapping or the backing.
        unsafe { (at as *const u32).read_volatile() }
    }

    /// virtio-gpu: transfers and flushes the console's rows that changed
    /// (nothing while a compositor owns the screen).
    fn flush_console(&self) {
        let Some(s) = self.scanout() else { return };
        // Owned: leave the rows marked. `release` marks the whole screen
        // (console::resume) a moment before it clears `owned`; taking the
        // mark in between would lose it.
        if self.is_owned() {
            return;
        }
        let Some((y0, y1)) = console::take_dirty() else { return };
        let (y0, y1) = ((y0 as u32).min(self.height), (y1 as u32).min(self.height));
        if y0 < y1 {
            if let Err(e) = s.flush_rects(&[[0, y0, self.width, y1]]) {
                static WARNED: AtomicBool = AtomicBool::new(false);
                if !WARNED.swap(true, Ordering::Relaxed) {
                    kwarn!("virtio-gpu: console flush: {:?}", e);
                }
            }
        }
    }

    /// A display event of the host: reads the new preferred mode and logs
    /// it; the screen keeps its size.
    fn display_event(&self) {
        let Some(s) = self.scanout() else { return };
        if s.gpu.take_events() & virtio_gpu::EVENT_DISPLAY == 0 {
            return;
        }
        match s.gpu.display_info() {
            Ok(m) => {
                let m = m[s.index as usize];
                kprintln!(
                    "virtio-gpu: the host's display {} is now {}x{}{}; the screen stays {}x{}",
                    s.index,
                    m.width,
                    m.height,
                    if m.enabled { "" } else { " (off)" },
                    self.width,
                    self.height
                );
            }
            Err(e) => kwarn!("virtio-gpu: display information after an event: {:?}", e),
        }
    }

    /// Puts the cursor plane where the raw input thread put the cursor:
    /// shown, moved or hidden as needed.
    fn sync_plane(&self) {
        let Some(cp) = self.plane() else { return };
        let mut p = PLANE.lock();
        let c = super::router::cursor();
        // A move is timed from its raw event only if that event is new
        // since the plane was last looked at (SetCursorPos moves the
        // cursor without one).
        let fresh = c.time != 0 && c.time != p.last_event;
        p.last_event = c.time;
        let want = p.enabled && PLANE_ON.load(Ordering::Acquire) && c.shape != 0;
        let r = if !want {
            if !p.shown {
                return;
            }
            p.shown = false;
            cp.hide()
        } else if !p.shown {
            p.shown = true;
            (p.x, p.y) = (c.x, c.y);
            p.updates += 1;
            cp.show(c.x, c.y, p.hot.0, p.hot.1)
        } else if (p.x, p.y) != (c.x, c.y) {
            (p.x, p.y) = (c.x, c.y);
            p.moves += 1;
            let r = cp.move_to(c.x, c.y);
            // From the raw event to the device having the move.
            if fresh {
                let us = time::ticks_to_us(cpu::rdtsc().saturating_sub(c.time));
                p.latency_us += us;
                p.latency_n += 1;
                p.latency_max_us = p.latency_max_us.max(us);
            }
            r
        } else {
            Ok(())
        };
        if let Err(e) = r {
            p.errors += 1;
            if p.errors == 1 {
                kwarn!("virtio-gpu: cursor plane: {:?}", e);
            }
        }
    }

    /// OpSetCursorPlane: shows `image` (premultiplied BGRA, `w` x `h`, at
    /// most 64x64) as the hardware cursor with its hot spot at `hot`, or
    /// hides the plane (None).
    pub fn set_cursor_plane(&self, image: Option<(&[u32], u32, u32, u32, u32)>) -> Result<(), NtStatus> {
        let cp = self.plane().ok_or(NOT_SUPPORTED)?;
        let mut p = PLANE.lock();
        match image {
            None => {
                p.enabled = false;
                PLANE_ON.store(false, Ordering::Release);
            }
            Some((pixels, w, h, hx, hy)) => {
                let size = virtio_gpu::CURSOR_SIZE;
                if w == 0 || h == 0 || w > size || h > size || hx >= w || hy >= h || pixels.len() < (w * h) as usize {
                    return Err(INVALID_PARAMETER);
                }
                let mut straight = vec![0u32; (size * size) as usize];
                for y in 0..h {
                    for x in 0..w {
                        straight[(y * size + x) as usize] = unpremultiply(pixels[(y * w + x) as usize]);
                    }
                }
                cp.set_image(&straight).map_err(status_of)?;
                p.enabled = true;
                // Shown again with UPDATE_CURSOR, which makes the device
                // read the new image.
                p.shown = false;
                p.hot = (hx, hy);
                p.size = (w, h);
                p.hash = image_hash(&pixels[..(w * h) as usize]);
                PLANE_ON.store(true, Ordering::Release);
            }
        }
        drop(p);
        self.sync_plane();
        Ok(())
    }

    /// The cursor plane as the device has it (after applying the cursor's
    /// latest position).
    pub fn plane_info(&self) -> PlaneInfo {
        self.sync_plane();
        let p = PLANE.lock();
        PlaneInfo {
            flags: if p.shown { abi::PLANE_SHOWN } else { 0 } | if p.enabled && PLANE_ON.load(Ordering::Acquire) { abi::PLANE_ENABLED } else { 0 },
            x: p.x,
            y: p.y,
            hot_x: p.hot.0,
            hot_y: p.hot.1,
            width: p.size.0,
            height: p.size.1,
            reserved: 0,
            image_hash: p.hash,
            updates: p.updates,
            moves: p.moves,
            move_us_total: p.latency_us,
            move_us_max: p.latency_max_us,
            move_count: p.latency_n,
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

/// FNV-1a (64 bits) of pixels as little-endian bytes ([`PlaneInfo`]).
pub fn image_hash(pixels: &[u32]) -> u64 {
    let mut h: u64 = 0xCBF2_9CE4_8422_2325;
    for p in pixels {
        for b in p.to_le_bytes() {
            h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01B3);
        }
    }
    h
}

/// The cursor plane's state.
struct Plane {
    /// The owner gave an image.
    enabled: bool,
    /// The device shows it, with its hot spot at (x, y).
    shown: bool,
    x: i32,
    y: i32,
    hot: (u32, u32),
    size: (u32, u32),
    hash: u64,
    updates: u64,
    moves: u64,
    errors: u64,
    /// The cursor's raw event time when the plane was last looked at, and
    /// the moves' times from their raw events to the device.
    last_event: u64,
    latency_us: u64,
    latency_n: u64,
    latency_max_us: u64,
}

static PLANE: Mutex<Plane> = Mutex::new(Plane {
    enabled: false,
    shown: false,
    x: 0,
    y: 0,
    hot: (0, 0),
    size: (0, 0),
    hash: 0,
    updates: 0,
    moves: 0,
    errors: 0,
    last_event: 0,
    latency_us: 0,
    latency_n: 0,
    latency_max_us: 0,
});
/// The owner has the plane on: cursor changes wake the display thread.
static PLANE_ON: AtomicBool = AtomicBool::new(false);

/// The console draws into memory that must be flushed (virtio-gpu).
static CONSOLE_FLUSH: AtomicBool = AtomicBool::new(false);
/// Work for the display thread.
static PENDING: AtomicU32 = AtomicU32::new(0);
static WORK: WaitQueue = WaitQueue::new();
const WORK_CONSOLE: u32 = 1;
const WORK_CURSOR: u32 = 2;
const WORK_EVENT: u32 = 4;

fn kick(bits: u32) {
    PENDING.fetch_or(bits, Ordering::AcqRel);
    WORK.wake_all();
}

/// The console wrote (called after printing, with no lock held). Wakes
/// the display thread on virtio-gpu, unless interrupts are off (an
/// interrupt handler, a spin lock, a panic): then the thread finds the
/// rows within a quarter of a second.
pub fn console_written() {
    if CONSOLE_FLUSH.load(Ordering::Acquire) && cpu::interrupts_enabled() && !crate::panic::is_panicking() {
        kick(WORK_CONSOLE);
    }
}

/// The raw input thread published the cursor: wakes the display thread
/// if the cursor plane is on and the hot spot moved or the cursor was
/// shown or hidden.
pub fn cursor_changed(x: i32, y: i32, shown: bool) {
    static LAST: AtomicU64 = AtomicU64::new(u64::MAX);
    let now = u64::from(x as u32 & 0x7FFF_FFFF) | (u64::from(y as u32 & 0x7FFF_FFFF) << 31) | (u64::from(shown) << 62);
    if LAST.swap(now, Ordering::AcqRel) != now && PLANE_ON.load(Ordering::Acquire) {
        kick(WORK_CURSOR);
    }
}

/// A virtio-gpu raised an event (interrupt context).
pub fn device_event() {
    if CONSOLE_FLUSH.load(Ordering::Acquire) {
        kick(WORK_EVENT);
    }
}

/// The panic screen on virtio-gpu: flushes the whole screen by polling.
pub fn panic_flush() {
    if let Some(s) = get().and_then(Device::scanout) {
        s.panic_flush();
    }
}

/// virtio-gpu's display thread: flushes the console's rows, moves the
/// cursor plane, handles display events.
fn display_thread(d: &'static Device) {
    loop {
        // While the console shows, look for rows printed with interrupts
        // off four times a second; while a compositor owns the screen,
        // once a second (so a missed wake-up costs at most that).
        let wait = if console::is_suspended() { 1_000_000 } else { 250_000 };
        let deadline = cpu::rdtsc() + time::us_to_ticks(wait);
        let _ = WORK.wait_timeout(|| PENDING.load(Ordering::Acquire) != 0, Some(deadline), || false);
        let work = PENDING.swap(0, Ordering::AcqRel);
        if work & WORK_EVENT != 0 {
            d.display_event();
        }
        if work & WORK_CURSOR != 0 {
            d.sync_plane();
        }
        d.flush_console();
    }
}

/// The process that owns the display (None: nobody, or the kernel).
#[allow(dead_code)] // Phase 8's pieces 2 and 15
pub fn owner() -> Option<u64> {
    get().map(|d| d.owner.load(Ordering::Acquire)).filter(|&pid| pid != 0)
}

/// An open handle to the display; the owner's gives the display back when
/// it goes.
pub struct DisplayHandle {
    pub device: &'static Device,
    pub owner: bool,
}

impl Drop for DisplayHandle {
    fn drop(&mut self) {
        if self.owner {
            self.device.release();
        }
    }
}

/// Takes `screen` in the place of the one in use.
#[allow(dead_code)] // Phase 8's pieces 14, 20 and 21
pub fn use_screen(screen: Arc<dyn Screen>) {
    let _ = screen;
    kwarn!("Display: another screen cannot be used yet");
}

/// The screen's vertical blank, at `time` (from an interrupt).
#[allow(dead_code)] // Phase 8's pieces 14, 20 and 21
pub fn vblank(time: u64) {
    let _ = time;
}

/// The sizes the screen offers.
#[allow(dead_code)] // Phase 8's pieces 14 and 23
pub fn modes() -> Vec<ScreenMode> {
    Vec::new()
}

/// Changes the screen's size, then tells the window manager
/// (`wm::screen_changed`).
#[allow(dead_code)] // Phase 8's pieces 14 and 23
pub fn set_mode(mode: ScreenMode) -> Result<(), NtStatus> {
    let _ = mode;
    Err(NOT_SUPPORTED)
}
