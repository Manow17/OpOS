//! Xe-LP's planes as a screen (Phase 8 piece 21): `opos-xe`'s [`Planes`]
//! behind the display's trait. What the chip is told is `opos-xe`'s; here is
//! which memory it shows, and when.
//!
//! * **The canvas** is where the firmware drew. On a chip that is the
//!   loader's framebuffer, and a screen that shows anything else is not
//!   taken. The model of the chip has no aperture onto its picture: there
//!   the canvas is memory of its own, and a flush copies.
//! * **A flip** shows the presented memory itself. Its pages stay in the
//!   global table for the next time: a program presents the same few
//!   pictures again and again. What cannot be shown so is refused, and the
//!   display copies it to the canvas.
//! * **The cursor** has two pictures, one shown and one to draw the next in.
//! * **`unflip` takes no lock:** a panic calls it too.
//!
//! The engine need not have started for any of this ([`Chip::alone`]).

use crate::arch::cpu;
use crate::boot;
use crate::gui::display;
use crate::gui::screen::{CURSOR, Canvas, FLIP, Picture, Screen, ScreenMode, VBLANK};
use crate::mm::{PAGE_SIZE, phys_to_virt, vmm};
use crate::ntstatus::*;
use crate::sched::{self, Mutex};
use crate::sync::SetOnce;
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, Ordering};
use opos_bootinfo::PixelFormat;
use opos_winabi::gui as abi;
use opos_xe::{Frames, GlobalTable, Mmio, Planes};

/// Pictures that stay mapped: those of a program with a few, twice.
const KEPT: usize = 6;
/// The pages of a cursor's picture, 64x64, and how far the second lies behind
/// the first: at the next multiple of 64 KiB, which the planes want.
const POINTER_PAGES: usize = 4;
const POINTER_APART: usize = 16;
/// The longest wait for the cursor's last picture to be the one shown.
const POINTER_MS: u32 = 50;

/// What the driver of the chip gives.
pub struct Chip {
    pub mmio: Arc<dyn Mmio>,
    /// The one there is, which the engine uses too.
    pub table: Arc<GlobalTable>,
    pub frames: Arc<dyn Frames>,
    /// Where the processor sees the global table's memory (BAR 2); None: not
    /// at all, as on the model.
    pub aperture: Option<u64>,
    /// No engine started: the planes turn the chip's interrupts on and off.
    pub alone: bool,
}

/// The screen, once there is one.
static SCREEN: SetOnce<Arc<XeScreen>> = SetOnce::new();

pub fn get() -> Option<&'static Arc<XeScreen>> {
    SCREEN.get()
}

/// Finds the lit screen, once. It is not in use yet: [`take`].
pub fn find(chip: Chip) -> Result<&'static Arc<XeScreen>, &'static str> {
    let screen = Arc::new(XeScreen::new(chip)?);
    let mut first = false;
    let kept = SCREEN.get_or_set(|| {
        first = true;
        screen
    });
    first.then_some(kept).ok_or("there is one already")
}

/// The display moves to the screen found.
pub fn take() {
    if let Some(s) = get() {
        display::use_screen(s.clone());
        let m = s.mode;
        kok!("Xe: the screen is {}x{} at {}.{:03} Hz{}", m.width, m.height, m.refresh_mhz / 1000, m.refresh_mhz % 1000, if s.planes.has_cursor() { ", with a cursor plane" } else { "" });
    }
}

/// From the chip's interrupt, before the engine's part is asked.
pub fn interrupt() {
    if let Some(s) = get()
        && s.planes.interrupt()
    {
        s.blanks.fetch_add(1, Ordering::Relaxed);
        display::vblank(cpu::rdtsc());
    }
}

pub struct XeScreen {
    planes: Planes,
    table: Arc<GlobalTable>,
    frames: Arc<dyn Frames>,
    mode: ScreenMode,
    canvas: Canvas,
    /// The firmware's pages, if a flush has to copy there.
    copied: Option<Copied>,
    /// Mapped pictures, the last used one at the end.
    mapped: Mutex<Vec<Mapped>>,
    pointer: Mutex<Pointer>,
    /// Vertical blanks told.
    pub blanks: AtomicU64,
}

/// A canvas of its own.
struct Copied {
    _pixels: Vec<u32>,
    pages: Vec<u64>,
    stride: u64,
}

struct Mapped {
    frames: Box<[u64]>,
    at: u32,
}

#[derive(Default)]
struct Pointer {
    /// Made when first needed.
    pictures: Option<Pictures>,
    /// The one shown last.
    shown: usize,
    at: [i32; 2],
    hot: [u32; 2],
}

struct Pictures {
    at: u32,
    /// The first one's, then the second one's.
    pages: Vec<u64>,
}

impl XeScreen {
    fn new(chip: Chip) -> Result<XeScreen, &'static str> {
        let Chip { mmio, table, frames, aperture, alone } = chip;
        let planes = Planes::find(mmio, table.clone()).map_err(|_| "the firmware set the screen up in a way this driver does not know")?;
        if alone {
            planes.alone();
        }
        let (width, height, measured) = planes.mode();
        let (canvas, copied) = match aperture {
            Some(aperture) => (firmwares(&planes, aperture).ok_or("the loader's picture is not the one on the screen")?, None),
            None => {
                let mut pixels = vec![0u32; width as usize * height as usize];
                let base = pixels.as_mut_ptr() as u64;
                let pages = planes.firmware_pages();
                if pages.is_empty() {
                    return Err("the firmware's picture has no pages");
                }
                let canvas = Canvas { base, stride: width, format: abi::FORMAT_BGRX, masks: [0xFF_0000, 0xFF00, 0xFF] };
                (canvas, Some(Copied { _pixels: pixels, pages, stride: planes.firmware().1.into() }))
            }
        };
        let edid = planes.edid(&|| frames.now()).unwrap_or_default();
        let refresh_mhz = refresh([width, height], measured, &opos_edid::edid_modes(&edid));
        let mode = ScreenMode { width, height, refresh_mhz };
        Ok(XeScreen { planes, table, frames, mode, canvas, copied, mapped: Mutex::new(Vec::new()), pointer: Mutex::new(Pointer::default()), blanks: AtomicU64::new(0) })
    }

    /// Where the pages lie for the chip, which is told if they are new.
    fn map(&self, frames: &[u64]) -> Result<u32, NtStatus> {
        let mut mapped = self.mapped.lock();
        let known = mapped.iter().position(|m| *m.frames == *frames);
        let m = match known {
            Some(i) => mapped.remove(i),
            None => {
                // The last two may be on the screen or on their way there.
                if mapped.len() == KEPT {
                    let old = mapped.remove(0);
                    sched::without_interrupts(|| self.table.unmap(old.at, old.frames.len() as u32));
                }
                // The table's lock is the engine's too, which holds it with
                // interrupts off.
                let at = sched::without_interrupts(|| self.table.map(frames, true)).map_err(|_| NO_MEMORY)?;
                Mapped { frames: frames.into(), at }
            }
        };
        let at = m.at;
        mapped.push(m);
        Ok(at)
    }

    /// Two pictures for the cursor, in one mapping.
    fn pictures(&self) -> Result<Pictures, NtStatus> {
        let mut pages = Vec::new();
        while pages.len() < 2 * POINTER_PAGES
            && let Some(page) = self.frames.take()
        {
            pages.push(page);
        }
        let mapped = (pages.len() == 2 * POINTER_PAGES).then(|| {
            // (What lies between them is never shown.)
            let between = core::iter::repeat_n(&pages[0], POINTER_APART - POINTER_PAGES);
            let all: Vec<u64> = pages[..POINTER_PAGES].iter().chain(between).chain(&pages[POINTER_PAGES..]).copied().collect();
            sched::without_interrupts(|| self.table.map(&all, true)).ok()
        });
        match mapped.flatten() {
            Some(at) => Ok(Pictures { at, pages }),
            None => {
                pages.iter().for_each(|page| self.frames.give(*page));
                Err(NO_MEMORY)
            }
        }
    }

    fn place(&self, p: &Pointer) {
        let [x, y] = [0, 1].map(|i| p.at[i].saturating_sub(p.hot[i] as i32));
        self.planes.move_cursor(x, y);
    }
}

/// The loader's framebuffer, if it is what the plane shows.
fn firmwares(planes: &Planes, aperture: u64) -> Option<Canvas> {
    let fb = boot::data().framebuffer?;
    let (address, stride) = planes.firmware();
    let (width, height, _) = planes.mode();
    let same = fb.phys_base == aperture + u64::from(address) && fb.stride * 4 == stride && (fb.width, fb.height) == (width, height);
    let format = match fb.format {
        PixelFormat::BGRX => abi::FORMAT_BGRX,
        PixelFormat::RGBX => abi::FORMAT_RGBX,
        _ => return None,
    };
    let base = vmm::framebuffer_virt().filter(|_| same)?;
    Some(Canvas { base, stride: fb.stride, format, masks: [fb.red_mask, fb.green_mask, fb.blue_mask] })
}

/// The refresh the screen gives for its size, if one is what was measured but
/// for the measurement's error (one part in 200).
pub fn refresh(size: [u32; 2], measured: u32, modes: &[(u32, u32, u32)]) -> u32 {
    let near = modes.iter().filter(|m| [m.0, m.1] == size && m.2.abs_diff(measured) <= measured / 200);
    near.map(|m| m.2).min_by_key(|r| r.abs_diff(measured)).unwrap_or(measured)
}

impl Screen for XeScreen {
    fn caps(&self) -> u32 {
        FLIP | VBLANK | if self.planes.has_cursor() { CURSOR } else { 0 }
    }

    fn mode(&self) -> ScreenMode {
        self.mode
    }

    /// Another would need clocks and voltages of the board.
    fn modes(&self) -> Vec<ScreenMode> {
        vec![self.mode]
    }

    fn canvas(&self) -> Canvas {
        self.canvas
    }

    fn flush(&self, rects: &[[i32; 4]]) -> Result<(), NtStatus> {
        let Some(c) = &self.copied else { return Ok(()) };
        let size = [self.mode.width as i32, self.mode.height as i32];
        for r in rects {
            let [x0, x1] = [r[0], r[2]].map(|x| x.clamp(0, size[0]) as u64);
            let [y0, y1] = [r[1], r[3]].map(|y| y.clamp(0, size[1]) as u64);
            for y in y0..y1 {
                let (mut from, mut to) = (self.canvas.base + 4 * (y * u64::from(self.canvas.stride) + x0), y * c.stride + 4 * x0);
                let end = y * c.stride + 4 * x1;
                while to < end {
                    let n = (end - to).min(PAGE_SIZE - to % PAGE_SIZE);
                    let page = phys_to_virt(c.pages[(to / PAGE_SIZE) as usize]) + to % PAGE_SIZE;
                    // SAFETY: from the canvas, which `copied` holds, to a page
                    // of the firmware's picture; both hold every row.
                    unsafe { core::ptr::copy_nonoverlapping(from as *const u8, page as *mut u8, n as usize) };
                    (from, to) = (from + n, to + n);
                }
            }
        }
        Ok(())
    }

    fn flip(&self, picture: &Picture) -> Result<(), NtStatus> {
        if picture.offset % PAGE_SIZE != 0 || !self.planes.takes(0, picture.stride, picture.format) {
            return Err(NOT_SUPPORTED);
        }
        let bytes = u64::from(picture.stride) * u64::from(self.mode.height - 1) + 4 * u64::from(self.mode.width);
        let first = (picture.offset / PAGE_SIZE) as usize;
        let frames = picture.frames.get(first..).and_then(|f| f.get(..bytes.div_ceil(PAGE_SIZE) as usize)).ok_or(INVALID_PARAMETER)?;
        let at = self.map(frames)?;
        // The planes read memory, not the processor's caches.
        for frame in frames {
            self.frames.flush(*frame, PAGE_SIZE);
        }
        self.planes.flip(at, picture.stride, picture.format);
        Ok(())
    }

    fn flipped(&self) -> bool {
        self.planes.flipped()
    }

    fn unflip(&self) {
        self.planes.unflip();
    }

    fn set_mode(&self, _: ScreenMode) -> Result<(), NtStatus> {
        Err(NOT_SUPPORTED)
    }

    fn vblank(&self, on: bool) {
        self.planes.vblank(on);
    }

    fn cursor(&self, image: Option<&[u32; 4096]>, hot: [u32; 2]) -> Result<(), NtStatus> {
        if !self.planes.has_cursor() {
            return Err(NOT_SUPPORTED);
        }
        let mut p = self.pointer.lock();
        let Some(image) = image else {
            self.planes.cursor(None);
            return Ok(());
        };
        if p.pictures.is_none() {
            p.pictures = Some(self.pictures()?);
        }
        // The other one may still be read until the next blank.
        for _ in 0..POINTER_MS {
            if self.planes.cursor_changed() {
                break;
            }
            sched::sleep_ms(1);
        }
        p.shown ^= 1;
        let Some(pictures) = &p.pictures else { return Err(NO_MEMORY) };
        let at = pictures.at + (p.shown * POINTER_APART) as u32 * PAGE_SIZE as u32;
        for (page, pixels) in pictures.pages[p.shown * POINTER_PAGES..].iter().zip(image.chunks_exact(PAGE_SIZE as usize / 4)) {
            for (i, two) in pixels.chunks_exact(2).enumerate() {
                self.frames.write(page + 8 * i as u64, u64::from(two[1]) << 32 | u64::from(two[0]));
            }
            self.frames.flush(*page, PAGE_SIZE);
        }
        p.hot = hot;
        self.place(&p);
        self.planes.cursor(Some(at));
        Ok(())
    }

    fn move_cursor(&self, x: i32, y: i32) {
        let mut p = self.pointer.lock();
        p.at = [x, y];
        self.place(&p);
    }
}
