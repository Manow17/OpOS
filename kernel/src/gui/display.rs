//! The display device: the UEFI GOP framebuffer, its owner and its frame
//! clock.
//!
//! * **Owner.** One process at a time may own the display (a compositor).
//!   While it does, the kernel console draws nothing; when the owner's
//!   handle goes (closed, or the process ended), the console clears the
//!   screen and continues.
//! * **Present.** The owner composes into a buffer of its own and presents
//!   rectangles of it: the kernel copies them, row by row, from user memory
//!   to the write-combining framebuffer. No process maps the device.
//! * **Frame clock.** A virtual vblank at 60 Hz: frame `n` begins at
//!   `epoch + n * period` on the TSC. Waiting for a frame sleeps on the
//!   scheduler's deadline timer, so nothing ticks while nobody waits.

use crate::arch::cpu;
use crate::mm::{uaccess, vmm};
use crate::ntstatus::*;
use crate::sched::WaitQueue;
use crate::sync::SpinLock;
use crate::{boot, console, time};
use alloc::boxed::Box;
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, Ordering};
use opos_winabi::gui::{self as abi, DisplayInfo, DisplayStats, FrameInfo};

/// Frames per second of the frame clock.
pub const REFRESH_HZ: u64 = 60;

pub struct Device {
    pub width: u32,
    pub height: u32,
    /// Pixels per framebuffer row.
    pub stride: u32,
    pub format: u32,
    pub masks: [u32; 3],
    /// Kernel address of the framebuffer (write-combining).
    virt: u64,
    /// TSC value at which frame 0 began.
    epoch: u64,
    /// TSC ticks per frame.
    period: u64,
    owned: AtomicBool,
    presents: AtomicU64,
    rects: AtomicU64,
    pixels: AtomicU64,
    late: AtomicU64,
    waits: AtomicU64,
    acquisitions: AtomicU64,
    last_frame: AtomicU64,
}

static DEVICE: AtomicPtr<Device> = AtomicPtr::new(core::ptr::null_mut());
/// Threads waiting for a frame (each wakes by its own deadline).
static FRAME_WAITERS: WaitQueue = WaitQueue::new();

/// Sets the display up from the framebuffer the loader found (after the
/// TSC is calibrated). Returns it, or None without a framebuffer.
pub fn init() -> Option<&'static Device> {
    let fb = boot::data().framebuffer?;
    let virt = vmm::framebuffer_virt()?;
    let format = match fb.format {
        opos_bootinfo::PixelFormat::BGRX => abi::FORMAT_BGRX,
        opos_bootinfo::PixelFormat::RGBX => abi::FORMAT_RGBX,
        _ => abi::FORMAT_MASKS,
    };
    let d = Box::leak(Box::new(Device {
        width: fb.width,
        height: fb.height,
        stride: fb.stride,
        format,
        masks: [fb.red_mask, fb.green_mask, fb.blue_mask],
        virt,
        epoch: cpu::rdtsc(),
        period: (time::tsc_hz() / REFRESH_HZ).max(1),
        owned: AtomicBool::new(false),
        presents: AtomicU64::new(0),
        rects: AtomicU64::new(0),
        pixels: AtomicU64::new(0),
        late: AtomicU64::new(0),
        waits: AtomicU64::new(0),
        acquisitions: AtomicU64::new(0),
        last_frame: AtomicU64::new(0),
    }));
    DEVICE.store(d, Ordering::Release);
    Some(d)
}

/// The display, if there is one.
pub fn get() -> Option<&'static Device> {
    // SAFETY: set once to a leaked Box, never freed.
    unsafe { DEVICE.load(Ordering::Acquire).as_ref() }
}

impl Device {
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
            flags: if self.is_owned() { abi::OWNED } else { 0 } | if owner { abi::OWNER } else { 0 },
            reserved: 0,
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
        console::suspend();
        self.acquisitions.fetch_add(1, Ordering::Relaxed);
        Ok(DisplayHandle { device: self, owner: true, input: SpinLock::new(super::input::Reader::new()) })
    }

    /// A handle that may query and wait for frames, but not present.
    pub fn open(&'static self) -> DisplayHandle {
        DisplayHandle { device: self, owner: false, input: SpinLock::new(super::input::Reader::new()) }
    }

    fn release(&self) {
        // The console takes the screen back before anyone else can acquire
        // it, so it can never draw over a new owner.
        console::resume();
        self.owned.store(false, Ordering::Release);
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
    /// the framebuffer. Returns the pixels copied.
    pub fn present_user(&self, src: u64, pitch: u64, rects: &[[i32; 4]], frame: u64) -> Result<u64, NtStatus> {
        let (w, h) = (i64::from(self.width), i64::from(self.height));
        if pitch < 4 * w as u64 || pitch % 4 != 0 || pitch > 1 << 20 {
            return Err(INVALID_PARAMETER);
        }
        let mut pixels = 0u64;
        let mut copied = 0u64;
        let mut result = Ok(());
        'rects: for r in rects {
            let (x0, y0) = (i64::from(r[0]).clamp(0, w), i64::from(r[1]).clamp(0, h));
            let (x1, y1) = (i64::from(r[2]).clamp(x0, w), i64::from(r[3]).clamp(y0, h));
            if x0 == x1 || y0 == y1 {
                continue;
            }
            copied += 1;
            let bytes = (4 * (x1 - x0)) as usize;
            for y in y0..y1 {
                let from = src.wrapping_add(y as u64 * pitch + 4 * x0 as u64);
                let to = self.virt + 4 * (y as u64 * u64::from(self.stride) + x0 as u64);
                // SAFETY: the row lies inside the framebuffer mapping (x
                // and y are clipped to the screen; stride >= width).
                let dst = unsafe { core::slice::from_raw_parts_mut(to as *mut u8, bytes) };
                if let Err(e) = uaccess::copy_from_user(dst, from) {
                    result = Err(e);
                    break 'rects;
                }
            }
            pixels += ((x1 - x0) * (y1 - y0)) as u64;
        }
        self.presents.fetch_add(1, Ordering::Relaxed);
        self.rects.fetch_add(copied, Ordering::Relaxed);
        self.pixels.fetch_add(pixels, Ordering::Relaxed);
        self.last_frame.store(frame, Ordering::Relaxed);
        if self.current_frame() > frame {
            self.late.fetch_add(1, Ordering::Relaxed);
        }
        result.map(|_| pixels)
    }

    /// The framebuffer's pixel at (x, y), as stored (for the self-tests).
    pub fn read_pixel(&self, x: u32, y: u32) -> u32 {
        assert!(x < self.width && y < self.height);
        let at = self.virt + 4 * (u64::from(y) * u64::from(self.stride) + u64::from(x));
        // SAFETY: inside the framebuffer mapping.
        unsafe { (at as *const u32).read_volatile() }
    }
}

/// An open handle to the display; the owner's gives the display back when
/// it goes.
pub struct DisplayHandle {
    pub device: &'static Device,
    pub owner: bool,
    /// The owner's place in the raw input queue (from the moment it
    /// acquired the display).
    pub input: SpinLock<super::input::Reader>,
}

impl Drop for DisplayHandle {
    fn drop(&mut self) {
        if self.owner {
            self.device.release();
        }
    }
}
